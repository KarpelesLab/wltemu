//! `onekey.thd89`: the THD89 secure element, at its I2C protocol.
//!
//! The SE's application is published only encrypted, so it cannot run here:
//! this is a **protocol-level model**, and everything in it was learned
//! black-box from what the firmware sends and how it reacts to answers
//! (docs/wallets/onekey.md, *Secure element*). No datasheet for the THD89 or
//! for OneKey's applet has been found; nothing here is from OneKey's source.
//!
//! # Framing (observed)
//!
//! One command is one I2C write; its answer is read back by one I2C read:
//!
//! ```text
//! MCU -> SE   LEN_HI LEN_LO  APDU[LEN]           XOR
//! SE -> MCU   LEN_HI LEN_LO  DATA[LEN] SW1 SW2   XOR   (LEN counts SW1 SW2)
//! ```
//!
//! `XOR` is the exclusive-or of every byte before it. The APDU is ISO 7816-4
//! shaped (`CLA INS P1 P2 [Lc data] [Le]`) and the status words are ISO's
//! (`90 00` success). Evidence: `00 05 80 ca 00 00 00 4f` is `80 CA 00 00 00`
//! with a big-endian length of 5 and the XOR of the six bytes before it; the
//! firmware reads 3 bytes of an answer, then exactly `LEN - 1 + 1` more, and
//! rejects a frame whose `LEN` exceeds what it asked for.
//!
//! # Commands (observed, and how they are answered)
//!
//! | APDU | when | answer | confidence |
//! |---|---|---|---|
//! | `80 CA 00 00 00` | 1S bootloader, first; 1S app | state byte `55` | `00` gives "SE in boot state", `33`/`55` boot the firmware, others a fatal error; `55` vs `33` [?] |
//! | `00 F7 00 00 00` | 1S app | ASCII version `1.3.2` | lower is refused ("SE firmware error, Version: 1.3.2"); the value [?] |
//! | `00 F7 00 00 02` | Classic app, first | the same version, binary | "Get SE version failed" without an SE |
//! | `00 84 00 00 Le` | Classic app | `Le` random bytes | ISO 7816-4 GET CHALLENGE |
//! | `80 E1 P1 01 20 +32` | Classic app, P1 = 80, 81 | stored, `90 00` | each after a challenge [?] |
//! | `00 FA 00 00 00`, `00 FA 01 00 50 +80` | Classic app | `90 00` | [?] |
//! | `00 F8 04 00 01` | Classic app | `90 00` | [?] |
//! | `00 F5 00 05 00` (`00 F5 00 05 01 01` before 3.21.0) | 1S app | 64 bytes: the SE's ECDH key (secp256k1, X ‖ Y), minted from `seed` | "se_get_ecdh_pubke…" without it; 65 bytes are refused; pinned in OTP, the session's key |
//! | `00 F8 00 00 00` | 1S app | `55` once a mnemonic is stored | cached by the application |
//! | `00 84 00 00 02 00 10`, `00 FA 01 00 60` (`00 FA 00 00 60` before 3.21.0), `A4 84`, `84 ..` | 1S app | the session and its envelope | [`super::se1s`] |
//! | `00 F5 00 06 00` (`00 F5 00 05 01 02` before 3.21.0) | 1S app | `90 00` | any data is refused as too long |
//!
//! Anything else is answered `6D 00` (ISO 7816-4: instruction not
//! supported), so a command the model does not know shows up in the log and
//! on the firmware's own error path rather than as a fabricated success.
//!
//! **Not modelled**: the SE's processing time (it answers at once), what it
//! does while busy (a real part presumably NACKs), the Classic's secure
//! channel (`E1`/`FA`), and
//! every command not in the table.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec;
use alloc::vec::Vec;

use rsemu::bus::i2c::{Ack, Address, Direction, I2cBus, I2cSlave, buses};
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::machine::validate::{ClassSchema, PropSchema};
use rsemu::machine::{Bindings, Instance};

/// The class name a board file writes.
pub const CLASS_NAME: &str = "onekey.thd89";

