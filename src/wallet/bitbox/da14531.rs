//! `bitbox.da14531`: the BitBox02 Nova's Bluetooth co-processor, a Renesas
//! DA14531, on the MCU's SERCOM0 UART: a **protocol-level model (a
//! shortcut)**. Its BLE firmware is not run (rsemu has no DA14531, and no
//! radio to give it); this stands in for it at the serial line, so that the
//! MCU's firmware finds a chip that boots, takes its firmware and talks.
//!
//! Two layers, both read from the MCU's side of the line in BitBox's
//! Apache-2.0 firmware (`src/da14531/da14531_protocol.c`,
//! `da14531_handler.c`, `da14531.h`, `src/rust/bitbox-framed-serial-link`,
//! `src/rust/bitbox-da14531`, `src/rust/bitbox02-rust/src/main_loop.rs`):
//!
//! * **The boot ROM's UART boot** (Renesas AN-B-072, *DA14531 Booting from
//!   Serial Interfaces* [?]: the steps here are those the MCU's loader
//!   expects, which is that protocol): the chip sends `STX` (`02`) until
//!   the MCU answers `SOH` (`01`) and the image's length (two bytes, low
//!   first); it acknowledges (`ACK`, `06`), takes that many bytes, and
//!   answers their XOR; the MCU sends `ACK` if the XOR is the one it keeps
//!   for the image, and the chip starts the image. `STX` is repeated every
//!   [`STX_PERIOD_US`] [?] while nobody answers. This layer is the real
//!   chip's behaviour as the MCU's loader states it; the image itself is
//!   not run.
//! * **BitBox's BLE application** (the shortcut): frames `7E type len_lo
//!   len_hi payload crc_lo crc_hi 7E`, with `7E` and `7D` escaped as `7D, b
//!   ^ 20` and the CRC CRC-16/ARC over type, length and payload; types
//!   `B4` control and `3C` HWW data (one 64-byte report). Once started it
//!   asks the MCU for its identity address, its identity resolving key, its
//!   bond database, its name and its product string [?] (the order and the
//!   set are assumed: what a BLE stack needs before it advertises, and every
//!   request the MCU answers), then reports `advertising`. It answers the
//!   MCU's status request with its state, and stops at the MCU's power-down
//!   (sent once a USB host speaks), and starts again from the boot ROM at
//!   its reset command. HWW data from the MCU has no BLE central to go to
//!   and is counted and dropped.
//!
//! The model also escapes `02` on its way to the MCU [?]: the MCU's link
//! takes a raw `02` anywhere for a chip that rebooted into its ROM, so the
//! BLE firmware cannot send one unescaped.
//!
//! **Not modelled**: the radio, so no BLE central ever connects, pairs
//! (`CTRL_CMD_PAIRING_CODE`) or sends HWW data; the chip's own timing
//! beyond [`STX_PERIOD_US`] and [`APP_START_US`] [?]; its power states.

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::ToString;
use alloc::sync::Arc;
use alloc::vec::Vec;

use rsemu::bus::uart::{LinkEnd, Side, UartLink, links};
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::sched::{Budget, Consumed};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::host::chardev::CharDevice;
use rsemu::machine::validate::{ClassSchema, PropSchema};
use rsemu::machine::{Bindings, Instance};

/// The class name a board file writes.
pub const CLASS_NAME: &str = "bitbox.da14531";

/// The boot ROM's request for an image.
pub const STX: u8 = 0x02;
/// The MCU's answer: an image follows.
pub const SOH: u8 = 0x01;
/// Acknowledge.
pub const ACK: u8 = 0x06;
/// Refuse.
pub const NAK: u8 = 0x15;
/// The framed link's start/end of frame.
pub const SOF: u8 = 0x7e;
/// The framed link's escape.
pub const ESCAPE: u8 = 0x7d;
/// A frame type: control.
pub const CTRL: u8 = 0xb4;
/// A frame type: HWW data (one 64-byte USB report).
pub const BLE_DATA: u8 = 0x3c;

