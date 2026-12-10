//! The automation driver: a Rust API over [`Wallet`] for scripts and tests.
//!
//! Everything here goes through the `Wallet` trait and nothing more specific
//! (CLAUDE.md, "one code path"), so it drives every board the same way: a
//! Coldcard keypad, a Trezor's two buttons, a touch screen. Time is the
//! wallet's virtual time; nothing here reads a clock, so a run is a pure
//! function of the wallet, its image and the calls made.
//!
//! ```no_run
//! # fn demo(image: &[u8]) -> Result<(), wltemu::drive::DriveError> {
//! use wltemu::drive::{Driver, Predicate, ms};
//! let mut d = Driver::new(wltemu::wallet::open("coldcard-mk3", image)?);
//! d.wait_until(&Predicate::Lit, ms(30_000))?;
//! d.press("ok")?;
//! d.expect(&Predicate::Changed)?;
//! # Ok(()) }
//! ```
//!
//! On top: [`script`], the line-based scenario format; [`glyph`], reading
//! text off the screen with templates learned from emulator renders;
//! [`png`], screenshots; [`report`], JSON / JUnit / contact sheets for the
//! matrix runner. `docs/automation.md` is the user guide.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use crate::catalog::Input;
use crate::wallet::{EntropyCount, Frame, InputEvent, Wallet};

#[cfg(feature = "btc")]
pub mod bitbox;
#[cfg(feature = "btc")]
pub mod btc;
pub mod catcard;
#[cfg(feature = "btc")]
pub mod ckcc;
pub mod glyph;
pub mod keepkey;
pub mod library;
pub mod png;
pub mod proto;
pub mod qr;
pub mod report;
#[cfg(feature = "std")]
pub mod runner;
pub mod script;
pub mod trezor;

use glyph::{Bitmap, Font};

/// Nanoseconds in `n` milliseconds.
pub const fn ms(n: u64) -> u64 {
    n * 1_000_000
}

/// The longest [`Driver::key_settle_ns`] waits for the screen after a key.
pub const KEY_SETTLE_LIMIT_NS: u64 = ms(5_000);

/// What went wrong while driving.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveError {
    /// The wallet (the emulator under it) failed.
    Wallet(crate::Error),
    /// The model has no key with this label.
    UnknownKey(String),
    /// The model has no input that can type this character.
    CannotType(char),
    /// A screen condition did not hold within its time.
    Timeout {
        /// The condition, as written.
        what: String,
        /// Virtual time waited, in nanoseconds.
        waited_ns: u64,
        /// What the screen showed at the end (hash, text if a font is set).
        seen: String,
    },
    /// A condition did not hold.
    Failed {
        /// The condition, as written.
        what: String,
        /// What was seen instead.
        seen: String,
    },
    /// A text condition was used with no glyph font loaded.
    NoFont,
    /// Something this wallet or driver cannot do (yet).
    Unsupported(String),
    /// A host-side step failed: a host command, a bridge, a file.
    Host(String),
    /// The run was stopped from outside: a [`Watch`] asked for it (a front
    /// end's stop button).
    Stopped(String),
}

impl fmt::Display for DriveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DriveError::Wallet(e) => write!(f, "{e}"),
            DriveError::UnknownKey(k) => write!(f, "this model has no key {k:?}"),
            DriveError::CannotType(c) => write!(f, "this model has no key that types {c:?}"),
            DriveError::Timeout {
                what,
                waited_ns,
                seen,
            } => write!(
                f,
                "timed out after {} ms waiting for {what}; screen: {seen}",
                waited_ns / 1_000_000
            ),
            DriveError::Failed { what, seen } => write!(f, "expected {what}; screen: {seen}"),
            DriveError::NoFont => f.write_str("text matching needs a glyph font (`font <file>`)"),
            DriveError::Unsupported(w) => write!(f, "unsupported: {w}"),
            DriveError::Host(w) => write!(f, "host: {w}"),
            DriveError::Stopped(w) => write!(f, "stopped: {w}"),
        }
    }
}

impl core::error::Error for DriveError {}

impl From<crate::Error> for DriveError {
    fn from(e: crate::Error) -> Self {
        DriveError::Wallet(e)
    }
}

/// A rectangle of the screen, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    /// Left.
    pub x: u16,
    /// Top.
    pub y: u16,
    /// Width.
    pub w: u16,
    /// Height.
    pub h: u16,
}

/// A condition on the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Predicate {
    /// The whole frame hashes to this ([`frame_hash`]).
    Hash(u64),
    /// A region hashes to this.
    RegionHash(Rect, u64),
    /// A region's mean colour ([`region_mean`]) is within the tolerance of
    /// this RGB, on every channel: a picture (a wallpaper, a photo)
    /// checked against its source's colours, which a decoder or a pixel
    /// format may round differently but not lose.
    RegionColour(Rect, [u8; 3], u8),
    /// The frame differs from the one at the last [`Driver::mark`].
    Changed,
    /// A region differs from what it was at the last mark.
    RegionChanged(Rect),
    /// Some pixel differs from the background (the screen shows anything).
    Lit,
    /// Text read with the loaded font contains this (see
    /// [`text_matches`]).
    Text(String),
    /// Text inside a region contains this.
    RegionText(Rect, String),
    /// The opposite.
    Not(Box<Predicate>),
}

