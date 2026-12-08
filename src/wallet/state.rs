//! Save states: a running wallet written to bytes and read back, so a run
//! can stop and later continue exactly where it was (docs/automation.md,
//! "Save states").
//!
//! A board's state is rsemu's machine snapshot ([`rsemu::machine::Machine::save`]:
//! every device chunk, the clock forest, the scheduler, the wires) plus what
//! wltemu keeps beside the machine: the USB host model ([`super::usb`]), a
//! secure-element tap, a board's own bookkeeping. A board writes both with
//! [`super::Wallet::save_board`]; this module wraps that in a *state file*
//! (`.wltstate`) that says what it is a state of, so a file is never loaded
//! into a wallet it does not belong to.
//!
//! # The file
//!
//! Little-endian, fixed-width integers, no padding (the same rules as
//! rsemu's own snapshot format, `rsemu::core::state`):
//!
//! ```text
//! magic     8 bytes  "WLTSTATE"
//! format    u32      FORMAT
//! model     str      the catalog id ("trezor-t1b1")
//! image     str      the image identity (Identity::image)
//! wltemu    str      the wltemu version that wrote it
//! rsemu     str      the rsemu version it was linked against
//! count     u32      sections
//! section*           str name, bytes packed payload
//! ```
//!
//! `str` and `bytes` are a `u64` length and that many bytes. A section's
//! payload is stored run-length coded ([`pack`]): a board's state is mostly
//! erased flash and empty cards (a Coldcard's socket model holds a 32 MiB
//! card even when the slot is empty), which this takes from tens of
//! megabytes to what the firmware actually wrote. The sections
//! are `board` (the board's own state, [`super::Wallet::save_board`]) and
//! whatever the caller adds: the automation driver adds `driver` (its
//! virtual clock, [`crate::drive::Driver::save_state`]).
//!
//! # Refusals
//!
//! A state loads only into a wallet of the same model, built from the same
//! image (and bootloader, and machine seed), by the same wltemu and rsemu
//! versions. Each mismatch is refused with a message naming both sides,
//! never by loading something that runs wrongly: an rsemu snapshot of one
//! version can carry device chunks another version encodes differently, and
//! a board built from another image has other code in its flash
//! (rsemu's `Machine::load` checks the machine's *shape*, not its content).
//!
//! # What is not in a state
//!
//! The entropy counters ([`super::EntropyCount`]: observation, not machine
//! state) keep counting in the wallet a state is loaded into. The panel's
//! frame `generation` moves on (a front end redraws). Host-side sessions
//! attached to a driver (a Trezor host session, a USB bridge) are not saved:
//! see [`crate::drive::Driver::load_state`].

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::{Error, Result};

/// The first bytes of every state file.
pub const MAGIC: &[u8; 8] = b"WLTSTATE";

/// The envelope's format version. Bumped when the envelope or any board's
/// `board` section changes layout; a file of another format is refused.
pub const FORMAT: u32 = 2;

/// The usual file extension.
pub const EXTENSION: &str = "wltstate";

/// The wltemu version written into a state file.
pub const WLTEMU_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The rsemu version written into a state file.
pub const RSEMU_VERSION: &str = rsemu::core::build::VERSION;

/// What a state belongs to: the model and the exact image it was built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The catalog id.
    pub model: String,
    /// The image's identity: a 128-bit FNV-1a of the image bytes and its
    /// length, then the same of the bootloader the board was given (if
    /// any) and the machine seed (if any). Empty when unknown (a board built
    /// directly rather than through [`super::open_opts`]).
    pub image: String,
}

impl Identity {
    /// The identity of `model` built from `image` with `boot` and `seed`
    /// ([`super::OpenOptions`]).
    pub fn new(model: &str, image: &[u8], boot: Option<&[u8]>, seed: Option<u64>) -> Identity {
        let mut s = format!("image {:032x}/{}", fnv128(image), image.len());
        match boot {
            Some([]) => s += " boot direct",
            Some(b) => s += &format!(" boot {:032x}/{}", fnv128(b), b.len()),
            None => {}
        }
        if let Some(seed) = seed {
            s += &format!(" seed {seed}");
        }
        Identity {
            model: model.into(),
            image: s,
        }
    }

    /// The identity of a board built with `resources` too
    /// ([`super::OpenOptions::resources`]).
    #[must_use]
    pub fn with_resources(mut self, resources: &[u8]) -> Identity {
        self.image += &format!(" resources {:032x}/{}", fnv128(resources), resources.len());
        self
    }
}