/// ISO 7816-4 status words.
const SW_OK: [u8; 2] = [0x90, 0x00];
const SW_WRONG_LENGTH: [u8; 2] = [0x67, 0x00];
const SW_INS_UNKNOWN: [u8; 2] = [0x6D, 0x00];

/// `80 CA 00 00`'s answer in application state.
const STATE_APP: u8 = 0x55;
/// The applet version this model reports [?].
const VERSION: &[u8] = b"1.3.2";

/// One I2C transfer, START to STOP (or repeated START).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Seven-bit address.
    pub address: u8,
    /// `true` for a read.
    pub read: bool,
    /// The bytes that crossed the bus.
    pub bytes: Vec<u8>,
}

/// The applet's state: what the commands in the table read and write.
#[derive(Debug)]
struct Applet {
    /// splitmix64 state for GET CHALLENGE: deterministic, seeded per device
    /// (`seed`), never from the host.
    rng: u64,
    /// What `80 E1 P1 ..` stored, by `P1`.
    keys: BTreeMap<u8, Vec<u8>>,
    /// The Classic 1S's session and the application behind it.
    secure: super::se1s::Secure,
    /// The Pro's protocol instead (`variant = "pro"`, [`super::sepro`]).
    pro: Option<super::sepro::Pro>,
}

impl Applet {
    fn new(seed: u64) -> Applet {
        Applet {
            rng: seed,
            keys: BTreeMap::new(),
            secure: super::se1s::Secure::new(seed),
            pro: None,
        }
    }

    fn with_variant(seed: u64, pro: Option<u8>) -> Applet {
        let mut a = Applet::new(seed);
        a.pro = pro.map(|address| super::sepro::Pro::new(seed, address));
        a
    }