impl fmt::Display for Predicate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let r = |r: &Rect| format!("region {} {} {} {}", r.x, r.y, r.w, r.h);
        match self {
            Predicate::Hash(h) => write!(f, "screen == {h:016x}"),
            Predicate::RegionHash(rc, h) => write!(f, "{} == {h:016x}", r(rc)),
            Predicate::RegionColour(rc, [cr, cg, cb], t) => {
                write!(f, "{} colour {cr:02x}{cg:02x}{cb:02x} {t}", r(rc))
            }
            Predicate::Changed => f.write_str("screen changed"),
            Predicate::RegionChanged(rc) => write!(f, "{} changed", r(rc)),
            Predicate::Lit => f.write_str("screen lit"),
            Predicate::Text(t) => write!(f, "screen ~ {t:?}"),
            Predicate::RegionText(rc, t) => write!(f, "{} ~ {t:?}", r(rc)),
            Predicate::Not(p) => write!(f, "not {p}"),
        }
    }
}

/// FNV-1a (64-bit) over the frame's size and pixels. A fingerprint for
/// equality checks, not a cryptographic hash.
pub fn frame_hash(f: &Frame<'_>) -> u64 {
    region_hash(
        f,
        Rect {
            x: 0,
            y: 0,
            w: f.width,
            h: f.height,
        },
    )
}

/// FNV-1a (64-bit) over a region's size and pixels (clipped to the frame).
pub fn region_hash(f: &Frame<'_>, r: Rect) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |b: u8| {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for b in r.w.to_le_bytes().into_iter().chain(r.h.to_le_bytes()) {
        eat(b);
    }
    let (fw, fh) = (usize::from(f.width), usize::from(f.height));
    for y in usize::from(r.y)..(usize::from(r.y) + usize::from(r.h)).min(fh) {
        for x in usize::from(r.x)..(usize::from(r.x) + usize::from(r.w)).min(fw) {
            let i = (y * fw + x) * 4;
            for &b in f.rgba.get(i..i + 3).unwrap_or(&[0; 3]) {
                eat(b);
            }
        }
    }
    h
}

/// The mean colour of a region (clipped to the frame), each channel
/// rounded; black for a region wholly outside it.
pub fn region_mean(f: &Frame<'_>, r: Rect) -> [u8; 3] {
    let (fw, fh) = (usize::from(f.width), usize::from(f.height));
    let mut sum = [0u64; 3];
    let mut n = 0u64;
    for y in usize::from(r.y)..(usize::from(r.y) + usize::from(r.h)).min(fh) {
        for x in usize::from(r.x)..(usize::from(r.x) + usize::from(r.w)).min(fw) {
            let i = (y * fw + x) * 4;
            if let Some(px) = f.rgba.get(i..i + 3) {
                for (s, &b) in sum.iter_mut().zip(px) {
                    *s += u64::from(b);
                }
                n += 1;
            }
        }
    }
    sum.map(|s| ((s + n / 2) / n.max(1)) as u8)
}

/// Whether text read off the screen contains `needle`: on one line as
/// read, or, failing that, anywhere in the screen's text with all whitespace
/// removed (so a phrase broken over two lines, or a space width the font got
/// wrong, still matches). A `?` in `needle` also matches a glyph the font
/// cannot read.
pub fn text_matches(lines: &[String], needle: &str) -> bool {
    // A `?` in the needle matches a `?` the font knows or a glyph it cannot
    // read ([`glyph::UNKNOWN`]): a font without a `?` still meets "Proceed?".
    let lines: Vec<String> = lines
        .iter()
        .map(|l| l.replace(glyph::UNKNOWN, "?"))
        .collect();
    if lines.iter().any(|l| l.contains(needle)) {
        return true;
    }
    let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
    let all: String = lines.iter().map(|l| squash(l)).collect();
    all.contains(&squash(needle))
}

/// Something that runs beside the wallet and has to be serviced as virtual
/// time passes: a USB bridge to host software ([`crate::bridge`] in the
/// CLI), a recorder. [`Driver::run`] calls every attachment's
/// [`Attachment::pump`] after each [`Driver::pump_ns`] of virtual time.
pub trait Attachment: Send + fmt::Debug {
    /// Do whatever is due. Must not block.
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String>;
    /// One line for logs.
    fn describe(&self) -> String;
    /// Where host software reaches it (`udp:127.0.0.1:21324`), if anywhere.
    /// A scenario's `bridge` step puts it in the `BRIDGE` variable.
    fn endpoint(&self) -> Option<String> {
        None
    }
    /// Itself, for a step that needs this attachment's own interface (the
    /// [`trezor::Session`] a scenario's `trezor` steps talk to).
    fn as_any(&mut self) -> Option<&mut dyn core::any::Any> {
        None
    }
    /// Itself, read-only (conditions on an attachment's state).
    fn as_any_ref(&self) -> Option<&dyn core::any::Any> {
        None
    }
}

