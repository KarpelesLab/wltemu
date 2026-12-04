//! The scenario format: a small line-based script over the [`Driver`].
//!
//! ```text
//! # Coldcard Mk3: the bootloader's first screen
//! model   coldcard-mk3
//! image   fw:3.0.6
//! font    coldcard-mk3.glyphs
//! wait    screen changed            within 5s
//! wait    screen ~ "Replug"         within 10s
//! press   ok
//! type    1234
//! expect  screen ~ "Confirm PIN"
//! expect  entropy STM32L496RGT6 delivered >= 32
//! png     after-pin.png
//! ```
//!
//! One command per line; `#` starts a comment; arguments are words or
//! `"double-quoted strings"` (with `\"` and `\\`). The header directives
//! (`model`, `image`, `seed`, `font`) may appear anywhere but take effect
//! before the first step. `docs/automation.md` lists every command.
//!
//! The runner stops at the first failing step and reports it with its line
//! number; what ran before it is in the report too.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::{DriveError, Driver, Predicate, Rect};

/// A parse error, with its 1-based line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    /// Line number, from 1.
    pub line: usize,
    /// What is wrong.
    pub msg: String,
}

impl core::fmt::Display for ParseError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "line {}: {}", self.line, self.msg)
    }
}

/// Which entropy counter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    /// [`crate::wallet::EntropyCount::draws`].
    Draws,
    /// [`crate::wallet::EntropyCount::delivered`].
    Delivered,
    /// [`crate::wallet::EntropyCount::internal`].
    Internal,
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmp {
    /// `>=`
    Ge,
    /// `>`
    Gt,
    /// `<=`
    Le,
    /// `<`
    Lt,
    /// `==`
    Eq,
}

impl Cmp {
    fn holds(self, a: u64, b: u64) -> bool {
        match self {
            Cmp::Ge => a >= b,
            Cmp::Gt => a > b,
            Cmp::Le => a <= b,
            Cmp::Lt => a < b,
            Cmp::Eq => a == b,
        }
    }
    fn as_str(self) -> &'static str {
        match self {
            Cmp::Ge => ">=",
            Cmp::Gt => ">",
            Cmp::Le => "<=",
            Cmp::Lt => "<",
            Cmp::Eq => "==",
        }
    }
}

/// One step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `run 500ms`: advance time.
    Run(u64),
    /// `press ok`: press and release a key.
    Press(String),
    /// `hold ok`: put a key down.
    Hold(String),
    /// `release ok`: let it up.
    Release(String),
    /// `touch x y`: tap the touch panel.
    Touch(u16, u16),
    /// `type 1234`: one key per character.
    Type(String),
    /// `wait <cond> within <time>` (also `boot until <cond> within <time>`).
    Wait(Predicate, u64),
    /// `expect <cond>` (with `within <time>`, a wait).
    Expect(Predicate),
    /// `expect entropy <source> <counter> <op> <n>`: counters since the
    /// last `mark entropy` (or the start).
    Entropy(String, Counter, Cmp, u64),
    /// `mark` / `mark screen`: the reference for `changed`.
    Mark,
    /// `mark entropy`: the reference for `expect entropy`.
    MarkEntropy,
    /// `png <file>`: save the screen.
    Png(String),
    /// `show`: log the screen's hash and text.
    Show,
    /// `keytime <down> <gap>`: how long `press` holds a key, and the pause.
    KeyTime(u64, u64),
    /// `snapshot <name>`: not supported yet (the `Wallet` trait has no
    /// snapshot); fails with a message saying so.
    Snapshot(String),
    /// `usb send <hex>`.
    UsbSend(Vec<u8>),
    /// `usb expect <hex>`: the next bytes the device sends start with this.
    UsbExpect(Vec<u8>, u64),
    /// `card ...`: the microSD card (slot 0), see [`CardOp`].
    Card(CardOp),
}

