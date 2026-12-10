//! One WebSocket = one session = one wallet. The server owns the run loop: the
//! emulator runs on this thread, paced to the wall clock (or flat out), and
//! pushes what the page shows.
//!
//! # Protocol
//!
//! Page → server, text: `{"id":N,"call":"<name>","args":{...}}`. The calls
//! mirror `src/wasm.rs`: `version`, `catalog`, `inspect`, `open {model, boot?}`,
//! `close`, `run {us}`, `frame`, `input {kind,index|code|x,y,down}`,
//! `entropy`, `diag`, plus the run-loop controls `pause {paused}` and
//! `speed {factor}` (1 = real time, 0 = as fast as possible), and
//! `bridge {spec}` (`udp:21324`: the wallet's USB offered to host tools such
//! as trezorctl, src/bridge; answers the endpoint; `{spec: null}` closes it;
//! it closes with the wallet too). `inspect` and
//! `open` take the binary message sent just before them as their bytes
//! (`open`'s `boot: n`: its first n bytes are the bootloader the image runs
//! on). `bootloaderAuto {model, note}` answers what `bootloader auto` means
//! for a release with that listing note: on a Trezor the file of Trezor's
//! data tree, on a OneKey the pinned file `{file, url, sha256, version}`,
//! for a bootloader wltemu makes itself `{derived: {...}}`
//! ([`crate::json::bootloader_auto`]; the browser build asks
//! `wltemu_scenario` the same, and makes a derived one in the page with
//! `wltemu_derive_bootloader`; here `firmwareFetch {bootloader: true}`
//! makes it, as `wltemu fw` does; a page that fetched the files itself
//! sends them with `deriveBootloader {model, version, installer: n}`, the
//! binary message before it being the installing release's image, n bytes,
//! then the bootloader it goes over (none for one the release carries),
//! and gets the bootloader back as a binary message of type 3 (below) and
//! then `{"bytes": n}`).
//! Without an `id`, a call gets no answer (inputs are sent that way).
//!
//! Engines ([`crate::wallet::Engine`]; docs/automation.md, "Engines"):
//! `open` takes `engine: "interp"|"jit"` (absent: the server's own,
//! `wltemu --engine`), and answers which one the board's cores run on:
//! `{"ok":true,"boot":...,"engine":"interp"|"jit","engineAsked":...}`, with
//! `"engineNote":"<why>"` when the build, the board or the host could not
//! run the JIT and the wallet runs on the interpreter instead. `loadState`
//! takes `engine` too: another engine than the open wallet's re-opens its
//! image on that engine and loads the state there (the engine is not part
//! of a state; a refused state leaves the wallet as it was); it answers
//! `{"loaded":true,"engine":...,"engineAsked":...,"engineNote"?:...}`.
//! `engines` answers what this server can run:
//! `{"default":"interp"|"jit","available":["interp","jit"?],"native":b}`
//! (`jit` listed only in a build with the `jit` feature; `native`: this
//! host has a code generator for it). The status push carries `engine`.
//!
//! Published firmware ([`super::firmware`]): `firmwareList {model}` and
//! `firmwareFetch {model, source, file, bootloader?}` list and download
//! (into the server's firmware cache, checked as `wltemu fw` checks) what
//! the model's catalog sources publish; a fetched image is staged here, and
//! `open {model, staged: true}` boots it (with its bootloader, if one was
//! fetched) instead of a binary message. Both answer from a thread of their
//! own, so other calls are answered meanwhile.
//!
//! Scenario runs ([`super::run`]): `scenarios` (the list), `scenario {path}`
//! (its text), `runScenario {path, image?, upload?, seed?, speed?, engine?}` and
//! `stopScenario`; while one runs it owns the session's screen, and its
//! progress arrives as `{"push":"run",...}` messages. docs/automation.md,
//! "Scenarios from the web UI", has the details.
//!
//! The Trezor host panel ([`crate::drive::trezor::live`]): `trezorSchema`,
//! `trezorStart {autoAck?, passphrase?}`, `trezorStop`,
//! `trezorSend {name, fields}` and `trezorHistory {from?}` act on the open
//! wallet's driver exactly as the browser build's `wltemu_trezor` does; while
//! a session is attached, its new history entries are pushed as
//! `{"push":"trezor","next":n,"entries":[...]}`. A session and a `bridge`
//! both want the wallet's USB: one at a time.
//!
//! Save states ([`crate::wallet::state`]): `saveState` answers
//! `{"bytes": n}` right after sending the `.wltstate` file as a binary
//! message of type 2 (below); `loadState` continues the wallet from the
//! binary message sent just before it (a state of another model, image or
//! version is refused, and the wallet runs on; a paused run loop stays
//! paused); `stateInfo` answers what
//! the binary message sent before it is a state of, and whether it fits the
//! open wallet (the browser build's `wltemu_state_info`). A loaded state
//! stops a Trezor host session.
//!
//! Server → page, text: `{"id":N,"ok":<value>}` or `{"id":N,"error":"..."}`;
//! and pushes `{"push":"status","running":b,"speed":x,"virtualMs":n,"entropy":[...]}`
//! about five times a second, and `{"push":"stopped","error":"...","diag":"..."}`
//! when the emulator fails.
//!
//! Server → page, binary: a screen update, sent only when the frame
//! generation changes, at most ~60 times a second. Little-endian:
//!
//! ```text
//! 0  u8   1 (screen rectangle)
//! 1  u8×3 reserved, 0
//! 4  u32  frame generation (low 32 bits)
//! 8  u16  screen width     10 u16 screen height
//! 12 u16  x  14 u16 y  16 u16 w  18 u16 h    the dirty rectangle
//! 20      w*h*4 bytes of RGBA8888, row-major
//! ```
//!
//! The rectangle bounds every pixel that changed since the previous update,
//! so a 480x800 panel redrawing a spinner sends the spinner, not the screen.
//!
//! Server → page, binary type 2: a save state, `saveState`'s bytes.
//!
//! ```text
//! 0  u8   2 (save state)
//! 1  u8×3 reserved, 0
//! 4       the .wltstate file
//! ```
//!
//! Server → page, binary type 3: a bootloader `deriveBootloader` made, laid
//! out as type 2 (`3`, three zero bytes, then the file).