/// Watches the wallet as virtual time passes, without touching it: a front
/// end showing the screen live, a stop button. [`Driver::run`] calls
/// [`Watch::tick`] after every [`Driver::watch_ns`] of virtual time (or every
/// [`Driver::pump_ns`] when attachments set the pace) while one is set.
///
/// A watch only observes: the wallet it is handed is shared, and slicing
/// [`Wallet::run_for`] finer does not change what the machine does (rsemu's
/// scheduler is the clock), so a watched run is the same run.
pub trait Watch: Send + fmt::Debug {
    /// `now_ns` of virtual time has passed. An error stops the run: the
    /// step under way fails with [`DriveError::Stopped`] and the message.
    fn tick(&mut self, wallet: &dyn Wallet, now_ns: u64) -> Result<(), String>;
    /// A message went to or came from the device on a [`trezor::Session`]
    /// (or a `ckcc::Session`, with the `btc` feature)
    /// attached to the driver, in the order they happened (delivered by
    /// [`Driver::flush_wire`]: after every slice of [`Driver::run`], and
    /// after every scenario step).
    fn wire(&mut self, entry: &trezor::Logged) {
        let _ = entry;
    }
}

/// Drives one wallet.
#[derive(Debug)]
pub struct Driver {
    wallet: Box<dyn Wallet>,
    now_ns: u64,
    /// How long a key stays down in [`Driver::press`], and the pause after.
    pub key_down_ns: u64,
    /// The pause after a key is released.
    pub key_gap_ns: u64,
    /// After that pause, when not zero: run until the screen has stayed
    /// unchanged this long, at most [`KEY_SETTLE_LIMIT_NS`]
    /// ([`crate::wallet::KeyTiming::settle_ns`]).
    pub key_settle_ns: u64,
    /// The slice [`Driver::wait_until`] advances by between checks.
    pub poll_ns: u64,
    /// The slice [`Driver::run`] advances by between pumps of the
    /// attachments (1 ms: a USB full-speed frame).
    pub pump_ns: u64,
    /// The slice [`Driver::run`] advances by between calls to the
    /// [`Watch`] (10 ms), when one is set and no attachment needs less.
    pub watch_ns: u64,
    attachments: Vec<Box<dyn Attachment>>,
    watch: Option<Box<dyn Watch>>,
    font: Option<Font>,
    /// Every glyph a font read has met since recording started, with what
    /// the font read it as ([`Driver::record_reads`]); `None`: not recording.
    reads: core::cell::RefCell<Option<GlyphReads>>,
    mark_rgba: Vec<u8>,
    entropy_mark: Vec<EntropyCount>,
}

/// Glyphs read off the screen, by [`glyph::GlyphBox::key`], with what the
/// font read each as (`None`: unknown, [`glyph::UNKNOWN`]).
pub type GlyphReads = alloc::collections::BTreeMap<Vec<u8>, Option<String>>;

impl Driver {
    /// Take over a wallet. Its screen now is the first mark.
    pub fn new(wallet: Box<dyn Wallet>) -> Driver {
        let n = wallet.entropy().len();
        let keys = wallet.key_timing();
        let mut d = Driver {
            wallet,
            now_ns: 0,
            key_down_ns: keys.down_ns,
            key_gap_ns: keys.gap_ns,
            key_settle_ns: keys.settle_ns,
            poll_ns: ms(10),
            pump_ns: ms(1),
            watch_ns: ms(10),
            attachments: Vec::new(),
            watch: None,
            font: None,
            reads: core::cell::RefCell::new(None),
            mark_rgba: Vec::new(),
            entropy_mark: alloc::vec![EntropyCount::default(); n],
        };
        d.mark();
        d
    }

    /// The wallet.
    pub fn wallet(&self) -> &dyn Wallet {
        self.wallet.as_ref()
    }

    /// The wallet, mutably (for what the driver does not wrap, such as USB).
    pub fn wallet_mut(&mut self) -> &mut dyn Wallet {
        self.wallet.as_mut()
    }

    /// Give the wallet back.
    pub fn into_wallet(self) -> Box<dyn Wallet> {
        self.wallet
    }

    /// Virtual time since the driver took over, in nanoseconds.
    pub fn now_ns(&self) -> u64 {
        self.now_ns
    }

    /// A save state of the wallet ([`Wallet::save_state`]) with the
    /// driver's own section: its virtual clock ([`Driver::now_ns`]).
    pub fn save_state(&self) -> Result<Vec<u8>, DriveError> {
        self.save_state_with(&[])
    }

    /// [`Driver::save_state`] with the caller's own sections added (a
    /// scenario's run state: `drive::script`).
    pub fn save_state_with(&self, extra: &[(&str, &[u8])]) -> Result<Vec<u8>, DriveError> {
        let mut w = crate::wallet::state::Writer::new();
        w.u64(self.now_ns);
        let d = w.into_vec();
        let mut sections: Vec<(&str, &[u8])> = alloc::vec![("driver", &d[..])];
        sections.extend_from_slice(extra);
        Ok(crate::wallet::state::save(self.wallet.as_ref(), &sections)?)
    }

