//! `wltemu.coldcard-q-scanner`: the Coldcard Q's QR scanner, a **protocol-
//! level model** of a module whose part number is not known (CLAUDE.md,
//! "Accuracy is the product": named as such in the catalog and the docs).
//!
//! The Q's scanner is not a camera the MCU drives. It is an external
//! decoded-barcode engine on a 12-pin FFC (`J6`) that hands the MCU decoded
//! text over USART2 (`QR_TX` PA2, `QR_RX` PA3, 8N1), with an open-drain,
//! active-low `QR_RESET` on PE0 (hw-reference `qr.md` §1, §3.1). Neither the
//! firmware, the BOM nor the schematic names the module (`qr.md` §10), and
//! its command language (`S_CMD_*`, `T_OUT_*`, `SRDF*` tokens in a
//! `5A … A5` frame) is not the GM65's (`7E 00` frames, zone writes), so
//! rsemu's `grow.gm65` does not fit and this is a wltemu part (CLAUDE.md,
//! "Where code goes": a vendor-specific protocol).
//!
//! # What it implements (`qr.md`)
//!
//! * **Framing** (§3.2): `5A fid len_hi len_lo body… BCC A5`, `fid` 0 from
//!   the host and 1 from the module, `BCC` the XOR of `fid` through the last
//!   body byte. A framed setting is answered with the framed `OKAY`
//!   (`5A 01 00 02 90 00 93 A5`), a framed query with its data framed. A
//!   **bare** command (the token alone, no frame) is answered with a bare
//!   `90 00`. A frame whose `BCC`, `fid` or `ETX` is wrong, and a token the
//!   module does not know, get silence, which is the protocol's NACK.
//! * **The commands** of §5.1: `T_OUT_CVER` (the version, the `version`
//!   property, `V2.3.0.7` by default, the example §9 gives [?]),
//!   `S_CMD_H3BR<n>` (the baud rate), `S_CMD_FFFF` (factory settings),
//!   `S_CMD_0000` (settings locked), the `MT…`/`MA…` timing and trigger
//!   settings (stored), `S_CMD_059A` (CR LF after decoded data),
//!   `S_CMD_0407` (the decode-LED drive, stored), `S_CMD_020E` / `020D`
//!   (continuous scanning on and off), `S_CMD_03L0/1/2` (the illumination),
//!   `SRDF0051` / `SRDF0050` (wake and sleep). The output-format commands
//!   §5.1 lists as known but unused (`05F1`, `05L1`, …) are not taken.
//! * **The baud rate** (§3.1, §4): the module starts at 9600 and changes on
//!   `S_CMD_H3BR<n>` after it has acknowledged at the old rate. A link
//!   carries bytes, not bits, so the model reads the rate USART2 is
//!   programmed for (`BRR`, `CR1.OVER8` and `PRESC`, over the `kernel-hz`
//!   kernel clock: RM0432 §43.5.7 and §43.8.12) each time it moves a byte: a
//!   byte either way while the two rates differ by more than 3 % is lost, as
//!   the framing errors it would be on the wire are (the firmware then times
//!   out, which is its NACK). This is what makes the firmware's 57600/9600
//!   probe of §4 go the way it goes on the device.
//! * **Sleep** (§7): asleep, the module answers only `SRDF0051` (which wakes
//!   it) and `SRDF0050`, and reads no code.
//! * **Reset** (§2): `QR_RESET` low holds the module in reset (nothing is
//!   answered, scanning stops, the light goes off); released, it is awake
//!   in command mode at 9600, the rate it boots at (§3.1). The other
//!   settings are kept, as the firmware's `S_CMD_FFFF` before configuring
//!   suggests they are on the module [?]; it sets them all again anyway.
//!   A power cycle (a cold reset) does the same.
//! * **Scanning** (§6): while continuous scanning is on and the module is
//!   awake, each code the host shows ([`Camera::show`]) is sent as its bytes,
//!   then `CR LF` if `S_CMD_059A` asked for it. Codes shown while it is not
//!   scanning wait in front of it, in order, as with rsemu's `grow.gm65`.
//!
//! # Not modelled
//!
//! The module's boot time after a reset (§2 says the firmware allows ~2 s;
//! the module's own figure is not known), the automatic sleep after the idle
//! time (`S_CMD_MT20`, `S_CMD_MTRF500`; the firmware wakes the module before
//! each use, §6), the same-code re-read every 50 ms of a code held in view
//! (each [`Camera::show`] is one read), the decode LED (D14) and the beeper,
//! `QR_TRIG` (PE1, unused by the firmware), the module's USB, the config
//! barcodes `S_CMD_0000` locks out, and the camera itself: the module hands
//! over decoded text, so no image is made and none decoded (coldcard-emu
//! `DEVICES.md` §8).