/// What a `card` step does. Images and files are named as the front end
/// resolves them ([`Host::load`], [`Host::save`]); names on the card are
/// paths in its FAT filesystem ([`crate::fat`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CardOp {
    /// `card insert <image>` (or `card insert blank`: a freshly formatted
    /// card): push a card in.
    Insert(String),
    /// `card eject`: take it out.
    Eject,
    /// `card put <name> <file>`: what a person does at a PC: take the card
    /// out (or take a blank one if the slot is empty), write `file` onto it
    /// as `name`, and push it back in.
    Put(String, String),
    /// `card get <name-or-glob> <file>`: read the card in the slot as it
    /// stands and save the one file matching the name (`*` and `?` work:
    /// `*-signed.psbt`) as `file`.
    Get(String, String),
    /// `card expect <name-or-glob> [within <time>]`: exactly one file on the
    /// card matches; with a time, keep looking (every 500 ms of virtual time)
    /// until one does.
    Expect(String, u64),
    /// `card save <file>`: save the whole card image.
    Save(String),
}

/// A step and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Line number, from 1.
    pub line: usize,
    /// The line as written (trimmed).
    pub source: String,
    /// What it does.
    pub command: Command,
}

/// A parsed scenario.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Scenario {
    /// `model <id>`.
    pub model: Option<String>,
    /// `image <path | fw:<version>>`: the front end resolves it.
    pub image: Option<String>,
    /// `seed <n>`: recorded in reports. The `Wallet` trait has no seed input
    /// yet, so a run is deterministic per image but not per seed.
    pub seed: Option<u64>,
    /// `font <file>`: the front end loads it.
    pub font: Option<String>,
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// Split a line into words, honouring double quotes.
fn words(line: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_word = false;
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                in_word = true;
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(e) => cur.push(e),
                            None => return Err("unterminated string".into()),
                        },
                        Some(c) => cur.push(c),
                        None => return Err("unterminated string".into()),
                    }
                }
            }
            '#' if !in_word => break,
            c if c.is_whitespace() => {
                if in_word {
                    out.push(core::mem::take(&mut cur));
                    in_word = false;
                }
            }
            c => {
                in_word = true;
                cur.push(c);
            }
        }
    }
    if in_word {
        out.push(cur);
    }
    Ok(out)
}

/// `30s`, `500ms`, `2m`, `100us`, `20ns`; a bare number is milliseconds.
pub fn parse_duration(s: &str) -> Option<u64> {
    let split = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let (num, unit) = s.split_at(split);
    let scale: u64 = match unit {
        "" | "ms" => 1_000_000,
        "s" => 1_000_000_000,
        "m" | "min" => 60_000_000_000,
        "us" => 1_000,
        "ns" => 1,
        _ => return None,
    };
    if let Some((i, f)) = num.split_once('.') {
        let i: u64 = if i.is_empty() { 0 } else { i.parse().ok()? };
        let mut frac = 0u64;
        let mut div = 1u64;
        for d in f.chars().take(9) {
            frac = frac * 10 + u64::from(d.to_digit(10)?);
            div *= 10;
        }
        Some(i * scale + frac * scale / div)
    } else {
        num.parse::<u64>().ok()?.checked_mul(scale)
    }
}

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    let s: String = s
        .chars()
        .filter(|c| !c.is_whitespace() && *c != ':')
        .collect();
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Parse a condition from words: `[not] <subject> <relation>`, where subject
/// is `screen` or `region x y w h` and relation is `~ "text"`, `!~ "text"`,
/// `== <hash>`, `!= <hash>`, `changed`, `lit` or `blank`. Returns the
/// predicate and how many words it used.
fn predicate(w: &[String]) -> Result<(Predicate, usize), String> {
    let mut i = 0;
    let mut negate = false;
    if w.first().is_some_and(|s| s == "not") {
        negate = true;
        i += 1;
    }
    let region = match w.get(i).map(String::as_str) {
        Some("screen") => {
            i += 1;
            None
        }
        Some("region") => {
            let n = |k: usize| -> Result<u16, String> {
                w.get(i + k)
                    .and_then(|v| v.parse().ok())
                    .ok_or_else(|| "region wants x y w h".to_string())
            };
            let r = Rect {
                x: n(1)?,
                y: n(2)?,
                w: n(3)?,
                h: n(4)?,
            };
            i += 5;
            Some(r)
        }
        _ => return Err("a condition starts with `screen` or `region x y w h`".into()),
    };
    let rel = w.get(i).map(String::as_str).ok_or("missing relation")?;
    i += 1;
    let arg = |k: usize| {
        w.get(k)
            .cloned()
            .ok_or_else(|| format!("{rel} wants an argument"))
    };
    let hash = |s: String| {
        u64::from_str_radix(s.trim_start_matches("0x"), 16)
            .map_err(|_| format!("{s:?} is not a hex hash"))
    };
    let (p, flip) = match (rel, region) {
        ("~", None) => (Predicate::Text(arg(i)?), false),
        ("!~", None) => (Predicate::Text(arg(i)?), true),
        ("~", Some(r)) => (Predicate::RegionText(r, arg(i)?), false),
        ("!~", Some(r)) => (Predicate::RegionText(r, arg(i)?), true),
        ("==", None) => (Predicate::Hash(hash(arg(i)?)?), false),
        ("!=", None) => (Predicate::Hash(hash(arg(i)?)?), true),
        ("==", Some(r)) => (Predicate::RegionHash(r, hash(arg(i)?)?), false),
        ("!=", Some(r)) => (Predicate::RegionHash(r, hash(arg(i)?)?), true),
        ("changed", None) => (Predicate::Changed, false),
        ("changed", Some(r)) => (Predicate::RegionChanged(r), false),
        ("unchanged", None) => (Predicate::Changed, true),
        ("unchanged", Some(r)) => (Predicate::RegionChanged(r), true),
        ("lit", None) => (Predicate::Lit, false),
        ("blank", None) => (Predicate::Lit, true),
        (other, _) => return Err(format!("unknown relation {other:?}")),
    };
    if matches!(rel, "~" | "!~" | "==" | "!=") {
        i += 1;
    }
    let p = if flip ^ negate {
        Predicate::Not(Box::new(p))
    } else {
        p
    };
    Ok((p, i))
}

