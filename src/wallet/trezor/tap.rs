//! A tap on the OPTIGA's I²C bus, between the MCU and rsemu's
//! `infineon.optiga`.
//!
//! The part is moved to a bus of its own that no controller masters
//! ([`INNER_BUS`]); the tap takes its place on the MCU's bus and forwards
//! every call to the part's [`I2cSlave`] face. It adds no time. It does two
//! things on the way:
//!
//! * **Bring-up trace**: `WLTEMU_OPTIGA=1` prints every transfer, both ways,
//!   as it happens. Frames are the IFX I2C data link's (FCTR, LEN, packet,
//!   FCS; IFX I2C Protocol Specification §3); under the Shielded Connection
//!   their payload is encrypted.
//! * **STOP-GAP for rsemu#155** (fixed upstream after 0.0.27): rsemu 0.0.27's
//!   HMAC verification (`DecryptSym` in an HMAC mode, the authorization into
//!   `Auto`) MACs the session's challenge *and then* the host's input, which
//!   per the SRM (v3.70, Table 47 and its notes) already begins with that
//!   challenge; a correct host never reaches `Auto`. The Safe 5 and Safe 3
//!   firmware authorize this way before their PIN objects, and stop on
//!   "derive_kek_set failed". Until a release has the fix, the tap drops the
//!   challenge from the input of such a command (re-framing it, with a fresh
//!   FCS), so 0.0.27 MACs exactly what the part would. Remove this with the
//!   bump to the release that carries rsemu's fix.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::bus::i2c::{Ack, Address, Direction, I2cSlave};
use rsemu::core::Captured;
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::dev::infineon::optiga::{cmd, fcs, frame};

/// The bus the part is moved to.
pub const INNER_BUS: &str = "wltemu-optiga-tap";

/// The `DATA` register (IFX I2C §2.1, Table 2-1): frames go through it.
const REG_DATA: u8 = 0x80;
/// `GetRandom` (SRM, "Commands"); its `0x00` parameter keeps the random in
/// a session context when the data names one.
const GET_RANDOM: u8 = 0x0c;
/// The command code's top bit: "flush last error" (SRM, the APDU's `Cmd`).
const CMD_FLUSH: u8 = 0x80;

#[derive(Debug, Default)]
struct State {
    /// The direction of the transfer in progress, if one is.
    dir: Option<Direction>,
    /// Its bytes so far (for the trace).
    bytes: Vec<u8>,
    /// The byte the part last put on the bus, delivered at its acknowledge.
    out: u8,
    /// A write to `DATA` held back until its stop, to be fixed up.
    held: Option<Vec<u8>>,
    /// Session contexts a `GetRandom` filled, and how many bytes (optional
    /// data and random) each holds.
    challenges: BTreeMap<u16, usize>,
}

/// The tap. See the module documentation.
#[derive(Debug)]
pub struct OptigaTap {
    part: Arc<Captured<dyn I2cSlave>>,
    print: bool,
    state: Mutex<State>,
}

impl OptigaTap {
    pub fn new(part: Arc<Captured<dyn I2cSlave>>, print: bool) -> OptigaTap {
        OptigaTap {
            part,
            print,
            state: Mutex::with_rank(LockRank::LEAF, State::default()),
        }
    }

    /// The end of a transfer: deliver a held frame, print the transfer.
    fn finish(&self, part: &Arc<dyn I2cSlave>) {
        let (held, dir, bytes) = {
            let mut s = self.state.lock();
            let held = s.held.take();
            let held = held.map(|f| fix_up(&mut s.challenges, f));
            (held, s.dir.take(), core::mem::take(&mut s.bytes))
        };
        if let Some(f) = held {
            for b in f {
                let _ = part.write(b);
            }
        }
        if let (true, Some(dir)) = (self.print, dir) {
            print(dir, &bytes);
        }
    }
}