/// 128-bit FNV-1a: an identity check, not a cryptographic hash (a state file
/// is not a security boundary: whoever can write one can write the image).
pub fn fnv128(bytes: &[u8]) -> u128 {
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013B;
    let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    for &b in bytes {
        h ^= u128::from(b);
        h = h.wrapping_mul(PRIME);
    }
    h
}

/// A decoded state file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateFile {
    /// What it is a state of.
    pub identity: Identity,
    /// The wltemu version that wrote it.
    pub wltemu: String,
    /// The rsemu version it was written with.
    pub rsemu: String,
    /// Named sections, in the order written.
    pub sections: Vec<(String, Vec<u8>)>,
}

impl StateFile {
    /// A file for `identity`, by this build.
    pub fn new(identity: Identity) -> StateFile {
        StateFile {
            identity,
            wltemu: WLTEMU_VERSION.into(),
            rsemu: RSEMU_VERSION.into(),
            sections: Vec::new(),
        }
    }

    /// The section called `name`.
    pub fn section(&self, name: &str) -> Option<&[u8]> {
        self.sections
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.as_slice())
    }

    /// The bytes of the file.
    pub fn encode(&self) -> Vec<u8> {
        let mut w = Writer::new();
        w.raw(MAGIC);
        w.u32(FORMAT);
        w.str(&self.identity.model);
        w.str(&self.identity.image);
        w.str(&self.wltemu);
        w.str(&self.rsemu);
        w.u32(self.sections.len() as u32);
        for (name, bytes) in &self.sections {
            w.str(name);
            w.bytes(&pack(bytes));
        }
        w.into_vec()
    }

    /// Read a file. Only its form is checked here; [`StateFile::check`]
    /// says whether it fits a wallet.
    pub fn decode(bytes: &[u8]) -> Result<StateFile> {
        if bytes.len() < 12 || &bytes[..8] != MAGIC {
            return Err(Error::State(
                "not a wltemu save state (no WLTSTATE header)".into(),
            ));
        }
        let mut r = Reader::new(&bytes[8..]);
        let format = r.u32()?;
        if format != FORMAT {
            return Err(Error::State(format!(
                "a save state of format {format}; this wltemu reads format {FORMAT}"
            )));
        }
        let model = r.str()?;
        let image = r.str()?;
        let wltemu = r.str()?;
        let rsemu = r.str()?;
        let count = r.u32()?;
        let mut sections = Vec::new();
        for _ in 0..count {
            let name = r.str()?;
            let payload = unpack(r.bytes()?)?;
            sections.push((name, payload));
        }
        r.end()?;
        Ok(StateFile {
            identity: Identity { model, image },
            wltemu,
            rsemu,
            sections,
        })
    }

    /// Whether this file may be loaded into a wallet of `identity` by this
    /// build; the error says what differs.
    pub fn check(&self, identity: &Identity) -> Result<()> {
        if self.identity.model != identity.model {
            return Err(Error::State(format!(
                "this save state is of a {}, not a {}",
                self.identity.model, identity.model
            )));
        }
        if self.identity.image != identity.image {
            return Err(Error::State(format!(
                "this save state was taken on another firmware image (its {}; this wallet's {}): open the image it was taken on",
                or_unknown(&self.identity.image),
                or_unknown(&identity.image)
            )));
        }
        if self.wltemu != WLTEMU_VERSION || self.rsemu != RSEMU_VERSION {
            return Err(Error::State(format!(
                "this save state was written by wltemu {} on rsemu {}; this is wltemu {WLTEMU_VERSION} on rsemu {RSEMU_VERSION}, and states do not cross versions",
                self.wltemu, self.rsemu
            )));
        }
        Ok(())
    }

    /// One line describing the file (`stateInfo`), as JSON:
    /// `{"model":..,"image":..,"wltemu":..,"rsemu":..,"sections":[..]}`.
    pub fn json(&self) -> String {
        let mut o = String::from("{\"model\":");
        crate::json::string(&mut o, &self.identity.model);
        o.push_str(",\"image\":");
        crate::json::string(&mut o, &self.identity.image);
        o.push_str(",\"wltemu\":");
        crate::json::string(&mut o, &self.wltemu);
        o.push_str(",\"rsemu\":");
        crate::json::string(&mut o, &self.rsemu);
        o.push_str(",\"sections\":[");
        for (i, (name, b)) in self.sections.iter().enumerate() {
            if i > 0 {
                o.push(',');
            }
            o.push_str("{\"name\":");
            crate::json::string(&mut o, name);
            o.push_str(&format!(",\"bytes\":{}}}", b.len()));
        }
        o.push_str("]}");
        o
    }
}