/// Control commands (`src/da14531/da14531.h`).
pub mod cmd {
    /// The device name (MCU to chip: set; chip to MCU: get).
    pub const DEVICE_NAME: u8 = 1;
    /// The bond database, get.
    pub const BOND_DB_GET: u8 = 2;
    /// The bond database, set.
    pub const BOND_DB_SET: u8 = 3;
    /// A BLE pairing code to show.
    pub const PAIRING_CODE: u8 = 4;
    /// The connection state.
    pub const BLE_STATUS: u8 = 5;
    /// The identity resolving key.
    pub const IRK: u8 = 6;
    /// The product string.
    pub const PRODUCT_STRING: u8 = 7;
    /// Reset the chip.
    pub const BLE_CHIP_RESET: u8 = 8;
    /// The identity address.
    pub const IDENTITY_ADDRESS: u8 = 9;
    /// Power down.
    pub const BLE_POWER_DOWN: u8 = 12;
}

/// How often the boot ROM sends `STX` while nobody answers, in µs [?].
pub const STX_PERIOD_US: u64 = 10_000;
/// From the image's `ACK` to the application's first frame, in µs [?].
pub const APP_START_US: u64 = 5_000;
/// The longest image the boot ROM takes (the MCU's limit: 32 KiB).
pub const MAX_IMAGE: usize = 32 * 1024;

/// Where the chip is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The boot ROM, waiting for `SOH` and the length.
    Rom,
    /// Taking the image: this many bytes left.
    Image(usize),
    /// The XOR sent; waiting for the MCU's `ACK`.
    Checksum,
    /// The image started at this instant (µs).
    App(u64),
    /// Powered down by the MCU.
    Down,
}

impl Phase {
    fn code(self) -> (u8, u64) {
        match self {
            Phase::Rom => (0, 0),
            Phase::Image(n) => (1, n as u64),
            Phase::Checksum => (2, 0),
            Phase::App(t) => (3, t),
            Phase::Down => (4, 0),
        }
    }

    fn from_code(c: u8, v: u64) -> rsemu::Result<Phase> {
        Ok(match c {
            0 => Phase::Rom,
            1 => Phase::Image(v as usize),
            2 => Phase::Checksum,
            3 => Phase::App(v),
            4 => Phase::Down,
            _ => return Err(rsemu::Error::State("bitbox.da14531: a phase".into())),
        })
    }
}

#[derive(Debug)]
struct State {
    phase: Phase,
    /// Virtual time, µs (the device's 1 MHz domain).
    now: u64,
    /// An `STX` went out and nothing but `SOH` has come back since.
    armed: bool,
    /// When the boot ROM sends its next `STX`.
    next_stx: u64,
    /// Bytes from the MCU not yet used.
    rx: Vec<u8>,
    /// Bytes for the MCU, not yet on the line.
    tx: VecDeque<u8>,
    /// Bytes on the line to the MCU that its SERCOM has not taken yet
    /// (refreshed from the link before each step).
    line_busy: bool,
    /// The image's XOR so far, and its length.
    xor: u8,
    image_len: usize,
    /// The start-up requests have been sent.
    started: bool,
    /// HWW data frames that had no central to go to.
    dropped: u64,
    /// The name and product string the MCU set.
    name: Vec<u8>,
    product: Vec<u8>,
    /// What happened, for the board's diagnostics (newest last).
    log: Vec<alloc::string::String>,
}

impl State {
    fn fresh() -> State {
        State {
            phase: Phase::Rom,
            now: 0,
            armed: false,
            next_stx: STX_PERIOD_US,
            rx: Vec::new(),
            tx: VecDeque::new(),
            line_busy: false,
            xor: 0,
            image_len: 0,
            started: false,
            dropped: 0,
            name: Vec::new(),
            product: Vec::new(),
            log: Vec::new(),
        }
    }

    fn note(&mut self, s: alloc::string::String) {
        if self.log.len() < 64 {
            self.log.push(s);
        }
    }

    /// Queue a framed control payload for the MCU.
    fn send(&mut self, ty: u8, payload: &[u8]) {
        self.tx.extend(frame(ty, payload));
    }