    /// Continue from a save state ([`Wallet::load_state`]): the wallet as it
    /// was, and the virtual clock as it was when the state carries the
    /// driver's section (one saved from a bare wallet leaves the clock
    /// where it is). A state of another model, image or version is refused
    /// and nothing changes.
    ///
    /// What the driver holds beside the wallet is not in a state. A
    /// [`trezor::Session`] attached to the driver is stopped, because its
    /// half of the conversation belongs to the run being replaced (start a
    /// new one); other attachments (a USB bridge) stay, and host software on
    /// the far side sees the device as it was at the save. The screen mark
    /// is the restored screen; the entropy counters go on counting.
    pub fn load_state(&mut self, bytes: &[u8]) -> Result<(), DriveError> {
        self.load_state_file(bytes).map(|_| ())
    }

    /// [`Driver::load_state`], returning the file for the caller's own
    /// sections.
    pub fn load_state_file(
        &mut self,
        bytes: &[u8],
    ) -> Result<crate::wallet::state::StateFile, DriveError> {
        let f = crate::wallet::state::load(self.wallet.as_mut(), bytes)?;
        if let Some(d) = f.section("driver") {
            let mut r = crate::wallet::state::Reader::new(d);
            self.now_ns = r.u64()?;
        }
        self.detach::<trezor::Session>();
        self.mark();
        Ok(f)
    }

    /// The screen [`Driver::mark`] remembered (RGBA; empty before the
    /// first mark).
    pub fn marked_screen(&self) -> &[u8] {
        &self.mark_rgba
    }

    /// Remember `rgba` as the marked screen (a run state carries it, so
    /// `screen changed` means after a resume what it meant before).
    pub fn set_marked_screen(&mut self, rgba: Vec<u8>) {
        self.mark_rgba = rgba;
    }

    /// Use this font for text conditions.
    pub fn set_font(&mut self, font: Option<Font>) {
        self.font = font;
    }

    /// The font in use.
    pub fn font(&self) -> Option<&Font> {
        self.font.as_ref()
    }

    /// The text on `bm` (a frame, or part of one), line by line, with the
    /// loaded font; while recording ([`Driver::record_reads`]), every glyph
    /// met is kept with what it read as.
    pub fn read(&self, bm: &Bitmap) -> Result<Vec<String>, DriveError> {
        let font = self.font.as_ref().ok_or(DriveError::NoFont)?;
        let mut reads = self.reads.borrow_mut();
        Ok(match reads.as_mut() {
            None => font.read(bm),
            Some(r) => font.read_seen(bm, &mut |g, t| {
                r.entry(g.key()).or_insert_with(|| t.map(String::from));
            }),
        })
    }

    /// Start keeping every glyph [`Driver::read`] meets, from `reads` (what
    /// an earlier part of the run met), or stop (`None`). A prefix state
    /// keeps them, so a run with another font resumes from it only when
    /// that font reads them all alike (`drive::script`, "Prefix states").
    pub fn record_reads(&mut self, reads: Option<GlyphReads>) {
        *self.reads.get_mut() = reads;
    }

    /// The glyphs met since recording started ([`Driver::record_reads`]).
    pub fn glyph_reads(&self) -> Option<GlyphReads> {
        self.reads.borrow().clone()
    }

    /// How many of `reads` the loaded font reads otherwise than they were
    /// read (each glyph again, as [`Driver::read`] would), and the first
    /// such glyph's two readings; `(0, None)` when it reads them all alike.
    pub fn reads_differ(&self, reads: &GlyphReads) -> (usize, Option<(String, String)>) {
        let mut n = 0;
        let mut first = None;
        let show = |t: &Option<String>| t.clone().unwrap_or_else(|| glyph::UNKNOWN.into());
        for (k, was) in reads {
            let now = match (glyph::GlyphBox::from_key(k), &self.font) {
                (Some(g), Some(f)) => f.read_glyph(&g),
                _ => None,
            };
            if &now != was || self.font.is_none() {
                n += 1;
                first.get_or_insert_with(|| (show(was), show(&now)));
            }
        }
        (n, first)
    }

    /// Advance virtual time (in [`Driver::pump_ns`] slices, pumping the
    /// attachments after each, when there are any).
    pub fn run(&mut self, ns: u64) -> Result<(), DriveError> {
        if self.attachments.is_empty() && self.watch.is_none() {
            self.wallet.run_for(ns)?;
            self.now_ns += ns;
            return Ok(());
        }
        let slice = if self.attachments.is_empty() {
            self.watch_ns
        } else {
            self.pump_ns
        };
        let mut left = ns;
        while left > 0 {
            let step = left.min(slice.max(1));
            self.wallet.run_for(step)?;
            self.now_ns += step;
            left -= step;
            for a in &mut self.attachments {
                a.pump(self.wallet.as_mut()).map_err(DriveError::Host)?;
            }
            self.flush_wire();
            if let Some(w) = self.watch.as_mut() {
                w.tick(self.wallet.as_ref(), self.now_ns)
                    .map_err(DriveError::Stopped)?;
            }
        }
        Ok(())
    }

    /// Have `w` watch the run from now on (`None`: stop watching). Returns
    /// the one it replaces.
    pub fn set_watch(&mut self, w: Option<Box<dyn Watch>>) -> Option<Box<dyn Watch>> {
        core::mem::replace(&mut self.watch, w)
    }