use alloc::boxed::Box;
use alloc::collections::VecDeque;
use alloc::string::{String, ToString};
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::fmt;

use rsemu::bus::uart::{LinkEnd, Side, links};
use rsemu::core::device::{Device, DeviceClass, PropertySpec, RealizeCtx, ResetKind, SinkPin};
use rsemu::core::props::{Props, ValueKind};
use rsemu::core::sched::{Budget, Consumed};
use rsemu::core::space::{AddressSpace, MemAttrs};
use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};
use rsemu::core::sync::{LockRank, Mutex};
use rsemu::core::value::Width;
use rsemu::core::wire::{Level, WireId, WireSink};
use rsemu::host::chardev::CharDevice;
use rsemu::machine::Bindings;
use rsemu::machine::realize::{BindCtx, Instance};
use rsemu::machine::validate::{ClassSchema, ClassTable, PortDir, PropSchema};

/// The class name a machine description writes.
pub const CLASS_NAME: &str = "wltemu.coldcard-q-scanner";

/// The snapshot chunk version.
const STATE_VERSION: u32 = 1;

/// The reset input, active low (`QR_RESET`).
pub const RESET_PIN: &str = "reset";

/// What a framed setting is acknowledged with (`qr.md` §3.2).
pub const OKAY: [u8; 8] = [0x5a, 0x01, 0x00, 0x02, 0x90, 0x00, 0x93, 0xa5];
/// What a bare command is acknowledged with.
pub const RAW_OKAY: [u8; 2] = [0x90, 0x00];
/// Frame delimiters.
const STX: u8 = 0x5a;
const ETX: u8 = 0xa5;

/// The rate the module starts at (`qr.md` §4).
pub const FACTORY_BAUD: u32 = 9600;
/// The default `T_OUT_CVER` answer, `qr.md` §9's example [?].
pub const DEFAULT_VERSION: &str = "V2.3.0.7";

/// The longest frame the module takes; a longer length is noise.
const MAX_BODY: usize = 64;
/// The most codes waiting in front of the camera; one more drops the oldest.
pub const MAX_QUEUED: usize = 64;
/// How far apart the two ends' rates may be and still frame each other's
/// characters: 3 %, a little under the half bit a 10-bit frame tolerates
/// with both ends' sampling error (RM0432 §43.5.8 puts the receiver's own
/// tolerance at 3.75 % to 4.375 % for 16x oversampling).
const BAUD_TOLERANCE_PERMILLE: u64 = 30;

/// USART registers, from the block's base (RM0432 §43.8).
const CR1: u64 = 0x00;
const BRR: u64 = 0x0c;
const PRESC: u64 = 0x2c;
const CR1_UE: u32 = 1 << 0;
const CR1_OVER8: u32 = 1 << 15;

/// One `S_CMD_` command the module knows, and what it does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cmd {
    Version,
    Baud(u32),
    Factory,
    Lock,
    CrLf,
    DecodeLed,
    ScanOn,
    ScanOff,
    Light(u8),
    Wake,
    Sleep,
    /// A timing or trigger setting: stored, no behaviour here.
    Stored,
}