use std::io::{self, BufReader};
use std::net::{Shutdown, TcpStream};
use std::sync::mpsc::{self, RecvTimeoutError, TryRecvError};
use std::time::{Duration, Instant};

use super::Config;
use super::firmware;
use super::run::{self, ImageChoice, RunMsg, RunRequest};
use super::value::{self, Value};
use super::ws::{self, Message};
use crate::drive::Driver;
use crate::drive::trezor::{self, live};
use crate::json;
use crate::wallet::{Engine, EngineUsed, Frame, InputEvent};

/// Virtual time per emulator step: small enough that inputs and control
/// messages are seen promptly, large enough that the per-call cost vanishes.
const SLICE_NS: u64 = 1_000_000;
/// Minimum wall time between screen updates (~60 Hz).
const FRAME_EVERY: Duration = Duration::from_millis(16);
/// Wall time between status pushes.
const STATUS_EVERY: Duration = Duration::from_millis(200);
/// Lagging the wall clock by more than this, pacing gives up catching up.
const MAX_LAG: Duration = Duration::from_millis(250);

/// What the session thread waits on: the page, and a scenario run.
#[derive(Debug)]
pub(super) enum Event {
    Msg(Message),
    Ping(Vec<u8>),
    Run(RunMsg),
    /// A firmware call done on its thread: the answer for request `id`, and
    /// what to stage for `open {staged: true}`.
    Firmware {
        id: Value,
        reply: Result<String, String>,
        staged: Option<Staged>,
    },
    /// `deriveBootloader` done on its thread: the bootloader's bytes for
    /// request `id`, or why not.
    Derived {
        id: Value,
        reply: Result<Vec<u8>, String>,
    },
}

/// What a firmware call's thread ends with: the answer, and what to stage.
type FirmwareDone = (Result<String, String>, Option<Staged>);

/// A fetched image waiting for `open {model, staged: true}`.
#[derive(Debug)]
pub(super) struct Staged {
    model: String,
    image: Vec<u8>,
    boot: Option<Vec<u8>>,
}

struct Session {
    out: TcpStream,
    /// The interactive wallet, in the driver every front end runs it in
    /// (attachments such as a Trezor host session ride along).
    wallet: Option<Driver>,
    /// How many Trezor session history entries the page has been sent.
    wire_sent: usize,
    /// The USB bridge, pumped after every slice while the wallet runs.
    bridge: Option<Box<dyn crate::bridge::Bridge>>,
    /// The binary message waiting for the call that uses it.
    bytes: Option<Vec<u8>>,
    /// The last image `firmwareFetch` got, waiting for `open {staged}`.
    staged: Option<Staged>,
    /// The bootloader the flash keeps across images.
    flash: crate::wallet::BootMemory,
    /// The open wallet's engine, asked for and in effect.
    engine: Option<EngineUsed>,
    /// What the open wallet was opened from, for `loadState` to re-open it
    /// on another engine.
    opened: Option<Staged>,
    paused: bool,
    /// Virtual seconds per wall second; 0 = unpaced.
    factor: f64,
    /// Pacing baseline: virtual time `base_virt` was reached at `base_wall`.
    base_wall: Instant,
    base_virt: u64,
    /// Virtual nanoseconds run since `open`.
    virt: u64,
    /// The last screen sent: its generation, size and pixels.
    sent_gen: Option<u64>,
    sent_size: (u16, u16),
    sent: Vec<u8>,
    last_frame: Instant,
    last_status: Instant,
    status_virt: u64,
    cfg: std::sync::Arc<Config>,
    /// For runs to report to this session.
    tx: mpsc::Sender<Event>,
    /// The scenario run in progress.
    run: Option<run::Handle>,
}

/// Serve a session on an upgraded connection until it closes.
pub(super) fn run(
    conn: TcpStream,
    mut rd: BufReader<TcpStream>,
    cfg: std::sync::Arc<Config>,
) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let run_tx = tx.clone();
    // The read side lives on its own thread, so a blocking read never stalls
    // the emulator; everything that writes stays on this one.
    std::thread::spawn(move || {
        let mut pings = Vec::new();
        loop {
            let m = ws::read_message(&mut rd, &mut pings).unwrap_or(Message::Close);
            for p in pings.drain(..) {
                let _ = tx.send(Event::Ping(p));
            }
            let close = m == Message::Close;
            if tx.send(Event::Msg(m)).is_err() || close {
                return;
            }
        }
    });
    let now = Instant::now();
    let mut s = Session {
        out: conn,
        wallet: None,
        wire_sent: 0,
        bridge: None,
        bytes: None,
        staged: None,
        flash: Default::default(),
        engine: None,
        opened: None,
        paused: false,
        factor: 1.0,
        base_wall: now,
        base_virt: 0,
        virt: 0,
        sent_gen: None,
        sent_size: (0, 0),
        sent: Vec::new(),
        last_frame: now,
        last_status: now,
        status_virt: 0,
        cfg,
        tx: run_tx,
        run: None,
    };
    let r = s.event_loop(&rx);
    if let Some(h) = s.run.take() {
        h.stop();
    }
    let _ = ws::write_frame(&mut s.out, 0x8, &[]);
    let _ = s.out.shutdown(Shutdown::Both);
    r
}