fn within(w: &[String]) -> Result<Option<u64>, String> {
    match w {
        [] => Ok(None),
        [k, t] if k == "within" => parse_duration(t)
            .map(Some)
            .ok_or_else(|| format!("{t:?} is not a duration")),
        _ => Err(format!("unexpected {:?}", w.join(" "))),
    }
}

fn command(w: &[String]) -> Result<Command, String> {
    let one = |what: &str| -> Result<String, String> {
        match w {
            [_, a] => Ok(a.clone()),
            _ => Err(format!("{} wants one {what}", w[0])),
        }
    };
    let dur = |s: &String| parse_duration(s).ok_or_else(|| format!("{s:?} is not a duration"));
    Ok(match w[0].as_str() {
        "run" => Command::Run(dur(&one("duration")?)?),
        "press" => Command::Press(one("key")?),
        "hold" => Command::Hold(one("key")?),
        "release" => Command::Release(one("key")?),
        "type" => Command::Type(w[1..].join(" ")),
        "touch" => match w {
            [_, x, y] => Command::Touch(
                x.parse().map_err(|_| "touch wants x y")?,
                y.parse().map_err(|_| "touch wants x y")?,
            ),
            _ => return Err("touch wants x y".into()),
        },
        "wait" | "boot" => {
            let rest = match w.get(1).map(String::as_str) {
                Some("until") => &w[2..],
                _ => &w[1..],
            };
            let (p, n) = predicate(rest)?;
            let t = within(&rest[n..])?.ok_or("wait needs `within <time>`")?;
            Command::Wait(p, t)
        }
        "expect" if w.get(1).is_some_and(|s| s == "entropy") => {
            let [_, _, src, ctr, op, n] = w else {
                return Err("expect entropy <source> <draws|delivered|internal> <op> <n>".into());
            };
            let ctr = match ctr.as_str() {
                "draws" => Counter::Draws,
                "delivered" | "bytes" => Counter::Delivered,
                "internal" => Counter::Internal,
                _ => return Err(format!("unknown counter {ctr:?}")),
            };
            let op = match op.as_str() {
                ">=" => Cmp::Ge,
                ">" => Cmp::Gt,
                "<=" => Cmp::Le,
                "<" => Cmp::Lt,
                "==" => Cmp::Eq,
                _ => return Err(format!("unknown comparison {op:?}")),
            };
            Command::Entropy(
                src.clone(),
                ctr,
                op,
                n.parse().map_err(|_| format!("{n:?} is not a number"))?,
            )
        }
        "expect" => {
            let (p, n) = predicate(&w[1..])?;
            match within(&w[1 + n..])? {
                Some(t) => Command::Wait(p, t),
                None => Command::Expect(p),
            }
        }
        "mark" => match w.get(1).map(String::as_str) {
            None | Some("screen") => Command::Mark,
            Some("entropy") => Command::MarkEntropy,
            Some(o) => return Err(format!("mark what? {o:?}")),
        },
        "png" => Command::Png(one("file name")?),
        "show" => Command::Show,
        "keytime" => match w {
            [_, d, g] => Command::KeyTime(dur(d)?, dur(g)?),
            _ => return Err("keytime wants <down> <gap>".into()),
        },
        "snapshot" => Command::Snapshot(one("name")?),
        "usb" => match w {
            [_, s, hex @ ..] if s == "send" => {
                Command::UsbSend(hex_bytes(&hex.join("")).ok_or("usb send wants hex bytes")?)
            }
            [_, s, hex, rest @ ..] if s == "expect" => Command::UsbExpect(
                hex_bytes(hex).ok_or("usb expect wants hex bytes")?,
                within(rest)?.unwrap_or(super::ms(1000)),
            ),
            _ => return Err("usb send <hex> | usb expect <hex> [within <time>]".into()),
        },
        "card" => Command::Card(match w {
            [_, op, a] if op == "insert" => CardOp::Insert(a.clone()),
            [_, op] if op == "eject" => CardOp::Eject,
            [_, op, n, f] if op == "put" => CardOp::Put(n.clone(), f.clone()),
            [_, op, n, f] if op == "get" => CardOp::Get(n.clone(), f.clone()),
            [_, op, n, rest @ ..] if op == "expect" => {
                CardOp::Expect(n.clone(), within(rest)?.unwrap_or(0))
            }
            [_, op, f] if op == "save" => CardOp::Save(f.clone()),
            _ => {
                return Err(
                    "card insert <image>|blank | card eject | card put <name> <file> | \
                     card get <name> <file> | card expect <name> [within <time>] | card save <file>"
                        .into(),
                );
            }
        }),
        other => return Err(format!("unknown command {other:?}")),
    })
}