/// The command a token is, if the module knows it.
fn command(token: &[u8]) -> Option<Cmd> {
    let t = core::str::from_utf8(token).ok()?;
    Some(match t {
        "T_OUT_CVER" => Cmd::Version,
        "S_CMD_FFFF" => Cmd::Factory,
        "S_CMD_0000" => Cmd::Lock,
        "S_CMD_059A" => Cmd::CrLf,
        "S_CMD_0407" => Cmd::DecodeLed,
        "S_CMD_020E" => Cmd::ScanOn,
        "S_CMD_020D" => Cmd::ScanOff,
        "S_CMD_03L0" => Cmd::Light(0),
        "S_CMD_03L1" => Cmd::Light(1),
        "S_CMD_03L2" => Cmd::Light(2),
        "SRDF0051" => Cmd::Wake,
        "SRDF0050" => Cmd::Sleep,
        "S_CMD_MT11" | "S_CMD_MT20" | "S_CMD_MT30" | "S_CMD_MA31" => Cmd::Stored,
        _ => {
            let digits = |s: &str, n: core::ops::RangeInclusive<usize>| {
                n.contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
            };
            if let Some(n) = t.strip_prefix("S_CMD_H3BR") {
                if !digits(n, 4..=6) {
                    return None;
                }
                Cmd::Baud(n.parse().ok()?)
            } else {
                let n = t
                    .strip_prefix("S_CMD_MTRS")
                    .or_else(|| t.strip_prefix("S_CMD_MTRF"))
                    .or_else(|| t.strip_prefix("S_CMD_MARS"))
                    .or_else(|| t.strip_prefix("S_CMD_MARR"))
                    .or_else(|| t.strip_prefix("S_CMD_MARI"))?;
                if !digits(n, 1..=5) {
                    return None;
                }
                Cmd::Stored
            }
        }
    })
}

/// A frame from the module (`fid` 1) around `body`.
#[must_use]
pub fn frame(fid: u8, body: &[u8]) -> Vec<u8> {
    let len = body.len() as u16;
    let mut f = Vec::with_capacity(body.len() + 6);
    f.push(STX);
    f.push(fid);
    f.extend_from_slice(&len.to_be_bytes());
    f.extend_from_slice(body);
    let bcc = f[1..].iter().fold(0u8, |a, &b| a ^ b);
    f.push(bcc);
    f.push(ETX);
    f
}

/// What a parse of the host's bytes found at their head.
enum Head {
    /// Not enough bytes yet to say.
    More,
    /// Noise: drop this many bytes.
    Skip(usize),
    /// A framed command body, `n` bytes long in all.
    Framed(Vec<u8>, usize),
    /// A bare token, `n` bytes long.
    Bare(Vec<u8>, usize),
}

/// The bare tokens the firmware sends, by prefix and length (`qr.md` §5.1:
/// scan start/stop, the light, wake and sleep; all fixed-length).
const BARE: &[(&[u8], usize)] = &[(b"S_CMD_", 10), (b"SRDF", 8), (b"T_OUT_", 10)];

fn head(rx: &[u8]) -> Head {
    let Some(&first) = rx.first() else {
        return Head::More;
    };
    if first == STX {
        if rx.len() < 4 {
            return Head::More;
        }
        let len = usize::from(u16::from_be_bytes([rx[2], rx[3]]));
        if len > MAX_BODY {
            return Head::Skip(1);
        }
        let total = len + 6;
        if rx.len() < total {
            return Head::More;
        }
        let bcc = rx[1..4 + len].iter().fold(0u8, |a, &b| a ^ b);
        if rx[1] != 0 || rx[4 + len] != bcc || rx[5 + len] != ETX {
            // A frame that arrived whole and fails its checks is dropped whole.
            return Head::Skip(total);
        }
        return Head::Framed(rx[4..4 + len].to_vec(), total);
    }
    for &(prefix, len) in BARE {
        let n = rx.len().min(prefix.len());
        if rx[..n] == prefix[..n] {
            if rx.len() < len {
                return Head::More;
            }
            return Head::Bare(rx[..len].to_vec(), len);
        }
    }
    Head::Skip(1)
}