    fn next(&mut self) -> u64 {
        // splitmix64 (Steele, Lea and Flood, "Fast splittable pseudorandom
        // number generators", OOPSLA 2014).
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// One APDU in, data and status words out.
    fn apdu(&mut self, apdu: &[u8]) -> Vec<u8> {
        let Some(&[cla, ins, p1, p2]) = apdu.get(..4).map(|h| <&[u8; 4]>::try_from(h).unwrap())
        else {
            return SW_WRONG_LENGTH.to_vec();
        };
        if let Some(pro) = &mut self.pro {
            return pro.apdu(apdu);
        }
        let body = &apdu[4..];
        // Case 2 (`Le` only) or case 3 (`Lc data`), short form.
        let le = (body.len() == 1).then(|| usize::from(body[0]));
        let data = match body.split_first() {
            Some((&lc, rest)) if body.len() > 1 && rest.len() == usize::from(lc) => rest,
            _ => &[],
        };
        // The Classic 1S's session and its envelope (`se1s`).
        match (cla, ins, p1, p2) {
            (0x84, ..) => return self.secure.command(apdu),
            (0xA4, 0x84, 0x00, 0x00) => return self.secure.nonce(apdu),
            (0x00, 0x84, 0x00, 0x00) if data.len() == 2 => return self.secure.challenge(),
            (0x00, 0xFA, p1 @ (0x00 | 0x01), 0x00) if data.len() == 96 => {
                return self.secure.open_session(p1, data);
            }
            _ => {}
        }
        let mut out = match (cla, ins, p1, p2) {
            // The applet's state: 0x55 runs the application [?]. The 1S
            // bootloader boots its firmware on 0x33 or 0x55, shows "SE in
            // boot state" on 0x00, and stops on a fatal error otherwise.
            (0x80, 0xCA, 0x00, 0x00) => vec![STATE_APP],
            // Version. Asked with `Le` = 0 (the 1S application) it is ASCII,
            // and 3.21.0 refuses below "1.3.2" ("SE firmware error",
            // "Version: 1.3.2"); asked for two bytes (the Classic
            // application), binary. The value is the lowest accepted [?].
            (0x00, 0xF7, 0x00, 0x00) => match le {
                Some(0) | None => VERSION.to_vec(),
                Some(n) => {
                    let mut v = vec![0u8; n];
                    v.iter_mut()
                        .zip(VERSION.split(|&c| c == b'.'))
                        .for_each(|(b, d)| *b = d.iter().fold(0, |a, c| a * 10 + (c - b'0')));
                    v
                }
            },
            // GET CHALLENGE (ISO 7816-4 §11.5.3).
            (0x00, 0x84, 0x00, 0x00) => (0..le.unwrap_or(8)).map(|_| self.next() as u8).collect(),
            (0x80, 0xE1, p1, 0x01) if data.len() == 32 => {
                self.keys.insert(p1, data.to_vec());
                Vec::new()
            }
            (0x00, 0xFA, 0x00 | 0x01, 0x00) | (0x00, 0xF8, 0x04, 0x00) => Vec::new(),
            // 1S: whether the wallet holds a seed, `55` for yes (the
            // application caches it; *from the image's code*, 0x0803AF04).
            (0x00, 0xF8, 0x00, 0x00) => vec![self.secure.app.initialized()],
            // 1S: the SE's ECDH public key (secp256k1, X || Y), which the
            // application pins in its OTP on first boot, then its lock
            // (`P2` = 06, no data) (`se1s`). Before 3.21.0 both are `P2` =
            // 05 with one byte of data, `01` the key and `02` the lock
            // (*from the image's code*, 3.20.0's 0x0802E5D0, 0x0802E600).
            (0x00, 0xF5, 0x00, 0x05) if data != [0x02] => self.secure.public_key().to_vec(),
            (0x00, 0xF5, 0x00, 0x05) | (0x00, 0xF5, 0x00, 0x06) => {
                self.secure.locked = true;
                Vec::new()
            }
            _ => return SW_INS_UNKNOWN.to_vec(),
        };
        out.extend_from_slice(&SW_OK);
        out
    }
}

/// A command frame's APDU, if the frame is well formed.
fn unframe(frame: &[u8]) -> Option<&[u8]> {
    let (&check, body) = frame.split_last()?;
    let len = usize::from(u16::from_be_bytes([*body.first()?, *body.get(1)?]));
    (body.len() == 2 + len && xor(body) == check).then(|| &body[2..])
}

/// An answer framed for the wire.
fn frame(answer: &[u8]) -> Vec<u8> {
    let mut f = (answer.len() as u16).to_be_bytes().to_vec();
    f.extend_from_slice(answer);
    f.push(xor(&f));
    f
}

fn xor(b: &[u8]) -> u8 {
    b.iter().fold(0, |a, b| a ^ b)
}

#[derive(Debug)]
struct State {
    open: Option<Transfer>,
    log: Vec<Transfer>,
    applet: Applet,
    /// The framed answer to the last command, and how far a read is into it.
    answer: Vec<u8>,
    at: usize,
    /// Bring-up: framed answers that take the place of the model's, in order.
    scripted: VecDeque<Vec<u8>>,
}

/// The bus face.
#[derive(Debug)]
struct Target {
    address: Option<u8>,
    state: Mutex<State>,
}

impl Target {
    fn close(s: &mut State) {
        let Some(t) = s.open.take() else { return };
        if !t.read && !t.bytes.is_empty() {
            let answer = match unframe(&t.bytes) {
                Some(apdu) => frame(&s.applet.apdu(apdu)),
                None => frame(&SW_WRONG_LENGTH),
            };
            s.answer = s.scripted.pop_front().unwrap_or(answer);
        }
        if s.log.len() < 4096 {
            s.log.push(t);
        }
    }
}

impl I2cSlave for Target {
    fn address(&self, address: Address, dir: Direction) -> Ack {
        let mut s = self.state.lock();
        Target::close(&mut s);
        let Address::Seven(a) = address else {
            return Ack::Nack;
        };
        if self.address.is_some_and(|mine| mine != a) {
            return Ack::Nack;
        }
        // Every read starts at the top of the last answer.
        s.at = 0;
        s.open = Some(Transfer {
            address: a,
            read: dir == Direction::Read,
            bytes: Vec::new(),
        });
        Ack::Ack
    }