/// Note what a `GetRandom` into a session holds, and drop the challenge
/// from an HMAC verification's input (the rsemu#155 stop-gap). `held` is the
/// register address and the frame; anything that is not an unchained,
/// unprotected command frame passes as it was.
fn fix_up(challenges: &mut BTreeMap<u16, usize>, held: Vec<u8>) -> Vec<u8> {
    // REG, FCTR, LEN (2), PCTR, Cmd, Param, InLen (2), data..., FCS (2).
    if held.len() < 12 || held[0] != REG_DATA || held[4] != 0 {
        return held;
    }
    let len = usize::from(u16::from_be_bytes([held[2], held[3]]));
    if held.len() != 1 + 3 + len + 2 || len < 5 {
        return held;
    }
    let fctr = held[1];
    let apdu = &held[5..4 + len];
    let (code, param) = (apdu[0] & !CMD_FLUSH, apdu[1]);
    let data = &apdu[4..];
    if code == GET_RANDOM && param == 0x00 && data.len() >= 4 {
        // Length (2), session OID (2), then optional data in tag 0x41.
        let n = usize::from(u16::from_be_bytes([data[0], data[1]]));
        let oid = u16::from_be_bytes([data[2], data[3]]);
        let opt = match data.get(4..7) {
            Some([0x41, a, b]) => usize::from(u16::from_be_bytes([*a, *b])),
            _ => 0,
        };
        challenges.insert(oid, n + opt);
        return held;
    }
    if code != cmd::DECRYPT_SYM || !(0x20..=0x22).contains(&param) || data.len() < 7 {
        return held;
    }
    // Key OID (2), then tag 0x01: session OID (2) ‖ the host's input.
    let (tag, n) = (data[2], usize::from(u16::from_be_bytes([data[3], data[4]])));
    if tag != 0x01 || n < 2 || data.len() < 5 + n {
        return held;
    }
    let oid = u16::from_be_bytes([data[5], data[6]]);
    let Some(&c) = challenges.get(&oid) else {
        return held;
    };
    if n < 2 + c {
        return held;
    }
    let mut d = Vec::with_capacity(data.len() - c);
    d.extend_from_slice(&data[..3]);
    d.extend_from_slice(&((n - c) as u16).to_be_bytes());
    d.extend_from_slice(&data[5..7]);
    d.extend_from_slice(&data[7 + c..]);
    let mut packet = Vec::with_capacity(5 + d.len());
    packet.push(0); // PCTR
    packet.extend_from_slice(&apdu[..2]);
    packet.extend_from_slice(&(d.len() as u16).to_be_bytes());
    packet.extend_from_slice(&d);
    let mut out = Vec::with_capacity(packet.len() + 6);
    out.push(REG_DATA);
    out.extend_from_slice(&frame(fctr, &packet));
    debug_assert_eq!(
        fcs(&out[1..out.len() - 2]).to_be_bytes(),
        out[out.len() - 2..]
    );
    out
}

#[cfg(feature = "std")]
fn print(dir: Direction, bytes: &[u8]) {
    use core::fmt::Write;
    let mut s = alloc::string::String::new();
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    let arrow = match dir {
        Direction::Write => "->",
        Direction::Read => "<-",
    };
    std::eprintln!("optiga {arrow} {s}");
}

#[cfg(not(feature = "std"))]
fn print(_dir: Direction, _bytes: &[u8]) {}

impl I2cSlave for OptigaTap {
    fn address(&self, address: Address, dir: Direction) -> Ack {
        let Some(part) = self.part.last() else {
            return Ack::Nack;
        };
        // A repeated START ends the transfer before it.
        if self.state.lock().dir.is_some() {
            self.finish(&part);
        }
        let ack = part.address(address, dir);
        if ack == Ack::Ack {
            self.state.lock().dir = Some(dir);
        }
        ack
    }

    fn write(&self, byte: u8) -> Ack {
        {
            let mut s = self.state.lock();
            s.bytes.push(byte);
            if let Some(h) = s.held.as_mut() {
                h.push(byte);
                return Ack::Ack;
            }
            if s.bytes.len() == 1 && byte == REG_DATA {
                s.held = Some(alloc::vec![byte]);
                return Ack::Ack;
            }
        }
        self.part.last().map_or(Ack::Nack, |p| p.write(byte))
    }

    fn read(&self) -> u8 {
        let b = self.part.last().map_or(0xff, |p| p.read());
        self.state.lock().out = b;
        b
    }

    fn read_ack(&self, ack: Ack) {
        {
            let mut s = self.state.lock();
            let b = s.out;
            s.bytes.push(b);
        }
        if let Some(p) = self.part.last() {
            p.read_ack(ack);
        }
    }

    fn stop(&self) {
        if let Some(p) = self.part.last() {
            self.finish(&p);
            p.stop();
        }
    }