/// The module's state.
#[derive(Debug, Clone)]
struct State {
    /// The host's bytes not yet parsed.
    rx: Vec<u8>,
    /// Bytes for the host not yet on the line.
    tx: VecDeque<u8>,
    /// Codes in view, oldest first.
    shown: VecDeque<Vec<u8>>,
    /// The rate the module's UART is at.
    baud: u32,
    /// `QR_RESET` held low.
    in_reset: bool,
    asleep: bool,
    scanning: bool,
    /// `S_CMD_03L<n>`: 0 off, 1 on, 2 when needed.
    light: u8,
    /// `S_CMD_059A`: CR LF after decoded data.
    crlf: bool,
    /// `S_CMD_0407`: the decode LED driven.
    decode_led: bool,
    /// `S_CMD_0000`: settings closed.
    locked: bool,
    /// Codes read.
    reads: u64,
    /// Commands answered.
    commands: u64,
    /// Bytes lost to a rate mismatch, either way.
    garbled: u64,
}

impl State {
    fn new() -> State {
        State {
            rx: Vec::new(),
            tx: VecDeque::new(),
            shown: VecDeque::new(),
            baud: FACTORY_BAUD,
            in_reset: false,
            asleep: false,
            scanning: false,
            light: 0,
            crlf: false,
            decode_led: false,
            locked: false,
            reads: 0,
            commands: 0,
            garbled: 0,
        }
    }

    /// `S_CMD_FFFF`: the settings back to the factory's. Not the rate: the
    /// firmware sets 57600 after a factory reset only when its probe found
    /// the module at another rate (`qr.md` §5), so a module that fell back to
    /// 9600 here would be lost to it [?].
    fn factory(&mut self) {
        self.light = 0;
        self.crlf = false;
        self.decode_led = false;
        self.locked = false;
    }

    /// Answer one command; returns the rate to switch to once the answer
    /// is on the line.
    fn obey(&mut self, token: &[u8], framed: bool, version: &str, trace: bool) -> Option<u32> {
        let cmd = command(token)
            .filter(|c| !self.asleep || matches!(c, Cmd::Wake | Cmd::Sleep))
            .filter(|c| framed || *c != Cmd::Version);
        log(trace, framed, token, cmd.is_some());
        let cmd = cmd?;
        let mut new_baud = None;
        let answer: Vec<u8> = match cmd {
            Cmd::Version => frame(1, version.as_bytes()),
            other => {
                match other {
                    Cmd::Baud(b) => new_baud = Some(b),
                    Cmd::Factory => self.factory(),
                    Cmd::Lock => self.locked = true,
                    Cmd::CrLf => self.crlf = true,
                    Cmd::DecodeLed => self.decode_led = true,
                    Cmd::ScanOn => self.scanning = true,
                    Cmd::ScanOff => self.scanning = false,
                    Cmd::Light(l) => self.light = l,
                    Cmd::Wake => self.asleep = false,
                    Cmd::Sleep => {
                        self.asleep = true;
                        self.scanning = false;
                    }
                    Cmd::Stored | Cmd::Version => {}
                }
                if framed {
                    OKAY.to_vec()
                } else {
                    RAW_OKAY.to_vec()
                }
            }
        };
        self.commands += 1;
        self.tx.extend(answer);
        new_baud
    }

    /// Parse and answer what the host has sent.
    fn commands(&mut self, version: &str, trace: bool) -> Option<u32> {
        let mut switch = None;
        loop {
            match head(&self.rx) {
                Head::More => break,
                Head::Skip(n) => {
                    self.rx.drain(..n);
                }
                // After a rate change, read on only once it has taken.
                Head::Framed(..) | Head::Bare(..) if switch.is_some() => break,
                Head::Framed(body, n) => {
                    self.rx.drain(..n);
                    switch = self.obey(&body, true, version, trace);
                }
                Head::Bare(body, n) => {
                    self.rx.drain(..n);
                    switch = self.obey(&body, false, version, trace);
                }
            }
        }
        switch
    }