    /// Use what the MCU sent and the time that passed.
    fn step(&mut self) {
        match self.phase {
            Phase::Rom => {
                // The answer to an STX is SOH, length low, length high, and
                // SOH comes first: anything else (the MCU's application
                // traffic, sent before it saw the STX) is not an answer,
                // and is dropped until the next STX.
                if !self.armed {
                    self.rx.clear();
                }
                match self.rx.first() {
                    Some(&SOH) if self.rx.len() >= 3 => {
                        self.armed = false;
                        let len = usize::from(u16::from_le_bytes([self.rx[1], self.rx[2]]));
                        self.rx.drain(..3);
                        if len == 0 || len > MAX_IMAGE {
                            self.tx.push_back(NAK);
                        } else {
                            self.tx.push_back(ACK);
                            self.xor = 0;
                            self.image_len = len;
                            self.phase = Phase::Image(len);
                            return;
                        }
                    }
                    Some(&SOH) | None => {}
                    Some(_) => {
                        self.rx.clear();
                        self.armed = false;
                    }
                }
                if self.now >= self.next_stx {
                    self.next_stx = self.now + STX_PERIOD_US;
                    if self.tx.is_empty() && !self.line_busy {
                        self.rx.clear();
                        self.tx.push_back(STX);
                        self.armed = true;
                    }
                }
            }
            Phase::Image(left) => {
                let n = left.min(self.rx.len());
                for b in self.rx.drain(..n) {
                    self.xor ^= b;
                }
                if left == n {
                    self.tx.push_back(self.xor);
                    self.phase = Phase::Checksum;
                } else {
                    self.phase = Phase::Image(left - n);
                }
            }
            Phase::Checksum => {
                if let Some(&b) = self.rx.first() {
                    self.rx.remove(0);
                    if b == ACK {
                        let n = self.image_len;
                        self.note(alloc::format!("image of {n} bytes loaded, started"));
                        self.phase = Phase::App(self.now);
                        self.started = false;
                    } else {
                        self.phase = Phase::Rom;
                        self.next_stx = self.now + STX_PERIOD_US;
                    }
                }
            }
            Phase::App(t) => {
                if !self.started && self.now >= t + APP_START_US {
                    self.started = true;
                    for c in [
                        cmd::IDENTITY_ADDRESS,
                        cmd::IRK,
                        cmd::BOND_DB_GET,
                        cmd::DEVICE_NAME,
                        cmd::PRODUCT_STRING,
                    ] {
                        self.send(CTRL, &[c]);
                    }
                    self.send(CTRL, &[cmd::BLE_STATUS, 0]);
                }
                while let Some((ty, payload)) = take_frame(&mut self.rx) {
                    self.frame_in(ty, &payload);
                    if self.phase != Phase::App(t) {
                        break;
                    }
                }
            }
            Phase::Down => self.rx.clear(),
        }
    }

    /// A frame from the MCU, in the application.
    fn frame_in(&mut self, ty: u8, p: &[u8]) {
        if ty == BLE_DATA {
            self.dropped += 1;
            return;
        }
        if ty != CTRL {
            return;
        }
        match p.first().copied() {
            Some(cmd::DEVICE_NAME) => self.name = p[1..].to_vec(),
            Some(cmd::PRODUCT_STRING) => self.product = p[1..].to_vec(),
            Some(cmd::BLE_STATUS) => self.send(CTRL, &[cmd::BLE_STATUS, 0]),
            Some(cmd::BLE_POWER_DOWN) => {
                self.note("powered down by the MCU".to_string());
                self.phase = Phase::Down;
                self.tx.clear();
            }
            Some(cmd::BLE_CHIP_RESET) => {
                self.note("reset by the MCU".to_string());
                self.phase = Phase::Rom;
                self.next_stx = self.now + STX_PERIOD_US;
                self.tx.clear();
            }
            Some(c @ (cmd::IDENTITY_ADDRESS | cmd::IRK | cmd::BOND_DB_GET)) => {
                self.note(alloc::format!(
                    "the MCU answered {c} with {} bytes",
                    p.len() - 1
                ));
            }
            _ => {}
        }
    }
}