    fn write(&self, byte: u8) -> Ack {
        let mut s = self.state.lock();
        match &mut s.open {
            Some(t) => {
                t.bytes.push(byte);
                Ack::Ack
            }
            None => Ack::Nack,
        }
    }

    fn read(&self) -> u8 {
        let mut s = self.state.lock();
        // Past the end of the answer (or with none): 0xFF [?].
        let b = s.answer.get(s.at).copied().unwrap_or(0xFF);
        s.at += 1;
        if let Some(t) = &mut s.open {
            t.bytes.push(b);
        }
        b
    }

    fn stop(&self) {
        Target::close(&mut self.state.lock());
    }
}

/// The device.
#[derive(Debug)]
pub struct Thd89 {
    target: Arc<Target>,
    bus: Arc<I2cBus>,
    seed: u64,
    /// The Pro's protocol, and the address its key is minted for.
    pro: Option<u8>,
}

impl Thd89 {
    fn new(props: &Props) -> rsemu::Result<Thd89> {
        let mut r = props.reader();
        let bus = r.require_str("bus")?;
        let address = r.or("address", 0u64)?;
        let seed = r.or("seed", 0x7468_6438_3953_4545u64)?;
        let variant = r.or("variant", String::from("1s"))?;
        r.finish()?;
        let pro = match variant.as_str() {
            "1s" => None,
            "pro" => Some(address as u8),
            _ => {
                return Err(rsemu::Error::Property(alloc::format!(
                    "onekey.thd89: unknown variant {variant:?}"
                )));
            }
        };
        let bus = buses::attach(props, bus)?;
        let address = (address != 0).then_some(address as u8);
        Ok(Thd89 {
            target: Arc::new(Target {
                address,
                state: Mutex::with_rank(
                    LockRank::DEVICE,
                    State {
                        open: None,
                        log: Vec::new(),
                        applet: Applet::with_variant(seed, pro),
                        answer: Vec::new(),
                        at: 0,
                        scripted: VecDeque::new(),
                    },
                ),
            }),
            bus,
            seed,
            pro,
        })
    }

    /// Bring-up: answer the next command with `answer` (data and status
    /// words; framed here) instead of the model's. For learning what the
    /// firmware accepts; nothing in the product calls it.
    pub fn script_answer(&self, answer: &[u8]) {
        self.target.state.lock().scripted.push_back(frame(answer));
    }

    /// The Classic 1S application commands seen inside the session so far
    /// (plaintext `INS P1 P2 data`, and `SW data` answered), oldest first,
    /// and forget them (bring-up).
    pub fn take_trace(&self) -> Vec<(Vec<u8>, Vec<u8>)> {
        let mut s = self.target.state.lock();
        match &mut s.applet.pro {
            Some(p) => core::mem::take(&mut p.secure.trace),
            None => core::mem::take(&mut s.applet.secure.trace),
        }
    }

    /// The transfers recorded so far, oldest first, and forget them.
    pub fn take_log(&self) -> Vec<Transfer> {
        let mut s = self.target.state.lock();
        let mut log = core::mem::take(&mut s.log);
        log.extend(s.open.clone());
        log
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: 4,
    summary: "OneKey's THD89 secure element at its I2C protocol (protocol-level model)",
    properties: &[
        PropertySpec {
            name: "bus",
            kind: ValueKind::Str,
            required: true,
            summary: "the I2C bus it sits on, by name",
        },
        PropertySpec {
            name: "address",
            kind: ValueKind::Uint,
            required: false,
            summary: "its seven-bit address (0: answer every address, for discovery)",
        },
        PropertySpec {
            name: "variant",
            kind: ValueKind::Str,
            required: false,
            summary: "`1s` (the Classic and Classic 1S, default) or `pro` (the OneKey Pro's protocol, src/wallet/onekey/sepro.rs)",
        },
        PropertySpec {
            name: "seed",
            kind: ValueKind::Uint,
            required: false,
            summary: "seeds its random numbers and the 1S applet's ECDH key (minted by the emulator, per device)",
        },
    ],
    construct: |props| Ok(Box::new(Thd89::new(props)?)),
};

impl Device for Thd89 {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        self.bus
            .attach(Arc::clone(&self.target) as Arc<dyn I2cSlave>)
    }