    /// While scanning, put the next code in view on the line.
    fn scan(&mut self) {
        if !self.scanning || self.asleep || self.in_reset {
            return;
        }
        while let Some(code) = self.shown.pop_front() {
            self.tx.extend(code);
            if self.crlf {
                self.tx.extend(*b"\r\n");
            }
            self.reads += 1;
        }
    }

    /// A reset or a power-up: the module boots at 9600 (`qr.md` §3.1, §4)
    /// in command mode, awake, its light off.
    fn reset_line(&mut self) {
        self.baud = FACTORY_BAUD;
        self.rx.clear();
        self.tx.clear();
        self.scanning = false;
        self.asleep = false;
        self.light = 0;
    }
}

#[allow(unused_variables)]
fn log(trace: bool, framed: bool, token: &[u8], answered: bool) {
    #[cfg(feature = "std")]
    if trace {
        std::eprintln!(
            "qr <- {} {}{}",
            if framed { "framed" } else { "bare" },
            String::from_utf8_lossy(token),
            if answered { "" } else { " (silent)" }
        );
    }
}

/// The host's side of the module: what the camera sees, and counters.
pub struct Camera {
    state: Mutex<State>,
    version: String,
    trace: bool,
}

impl fmt::Debug for Camera {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Camera").finish_non_exhaustive()
    }
}

impl Camera {
    /// A module at its factory settings, nothing in view. `trace` prints
    /// each command to stderr (`WLTEMU_QR=1`).
    #[must_use]
    pub fn new(trace: bool) -> Camera {
        Camera {
            state: Mutex::with_rank(LockRank::DEVICE, State::new()),
            version: DEFAULT_VERSION.to_string(),
            trace,
        }
    }

    /// Hold a code whose decoded content is `code` in front of the module.
    /// It waits until a scan reads it; an empty code shows nothing.
    pub fn show(&self, code: &[u8]) {
        if code.is_empty() {
            return;
        }
        let mut s = self.state.lock();
        if s.shown.len() >= MAX_QUEUED {
            s.shown.pop_front();
        }
        s.shown.push_back(code.to_vec());
    }

    /// One line for the diagnostics.
    #[must_use]
    pub fn describe(&self) -> String {
        let s = self.state.lock();
        alloc::format!(
            " qr-baud={} qr-commands={} qr-garbled={} qr-{} qr-scanning={} qr-waiting={} qr-reads={}",
            s.baud,
            s.commands,
            s.garbled,
            if s.in_reset {
                "reset"
            } else if s.asleep {
                "asleep"
            } else {
                "awake"
            },
            s.scanning,
            s.shown.len(),
            s.reads
        )
    }
}

/// `QR_RESET` as its net sees it.
struct ResetPin(Arc<Camera>);

impl fmt::Debug for ResetPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResetPin")
    }
}

impl WireSink for ResetPin {
    fn set_level(&self, _src: WireId, _line: u32, level: Level) {
        let mut s = self.0.state.lock();
        let low = level.is_low();
        if low && !s.in_reset {
            s.reset_line();
        }
        s.in_reset = low;
    }
}

/// The module on the board.
pub struct Scanner {
    camera: Arc<Camera>,
    line: Arc<LinkEnd>,
    reset: Arc<ResetPin>,
    /// Where the host's USART is mapped, and its kernel clock.
    usart: u64,
    kernel_hz: u64,
    space: Mutex<Option<Arc<AddressSpace>>>,
}

impl fmt::Debug for Scanner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scanner").finish_non_exhaustive()
    }
}

impl Scanner {
    fn new(props: &Props, camera: Arc<Camera>) -> rsemu::Result<Scanner> {
        let mut r = props.reader();
        let link = r.require_str("link")?.to_string();
        let usart = r.require::<u64>("usart")?;
        let kernel_hz = r.require::<u64>("kernel-hz")?;
        r.finish()?;
        let line = links::attach(props, &link)?.end(Side::B);
        Ok(Scanner {
            reset: Arc::new(ResetPin(Arc::clone(&camera))),
            camera,
            line,
            usart,
            kernel_hz,
            space: Mutex::with_rank(LockRank::DEVICE, None),
        })
    }