/// What the front ends answer for `stateInfo` (the browser build's
/// `wltemu_state_info`, the server's `stateInfo`): the file's
/// [`StateFile::json`] with `"fits"` (whether it loads into `current`, the
/// open wallet's identity; `null` with none open) and `"why"` (the refusal,
/// when it does not fit).
pub fn info_json(bytes: &[u8], current: Option<&Identity>) -> Result<String> {
    let f = StateFile::decode(bytes)?;
    let mut o = f.json();
    o.pop();
    match current.map(|c| f.check(c)) {
        None => o.push_str(",\"fits\":null"),
        Some(Ok(())) => o.push_str(",\"fits\":true"),
        Some(Err(e)) => {
            o.push_str(",\"fits\":false,\"why\":");
            crate::json::string(&mut o, &format!("{e}"));
        }
    }
    o.push('}');
    Ok(o)
}

fn or_unknown(s: &str) -> &str {
    if s.is_empty() { "unknown image" } else { s }
}

/// Write `w`'s state file, with `extra` sections after its `board` one.
pub fn save<W: super::Wallet + ?Sized>(w: &W, extra: &[(&str, &[u8])]) -> Result<Vec<u8>> {
    let mut f = StateFile::new(w.identity());
    f.sections.push(("board".into(), w.save_board()?));
    for (name, b) in extra {
        f.sections.push(((*name).to_string(), b.to_vec()));
    }
    Ok(f.encode())
}

/// Check `bytes` against `w` and load its `board` section; the file, for
/// the caller's own sections.
pub fn load<W: super::Wallet + ?Sized>(w: &mut W, bytes: &[u8]) -> Result<StateFile> {
    let f = StateFile::decode(bytes)?;
    f.check(&w.identity())?;
    let board = f
        .section("board")
        .ok_or_else(|| Error::State("the save state has no board section".into()))?;
    // What to go back to if the board refuses the section half way (a
    // malformed field after the machine loaded): the wallet as it was.
    let before = w.save_board().ok();
    if let Err(e) = w.load_board(board) {
        if let Some(b) = before {
            let _ = w.load_board(&b);
        }
        return Err(e);
    }
    Ok(f)
}

/// Runs shorter than this stay literal.
const MIN_RUN: usize = 16;

/// The largest payload [`unpack`] makes (a malformed file must not ask for
/// unbounded memory): 1 GiB, far above any board's state.
const MAX_UNPACKED: u64 = 1 << 30;

/// Run-length code `data`: a sequence of `u32 literal length, the literal
/// bytes, u32 run length, u8 run byte`, until the data ends (a trailing
/// empty run is written as length 0). Deterministic: one input has one
/// output.
pub fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() / 8 + 16);
    let mut lit = 0; // start of the pending literal
    let mut i = 0;
    while i < data.len() {
        let b = data[i];
        let mut j = i + 1;
        while j < data.len() && data[j] == b && j - i < u32::MAX as usize {
            j += 1;
        }
        let long_literal = i - lit >= u32::MAX as usize - MIN_RUN;
        if j - i >= MIN_RUN || long_literal {
            let run = if j - i >= MIN_RUN { j - i } else { 0 };
            out.extend_from_slice(&((i - lit) as u32).to_le_bytes());
            out.extend_from_slice(&data[lit..i]);
            out.extend_from_slice(&(run as u32).to_le_bytes());
            out.push(b);
            i += run;
            lit = i;
        } else {
            i = j;
        }
    }
    if lit < data.len() || data.is_empty() {
        out.extend_from_slice(&((data.len() - lit) as u32).to_le_bytes());
        out.extend_from_slice(&data[lit..]);
        out.extend_from_slice(&0u32.to_le_bytes());
        out.push(0);
    }
    out
}

/// Undo [`pack`].
pub fn unpack(packed: &[u8]) -> Result<Vec<u8>> {
    let mut r = Reader::new(packed);
    let mut out = Vec::new();
    while !r.buf.is_empty() {
        let n = r.u32()? as usize;
        out.extend_from_slice(r.take(n)?);
        let run = r.u32()?;
        let b = r.u8()?;
        if out.len() as u64 + u64::from(run) > MAX_UNPACKED {
            return Err(Error::State(
                "the save state unpacks to more than 1 GiB".into(),
            ));
        }
        out.resize(out.len() + run as usize, b);
    }
    Ok(out)
}