    /// Service `a` from now on, as virtual time passes.
    pub fn attach(&mut self, a: Box<dyn Attachment>) {
        self.attachments.push(a);
    }

    /// Stop servicing the first attachment of type `T`; whether there was
    /// one.
    pub fn detach<T: 'static>(&mut self) -> bool {
        let at = self
            .attachments
            .iter()
            .position(|a| a.as_any_ref().is_some_and(|x| x.is::<T>()));
        at.map(|i| self.attachments.remove(i)).is_some()
    }

    /// Hand the [`Watch`] every [`trezor::Session`] message it has not seen
    /// yet ([`Watch::wire`]). Nothing happens without a watch.
    pub fn flush_wire(&mut self) {
        let Some(w) = self.watch.as_mut() else {
            return;
        };
        for a in &mut self.attachments {
            if let Some(s) = a.as_any().and_then(|x| x.downcast_mut::<trezor::Session>()) {
                for l in s.take_new() {
                    w.wire(l);
                }
            }
            #[cfg(feature = "btc")]
            if let Some(s) = a.as_any().and_then(|x| x.downcast_mut::<ckcc::Session>()) {
                for l in s.take_new() {
                    w.wire(l);
                }
            }
        }
    }

    /// The first attachment of type `T`, read-only.
    pub fn attachment<T: 'static>(&self) -> Option<&T> {
        self.attachments
            .iter()
            .find_map(|a| a.as_any_ref().and_then(|x| x.downcast_ref::<T>()))
    }

    /// The first attachment of type `T`.
    pub fn attachment_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.attachments
            .iter_mut()
            .find_map(|a| a.as_any().and_then(|x| x.downcast_mut::<T>()))
    }

    /// The attachments, described.
    pub fn attachments(&self) -> Vec<String> {
        self.attachments.iter().map(|a| a.describe()).collect()
    }

    /// The current frame.
    pub fn frame(&self) -> Frame<'_> {
        self.wallet.frame()
    }

    /// [`frame_hash`] of the current frame.
    pub fn frame_hash(&self) -> u64 {
        frame_hash(&self.wallet.frame())
    }

    /// [`region_hash`] of a region of the current frame.
    pub fn region_hash(&self, r: Rect) -> u64 {
        region_hash(&self.wallet.frame(), r)
    }

    /// The current frame as a PNG file.
    pub fn png(&self) -> Vec<u8> {
        let f = self.wallet.frame();
        png::encode(u32::from(f.width), u32::from(f.height), f.rgba)
    }

    /// The current frame as a binary picture.
    pub fn bitmap(&self) -> Bitmap {
        let f = self.wallet.frame();
        Bitmap::from_rgba(usize::from(f.width), usize::from(f.height), f.rgba)
    }

    /// A region of the current frame as a binary picture, binarised
    /// against the region's own background ([`Bitmap::from_rgba_region`]).
    pub fn bitmap_in(&self, r: Rect) -> Bitmap {
        let f = self.wallet.frame();
        Bitmap::from_rgba_region(
            usize::from(f.width),
            usize::from(f.height),
            f.rgba,
            usize::from(r.x),
            usize::from(r.y),
            usize::from(r.w),
            usize::from(r.h),
        )
    }

    /// The text on the screen, line by line, with the loaded font.
    pub fn text(&self) -> Result<Vec<String>, DriveError> {
        self.read(&self.bitmap())
    }

    /// Remember the current screen (for `changed`) and entropy counters (for
    /// [`Driver::entropy_since_mark`]). Every input call marks first.
    pub fn mark(&mut self) {
        self.mark_rgba.clear();
        self.mark_rgba.extend_from_slice(self.wallet.frame().rgba);
    }

    /// Remember the entropy counters now.
    pub fn mark_entropy(&mut self) {
        self.entropy_mark = self.wallet.entropy();
    }

    /// Entropy counters, per [`crate::catalog::Model::entropy_sources`].
    pub fn entropy(&self) -> Vec<EntropyCount> {
        self.wallet.entropy()
    }

    /// Entropy drawn since [`Driver::mark_entropy`] (or the start).
    pub fn entropy_since_mark(&self) -> Vec<EntropyCount> {
        self.wallet
            .entropy()
            .iter()
            .zip(
                self.entropy_mark
                    .iter()
                    .chain(core::iter::repeat(&EntropyCount::default())),
            )
            .map(|(n, m)| EntropyCount {
                draws: n.draws - m.draws,
                delivered: n.delivered - m.delivered,
                internal: n.internal - m.internal,
            })
            .collect()
    }

    /// The index of a key by its label (case-insensitive), across the
    /// model's buttons and keypads.
    pub fn key_index(&self, label: &str) -> Option<u8> {
        let mut i = 0usize;
        for inp in self.wallet.model().input {
            if let Input::Buttons(l) | Input::Keypad(l) = inp {
                for k in l.iter() {
                    if k.eq_ignore_ascii_case(label) {
                        return u8::try_from(i).ok();
                    }
                    i += 1;
                }
            }
        }
        None
    }

    fn button(&mut self, label: &str, down: bool) -> Result<(), DriveError> {
        if let Some(index) = self.key_index(label) {
            self.wallet.input(InputEvent::Button { index, down });
            return Ok(());
        }
        let code = self
            .keyboard_key(label)
            .ok_or_else(|| DriveError::UnknownKey(label.into()))?;
        self.wallet.input(InputEvent::Key { code, down });
        Ok(())
    }

    /// On a model with a keyboard, the [`crate::wallet::keys`] code of a
    /// named key (`enter`, `cancel`, the arrows, ...) or of a one-character
    /// label.
    fn keyboard_key(&self, label: &str) -> Option<u32> {
        use crate::wallet::keys;
        if !self
            .wallet
            .model()
            .input
            .iter()
            .any(|i| matches!(i, Input::Keyboard))
        {
            return None;
        }
        let mut chars = label.chars();
        if let (Some(c), None) = (chars.next(), chars.next()) {
            return Some(c as u32);
        }
        Some(match label.to_ascii_lowercase().as_str() {
            "up" => keys::UP,
            "down" => keys::DOWN,
            "left" => keys::LEFT,
            "right" => keys::RIGHT,
            "enter" => keys::ENTER,
            "cancel" => keys::CANCEL,
            "backspace" | "delete" => keys::BACKSPACE,
            "tab" => keys::TAB,
            "shift" => keys::SHIFT,
            "sym" | "symbol" => keys::SYM,
            "power" => keys::POWER,
            "qr" => keys::QR,
            "nfc" => keys::NFC,
            "lamp" => keys::LAMP,
            "space" => keys::SPACE,
            _ => return None,
        })
    }

    /// Put a key down (and keep it down).
    pub fn hold(&mut self, label: &str) -> Result<(), DriveError> {
        self.mark();
        self.button(label, true)
    }

    /// Let a key up.
    pub fn release(&mut self, label: &str) -> Result<(), DriveError> {
        self.button(label, false)
    }

    /// Press and release a key: down for [`Driver::key_down_ns`], then a
    /// pause of [`Driver::key_gap_ns`].
    pub fn press(&mut self, label: &str) -> Result<(), DriveError> {
        self.hold(label)?;
        self.run(self.key_down_ns)?;
        self.release(label)?;
        self.run(self.key_gap_ns)?;
        self.key_settle()
    }

    /// After a key: wait for the screen to settle, when
    /// [`Driver::key_settle_ns`] asks for it. A screen that is still moving
    /// at [`KEY_SETTLE_LIMIT_NS`] (an animation) is not an error: the next
    /// step goes ahead.
    fn key_settle(&mut self) -> Result<(), DriveError> {
        if self.key_settle_ns == 0 {
            return Ok(());
        }
        match self.settle(self.key_settle_ns, KEY_SETTLE_LIMIT_NS) {
            Ok(_) | Err(DriveError::Timeout { .. }) => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Tap the touch panel at (x, y).
    pub fn touch(&mut self, x: u16, y: u16) -> Result<(), DriveError> {
        if !self
            .wallet
            .model()
            .input
            .iter()
            .any(|i| matches!(i, Input::Touch(_)))
        {
            return Err(DriveError::Unsupported(
                "this model has no touch panel".into(),
            ));
        }
        self.mark();
        self.wallet.input(InputEvent::Touch { x, y, down: true });
        self.run(self.key_down_ns)?;
        self.wallet.input(InputEvent::Touch { x, y, down: false });
        self.run(self.key_gap_ns)
    }

    /// Put a finger down at (x, y) and leave it there (`down`), or lift it:
    /// a contact held while other steps run. No time passes.
    pub fn touch_contact(&mut self, x: u16, y: u16, down: bool) -> Result<(), DriveError> {
        if !self
            .wallet
            .model()
            .input
            .iter()
            .any(|i| matches!(i, Input::Touch(_)))
        {
            return Err(DriveError::Unsupported(
                "this model has no touch panel".into(),
            ));
        }
        self.mark();
        self.wallet.input(InputEvent::Touch { x, y, down });
        Ok(())
    }

    /// Drag a finger from (x0, y0) to (x1, y1) over `ns` of virtual time, in
    /// 16 steps (a touch controller reports every few milliseconds), then
    /// lift it: a swipe.
    pub fn swipe(&mut self, x0: u16, y0: u16, x1: u16, y1: u16, ns: u64) -> Result<(), DriveError> {
        if !self
            .wallet
            .model()
            .input
            .iter()
            .any(|i| matches!(i, Input::Touch(_)))
        {
            return Err(DriveError::Unsupported(
                "this model has no touch panel".into(),
            ));
        }
        self.mark();
        const STEPS: i32 = 16;
        let lerp = |a: u16, b: u16, k: i32| {
            (i32::from(a) + (i32::from(b) - i32::from(a)) * k / STEPS) as u16
        };
        for k in 0..=STEPS {
            let (x, y) = (lerp(x0, x1, k), lerp(y0, y1, k));
            self.wallet.input(InputEvent::Touch { x, y, down: true });
            self.run(ns / STEPS as u64)?;
        }
        self.wallet.input(InputEvent::Touch {
            x: x1,
            y: y1,
            down: false,
        });
        self.run(self.key_gap_ns)
    }

    /// Type text: each character is a key whose label is that character
    /// (a keypad digit), or a keyboard key on a model with a keyboard.
    pub fn type_text(&mut self, text: &str) -> Result<(), DriveError> {
        let keyboard = self
            .wallet
            .model()
            .input
            .iter()
            .any(|i| matches!(i, Input::Keyboard));
        for c in text.chars() {
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            if self.key_index(s).is_some() {
                self.press(s)?;
            } else if keyboard {
                self.mark();
                let code = c as u32;
                self.wallet.input(InputEvent::Key { code, down: true });
                self.run(self.key_down_ns)?;
                self.wallet.input(InputEvent::Key { code, down: false });
                self.run(self.key_gap_ns)?;
                self.key_settle()?;
            } else {
                return Err(DriveError::CannotType(c));
            }
        }
        Ok(())
    }

    fn mark_frame(&self) -> Frame<'_> {
        let f = self.wallet.frame();
        Frame {
            rgba: if self.mark_rgba.len() == f.rgba.len() {
                &self.mark_rgba
            } else {
                &[]
            },
            ..f
        }
    }

    /// Whether `p` holds now.
    pub fn check(&self, p: &Predicate) -> Result<bool, DriveError> {
        let f = self.wallet.frame();
        Ok(match p {
            Predicate::Hash(h) => frame_hash(&f) == *h,
            Predicate::RegionHash(r, h) => region_hash(&f, *r) == *h,
            Predicate::RegionColour(r, want, t) => region_mean(&f, *r)
                .iter()
                .zip(want)
                .all(|(&a, &b)| a.abs_diff(b) <= *t),
            Predicate::Changed => f.rgba != self.mark_frame().rgba,
            Predicate::RegionChanged(r) => {
                region_hash(&f, *r) != region_hash(&self.mark_frame(), *r)
            }
            Predicate::Lit => self.bitmap().ink.iter().any(|&b| b),
            Predicate::Text(t) => text_matches(&self.text()?, t),
            Predicate::RegionText(r, t) => text_matches(&self.read(&self.bitmap_in(*r))?, t),
            Predicate::Not(p) => !self.check(p)?,
        })
    }

    /// A one-line description of the screen for error messages: its hash, and
    /// its text when a font is loaded.
    pub fn describe(&self) -> String {
        let mut s = format!("hash {:016x}", self.frame_hash());
        if let Ok(t) = self.text() {
            let t: Vec<&str> = t
                .iter()
                .map(String::as_str)
                .filter(|l| !l.is_empty())
                .collect();
            s += &format!(", text {:?}", t.join(" | "));
        }
        s
    }

    /// Fail unless `p` holds now.
    pub fn expect(&self, p: &Predicate) -> Result<(), DriveError> {
        if self.check(p)? {
            Ok(())
        } else {
            Err(DriveError::Failed {
                what: format!("{p}"),
                seen: self.describe(),
            })
        }
    }

    /// Run until the screen has not changed for `quiet_ns` (an animation
    /// has finished), for at most `timeout_ns`. Returns the time it took.
    pub fn settle(&mut self, quiet_ns: u64, timeout_ns: u64) -> Result<u64, DriveError> {
        let start = self.now_ns;
        let mut seen_gen = self.wallet.frame().generation;
        let mut rgba = self.wallet.frame().rgba.to_vec();
        let mut since = self.now_ns;
        loop {
            if self.now_ns - since >= quiet_ns {
                return Ok(self.now_ns - start);
            }
            if self.now_ns - start >= timeout_ns {
                return Err(DriveError::Timeout {
                    what: format!(
                        "the screen to stay unchanged for {} ms",
                        quiet_ns / 1_000_000
                    ),
                    waited_ns: self.now_ns - start,
                    seen: self.describe(),
                });
            }
            self.run(self.poll_ns.min(quiet_ns).max(1))?;
            let f = self.wallet.frame();
            if f.generation != seen_gen {
                seen_gen = f.generation;
                if f.rgba != rgba.as_slice() {
                    rgba.clear();
                    rgba.extend_from_slice(f.rgba);
                    since = self.now_ns;
                }
            }
        }
    }

    /// Run until `p` holds, checking every [`Driver::poll_ns`] (and only
    /// when the frame changed, for conditions on the frame alone), for at
    /// most `timeout_ns` of virtual time. Returns the time it took.
    pub fn wait_until(&mut self, p: &Predicate, timeout_ns: u64) -> Result<u64, DriveError> {
        let start = self.now_ns;
        let mut seen_gen = None;
        loop {
            let g = self.wallet.frame().generation;
            if seen_gen != Some(g) {
                seen_gen = Some(g);
                if self.check(p)? {
                    return Ok(self.now_ns - start);
                }
            }
            let waited = self.now_ns - start;
            if waited >= timeout_ns {
                return Err(DriveError::Timeout {
                    what: format!("{p}"),
                    waited_ns: waited,
                    seen: self.describe(),
                });
            }
            self.run(self.poll_ns.min(timeout_ns - waited))?;
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::catalog::{self, Model};

    /// A wallet that draws, in the toy font, the keys pressed so far.
    #[derive(Debug)]
    pub(crate) struct Fake {
        pub model: &'static Model,
        pub typed: String,
        pub rgba: Vec<u8>,
        pub generation: u64,
        pub t: u64,
        pub rng: u64,
        /// Draw "HI" this many ns after start.
        pub boot_ns: u64,
        /// Whether it says what it was built from and saves its state (a
        /// prefix state needs both).
        pub saves: bool,
    }

    impl Fake {
        pub(crate) fn new() -> Fake {
            Fake {
                model: catalog::model("coldcard-mk3").unwrap(),
                typed: String::new(),
                rgba: alloc::vec![0; 128 * 64 * 4],
                generation: 0,
                t: 0,
                rng: 0,
                boot_ns: ms(500),
                saves: false,
            }
        }
        fn redraw(&mut self) {
            let mut text = String::new();
            if self.t >= self.boot_ns {
                text.push_str("HI");
            }
            let shown: String = self
                .typed
                .chars()
                .map(|c| match c {
                    '1' => 'O',
                    '2' => 'K',
                    _ => '-',
                })
                .collect();
            self.rgba = glyph::tests::render(128, 64, &[(2, 2, &text), (2, 20, &shown)]);
            self.generation += 1;
        }
    }

    impl Wallet for Fake {
        fn model(&self) -> &'static Model {
            self.model
        }
        fn run_for(&mut self, ns: u64) -> crate::Result<()> {
            let before = self.t >= self.boot_ns;
            self.t += ns;
            self.rng += ns / 1_000_000;
            if before != (self.t >= self.boot_ns) {
                self.redraw();
            }
            Ok(())
        }
        fn frame(&self) -> Frame<'_> {
            Frame {
                width: 128,
                height: 64,
                rgba: &self.rgba,
                generation: self.generation,
            }
        }
        fn input(&mut self, ev: InputEvent) {
            if let InputEvent::Button { index, down: true } = ev {
                let l = match self.model.input[0] {
                    Input::Keypad(l) => l[usize::from(index)],
                    _ => "?",
                };
                self.typed.push(l.chars().next().unwrap_or('?'));
                self.redraw();
            }
        }
        fn entropy(&self) -> Vec<EntropyCount> {
            alloc::vec![
                EntropyCount {
                    draws: self.rng,
                    delivered: self.rng * 4,
                    internal: 0
                },
                EntropyCount::default()
            ]
        }
        fn usb_take(&mut self) -> Box<[u8]> {
            Box::new([])
        }
        fn usb_send(&mut self, _: &[u8]) {}
        fn identity(&self) -> crate::wallet::state::Identity {
            crate::wallet::state::Identity {
                model: self.model.id.into(),
                image: if self.saves {
                    "fake".into()
                } else {
                    String::new()
                },
            }
        }
        fn save_board(&self) -> crate::Result<Vec<u8>> {
            if !self.saves {
                return Err(crate::Error::Unimplemented("save states on this board"));
            }
            let mut w = crate::wallet::state::Writer::new();
            w.str(&self.typed);
            w.u64(self.t);
            w.u64(self.rng);
            Ok(w.into_vec())
        }
        fn load_board(&mut self, bytes: &[u8]) -> crate::Result<()> {
            let mut r = crate::wallet::state::Reader::new(bytes);
            self.typed = r.str()?;
            self.t = r.u64()?;
            self.rng = r.u64()?;
            self.redraw();
            Ok(())
        }
    }

    pub(crate) fn font() -> Font {
        let mut f = Font::default();
        let px = glyph::tests::render(64, 8, &[(1, 1, "HI OK-")]);
        f.learn(&Bitmap::from_rgba(64, 8, &px), None, &["HI OK-"], false)
            .unwrap();
        f
    }

    #[test]
    fn waits_presses_and_reads() {
        let mut d = Driver::new(Box::new(Fake::new()));
        assert!(!d.check(&Predicate::Lit).unwrap());
        assert_eq!(d.text(), Err(DriveError::NoFont));
        d.set_font(Some(font()));
        let took = d
            .wait_until(&Predicate::Text("HI".into()), ms(2000))
            .unwrap();
        assert_eq!(took, ms(500));
        d.press("1").unwrap();
        d.press("OK").unwrap();
        d.expect(&Predicate::Changed).unwrap();
        assert_eq!(d.text().unwrap(), ["HI", "O-"]);
        d.type_text("21").unwrap();
        assert_eq!(d.text().unwrap(), ["HI", "O-KO"]);
        assert_eq!(d.type_text("a"), Err(DriveError::CannotType('a')));
        assert!(matches!(d.press("enter"), Err(DriveError::UnknownKey(_))));
        let h = d.frame_hash();
        d.expect(&Predicate::Hash(h)).unwrap();
        assert!(d.expect(&Predicate::Hash(h ^ 1)).is_err());
        let e = d
            .wait_until(&Predicate::Text("nope".into()), ms(100))
            .unwrap_err();
        assert!(matches!(e, DriveError::Timeout { .. }), "{e}");
        assert!(d.entropy()[0].draws > 0);
        assert!(touch_is_refused(&mut d));
    }

    fn touch_is_refused(d: &mut Driver) -> bool {
        matches!(d.touch(1, 1), Err(DriveError::Unsupported(_)))
    }
}