    /// The rate the host's USART is programmed for, if it is enabled and
    /// its registers can be read.
    fn host_baud(&self) -> Option<u64> {
        let space = self.space.lock().clone()?;
        let attrs = MemAttrs::DEFAULT.with_debug(true);
        let reg = |off: u64| {
            space
                .read(self.usart + off, Width::U32, attrs)
                .ok()
                .map(|v| v as u32)
        };
        let cr1 = reg(CR1)?;
        if cr1 & CR1_UE == 0 {
            return None;
        }
        let brr = u64::from(reg(BRR)? & 0xffff);
        let presc = match reg(PRESC)? & 0xf {
            p @ 0..=4 => [1, 2, 4, 6, 8][p as usize],
            p @ 5..=6 => [10, 12][p as usize - 5],
            7 => 16,
            8 => 32,
            9 => 64,
            10 => 128,
            _ => 256,
        };
        let ck = self.kernel_hz / presc;
        let baud = if cr1 & CR1_OVER8 != 0 {
            let div = (brr & !0xf) | ((brr & 0x7) << 1);
            (2 * ck).checked_div(div)?
        } else {
            ck.checked_div(brr)?
        };
        Some(baud)
    }

    /// Whether characters at the module's rate frame at the host's.
    fn in_step(&self, module: u32) -> bool {
        match self.host_baud() {
            Some(host) => {
                let m = u64::from(module);
                host.abs_diff(m) * 1000 <= m * BAUD_TOLERANCE_PERMILLE
            }
            // A disabled USART puts nothing on the line and hears nothing.
            None => false,
        }
    }

    /// Take what the host sent, answer it, read a code if scanning, and
    /// send what the line takes.
    fn pump(&self) {
        let mut buf = [0u8; 256];
        loop {
            let n = self.line.read(&mut buf);
            if n == 0 {
                break;
            }
            let module = self.camera.state.lock().baud;
            let heard = self.in_step(module);
            let mut s = self.camera.state.lock();
            if s.in_reset || !heard {
                s.garbled += n as u64 * u64::from(!s.in_reset && !heard);
                continue;
            }
            s.rx.extend_from_slice(&buf[..n]);
            if s.rx.len() > 4 * MAX_BODY {
                let excess = s.rx.len() - 4 * MAX_BODY;
                s.rx.drain(..excess);
            }
            let switch = s.commands(&self.camera.version, self.camera.trace);
            if let Some(baud) = switch {
                // The acknowledgement goes at the old rate, then the module
                // changes over.
                let out: Vec<u8> = s.tx.drain(..).collect();
                drop(s);
                self.send(&out, module);
                let mut s = self.camera.state.lock();
                s.baud = baud;
                let _ = s.commands(&self.camera.version, self.camera.trace);
            }
        }
        let (out, module) = {
            let mut s = self.camera.state.lock();
            s.scan();
            (s.tx.drain(..).collect::<Vec<u8>>(), s.baud)
        };
        self.send(&out, module);
    }

    /// Put `out` on the line at the module's rate `module`: lost if the
    /// host is listening at another.
    fn send(&self, out: &[u8], module: u32) {
        if out.is_empty() {
            return;
        }
        if !self.in_step(module) {
            self.camera.state.lock().garbled += out.len() as u64;
            return;
        }
        let sent = self.line.write(out);
        if sent < out.len() {
            // The link is full: keep the rest for the next round, ahead of
            // anything newer.
            let mut s = self.camera.state.lock();
            for &b in out[sent..].iter().rev() {
                s.tx.push_front(b);
            }
        }
    }
}