/// Parse a scenario. Every bad line is reported, not just the first.
pub fn parse(text: &str) -> Result<Scenario, Vec<ParseError>> {
    let mut s = Scenario::default();
    let mut errors = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = n + 1;
        let w = match words(raw) {
            Ok(w) => w,
            Err(msg) => {
                errors.push(ParseError { line, msg });
                continue;
            }
        };
        if w.is_empty() {
            continue;
        }
        let mut err = |msg: String| errors.push(ParseError { line, msg });
        let header = |slot: &mut Option<String>, err: &mut dyn FnMut(String)| match &w[..] {
            [_, v] => *slot = Some(v.clone()),
            _ => err(format!("{} wants one value", w[0])),
        };
        match w[0].as_str() {
            "model" => header(&mut s.model, &mut err),
            "image" => header(&mut s.image, &mut err),
            "font" => header(&mut s.font, &mut err),
            "seed" => match w.get(1).and_then(|v| v.parse().ok()) {
                Some(v) if w.len() == 2 => s.seed = Some(v),
                _ => err("seed wants a number".into()),
            },
            _ => match command(&w) {
                Ok(command) => s.steps.push(Step {
                    line,
                    source: raw.trim().into(),
                    command,
                }),
                Err(msg) => err(msg),
            },
        }
    }
    if errors.is_empty() {
        Ok(s)
    } else {
        Err(errors)
    }
}

/// Side effects a scenario asks of the front end (the library does no I/O).
pub trait Host {
    /// Save a file the scenario produced (`png`, `card get`).
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// Read a file the scenario names (`card insert`, `card put`). A front
    /// end that has no files says so.
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        Err(format!("cannot read {name:?}: this front end has no files"))
    }
    /// A line for the log (`show`, warnings).
    fn log(&mut self, line: &str) {
        let _ = line;
    }
}