/// CRC-16/ARC (polynomial `8005` reflected, initial 0, no final XOR), as
/// the link's `crc` crate is asked for (`CRC_16_ARC`).
pub fn crc16_arc(data: &[u8]) -> u16 {
    let mut crc = 0u16;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xa001
            } else {
                crc >> 1
            };
        }
    }
    crc
}

/// A frame for the MCU: `7E`, the escaped type, length, payload and CRC,
/// `7E`. Escapes `7E`, `7D` and `02` [?].
pub fn frame(ty: u8, payload: &[u8]) -> Vec<u8> {
    let len = (payload.len() as u16).to_le_bytes();
    let mut body = alloc::vec![ty, len[0], len[1]];
    body.extend_from_slice(payload);
    let crc = crc16_arc(&body).to_le_bytes();
    body.extend_from_slice(&crc);
    let mut out = alloc::vec![SOF];
    for b in body {
        if b == SOF || b == ESCAPE || b == STX {
            out.push(ESCAPE);
            out.push(b ^ 0x20);
        } else {
            out.push(b);
        }
    }
    out.push(SOF);
    out
}

/// Cut the next whole frame from the MCU out of `rx`: its type and payload,
/// once its CRC checks; a frame that does not check is dropped.
fn take_frame(rx: &mut Vec<u8>) -> Option<(u8, Vec<u8>)> {
    loop {
        let start = rx.iter().position(|&b| b == SOF)?;
        rx.drain(..start);
        // The next SOF after at least one byte ends it (a single SOF may
        // sit between frames).
        let end = rx.iter().skip(1).position(|&b| b == SOF)? + 1;
        if end == 1 {
            rx.remove(0);
            continue;
        }
        let raw: Vec<u8> = rx.drain(..end).skip(1).collect();
        let mut body = Vec::with_capacity(raw.len());
        let mut esc = false;
        for b in raw {
            if esc {
                body.push(b ^ 0x20);
                esc = false;
            } else if b == ESCAPE {
                esc = true;
            } else {
                body.push(b);
            }
        }
        if body.len() < 5 {
            continue;
        }
        let len = usize::from(u16::from_le_bytes([body[1], body[2]]));
        if body.len() != 5 + len {
            continue;
        }
        let crc = u16::from_le_bytes([body[3 + len], body[4 + len]]);
        if crc16_arc(&body[..3 + len]) != crc {
            continue;
        }
        return Some((body[0], body[3..3 + len].to_vec()));
    }
}

/// The device.
pub struct Da14531 {
    /// The serial line to the MCU's SERCOM0 (end `a`); this is end `b`.
    link: Arc<UartLink>,
    end: Arc<LinkEnd>,
    state: Mutex<State>,
}

/// Its diagnostics ([`Da14531::describe`]), which the board's `diag` shows.
impl core::fmt::Debug for Da14531 {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&self.describe())
    }
}

impl Da14531 {
    fn new(props: &Props) -> rsemu::Result<Da14531> {
        let mut r = props.reader();
        let name = r.require_str("link")?.to_string();
        r.finish()?;
        let link = links::attach(props, &name)?;
        Ok(Da14531 {
            end: link.end(Side::B),
            link,
            state: Mutex::with_rank(LockRank::DEVICE, State::fresh()),
        })
    }

    /// What the model has seen, for diagnostics: the phase, the name and
    /// product the MCU set, the HWW frames dropped, then the events.
    pub fn describe(&self) -> alloc::string::String {
        let s = self.state.lock();
        alloc::format!(
            "da14531 {:?} name={:?} product={:?} dropped={} [{}]",
            s.phase,
            alloc::string::String::from_utf8_lossy(&s.name),
            alloc::string::String::from_utf8_lossy(&s.product),
            s.dropped,
            s.log.join("; ")
        )
    }