impl Session {
    fn running(&self) -> bool {
        self.wallet.is_some() && !self.paused
    }

    fn event_loop(&mut self, rx: &mpsc::Receiver<Event>) -> io::Result<()> {
        loop {
            // How long the emulator may wait for a message: not at all when
            // it is behind the wall clock, until it is due when ahead, a while
            // when idle.
            let wait = if self.running() {
                self.ahead()
            } else {
                Some(STATUS_EVERY)
            };
            let ev = match wait {
                None | Some(Duration::ZERO) => match rx.try_recv() {
                    Ok(e) => Some(e),
                    Err(TryRecvError::Empty) => None,
                    Err(TryRecvError::Disconnected) => return Ok(()),
                },
                Some(d) => match rx.recv_timeout(d) {
                    Ok(e) => Some(e),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return Ok(()),
                },
            };
            match ev {
                Some(Event::Ping(p)) => ws::write_frame(&mut self.out, 0xA, &p)?,
                Some(Event::Msg(Message::Close)) => return Ok(()),
                Some(Event::Msg(Message::Binary(b))) => self.bytes = Some(b),
                Some(Event::Msg(Message::Text(t))) => self.request(&t)?,
                Some(Event::Run(m)) => self.run_msg(m)?,
                Some(Event::Firmware { id, reply, staged }) => {
                    if staged.is_some() {
                        self.staged = staged;
                    }
                    self.reply(&id, reply)?;
                }
                Some(Event::Derived { id, reply }) => {
                    let reply = match reply {
                        Ok(b) => {
                            let mut m = Vec::with_capacity(4 + b.len());
                            m.extend_from_slice(&[3, 0, 0, 0]);
                            m.extend_from_slice(&b);
                            ws::write_binary(&mut self.out, &m)?;
                            Ok(format!("{{\"bytes\":{}}}", b.len()))
                        }
                        Err(e) => Err(e),
                    };
                    self.reply(&id, reply)?;
                }
                None if self.running() && self.ahead().is_none() => self.step()?,
                None => {}
            }
            self.push_wire()?;
            self.push_frame(false)?;
            if self.last_status.elapsed() >= STATUS_EVERY {
                self.push_status()?;
            }
        }
    }

    /// `None` when the emulator should run now; otherwise how far ahead of
    /// the wall clock it is.
    fn ahead(&mut self) -> Option<Duration> {
        if self.factor <= 0.0 {
            return None;
        }
        let wall = self.base_wall.elapsed();
        let target = self.base_virt + (wall.as_secs_f64() * self.factor * 1e9) as u64;
        if self.virt >= target {
            let d = Duration::from_secs_f64((self.virt - target) as f64 / 1e9 / self.factor);
            return Some(d.max(Duration::from_micros(100)));
        }
        // Slower than the device (the interpreter usually is): do not bank
        // the deficit, or a later speed-up would race to repay it.
        if Duration::from_secs_f64((target - self.virt) as f64 / 1e9 / self.factor) > MAX_LAG {
            self.repace();
        }
        None
    }

    fn repace(&mut self) {
        self.base_wall = Instant::now();
        self.base_virt = self.virt;
    }

    fn step(&mut self) -> io::Result<()> {
        let Some(w) = self.wallet.as_mut() else {
            return Ok(());
        };
        match w.run(SLICE_NS) {
            Ok(()) => {
                self.virt += SLICE_NS;
                if let Some(b) = self.bridge.as_mut()
                    && let Err(e) = b.pump(w.wallet_mut())
                {
                    eprintln!("bridge: {e}");
                }
                Ok(())
            }
            Err(e) => {
                self.paused = true;
                let mut o = String::from("{\"push\":\"stopped\",\"error\":");
                json::string(&mut o, &format!("{e}"));
                o.push_str(",\"diag\":");
                json::string(&mut o, &w.wallet().diag());
                o.push('}');
                // The last picture first: the page stops listening once told.
                self.push_frame(true)?;
                ws::write_text(&mut self.out, &o)?;
                self.push_status()
            }
        }
    }

    fn push_status(&mut self) -> io::Result<()> {
        let wall = self.last_status.elapsed().as_secs_f64();
        let speed = if wall > 0.0 && self.running() {
            (self.virt - self.status_virt) as f64 / 1e9 / wall
        } else {
            0.0
        };
        self.last_status = Instant::now();
        self.status_virt = self.virt;
        let entropy = self.wallet.as_ref().map_or_else(
            || String::from("null"),
            |w| json::entropy(&w.wallet().entropy()),
        );
        let engine = match (&self.wallet, self.engine) {
            (Some(_), Some(e)) => format!("\"{}\"", e.running.name()),
            _ => String::from("null"),
        };
        let msg = format!(
            "{{\"push\":\"status\",\"running\":{},\"speed\":{speed:.4},\"virtualMs\":{},\"engine\":{engine},\"entropy\":{entropy}}}",
            self.running(),
            self.virt / 1_000_000
        );
        ws::write_text(&mut self.out, &msg)
    }