/// A host that keeps files in memory, for tests and for the matrix runner
/// when it does not want the files.
#[derive(Debug, Default)]
pub struct MemoryHost {
    /// Files saved, in order.
    pub files: Vec<(String, Vec<u8>)>,
    /// Log lines.
    pub log: Vec<String>,
    /// Files a scenario may read ([`Host::load`]), by name.
    pub inputs: Vec<(String, Vec<u8>)>,
}

impl Host for MemoryHost {
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.files.push((name.into(), bytes.into()));
        Ok(())
    }
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.inputs
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, b)| b.clone())
            .ok_or_else(|| format!("no input {name:?}"))
    }
    fn log(&mut self, line: &str) {
        self.log.push(line.into());
    }
}

/// How one step went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepResult {
    /// Its line.
    pub line: usize,
    /// The line as written.
    pub source: String,
    /// Virtual time when it finished, in nanoseconds.
    pub at_ns: u64,
    /// `None` if it passed, or why it failed.
    pub error: Option<String>,
}

/// How a run went.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Outcome {
    /// Steps that ran, the failing one last.
    pub steps: Vec<StepResult>,
    /// Virtual time at the end, in nanoseconds.
    pub virtual_ns: u64,
    /// [`super::frame_hash`] of the final screen.
    pub final_hash: u64,
    /// The final screen.
    pub final_png: Vec<u8>,
    /// Log lines (`show`, notes).
    pub log: Vec<String>,
}

impl Outcome {
    /// Every step passed.
    pub fn passed(&self) -> bool {
        self.steps.iter().all(|s| s.error.is_none())
    }

    /// The failing step, if any.
    pub fn failure(&self) -> Option<&StepResult> {
        self.steps.iter().find(|s| s.error.is_some())
    }
}

fn source_index(d: &Driver, src: &str) -> Option<usize> {
    if let Ok(i) = src.parse::<usize>() {
        return Some(i);
    }
    d.wallet().model().entropy_sources().position(|c| {
        c.part.eq_ignore_ascii_case(src)
            || c.part
                .to_ascii_lowercase()
                .starts_with(&src.to_ascii_lowercase())
    })
}

fn step(
    d: &mut Driver,
    cmd: &Command,
    host: &mut dyn Host,
    log: &mut Vec<String>,
) -> Result<(), DriveError> {
    match cmd {
        Command::Run(ns) => d.run(*ns),
        Command::Press(k) => d.press(k),
        Command::Hold(k) => d.hold(k),
        Command::Release(k) => d.release(k),
        Command::Touch(x, y) => d.touch(*x, *y),
        Command::Type(t) => d.type_text(t),
        Command::Wait(p, t) => d.wait_until(p, *t).map(|_| ()),
        Command::Expect(p) => d.expect(p),
        Command::Mark => {
            d.mark();
            Ok(())
        }
        Command::MarkEntropy => {
            d.mark_entropy();
            Ok(())
        }
        Command::Entropy(src, ctr, op, n) => {
            let i = source_index(d, src).ok_or_else(|| {
                let names: Vec<&str> = d
                    .wallet()
                    .model()
                    .entropy_sources()
                    .map(|c| c.part)
                    .collect();
                DriveError::Unsupported(format!(
                    "no entropy source {src:?}; this model has {names:?}"
                ))
            })?;
            let c = d.entropy_since_mark().get(i).copied().unwrap_or_default();
            let v = match ctr {
                Counter::Draws => c.draws,
                Counter::Delivered => c.delivered,
                Counter::Internal => c.internal,
            };
            if op.holds(v, *n) {
                Ok(())
            } else {
                Err(DriveError::Failed {
                    what: format!("entropy {src} {ctr:?} {} {n}", op.as_str()),
                    seen: format!("{v}"),
                })
            }
        }
        Command::Png(name) => host
            .save(name, &d.png())
            .map_err(|e| DriveError::Unsupported(format!("cannot save {name}: {e}"))),
        Command::Show => {
            let mut l = format!("t={} ms {}", d.now_ns() / 1_000_000, d.describe());
            if d.font().is_none() {
                l += " (no font)";
            }
            host.log(&l);
            log.push(l);
            Ok(())
        }
        Command::KeyTime(down, gap) => {
            d.key_down_ns = *down;
            d.key_gap_ns = *gap;
            Ok(())
        }
        Command::Snapshot(_) => Err(DriveError::Unsupported(
            "snapshots: the Wallet trait has no snapshot/restore yet".into(),
        )),
        Command::UsbSend(b) => {
            d.wallet_mut().usb_send(b);
            Ok(())
        }
        Command::UsbExpect(want, t) => {
            let mut got = Vec::new();
            let start = d.now_ns();
            while got.len() < want.len() && d.now_ns() - start < *t {
                d.run(d.poll_ns)?;
                got.extend_from_slice(&d.wallet_mut().usb_take());
            }
            if got.starts_with(want) {
                Ok(())
            } else {
                Err(DriveError::Failed {
                    what: format!("usb {}", hex(want)),
                    seen: format!("usb {}", hex(&got)),
                })
            }
        }
        Command::Card(op) => card(d, op, host),
    }
}