    fn reset(&self, kind: ResetKind) {
        let mut s = self.target.state.lock();
        s.open = None;
        s.answer.clear();
        s.at = 0;
        if kind.is_power_on() {
            s.log.clear();
            // The 1S applet's wallet is non-volatile: only its session and
            // what it keeps in RAM go.
            let mut fresh = Applet::with_variant(self.seed, self.pro);
            core::mem::swap(&mut fresh.secure, &mut s.applet.secure);
            core::mem::swap(&mut fresh.pro, &mut s.applet.pro);
            fresh.secure.power_cycle();
            if let Some(p) = &mut fresh.pro {
                p.power_cycle();
            }
            s.applet = fresh;
        }
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        let s = self.target.state.lock();
        w.write_u64(s.applet.rng)?;
        w.write_u32(s.applet.keys.len() as u32)?;
        for (p1, key) in &s.applet.keys {
            w.write_u32(u32::from(*p1))?;
            w.write_bytes(key)?;
        }
        w.write_bytes(&s.answer)?;
        w.write_u64(s.at as u64)?;
        s.applet.secure.save(w)?;
        match &s.applet.pro {
            Some(p) => p.save(w),
            None => Ok(()),
        }
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let mut applet = Applet::with_variant(r.read_u64()?, self.pro);
        for _ in 0..r.read_u32()?.min(256) {
            let p1 = r.read_u32()? as u8;
            applet.keys.insert(p1, r.read_bytes()?.to_vec());
        }
        let answer = r.read_bytes()?.to_vec();
        let at = r.read_u64()? as usize;
        applet.secure.load(r)?;
        if let Some(p) = &mut applet.pro {
            p.load(r)?;
        }
        let mut s = self.target.state.lock();
        s.applet = applet;
        s.answer = answer;
        s.at = at;
        s.open = None;
        Ok(())
    }
}

impl Instance for Thd89 {}

/// Add the class to a build: registry, validator and constructor. `keep`
/// sees every instance constructed.
pub fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut rsemu::machine::validate::ClassTable,
    bindings: &mut Bindings,
    keep: impl Fn(&Arc<Thd89>) + Send + Sync + 'static,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME)
            .prop(PropSchema::new("bus", ValueKind::Str).required())
            .prop(PropSchema::new("address", ValueKind::Uint).range(0, 0x7f))
            .prop(PropSchema::new("seed", ValueKind::Uint))
            .prop(PropSchema::new("variant", ValueKind::Str)),
    );
    bindings.bind(CLASS_NAME, move |props| {
        let dev = Arc::new(Thd89::new(props)?);
        keep(&dev);
        Ok(dev)
    })
}

/// A transfer as one log line: `W 28: 01 02` / `R 28: ff ff`.
pub fn describe(t: &Transfer) -> String {
    let mut s = alloc::format!("{} {:02x}:", if t.read { "R" } else { "W" }, t.address);
    for b in &t.bytes {
        s += &alloc::format!(" {b:02x}");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_round_trip_with_the_observed_checksum() {
        // The Classic 1S bootloader's first command, as captured.
        let cmd = [0x00, 0x05, 0x80, 0xCA, 0x00, 0x00, 0x00, 0x4F];
        assert_eq!(unframe(&cmd), Some(&cmd[2..7]));
        assert_eq!(
            unframe(&[0x00, 0x05, 0x80, 0xCA, 0x00, 0x00, 0x00, 0x4E]),
            None
        );
        assert_eq!(frame(&SW_OK), [0x00, 0x02, 0x90, 0x00, 0x92]);
    }

    #[test]
    fn unknown_instructions_are_refused_not_faked() {
        let mut a = Applet::new(1);
        assert_eq!(a.apdu(&[0x00, 0x42, 0x00, 0x00, 0x00]), SW_INS_UNKNOWN);
        let c = a.apdu(&[0x00, 0x84, 0x00, 0x00, 0x10]);
        assert_eq!((c.len(), &c[16..]), (18, &SW_OK[..]));
    }
}