    /// Send the screen if it changed (or unconditionally with `force`, as a
    /// whole frame).
    fn push_frame(&mut self, force: bool) -> io::Result<()> {
        let Some(w) = self.wallet.take() else {
            return Ok(());
        };
        let r = if !force && self.last_frame.elapsed() < FRAME_EVERY {
            Ok(())
        } else {
            self.send_frame(&w.frame(), force)
        };
        self.wallet = Some(w);
        r
    }

    /// Send `f` if it is not the frame sent last (or unconditionally with
    /// `force`, as a whole frame): its dirty rectangle against what the page
    /// has.
    fn send_frame(&mut self, f: &Frame<'_>, force: bool) -> io::Result<()> {
        if !force && self.sent_gen == Some(f.generation) {
            return Ok(());
        }
        let (fw, fh) = (usize::from(f.width), usize::from(f.height));
        let whole =
            force || self.sent_size != (f.width, f.height) || self.sent.len() != f.rgba.len();
        let rect = if whole {
            Some((0, 0, fw, fh))
        } else {
            dirty(&self.sent, f.rgba, fw, fh)
        };
        self.sent_gen = Some(f.generation);
        self.last_frame = Instant::now();
        let Some((x, y, rw, rh)) = rect else {
            return Ok(()); // a new generation with the same pixels
        };
        let mut m = Vec::with_capacity(20 + rw * rh * 4);
        m.extend_from_slice(&[1, 0, 0, 0]);
        m.extend_from_slice(&(f.generation as u32).to_le_bytes());
        for v in [fw, fh, x, y, rw, rh] {
            m.extend_from_slice(&(v as u16).to_le_bytes());
        }
        for row in y..y + rh {
            let i = (row * fw + x) * 4;
            m.extend_from_slice(&f.rgba[i..i + rw * 4]);
        }
        self.sent_size = (f.width, f.height);
        self.sent.clear();
        self.sent.extend_from_slice(f.rgba);
        ws::write_binary(&mut self.out, &m)
    }