    /// Move the line: what the MCU sent into `rx`, and whether what the
    /// model sent is still on its way (the SERCOM takes it at its own
    /// character time).
    fn pull(&self, s: &mut State) {
        let mut buf = [0u8; 64];
        loop {
            let n = self.end.read(&mut buf);
            if n == 0 {
                break;
            }
            s.rx.extend_from_slice(&buf[..n]);
        }
        s.line_busy = !self.link.in_flight(Side::A).is_empty();
    }

    /// Put the next byte queued for the MCU on the line once the SERCOM has
    /// taken the last.
    ///
    /// STOP-GAP ([rsemu#226](https://github.com/rsemu/rsemu/issues/226)):
    /// one byte at a time, at most one per run of the model. The MCU runs
    /// SERCOM0 with RTS/CTS (`TXPO` = 2, PA06/PA07), so on the board the
    /// chip stops while the MCU's receive buffer is full; rsemu 0.0.30's
    /// SERCOM link has no handshaking, and the requests the chip sends back
    /// to back after it starts are overrun and lost. With handshaking this
    /// writes all of `tx` the link takes.
    fn push(&self, s: &mut State) {
        if s.line_busy {
            return;
        }
        if let Some(&b) = s.tx.front()
            && self.end.write(&[b]) == 1
        {
            s.tx.pop_front();
            s.line_busy = true;
        }
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: 2,
    summary: "the BitBox02 Nova's DA14531 at its UART: the boot ROM's UART boot, BitBox's BLE application as a protocol-level stand-in (a shortcut)",
    properties: &[PropertySpec {
        name: "link",
        kind: ValueKind::Str,
        required: true,
        summary: "the serial link to the MCU's USART, by name (this is its end `b`)",
    }],
    construct: |props| Ok(Box::new(Da14531::new(props)?)),
};

impl Device for Da14531 {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        Ok(())
    }

    fn reset(&self, kind: ResetKind) {
        if kind.is_power_on() {
            *self.state.lock() = State::fresh();
        }
    }

    fn is_runnable(&self) -> bool {
        true
    }

    fn run(&self, budget: Budget) -> Consumed {
        let mut s = self.state.lock();
        s.now += budget.ticks;
        self.pull(&mut s);
        s.step();
        self.push(&mut s);
        Consumed::new(budget.ticks)
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        let mut s = self.state.lock();
        // What the MCU sent and the model has not taken yet: taken now, as
        // the next run would.
        self.pull(&mut s);
        let (c, v) = s.phase.code();
        w.write_u8(c)?;
        w.write_u64(v)?;
        w.write_u64(s.now)?;
        w.write_u64(s.next_stx)?;
        w.write_bool(s.armed)?;
        w.write_bytes(&s.rx)?;
        let tx: Vec<u8> = s.tx.iter().copied().collect();
        w.write_bytes(&tx)?;
        w.write_bool(s.line_busy)?;
        // The bytes on the line on their way to this end (none: `pull`
        // just took them; the SERCOM saves those on their way to it).
        self.end.save_in_flight(w)?;
        w.write_u8(s.xor)?;
        w.write_u64(s.image_len as u64)?;
        w.write_bool(s.started)?;
        w.write_u64(s.dropped)?;
        w.write_bytes(&s.name)?;
        w.write_bytes(&s.product)?;
        w.write_seq_len(s.log.len() as u64)?;
        for l in &s.log {
            w.write_str(l)?;
        }
        Ok(())
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let mut s = State::fresh();
        let c = r.read_u8()?;
        s.phase = Phase::from_code(c, r.read_u64()?)?;
        s.now = r.read_u64()?;
        s.next_stx = r.read_u64()?;
        s.armed = r.read_bool()?;
        s.rx = r.read_bytes()?.to_vec();
        s.tx = r.read_bytes()?.iter().copied().collect();
        s.line_busy = r.read_bool()?;
        self.end.load_in_flight(r)?;
        s.xor = r.read_u8()?;
        s.image_len = r.read_u64()? as usize;
        s.started = r.read_bool()?;
        s.dropped = r.read_u64()?;
        s.name = r.read_bytes()?.to_vec();
        s.product = r.read_bytes()?.to_vec();
        for _ in 0..r.read_seq_len(1)? {
            s.log.push(r.read_string()?);
        }
        *self.state.lock() = s;
        Ok(())
    }
}