/// Little-endian writer for a board's own section.
#[derive(Debug, Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    /// An empty one.
    pub fn new() -> Writer {
        Writer::default()
    }
    /// Bytes as they are.
    pub fn raw(&mut self, b: &[u8]) {
        self.buf.extend_from_slice(b);
    }
    /// A byte.
    pub fn u8(&mut self, v: u8) {
        self.buf.push(v);
    }
    /// A `u16`.
    pub fn u16(&mut self, v: u16) {
        self.raw(&v.to_le_bytes());
    }
    /// A `u32`.
    pub fn u32(&mut self, v: u32) {
        self.raw(&v.to_le_bytes());
    }
    /// A `u64`.
    pub fn u64(&mut self, v: u64) {
        self.raw(&v.to_le_bytes());
    }
    /// A flag.
    pub fn bool(&mut self, v: bool) {
        self.u8(u8::from(v));
    }
    /// A length-prefixed byte string.
    pub fn bytes(&mut self, b: &[u8]) {
        self.u64(b.len() as u64);
        self.raw(b);
    }
    /// A length-prefixed UTF-8 string.
    pub fn str(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    /// `None` as 0, `Some(v)` as 1 and `v`.
    pub fn opt_u8(&mut self, v: Option<u8>) {
        self.bool(v.is_some());
        self.u8(v.unwrap_or(0));
    }
    /// What was written.
    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }
}

/// The reader for [`Writer`]'s output. Every read checks the length: a
/// truncated state is an error, never a panic.
#[derive(Debug)]
pub struct Reader<'a> {
    buf: &'a [u8],
}

impl<'a> Reader<'a> {
    /// Read `buf`.
    pub fn new(buf: &'a [u8]) -> Reader<'a> {
        Reader { buf }
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if n > self.buf.len() {
            return Err(Error::State("the save state is truncated".into()));
        }
        let (a, b) = self.buf.split_at(n);
        self.buf = b;
        Ok(a)
    }
    /// A byte.
    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }
    /// A `u16`.
    pub fn u16(&mut self) -> Result<u16> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    /// A `u32`.
    pub fn u32(&mut self) -> Result<u32> {
        let mut a = [0; 4];
        a.copy_from_slice(self.take(4)?);
        Ok(u32::from_le_bytes(a))
    }
    /// A `u64`.
    pub fn u64(&mut self) -> Result<u64> {
        let mut a = [0; 8];
        a.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(a))
    }
    /// A flag.
    pub fn bool(&mut self) -> Result<bool> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            v => Err(Error::State(format!("the save state has {v} for a flag"))),
        }
    }
    /// A length-prefixed byte string.
    pub fn bytes(&mut self) -> Result<&'a [u8]> {
        let n = self.u64()?;
        let n =
            usize::try_from(n).map_err(|_| Error::State("the save state is truncated".into()))?;
        self.take(n)
    }
    /// A length-prefixed UTF-8 string.
    pub fn str(&mut self) -> Result<String> {
        let b = self.bytes()?;
        core::str::from_utf8(b)
            .map(String::from)
            .map_err(|_| Error::State("the save state has a string that is not UTF-8".into()))
    }
    /// [`Writer::opt_u8`]'s value.
    pub fn opt_u8(&mut self) -> Result<Option<u8>> {
        let some = self.bool()?;
        let v = self.u8()?;
        Ok(some.then_some(v))
    }
    /// Expect the end: bytes left over are an error.
    pub fn end(&self) -> Result<()> {
        if self.buf.is_empty() {
            Ok(())
        } else {
            Err(Error::State(format!(
                "the save state has {} bytes too many",
                self.buf.len()
            )))
        }
    }
}

/// A board's `board` section: a tag naming the board's layout, then the
/// rsemu machine snapshot, then the board's own fields (`extra`).
#[cfg_attr(
    not(any(
        feature = "coldcard",
        feature = "trezor",
        feature = "onekey",
        feature = "keepkey",
        feature = "ledger",
        feature = "specter",
        feature = "bitbox",
        feature = "passport",
        feature = "krux"
    )),
    allow(dead_code)
)]
pub(crate) fn board_section(
    tag: &str,
    machine: &rsemu::machine::Machine,
    extra: impl FnOnce(&mut Writer) -> Result<()>,
) -> Result<Vec<u8>> {
    let mut w = Writer::new();
    w.str(tag);
    w.bytes(&machine.save().map_err(emulator)?);
    extra(&mut w)?;
    Ok(w.into_vec())
}