    fn stretching(&self) -> bool {
        self.part.last().is_some_and(|p| p.stretching())
    }

    fn peek(&self) -> u8 {
        self.part.last().map_or(0xff, |p| p.peek())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wrap(fctr: u8, apdu: &[u8]) -> Vec<u8> {
        let mut p = alloc::vec![0u8];
        p.extend_from_slice(apdu);
        let mut out = alloc::vec![REG_DATA];
        out.extend_from_slice(&frame(fctr, &p));
        out
    }

    #[test]
    fn the_challenge_is_dropped_from_an_hmac_verification() {
        let mut c = BTreeMap::new();
        // GetRandom 16 bytes into 0xE100, no optional data.
        let g = wrap(
            0x0e,
            &[
                0x8c, 0x00, 0x00, 0x07, 0x00, 0x10, 0xe1, 0x00, 0x41, 0x00, 0x00,
            ],
        );
        assert_eq!(fix_up(&mut c, g.clone()), g);
        assert_eq!(c.get(&0xe100), Some(&16));
        // DecryptSym HMAC-SHA256 with F1D0: E100 ‖ random, then the MAC.
        let mut apdu = alloc::vec![
            0x95, 0x20, 0x00, 0x00, 0xf1, 0xd0, 0x01, 0x00, 0x12, 0xe1, 0x00
        ];
        apdu.extend_from_slice(&[0xaa; 16]);
        apdu.extend_from_slice(&[0x43, 0x00, 0x20]);
        apdu.extend_from_slice(&[0x55; 32]);
        let n = (apdu.len() - 4) as u16;
        apdu[2..4].copy_from_slice(&n.to_be_bytes());
        let mut want = alloc::vec![
            0x95, 0x20, 0x00, 0x00, 0xf1, 0xd0, 0x01, 0x00, 0x02, 0xe1, 0x00
        ];
        want.extend_from_slice(&[0x43, 0x00, 0x20]);
        want.extend_from_slice(&[0x55; 32]);
        let n = (want.len() - 4) as u16;
        want[2..4].copy_from_slice(&n.to_be_bytes());
        assert_eq!(fix_up(&mut c, wrap(0x03, &apdu)), wrap(0x03, &want));
    }

    #[test]
    fn other_frames_pass_unchanged() {
        let mut c = BTreeMap::new();
        let f = wrap(0x04, &[0x81, 0x00, 0x00, 0x02, 0xe0, 0xc5]);
        assert_eq!(fix_up(&mut c, f.clone()), f);
        let clear = wrap(
            0x04,
            &[
                0x95, 0x20, 0x00, 0x08, 0xf1, 0xd0, 0x01, 0x00, 0x00, 0x43, 0x00, 0x00,
            ],
        );
        assert_eq!(fix_up(&mut c, clear.clone()), clear);
        assert_eq!(fix_up(&mut c, alloc::vec![0x82]), alloc::vec![0x82]);
    }
}

/// A bring-up tap on an SPI chip select (`WLTEMU_SPI=<bus>`): forwards every
/// word to the part it replaces and prints each selected burst (chip select
/// down to up) as hex on stderr, with the part's own words in brackets when
/// it answers anything but zero. Commands and display data travel the same
/// way, so a 128-byte burst on an OLED is a page of pixels and the short
/// ones between are commands. Native builds only; it adds no time.
#[cfg(feature = "std")]
#[derive(Debug)]
pub struct SpiLog {
    pub name: alloc::string::String,
    pub part: Arc<dyn rsemu::bus::spi::SpiSlave>,
    pub burst: Mutex<Vec<u8>>,
}

#[cfg(feature = "std")]
impl rsemu::bus::spi::SpiSlave for SpiLog {
    fn format(&self) -> rsemu::bus::spi::Format {
        self.part.format()
    }

    fn select(&self, selected: bool) {
        if !selected {
            let b = core::mem::take(&mut *self.burst.lock());
            if !b.is_empty() {
                let hex: alloc::string::String =
                    b.iter().map(|x| alloc::format!("{x:02x}")).collect();
                std::eprintln!("spi {} [{}] {hex}", self.name, b.len());
            }
        }
        self.part.select(selected);
    }

    fn transfer(&self, mosi: u32) -> u32 {
        self.burst.lock().push(mosi as u8);
        self.part.transfer(mosi)
    }

    fn peek(&self) -> u32 {
        self.part.peek()
    }
}