static CLASS: DeviceClass = DeviceClass {
    name: CLASS_NAME,
    version: STATE_VERSION,
    summary: "the Coldcard Q's QR scanner module, at the level of its serial protocol (part number \
              unknown)",
    properties: &[
        PropertySpec {
            name: "link",
            kind: ValueKind::Str,
            required: true,
            summary: "the serial link to the host's UART (end b)",
        },
        PropertySpec {
            name: "usart",
            kind: ValueKind::Uint,
            required: true,
            summary: "where the host's USART is mapped, to read the rate it is programmed for",
        },
        PropertySpec {
            name: "kernel-hz",
            kind: ValueKind::Uint,
            required: true,
            summary: "the host USART's kernel clock",
        },
    ],
    // Built outside a wallet (a plain rsemu build), the module has a
    // camera of its own nobody shows anything to.
    construct: |props| Ok(Box::new(Scanner::new(props, Arc::new(Camera::new(false)))?)),
};

impl Device for Scanner {
    fn class(&self) -> &'static DeviceClass {
        &CLASS
    }

    fn realize(&self, _ctx: &mut RealizeCtx<'_>) -> rsemu::Result<()> {
        Ok(())
    }

    fn reset(&self, kind: ResetKind) {
        // On the board's supply: a cold reset is a power cycle, a boot at
        // 9600. Codes in view stay in view.
        if kind == ResetKind::Cold {
            self.camera.state.lock().reset_line();
        }
    }

    fn sink(&self, port: &str, _sources: &[WireId]) -> Option<SinkPin> {
        (port == RESET_PIN).then(|| SinkPin {
            sink: Arc::clone(&self.reset) as Arc<dyn WireSink>,
            line: 0,
        })
    }

    fn is_runnable(&self) -> bool {
        true
    }

    fn run(&self, budget: Budget) -> Consumed {
        self.pump();
        Consumed::new(budget.ticks)
    }

    fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        {
            let s = self.camera.state.lock();
            w.write_bytes(&s.rx)?;
            let tx: Vec<u8> = s.tx.iter().copied().collect();
            w.write_bytes(&tx)?;
            w.write_u32(s.shown.len() as u32)?;
            for code in &s.shown {
                w.write_bytes(code)?;
            }
            w.write_u32(s.baud)?;
            for b in [
                s.in_reset,
                s.asleep,
                s.scanning,
                s.crlf,
                s.decode_led,
                s.locked,
            ] {
                w.write_bool(b)?;
            }
            w.write_u32(u32::from(s.light))?;
            w.write_u64(s.reads)?;
            w.write_u64(s.commands)?;
            w.write_u64(s.garbled)?;
        }
        self.line.save_in_flight(w)
    }

    fn load(&self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let bad =
            |what: &str| rsemu::Error::State(alloc::format!("a Q scanner snapshot with {what}"));
        let mut s = State::new();
        s.rx = r.read_bytes()?.to_vec();
        if s.rx.len() > 4 * MAX_BODY {
            return Err(bad("more pending input than the module holds"));
        }
        s.tx = r.read_bytes()?.iter().copied().collect();
        let shown = r.read_u32()? as usize;
        if shown > MAX_QUEUED {
            return Err(bad("more codes in view than the module queues"));
        }
        for _ in 0..shown {
            s.shown.push_back(r.read_bytes()?.to_vec());
        }
        s.baud = r.read_u32()?;
        s.in_reset = r.read_bool()?;
        s.asleep = r.read_bool()?;
        s.scanning = r.read_bool()?;
        s.crlf = r.read_bool()?;
        s.decode_led = r.read_bool()?;
        s.locked = r.read_bool()?;
        s.light = u8::try_from(r.read_u32()?).map_err(|_| bad("a light setting out of range"))?;
        s.reads = r.read_u64()?;
        s.commands = r.read_u64()?;
        s.garbled = r.read_u64()?;
        self.line.load_in_flight(r)?;
        *self.camera.state.lock() = s;
        Ok(())
    }
}

impl Instance for Scanner {
    fn bind(&self, ctx: &BindCtx<'_>) -> rsemu::Result<()> {
        *self.space.lock() = ctx.space().cloned();
        Ok(())
    }
}