    fn request(&mut self, text: &str) -> io::Result<()> {
        let v = match value::parse(text) {
            Ok(v) => v,
            Err(e) => return self.reply(&Value::Null, Err(format!("bad request: {e}"))),
        };
        let id = v.get("id").clone();
        let args = v.get("args");
        let call = v.get("call").str().unwrap_or("");
        let r = match call {
            "version" => {
                let mut o = String::new();
                json::string(&mut o, env!("CARGO_PKG_VERSION"));
                Ok(o)
            }
            "catalog" => Ok(json::catalog()),
            "bootloaderAuto" => json::bootloader_auto(
                args.get("model").str().unwrap_or(""),
                args.get("note").str().unwrap_or(""),
            ),
            "inspect" => Ok(json::image_report(&self.bytes.take().unwrap_or_default())),
            "engines" => {
                let mut o = format!(
                    "{{\"default\":\"{}\",\"available\":[\"interp\"",
                    self.cfg.engine.name()
                );
                if cfg!(feature = "jit") {
                    o.push_str(",\"jit\"");
                }
                o.push_str(&format!("],\"native\":{}}}", Engine::Jit.native()));
                Ok(o)
            }
            "firmwareList" | "firmwareFetch" => return self.firmware(call, &id, args),
            "deriveBootloader" => return self.derive_bootloader(&id, args),
            "open" if args.get("staged").truthy() => {
                let model = args.get("model").str().unwrap_or("");
                let engine = match self.engine_arg(args) {
                    Ok(e) => e,
                    Err(e) => return self.reply(&id, Err(e)),
                };
                match self.staged.take() {
                    Some(st) if st.model == model => Ok(self.open(st, engine)),
                    Some(st) => {
                        let e = format!("the staged image is for {}, not {model}", st.model);
                        self.staged = Some(st);
                        Err(e)
                    }
                    None => Err("no staged image: firmwareFetch one first".into()),
                }
            }
            "open" => {
                let engine = match self.engine_arg(args) {
                    Ok(e) => e,
                    Err(e) => return self.reply(&id, Err(e)),
                };
                let mut img = self.bytes.take().unwrap_or_default();
                // `boot: n`: the binary message is n bytes of boot code (a
                // bootloader the image runs on; 0 = direct boot) and then
                // the image, as the browser build's `wltemu_open_boot`.
                let boot = match args.get("boot").num() {
                    Some(n) if n >= 0.0 && n as usize <= img.len() => {
                        let rest = img.split_off(n as usize);
                        Some(core::mem::replace(&mut img, rest))
                    }
                    Some(_) => {
                        return self.reply(&id, Err("boot: longer than what was sent".into()));
                    }
                    None => None,
                };
                let st = Staged {
                    model: args.get("model").str().unwrap_or("").into(),
                    image: img,
                    boot,
                };
                Ok(self.open(st, engine))
            }
            "close" => {
                self.wallet = None;
                self.bridge = None;
                self.opened = None;
                Ok(String::from("null"))
            }
            "pause" => {
                self.paused = args.get("paused").truthy();
                self.repace();
                Ok(String::from("null"))
            }
            "speed" => {
                self.factor = args.get("factor").num().unwrap_or(1.0).max(0.0);
                self.repace();
                Ok(String::from("null"))
            }
            "run" => match self.wallet.as_mut() {
                // Explicit stepping, for scripts and tests; the page leaves
                // the clock to the server.
                Some(w) => {
                    let ns = args.get("us").num().unwrap_or(0.0).max(0.0) as u64 * 1000;
                    match w.run(ns) {
                        Ok(()) => {
                            self.virt += ns;
                            Ok(String::from("null"))
                        }
                        Err(e) => Err(format!("{e}")),
                    }
                }
                None => Err(String::from("no session")),
            },
            "frame" => {
                // The answer is the generation; the pixels follow as a whole
                // binary frame.
                let g = self.wallet.as_ref().map_or(0, |w| w.frame().generation);
                self.reply(&id, Ok(format!("{g}")))?;
                return self.push_frame(true);
            }
            // `{"call":"camera","args":{"qr":"text"}}` holds a QR code of the
            // text in front of the camera, `"distance":"close"` held close
            // (`"normal"`, the default: at reading distance; `QrDistance`,
            // `Wallet::camera_qr`); no `qr` takes it away (wasm's
            // `wltemu_camera_qr_at`, a scenario's `camera qr`/`qr-close`).
            // `{"image":{"width":w,"height":h}}`: a picture instead, the
            // binary message sent just before (grey or RGB, row-major; wasm's
            // `wltemu_camera_image`).
            "camera" => match (
                self.wallet.as_mut(),
                args.get("distance").str().map_or(
                    Some(Default::default()),
                    crate::wallet::QrDistance::from_name,
                ),
            ) {
                (None, _) => Err(String::from("no session")),
                (Some(_), None) => Err(String::from(
                    "camera: the distance is \"normal\" or \"close\"",
                )),
                (Some(w), Some(distance)) => match (args.get("qr").str(), args.get("image")) {
                    (Some(t), _) => w.wallet_mut().camera_qr(t.as_bytes(), distance),
                    (None, i) if i.get("width").num().is_some() => {
                        let px = self.bytes.take().unwrap_or_default();
                        let (wd, ht) = (
                            i.get("width").num().unwrap_or(0.0) as u32,
                            i.get("height").num().unwrap_or(0.0) as u32,
                        );
                        match crate::wallet::CameraImage::from_pixels(wd, ht, px) {
                            Some(img) => w.wallet_mut().camera(Some(img)),
                            None => Err(crate::Error::BadImage(
                                "not a width x height grey or RGB picture",
                            )),
                        }
                    }
                    (None, _) => w.wallet_mut().camera(None),
                }
                .map(|()| String::from("null"))
                .map_err(|e| format!("{e}")),
            },
            // `{"call":"externalPower","args":{"on":false}}` pulls external
            // (USB) power on a board that can run from its battery, `true`
            // plugs it back (`Wallet::external_power`; wasm's
            // `wltemu_external_power`, a scenario's `power usb off|on`).
            "externalPower" => match self.wallet.as_mut() {
                None => Err(String::from("no session")),
                Some(w) => w
                    .wallet_mut()
                    .external_power(args.get("on").truthy())
                    .map(|()| String::from("null"))
                    .map_err(|e| format!("{e}")),
            },
            // `{"call":"showCode","args":{"code":"text"}}` holds a code up to
            // the QR scanner, `code` being what it decodes, verbatim
            // (`Wallet::show_code`; wasm's `wltemu_show_code`, a scenario's
            // `qr`). `{"upload":true}` takes the binary message sent just
            // before instead, for a code that is not text.
            "showCode" => {
                let code = if args.get("upload").truthy() {
                    self.bytes.take()
                } else {
                    args.get("code").str().map(|t| t.as_bytes().to_vec())
                };
                match (self.wallet.as_mut(), code) {
                    (None, _) => Err(String::from("no session")),
                    (Some(_), None) => Err(String::from("showCode: no code")),
                    (Some(w), Some(c)) => w
                        .wallet_mut()
                        .show_code(&c)
                        .map(|()| String::from("null"))
                        .map_err(|e| format!("{e}")),
                }
            }
            "input" => {
                if let (Some(w), Some(ev)) = (self.wallet.as_mut(), input(args)) {
                    w.wallet_mut().input(ev);
                }
                Ok(String::from("null"))
            }
            "bridge" => match args.get("spec").str() {
                None => {
                    self.bridge = None;
                    Ok(String::from("null"))
                }
                Some(_) if self.wallet.is_none() => Err(String::from("no session")),
                Some(_) if self.trezor_session() => Err(String::from(
                    "the Trezor host session holds the wallet's USB; stop it first",
                )),
                Some(spec) => {
                    self.bridge = None; // free the port first
                    crate::bridge::open(spec).map(|b| {
                        let mut o = String::new();
                        json::string(&mut o, &b.endpoint().unwrap_or_default());
                        self.bridge = Some(b);
                        o
                    })
                }
            },
            "scenarios" => self.scenarios().and_then(|lib| {
                let list = lib.list()?;
                Ok(crate::drive::library::listings_json(&list))
            }),
            "scenario" => self.scenarios().and_then(|lib| {
                let path = args.get("path").str().unwrap_or("");
                if !run::safe_path(path) {
                    return Err(format!("not a scenario path: {path:?}"));
                }
                let mut o = String::new();
                json::string(&mut o, &lib.source(path)?);
                Ok(o)
            }),
            "runScenario" => self.run_scenario(args),
            "stopScenario" => {
                if let Some(h) = &self.run {
                    h.stop();
                }
                Ok(String::from("null"))
            }
            "entropy" => Ok(self.wallet.as_ref().map_or_else(
                || String::from("null"),
                |w| json::entropy(&w.wallet().entropy()),
            )),
            "diag" => {
                let mut o = String::new();
                json::string(
                    &mut o,
                    &self
                        .wallet
                        .as_ref()
                        .map(|w| w.wallet().diag())
                        .unwrap_or_default(),
                );
                Ok(o)
            }
            "saveState" => match self.wallet.as_ref() {
                Some(d) => match d.save_state() {
                    Ok(bytes) => {
                        let mut m = Vec::with_capacity(4 + bytes.len());
                        m.extend_from_slice(&[2, 0, 0, 0]);
                        m.extend_from_slice(&bytes);
                        ws::write_binary(&mut self.out, &m)?;
                        Ok(format!("{{\"bytes\":{}}}", bytes.len()))
                    }
                    Err(e) => Err(format!("{e}")),
                },
                None => Err(String::from("no session")),
            },
            "loadState" => {
                let bytes = self.bytes.take().unwrap_or_default();
                match args.get("engine") {
                    Value::Null => self.load_state(&bytes, None),
                    _ => self
                        .engine_arg(args)
                        .and_then(|e| self.load_state(&bytes, Some(e))),
                }
            }
            "stateInfo" => {
                let bytes = self.bytes.take().unwrap_or_default();
                let current = self.wallet.as_ref().map(|d| d.wallet().identity());
                crate::wallet::state::info_json(&bytes, current.as_ref())
                    .map_err(|e| format!("{e}"))
            }
            c if c.starts_with("trezor") => self.trezor(c, text),
            _ => Err(format!("unknown call {call:?}")),
        };
        let pushed_open = matches!(call, "open" | "loadState") && self.wallet.is_some();
        self.reply(&id, r)?;
        if pushed_open {
            self.push_frame(true)?;
            self.push_status()?;
        } else if matches!(call, "pause" | "close") {
            self.push_status()?;
        }
        Ok(())
    }