fn card_err(e: impl core::fmt::Display) -> DriveError {
    DriveError::Unsupported(format!("card: {e}"))
}

/// A `card` step on slot 0.
fn card(d: &mut Driver, op: &CardOp, host: &mut dyn Host) -> Result<(), DriveError> {
    match op {
        CardOp::Insert(f) if f != "blank" => {
            let img = host.load(f).map_err(card_err)?;
            d.wallet_mut()
                .insert_card(0, &img)
                .map_err(DriveError::Wallet)
        }
        CardOp::Eject => d
            .wallet_mut()
            .eject_card(0)
            .map(drop)
            .map_err(DriveError::Wallet),
        CardOp::Save(f) => {
            let img = d
                .wallet()
                .card(0)
                .ok_or_else(|| card_err("the slot is empty"))?;
            host.save(f, &img).map_err(card_err)
        }
        _ => card_files(d, op, host),
    }
}

/// The `card` steps that read or write files on the card. The FAT layer
/// ([`crate::fat`]) is behind the `fat` feature (not in the browser build).
#[cfg(not(feature = "fat"))]
fn card_files(_: &mut Driver, _: &CardOp, _: &mut dyn Host) -> Result<(), DriveError> {
    Err(card_err(
        "files on a card need the `fat` feature (not in the browser build)",
    ))
}