/// Read what [`board_section`] wrote: the machine is loaded, then `extra`
/// reads the board's fields.
#[cfg_attr(
    not(any(
        feature = "coldcard",
        feature = "trezor",
        feature = "onekey",
        feature = "keepkey",
        feature = "ledger",
        feature = "specter",
        feature = "bitbox",
        feature = "passport",
        feature = "krux"
    )),
    allow(dead_code)
)]
pub(crate) fn load_board_section(
    tag: &str,
    bytes: &[u8],
    machine: &mut rsemu::machine::Machine,
    extra: impl FnOnce(&mut Reader<'_>) -> Result<()>,
) -> Result<()> {
    let mut r = Reader::new(bytes);
    let got = r.str()?;
    if got != tag {
        return Err(Error::State(format!(
            "the save state's board section is a {got:?}, not a {tag:?}"
        )));
    }
    let snap = r.bytes()?;
    machine.load(snap).map_err(emulator)?;
    extra(&mut r)?;
    r.end()
}

#[cfg_attr(
    not(any(
        feature = "coldcard",
        feature = "trezor",
        feature = "onekey",
        feature = "keepkey",
        feature = "ledger",
        feature = "specter",
        feature = "bitbox",
        feature = "passport",
        feature = "krux"
    )),
    allow(dead_code)
)]
fn emulator(e: rsemu::Error) -> Error {
    Error::Emulator(format!("{e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_round_trips() {
        let mut f = StateFile::new(Identity::new("m", b"abc", Some(&[]), Some(7)));
        f.sections.push(("board".into(), alloc::vec![1, 2, 3]));
        f.sections.push(("driver".into(), Vec::new()));
        let bytes = f.encode();
        assert_eq!(StateFile::decode(&bytes).unwrap(), f);
        assert!(f.identity.image.ends_with("/3 boot direct seed 7"));
        // Truncated, or with a byte too many: refused, not a panic.
        for n in 0..bytes.len() {
            assert!(StateFile::decode(&bytes[..n]).is_err());
        }
        let mut long = bytes.clone();
        long.push(0);
        assert!(StateFile::decode(&long).is_err());
    }

    #[test]
    fn packing_round_trips() {
        let mut big = alloc::vec![0xFFu8; 100_000];
        big[5] = 1;
        big[70_000..70_010].copy_from_slice(b"0123456789");
        let cases: [&[u8]; 6] = [b"", b"a", &[7; 15], &[7; 16], b"abcabcabc", &big];
        for c in cases {
            let p = pack(c);
            assert_eq!(unpack(&p).unwrap(), c, "{} bytes", c.len());
        }
        assert!(pack(&big).len() < 64, "{}", pack(&big).len());
        // Malformed: truncated, or a run past the limit.
        let p = pack(b"hello world");
        assert!(unpack(&p[..p.len() - 1]).is_err());
        let mut bomb = 0u32.to_le_bytes().to_vec();
        bomb.extend_from_slice(&u32::MAX.to_le_bytes());
        bomb.push(0);
        let mut more = bomb.clone();
        for _ in 0..2 {
            more.extend_from_slice(&bomb);
        }
        assert!(unpack(&more).is_err());
    }

    #[test]
    fn mismatches_are_refused_by_name() {
        let f = StateFile::new(Identity::new("a", b"x", None, None));
        assert!(f.check(&Identity::new("a", b"x", None, None)).is_ok());
        let e = f.check(&Identity::new("b", b"x", None, None)).unwrap_err();
        assert!(e.to_string().contains("not a b"), "{e}");
        let e = f.check(&Identity::new("a", b"y", None, None)).unwrap_err();
        assert!(e.to_string().contains("another firmware image"), "{e}");
        let e = f
            .check(&Identity::new("a", b"x", None, Some(1)))
            .unwrap_err();
        assert!(e.to_string().contains("another firmware image"), "{e}");
        let mut old = f.clone();
        old.rsemu = "0.0.1".into();
        let e = old
            .check(&Identity::new("a", b"x", None, None))
            .unwrap_err();
        assert!(e.to_string().contains("rsemu 0.0.1"), "{e}");
    }
}