    /// A call's `engine` argument: absent, the server's own engine.
    fn engine_arg(&self, args: &Value) -> Result<Engine, String> {
        match args.get("engine") {
            Value::Null => Ok(self.cfg.engine),
            v => v
                .str()
                .and_then(Engine::parse)
                .ok_or_else(|| String::from("engine: \"interp\" or \"jit\"")),
        }
    }

    /// `loadState`: continue the wallet from `bytes`, on `engine` if given
    /// (another engine than the wallet's re-opens its image on it first,
    /// and the new wallet replaces the open one only once the state loads).
    fn load_state(&mut self, bytes: &[u8], engine: Option<Engine>) -> Result<String, String> {
        let Some(mut used) = self.engine.filter(|_| self.wallet.is_some()) else {
            return Err(String::from(
                "no session: open the image the state was taken on first",
            ));
        };
        let mut fresh = None;
        if let Some(e) = engine.filter(|e| *e != used.asked) {
            let o = self
                .opened
                .as_ref()
                .ok_or("the open wallet cannot be re-opened on another engine")?;
            let (w, _, u) = self
                .flash
                .open_engine(&o.model, &o.image, o.boot.as_deref(), e)
                .map_err(|err| format!("re-opening on {}: {err}", e.name()))?;
            fresh = Some(Driver::new(w));
            used = u;
        }
        let d = match fresh.as_mut() {
            Some(d) => d,
            None => self.wallet.as_mut().ok_or("no session")?,
        };
        d.load_state(bytes).map_err(|e| format!("{e}"))?;
        self.virt = d.now_ns();
        if let Some(d) = fresh {
            self.wallet = Some(d);
            self.engine = Some(used);
            self.sent_gen = None;
        }
        self.status_virt = self.virt;
        self.wire_sent = 0;
        self.repace();
        let mut o = String::from("{\"loaded\":true");
        used.json_fields(&mut o);
        o.push('}');
        Ok(o)
    }

    /// Boot `img` (on its `boot`, if given) on its `model`, the cores on
    /// `engine`: `open`'s answer, `{"ok":true,...}` or `{"error":"..."}`.
    fn open(&mut self, img: Staged, engine: Engine) -> String {
        // The screen is the wallet's now: a run still going stops, and its
        // frames are dropped.
        if let Some(h) = self.run.take() {
            h.stop();
        }
        self.wallet = None;
        self.bridge = None;
        self.opened = None;
        let r = self
            .flash
            .open_engine(&img.model, &img.image, img.boot.as_deref(), engine);
        match r {
            Ok((w, used, eng)) => {
                self.wallet = Some(Driver::new(w));
                self.engine = Some(eng);
                self.opened = Some(img);
                self.wire_sent = 0;
                self.paused = false;
                self.virt = 0;
                self.status_virt = 0;
                self.sent_gen = None;
                self.repace();
                used.reply_with(eng)
            }
            Err(e) => {
                let mut o = String::from("{\"error\":");
                json::string(&mut o, &format!("{e}"));
                o.push('}');
                o
            }
        }
    }