/// Add the class to a build, with `camera` as the module's host side.
pub(crate) fn install(
    registry: &mut rsemu::core::Registry,
    classes: &mut ClassTable,
    bindings: &mut Bindings,
    camera: Arc<Camera>,
) -> rsemu::Result<()> {
    registry.add(&CLASS)?;
    classes.insert(
        ClassSchema::new(CLASS_NAME)
            .prop(PropSchema::new("link", ValueKind::Str).required())
            .prop(PropSchema::new("usart", ValueKind::Uint).required())
            .prop(PropSchema::new("kernel-hz", ValueKind::Uint).required())
            .port(RESET_PIN, PortDir::In),
    );
    bindings.bind(CLASS_NAME, move |props| {
        Ok(Arc::new(Scanner::new(props, Arc::clone(&camera))?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_as_the_spec_works_them() {
        // qr.md §3.2's worked example, from the host (fid 0).
        let f = frame(0, b"T_OUT_CVER");
        assert_eq!(
            f,
            [
                0x5a, 0x00, 0x00, 0x0a, b'T', b'_', b'O', b'U', b'T', b'_', b'C', b'V', b'E', b'R',
                0x12, 0xa5
            ]
        );
        assert_eq!(frame(1, &[0x90, 0x00]), OKAY);
    }

    fn feed(s: &mut State, bytes: &[u8]) -> (Vec<u8>, Option<u32>) {
        s.rx.extend_from_slice(bytes);
        let b = s.commands(DEFAULT_VERSION, false);
        (s.tx.drain(..).collect(), b)
    }

    #[test]
    fn answers_framed_bare_and_nothing_else() {
        let mut s = State::new();
        assert_eq!(
            feed(&mut s, &frame(0, b"T_OUT_CVER")).0,
            frame(1, DEFAULT_VERSION.as_bytes())
        );
        assert_eq!(feed(&mut s, &frame(0, b"S_CMD_FFFF")).0, OKAY);
        assert_eq!(
            feed(&mut s, &frame(0, b"S_CMD_H3BR57600")),
            (OKAY.to_vec(), Some(57600))
        );
        assert_eq!(feed(&mut s, &frame(0, b"S_CMD_MTRF500")).0, OKAY);
        assert_eq!(feed(&mut s, b"S_CMD_020E").0, RAW_OKAY);
        assert!(s.scanning);
        // Unknown, or a bad checksum: silence.
        assert!(feed(&mut s, &frame(0, b"S_CMD_05F1")).0.is_empty());
        let mut bad = frame(0, b"S_CMD_020D");
        bad[14] ^= 1;
        assert!(feed(&mut s, &bad).0.is_empty());
        // A bare token split across two reads.
        assert!(feed(&mut s, b"S_CMD_0").0.is_empty());
        assert_eq!(feed(&mut s, b"20D").0, RAW_OKAY);
        assert!(!s.scanning);
    }

    #[test]
    fn sleeps_and_wakes() {
        let mut s = State::new();
        assert_eq!(feed(&mut s, b"SRDF0050").0, RAW_OKAY);
        assert!(feed(&mut s, &frame(0, b"T_OUT_CVER")).0.is_empty());
        assert_eq!(feed(&mut s, b"SRDF0050").0, RAW_OKAY);
        assert_eq!(feed(&mut s, &frame(0, b"SRDF0051")).0, OKAY);
        assert!(!feed(&mut s, &frame(0, b"T_OUT_CVER")).0.is_empty());
    }

    #[test]
    fn reads_codes_only_while_scanning() {
        let mut s = State::new();
        s.shown.push_back(b"hello".to_vec());
        s.scan();
        assert!(s.tx.is_empty());
        feed(&mut s, &frame(0, b"S_CMD_059A"));
        feed(&mut s, b"S_CMD_020E");
        s.scan();
        assert_eq!(s.tx.drain(..).collect::<Vec<u8>>(), b"hello\r\n");
        assert_eq!(s.reads, 1);
    }
}