/// The `card` steps that read or write files on the card.
#[cfg(feature = "fat")]
fn card_files(d: &mut Driver, op: &CardOp, host: &mut dyn Host) -> Result<(), DriveError> {
    use crate::fat;
    let blank = || fat::format(fat::DEFAULT_CARD, "").map_err(card_err);
    match op {
        CardOp::Put(name, f) => {
            let data = host.load(f).map_err(card_err)?;
            let mut img = match d.wallet().card(0) {
                Some(_) => d.wallet_mut().eject_card(0).map_err(DriveError::Wallet)?,
                None => blank()?,
            };
            fat::write(&mut img, name, &data).map_err(card_err)?;
            d.wallet_mut()
                .insert_card(0, &img)
                .map_err(DriveError::Wallet)
        }
        CardOp::Get(pattern, f) => {
            let img = d
                .wallet()
                .card(0)
                .ok_or_else(|| card_err("the slot is empty"))?;
            let name = fat::find(&img, pattern).map_err(card_err)?;
            let data = fat::read(&img, &name).map_err(card_err)?;
            host.log(&format!("card: {name} ({} bytes) -> {f}", data.len()));
            host.save(f, &data).map_err(card_err)
        }
        CardOp::Expect(pattern, t) => {
            const POLL: u64 = super::ms(500);
            let start = d.now_ns();
            loop {
                let seen = match d.wallet().card(0) {
                    None => String::from("the slot is empty"),
                    Some(img) => match fat::find(&img, pattern) {
                        Ok(_) => return Ok(()),
                        Err(e) => e.0,
                    },
                };
                let waited = d.now_ns() - start;
                if waited >= *t {
                    return Err(DriveError::Failed {
                        what: format!("card {pattern}"),
                        seen,
                    });
                }
                d.run(POLL.min(*t - waited))?;
            }
        }
        // `insert blank`; the others are handled by `card`.
        _ => {
            let img = blank()?;
            d.wallet_mut()
                .insert_card(0, &img)
                .map_err(DriveError::Wallet)
        }
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Run a scenario's steps on a driver (the header has been applied by the
/// caller: the wallet built from `model`/`image`, the font set). Stops at the
/// first failure.
pub fn run(s: &Scenario, d: &mut Driver, host: &mut dyn Host) -> Outcome {
    let mut out = Outcome::default();
    if s.seed.is_some() {
        let l = String::from(
            "note: `seed` is recorded but not applied (the Wallet trait has no seed input yet)",
        );
        host.log(&l);
        out.log.push(l);
    }
    for st in &s.steps {
        let r = step(d, &st.command, host, &mut out.log);
        let failed = r.is_err();
        out.steps.push(StepResult {
            line: st.line,
            source: st.source.clone(),
            at_ns: d.now_ns(),
            error: r.err().map(|e| e.to_string()),
        });
        if failed {
            break;
        }
    }
    out.virtual_ns = d.now_ns();
    out.final_hash = d.frame_hash();
    out.final_png = d.png();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::tests::{Fake, font};

    #[test]
    fn durations() {
        assert_eq!(parse_duration("30s"), Some(30_000_000_000));
        assert_eq!(parse_duration("500ms"), Some(500_000_000));
        assert_eq!(parse_duration("250"), Some(250_000_000));
        assert_eq!(parse_duration("1.5s"), Some(1_500_000_000));
        assert_eq!(parse_duration("2m"), Some(120_000_000_000));
        assert_eq!(parse_duration("3h"), None);
    }

    #[test]
    fn parses_and_reports_every_bad_line() {
        let s = parse(
            "model coldcard-mk3 # comment\n\
             image fw:3.0.6\n\
             boot until screen ~ \"Choose PIN\" within 30s\n\
             expect not region 0 0 10 10 == 00ff\n\
             expect screen changed within 1s\n\
             expect entropy stm32 delivered >= 32\n\
             usb send 01 02\n",
        )
        .unwrap();
        assert_eq!(s.model.as_deref(), Some("coldcard-mk3"));
        assert_eq!(s.steps.len(), 5);
        assert_eq!(
            s.steps[0].command,
            Command::Wait(Predicate::Text("Choose PIN".into()), 30_000_000_000)
        );
        assert!(matches!(
            &s.steps[1].command,
            Command::Expect(Predicate::Not(p)) if matches!(**p, Predicate::RegionHash(_, 0xff))
        ));
        assert!(matches!(
            s.steps[2].command,
            Command::Wait(Predicate::Changed, _)
        ));
        assert_eq!(s.steps[4].command, Command::UsbSend(alloc::vec![1, 2]));

        let e = parse("press\nfrobnicate\nwait screen lit\nok 1\nexpect screen ~ \"x").unwrap_err();
        let lines: Vec<usize> = e.iter().map(|e| e.line).collect();
        assert_eq!(lines, [1, 2, 3, 4, 5], "{e:?}");
    }

    #[test]
    fn runs_and_stops_at_the_first_failure() {
        let s = parse(
            "seed 1\n\
             wait screen ~ \"HI\" within 2s\n\
             mark entropy\n\
             press 1\n\
             type 2\n\
             expect screen ~ \"OK\"\n\
             expect entropy STM32L496RGT6 draws >= 100\n\
             png end.png\n\
             show\n\
             expect screen ~ \"nope\"\n\
             press 1\n",
        )
        .unwrap();
        let mut d = Driver::new(Box::new(Fake::new()));
        d.set_font(Some(font()));
        let mut host = MemoryHost::default();
        let o = run(&s, &mut d, &mut host);
        assert!(!o.passed());
        let f = o.failure().unwrap();
        assert_eq!(f.line, 10);
        assert!(f.error.as_ref().unwrap().contains("nope"), "{f:?}");
        assert_eq!(o.steps.len(), 9);
        assert_eq!(host.files[0].0, "end.png");
        assert!(
            host.log.iter().any(|l| l.contains("HI | OK")),
            "{:?}",
            host.log
        );
        assert!(o.virtual_ns >= 500_000_000);
    }

    /// A wallet with a card slot that "signs" a PSBT: two seconds after a
    /// card with `unsigned.psbt` goes in, `unsigned-signed.psbt` appears on
    /// it, as a Coldcard writes it.
    #[derive(Debug)]
    struct Signer {
        fake: Fake,
        card: Option<Vec<u8>>,
        since: u64,
    }

    impl crate::wallet::Wallet for Signer {
        fn model(&self) -> &'static crate::catalog::Model {
            self.fake.model()
        }
        fn run_for(&mut self, ns: u64) -> crate::Result<()> {
            self.since += ns;
            if self.since >= 2_000_000_000
                && let Some(img) = self.card.as_mut()
                && let Ok(tx) = crate::fat::read(img, "unsigned.psbt")
                && crate::fat::read(img, "unsigned-signed.psbt").is_err()
            {
                let mut signed = tx;
                signed.extend_from_slice(b"+sig");
                crate::fat::write(img, "unsigned-signed.psbt", &signed).unwrap();
            }
            self.fake.run_for(ns)
        }
        fn frame(&self) -> crate::wallet::Frame<'_> {
            self.fake.frame()
        }
        fn input(&mut self, ev: crate::wallet::InputEvent) {
            self.fake.input(ev);
        }
        fn entropy(&self) -> Vec<crate::wallet::EntropyCount> {
            self.fake.entropy()
        }
        fn usb_take(&mut self) -> Box<[u8]> {
            Box::new([])
        }
        fn usb_send(&mut self, _: &[u8]) {}
        fn card_slots(&self) -> usize {
            1
        }
        fn insert_card(&mut self, _: usize, image: &[u8]) -> crate::Result<()> {
            self.card = Some(image.to_vec());
            self.since = 0;
            Ok(())
        }
        fn card(&self, _: usize) -> Option<Vec<u8>> {
            self.card.clone()
        }
        fn eject_card(&mut self, _: usize) -> crate::Result<Vec<u8>> {
            self.card.take().ok_or(crate::Error::Unimplemented("empty"))
        }
    }

    #[test]
    fn card_steps_put_a_psbt_on_and_take_the_signed_one_off() {
        let s = parse(
            "card put unsigned.psbt tx.psbt\n\
             card expect *-signed.psbt within 5s\n\
             card get *-signed.psbt out.psbt\n\
             card save card.img\n\
             card eject\n\
             card get *-signed.psbt again.psbt\n",
        )
        .unwrap();
        assert_eq!(
            s.steps[0].command,
            Command::Card(CardOp::Put("unsigned.psbt".into(), "tx.psbt".into()))
        );
        assert_eq!(
            s.steps[1].command,
            Command::Card(CardOp::Expect("*-signed.psbt".into(), 5_000_000_000))
        );
        let mut d = Driver::new(Box::new(Signer {
            fake: Fake::new(),
            card: None,
            since: 0,
        }));
        let mut host = MemoryHost {
            inputs: alloc::vec![("tx.psbt".into(), b"psbt-bytes".to_vec())],
            ..MemoryHost::default()
        };
        let o = run(&s, &mut d, &mut host);
        // The last step fails: the card is out.
        assert_eq!(o.failure().map(|f| f.line), Some(6), "{:?}", o.steps);
        assert!(o.steps[1].at_ns >= 2_000_000_000, "{:?}", o.steps);
        assert_eq!(
            host.files[0],
            ("out.psbt".into(), b"psbt-bytes+sig".to_vec())
        );
        assert_eq!(host.files[1].0, "card.img");
        assert_eq!(host.files[1].1.len(), crate::fat::DEFAULT_CARD);
        assert!(parse("card frob\n").is_err());
        assert!(parse("card insert\n").is_err());
    }
}