    /// `firmwareList {model}`, `firmwareFetch {model, source, file,
    /// bootloader?}`: done on a thread of their own, answered as
    /// [`Event::Firmware`] when they finish.
    fn firmware(&mut self, call: &str, id: &Value, args: &Value) -> io::Result<()> {
        let Some(fw) = self.cfg.firmware.clone() else {
            return self.reply(
                id,
                Err("this server fetches no firmware; the page fetches it itself".into()),
            );
        };
        let name = args.get("model").str().unwrap_or("");
        let Some(model) = crate::catalog::model(name) else {
            return self.reply(id, Err(format!("{name}: unknown model")));
        };
        let job: Box<dyn FnOnce() -> FirmwareDone + Send> = if call == "firmwareList" {
            Box::new(move || (Ok(firmware::list_json(&*fw, model)), None))
        } else {
            let source = match args.get("source").num() {
                Some(n) if n >= 0.0 && (n as usize) < model.firmware.len() => n as usize,
                _ => return self.reply(id, Err("source: not one of the model's".into())),
            };
            let Some(file) = args.get("file").str().filter(|f| !f.is_empty()) else {
                return self.reply(id, Err("file: missing".into()));
            };
            let file = file.to_string();
            let boot = args.get("bootloader").truthy();
            Box::new(move || match fw.fetch(model, source, &file, boot) {
                Ok(f) => {
                    let reply = firmware::fetched_json(model, &f);
                    let staged = Staged {
                        model: model.id.into(),
                        image: f.bytes,
                        boot: f.boot.map(|(_, b)| b),
                    };
                    (Ok(reply), Some(staged))
                }
                Err(e) => (Err(e), None),
            })
        };
        let tx = self.tx.clone();
        let id = id.clone();
        std::thread::spawn(move || {
            let (reply, staged) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job))
                .unwrap_or_else(|_| (Err("the firmware fetch panicked".into()), None));
            let _ = tx.send(Event::Firmware { id, reply, staged });
        });
        Ok(())
    }

    /// `deriveBootloader {model, version, installer: n}`: the unpublished
    /// Trezor bootloader `version`, made from bytes the page fetched itself
    /// (the binary message before: the installing release's image, n bytes,
    /// then the bootloader it goes over, possibly none), on a thread of its
    /// own ([`crate::wallet::trezor::t3::derived_bootloader_named`], what the
    /// browser build's `wltemu_derive_bootloader` runs). Answered with
    /// [`Event::Derived`].
    fn derive_bootloader(&mut self, id: &Value, args: &Value) -> io::Result<()> {
        let mut installer = self.bytes.take().unwrap_or_default();
        let base = match args.get("installer").num() {
            Some(n) if n >= 0.0 && n as usize <= installer.len() => installer.split_off(n as usize),
            _ => return self.reply(id, Err("installer: not the length of what was sent".into())),
        };
        let model = args.get("model").str().unwrap_or("").to_string();
        let version = args.get("version").str().unwrap_or("").to_string();
        let tx = self.tx.clone();
        let id = id.clone();
        std::thread::spawn(move || {
            let reply = std::panic::catch_unwind(|| {
                crate::wallet::trezor::t3::derived_bootloader_named(
                    &model, &version, &installer, &base,
                )
            })
            .unwrap_or_else(|_| Err("making the bootloader panicked".into()));
            let _ = tx.send(Event::Derived { id, reply });
        });
        Ok(())
    }

    /// Whether a Trezor host session is attached to the wallet.
    fn trezor_session(&self) -> bool {
        self.wallet
            .as_ref()
            .is_some_and(|d| d.attachment::<trezor::Session>().is_some())
    }

    /// `trezorSchema`, `trezorStart`, `trezorStop`, `trezorSend`,
    /// `trezorHistory`: [`live::call`] on the wallet. The arguments are read
    /// again from the request's text with the library's JSON reader, the one
    /// the browser build's `wltemu_trezor` uses.
    fn trezor(&mut self, call: &str, text: &str) -> Result<String, String> {
        let name = match call {
            "trezorSchema" => "schema",
            "trezorStart" => "start",
            "trezorStop" => "stop",
            "trezorSend" => "send",
            "trezorHistory" => "history",
            _ => return Err(format!("unknown call {call:?}")),
        };
        if name == "start" && self.bridge.is_some() {
            return Err("a USB bridge holds the wallet's USB; close it first".into());
        }
        let req = json::parse(text.as_bytes())?;
        let r = live::call(self.wallet.as_mut(), name, req.get("args"));
        if name == "start" && r.is_ok() {
            // The answer holds the history so far; pushes go on from there.
            self.wire_sent = self
                .wallet
                .as_ref()
                .and_then(|d| d.attachment::<trezor::Session>())
                .map_or(0, |s| s.history.len());
        }
        r
    }

    /// Push the Trezor session's new history entries, if any:
    /// `{"push":"trezor","next":n,"entries":[...]}`.
    fn push_wire(&mut self) -> io::Result<()> {
        let Some(s) = self
            .wallet
            .as_ref()
            .and_then(|d| d.attachment::<trezor::Session>())
        else {
            return Ok(());
        };
        if s.history.len() <= self.wire_sent {
            return Ok(());
        }
        let mut o = format!(
            "{{\"push\":\"trezor\",\"next\":{},\"entries\":[",
            s.history.len()
        );
        for (i, l) in s.history.iter().enumerate().skip(self.wire_sent) {
            if i > self.wire_sent {
                o.push(',');
            }
            live::logged_json(&mut o, i, l);
        }
        o.push_str("]}");
        self.wire_sent = s.history.len();
        ws::write_text(&mut self.out, &o)
    }

    fn scenarios(&self) -> Result<std::sync::Arc<dyn run::Scenarios>, String> {
        self.cfg.scenarios.clone().ok_or_else(|| {
            String::from("this server offers no scenarios (wltemu serve --scenarios DIR)")
        })
    }

    /// `runScenario {path, image?, upload?, seed?, speed?, engine?}`: start a run. The
    /// interactive wallet, if any, is closed: the run owns the screen.
    fn run_scenario(&mut self, args: &Value) -> Result<String, String> {
        let lib = self.scenarios()?;
        if self.run.is_some() {
            return Err("a scenario is running; stop it first".into());
        }
        let path = args.get("path").str().unwrap_or("");
        if !run::safe_path(path) {
            return Err(format!("not a scenario path: {path:?}"));
        }
        let image = if args.get("upload").truthy() {
            Some(ImageChoice::Bytes(
                self.bytes.take().ok_or("upload: no image was sent")?,
            ))
        } else {
            match args.get("image").str().filter(|s| !s.is_empty()) {
                // Only published images: a path from the page could name any
                // file on this machine.
                Some(s) if s.starts_with("fw:") => Some(ImageChoice::Spec(s.into())),
                Some(s) => return Err(format!("image {s:?}: only fw:<version>, or an upload")),
                None => None,
            }
        };
        let seed = match args.get("seed") {
            Value::Null => None,
            v => Some(
                v.str()
                    .map(|s| s.trim().parse::<u64>())
                    .or_else(|| v.num().map(|n| Ok(n as u64)))
                    .and_then(Result::ok)
                    .ok_or("seed: a whole number")?,
            ),
        };
        let engine = match args.get("engine") {
            Value::Null => None,
            _ => Some(self.engine_arg(args)?),
        };
        let pace = run::Pace {
            factor: args.get("speed").num().unwrap_or(0.0).max(0.0),
        };
        self.wallet = None;
        self.bridge = None;
        self.opened = None;
        self.virt = 0;
        // The run's first frame goes whole.
        self.sent.clear();
        let req = RunRequest {
            path: path.into(),
            image,
            seed,
            engine,
            out_dir: Default::default(),
        };
        let h = run::start(lib, req, &self.cfg.runs_dir, pace, self.tx.clone());
        let id = h.id;
        self.run = Some(h);
        Ok(format!("{{\"run\":{id}}}"))
    }

    fn run_msg(&mut self, m: RunMsg) -> io::Result<()> {
        match m {
            RunMsg::Text(t) => ws::write_text(&mut self.out, &t),
            RunMsg::Done(t) => {
                let tag = self.run.as_ref().map(|h| format!("\"run\":{},", h.id));
                if tag.is_some_and(|tag| t.contains(&tag)) {
                    self.run = None;
                }
                ws::write_text(&mut self.out, &t)
            }
            RunMsg::Frame {
                width,
                height,
                generation,
                rgba,
            } => {
                if self.run.is_none() || self.wallet.is_some() {
                    return Ok(()); // a run let go of: the screen is not its
                }
                let f = Frame {
                    width,
                    height,
                    rgba: &rgba,
                    generation,
                };
                self.send_frame(&f, false)
            }
        }
    }

    fn reply(&mut self, id: &Value, r: Result<String, String>) -> io::Result<()> {
        let Some(id) = id.num() else {
            return Ok(()); // fire-and-forget
        };
        let mut o = format!("{{\"id\":{id}");
        match r {
            Ok(v) => {
                o.push_str(",\"ok\":");
                o.push_str(&v);
            }
            Err(e) => {
                o.push_str(",\"error\":");
                json::string(&mut o, &e);
            }
        }
        o.push('}');
        ws::write_text(&mut self.out, &o)
    }
}