impl Instance for Da14531 {}

/// Add the class to a build (`specter_board::Spec::install`).
pub fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut rsemu::machine::validate::ClassTable,
    bindings: &mut Bindings,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME).prop(PropSchema::new("link", ValueKind::Str).required()),
    );
    bindings.bind(CLASS_NAME, move |props| Ok(Arc::new(Da14531::new(props)?)))
}

/// The stand-in image the emulator puts in the Nova's first BLE firmware
/// slot, where BitBox's factory puts its BLE firmware: a minted blob, not
/// BitBox's (which is not run here, and not in this repository). It carries
/// what the MCU reads out of an image: the version record at `0x110`
/// (`struct da14531_firmware_version` in `src/memory/memory_spi.h`:
/// metadata version 1, the firmware version, a 20-byte hash), here version
/// 0 and the hash of nothing in particular, all `0x00` [?].
pub fn stand_in_image() -> Vec<u8> {
    let mut img = alloc::vec![0u8; 0x200];
    let tag = b"wltemu: a stand-in for BitBox's DA14531 firmware, not it";
    img[..tag.len()].copy_from_slice(tag);
    img[0x110] = 1; // metadata version
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_bitboxs() {
        // BitBox's own vector (`bitbox-framed-serial-link`,
        // test_format_basic_no_escaping: `7eb403000102034f157e`), CTRL 01
        // 02 03, with its 02 escaped on this side of the line.
        assert_eq!(
            frame(CTRL, &[1, 2, 3]),
            [
                0x7e, 0xb4, 0x03, 0x00, 0x01, 0x7d, 0x22, 0x03, 0x4f, 0x15, 0x7e
            ]
        );
        assert_eq!(crc16_arc(&[0xb4, 0x03, 0x00, 0x01, 0x02, 0x03]), 0x154f);
        // Empty payload: `7eb4000040267e`.
        assert_eq!(frame(CTRL, &[]), [0x7e, 0xb4, 0, 0, 0x40, 0x26, 0x7e]);
        let mut rx = frame(CTRL, &[1, 2, 3]);
        rx.extend(frame(BLE_DATA, &[0x7e; 64]));
        assert_eq!(take_frame(&mut rx), Some((CTRL, alloc::vec![1, 2, 3])));
        assert_eq!(take_frame(&mut rx), Some((BLE_DATA, alloc::vec![0x7e; 64])));
        assert!(take_frame(&mut rx).is_none());
    }

    #[test]
    fn the_boot_rom_takes_an_image() {
        let mut s = State::fresh();
        s.now = STX_PERIOD_US;
        s.step();
        assert_eq!(s.tx.pop_front(), Some(STX));
        s.rx.extend_from_slice(&[SOH, 3, 0]);
        s.step();
        assert_eq!(s.tx.pop_front(), Some(ACK));
        s.rx.extend_from_slice(&[0x10, 0x01]);
        s.step();
        assert_eq!(s.phase, Phase::Image(1));
        s.rx.push(0x22);
        s.step();
        assert_eq!(s.tx.pop_front(), Some(0x10 ^ 0x01 ^ 0x22));
        s.rx.push(ACK);
        s.step();
        assert!(matches!(s.phase, Phase::App(_)));
        s.now += APP_START_US;
        s.step();
        let first = take_frame(&mut s.tx.iter().copied().collect::<Vec<u8>>());
        assert_eq!(first, Some((CTRL, alloc::vec![cmd::IDENTITY_ADDRESS])));
        // Powered down: quiet.
        s.tx.clear();
        s.rx.extend(frame(CTRL, &[cmd::BLE_POWER_DOWN, 0]));
        s.step();
        assert_eq!(s.phase, Phase::Down);
        assert!(s.tx.is_empty());
    }
}