/// The page's input object, as in `WasmBackend.input`.
fn input(a: &Value) -> Option<InputEvent> {
    let down = a.get("down").truthy();
    let n = |k| a.get(k).num().map(|v| v as u32);
    Some(match a.get("kind").str()? {
        "button" => InputEvent::Button {
            index: n("index")? as u8,
            down,
        },
        "key" => InputEvent::Key {
            code: n("code")?,
            down,
        },
        "touch" => InputEvent::Touch {
            x: n("x")? as u16,
            y: n("y")? as u16,
            down,
        },
        _ => return None,
    })
}

/// The smallest rectangle `(x, y, w, h)` holding every pixel that differs
/// between two RGBA frames of `w`x`h`, or `None` when they are equal.
fn dirty(old: &[u8], new: &[u8], w: usize, h: usize) -> Option<(usize, usize, usize, usize)> {
    let row = |y: usize| y * w * 4..(y + 1) * w * 4;
    let y0 = (0..h).find(|&y| old[row(y)] != new[row(y)])?;
    let y1 = (y0..h).rev().find(|&y| old[row(y)] != new[row(y)])?;
    let (mut x0, mut x1) = (w, 0);
    for y in y0..=y1 {
        let (o, n) = (&old[row(y)], &new[row(y)]);
        if let Some(a) = (0..w).find(|&x| o[x * 4..x * 4 + 4] != n[x * 4..x * 4 + 4]) {
            let b = (a..w)
                .rev()
                .find(|&x| o[x * 4..x * 4 + 4] != n[x * 4..x * 4 + 4])?;
            x0 = x0.min(a);
            x1 = x1.max(b);
        }
    }
    Some((x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

#[cfg(test)]
mod tests {
    #[test]
    fn dirty_rectangle() {
        let (w, h) = (8, 6);
        let a = vec![0u8; w * h * 4];
        let mut b = a.clone();
        assert_eq!(super::dirty(&a, &b, w, h), None);
        b[(2 * w + 5) * 4 + 1] = 9;
        b[(4 * w + 3) * 4] = 9;
        assert_eq!(super::dirty(&a, &b, w, h), Some((3, 2, 3, 3)));
    }
}
