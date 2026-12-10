//! Run states: a scenario's run written into a save state, so another run
//! continues it (docs/automation.md, "Scenarios from a state").
//!
//! A run state is a `.wltstate` file ([`crate::wallet::state`]): the
//! wallet's `board` section and the driver's `driver` section (its clock),
//! plus two of this module's:
//!
//! - `script`: what the runner carries between steps beyond the driver: the
//!   variables, the last `trezor expect`/`ckcc expect` fields and `rpc`
//!   result, the `host timeout`, the key timings (`keytime`), the screen
//!   `screen changed` compares with, the in-memory `snapshot`s, and a Trezor
//!   host session's settings and clock (it must be idle: nothing queued,
//!   half-received or not yet taken; see [`Session::busy`]).
//! - `prefix` (only in a prefix state, the one a `checkpoint` keeps): where
//!   the run goes on (the step after the `checkpoint`), and the results and
//!   log lines of the steps before it, so a resumed run reports what a full
//!   run reports.
//!
//! Every field is written in a fixed order with the state module's
//! little-endian encoding; a file of another `script` layout is refused.
//!
//! The prefix cache's key ([`key`]) is what decides whether a run may
//! resume from a kept state: the wltemu and rsemu versions, the wallet's
//! identity (model, image, bootloader, machine seed), the font's `space`
//! and `pitch`, the state the run started from, the driver's timings, and
//! every step up to the `checkpoint` (each command as parsed, so comments
//! and spacing do not matter). What a step does is decided by those and by
//! what the font read off the screen, as long as no step before the
//! checkpoint reached outside the machine (a host command, a bridge, an
//! `rpc`, a file read): then the checkpoint keeps nothing.
//!
//! The font's templates are not in the key, so learning glyphs does not
//! throw the kept states away. Instead the `prefix` section keeps every
//! glyph read before the checkpoint with what it read as
//! ([`Driver::record_reads`]), and a run resumes from it only if its own
//! font reads each of them alike ([`Driver::reads_differ`]): then every
//! text the steps read, and so every step, came out as it would have with
//! this font (a font's reading of a screen is its segmentation, decided by
//! the bitmap and `pitch`, the spaces, by `space`, and each glyph's
//! reading), and the resumed run is the run this font makes.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use super::super::GlyphReads;
use super::super::proto::{Fields, Schema, Value};
use super::super::trezor::Session;
use super::{Command, DriveError, Driver, Scenario, State, StepResult};
use crate::wallet::state::{
    FORMAT, RSEMU_VERSION, Reader, StateFile, WLTEMU_VERSION, Writer, fnv128,
};

/// The `script` section's layout version.
const LAYOUT: u32 = 2;
/// The `prefix` section's layout version (2: the glyph reads).
const PREFIX_LAYOUT: u32 = 2;
/// The run state's own section.
const SCRIPT: &str = "script";
/// The prefix section.
const PREFIX: &str = "prefix";
/// How deep a message may nest in a kept `trezor expect` result.
const MAX_DEPTH: usize = 32;

/// What a prefix state adds: where the run goes on and what ran before.
#[derive(Debug, Default)]
pub(super) struct Prefix {
    /// The step to go on with (the one after the `checkpoint`).
    pub next: usize,
    /// The results of the steps before it, with each step's index.
    pub results: Vec<(usize, StepResult)>,
    /// The run's log lines so far.
    pub log: Vec<String>,
    /// Every glyph read off the screen so far, and what it read as.
    pub reads: GlyphReads,
}

/// Why the run cannot be written into a run state now, if it cannot.
fn not_now(d: &Driver) -> Option<String> {
    let session = d.attachment::<Session>();
    if let Some(why) = session.and_then(Session::busy) {
        return Some(format!("the trezor host session is busy ({why})"));
    }
    let others: Vec<String> = d
        .attachments()
        .into_iter()
        .filter(|a| session.is_none() || a != "trezor host session")
        .collect();
    if !others.is_empty() {
        return Some(format!(
            "{} attached (only a trezor host session is kept)",
            others.join(", ")
        ));
    }
    None
}

/// The run state's bytes: the driver's save state with the `script`
/// section (and `prefix`, when given).
pub(super) fn save(d: &Driver, st: &State, prefix: Option<&Prefix>) -> Result<Vec<u8>, DriveError> {
    if let Some(why) = not_now(d) {
        return Err(DriveError::Failed {
            what: "a run state".into(),
            seen: why,
        });
    }
    let script = encode_script(d, st);
    match prefix {
        None => d.save_state_with(&[(SCRIPT, &script)]),
        Some(p) => {
            let pre = encode_prefix(p);
            d.save_state_with(&[(SCRIPT, &script), (PREFIX, &pre)])
        }
    }
}

fn encode_script(d: &Driver, st: &State) -> Vec<u8> {
    let mut w = Writer::new();
    w.u32(LAYOUT);
    w.u32(st.vars.len() as u32);
    for (n, v) in &st.vars {
        w.str(n);
        w.str(v);
    }
    w.u64(st.host_timeout);
    w.str(&st.rpc_last);
    put_fields(&mut w, &st.trezor_last);
    put_fields(&mut w, &st.ckcc_last);
    w.u64(d.key_down_ns);
    w.u64(d.key_gap_ns);
    w.u64(d.key_settle_ns);
    w.u64(d.poll_ns);
    w.bytes(d.marked_screen());
    match d.attachment::<Session>() {
        None => w.bool(false),
        Some(s) => {
            w.bool(true);
            w.bool(s.auto_button_ack);
            w.bool(s.passphrase.is_some());
            w.str(s.passphrase.as_deref().unwrap_or(""));
            w.u64(s.clock_ns());
        }
    }
    w.u32(st.snapshots.len() as u32);
    for (n, b) in &st.snapshots {
        w.str(n);
        w.bytes(b);
    }
    w.into_vec()
}

fn encode_prefix(p: &Prefix) -> Vec<u8> {
    let mut w = Writer::new();
    w.u64(p.next as u64);
    w.u32(p.results.len() as u32);
    for (i, r) in &p.results {
        w.u64(*i as u64);
        w.u64(r.line as u64);
        w.str(&r.source);
        w.u64(r.at_ns);
    }
    w.u32(p.log.len() as u32);
    for l in &p.log {
        w.str(l);
    }
    w.u32(p.reads.len() as u32);
    for (k, t) in &p.reads {
        w.bytes(k);
        w.bool(t.is_some());
        w.str(t.as_deref().unwrap_or(""));
    }
    w.into_vec()
}

/// The `script` section, read.
struct Script {
    vars: Vec<(String, String)>,
    host_timeout: u64,
    rpc_last: String,
    trezor_last: Fields,
    ckcc_last: Fields,
    key_down_ns: u64,
    key_gap_ns: u64,
    key_settle_ns: u64,
    poll_ns: u64,
    mark: Vec<u8>,
    /// Auto-ack, passphrase, clock.
    session: Option<(bool, Option<String>, u64)>,
    snapshots: Vec<(String, Vec<u8>)>,
}

fn decode_script(b: &[u8]) -> crate::Result<Script> {
    let mut r = Reader::new(b);
    let layout = r.u32()?;
    if layout != LAYOUT {
        return Err(crate::Error::State(format!(
            "a run state of layout {layout}; this wltemu reads layout {LAYOUT}"
        )));
    }
    let n = r.u32()?;
    let mut vars = Vec::new();
    for _ in 0..n {
        let k = r.str()?;
        vars.push((k, r.str()?));
    }
    let host_timeout = r.u64()?;
    let rpc_last = r.str()?;
    let trezor_last = get_fields(&mut r, 0)?;
    let ckcc_last = get_fields(&mut r, 0)?;
    let key_down_ns = r.u64()?;
    let key_gap_ns = r.u64()?;
    let key_settle_ns = r.u64()?;
    let poll_ns = r.u64()?;
    let mark = r.bytes()?.to_vec();
    let session = if r.bool()? {
        let ack = r.bool()?;
        let has = r.bool()?;
        let p = r.str()?;
        Some((ack, has.then_some(p), r.u64()?))
    } else {
        None
    };
    let n = r.u32()?;
    let mut snapshots = Vec::new();
    for _ in 0..n {
        let k = r.str()?;
        snapshots.push((k, r.bytes()?.to_vec()));
    }
    r.end()?;
    Ok(Script {
        vars,
        host_timeout,
        rpc_last,
        trezor_last,
        ckcc_last,
        key_down_ns,
        key_gap_ns,
        key_settle_ns,
        poll_ns,
        mark,
        session,
        snapshots,
    })
}

fn decode_prefix(b: &[u8]) -> crate::Result<Prefix> {
    let mut r = Reader::new(b);
    let next = r.u64()? as usize;
    let n = r.u32()?;
    let mut results = Vec::new();
    for _ in 0..n {
        let i = r.u64()? as usize;
        let line = r.u64()? as usize;
        let source = r.str()?;
        let at_ns = r.u64()?;
        results.push((
            i,
            StepResult {
                line,
                source,
                at_ns,
                error: None,
            },
        ));
    }
    let n = r.u32()?;
    let mut log = Vec::new();
    for _ in 0..n {
        log.push(r.str()?);
    }
    let n = r.u32()?;
    let mut reads = GlyphReads::new();
    for _ in 0..n {
        let k = r.bytes()?.to_vec();
        let known = r.bool()?;
        let t = r.str()?;
        reads.insert(k, known.then_some(t));
    }
    r.end()?;
    Ok(Prefix {
        next,
        results,
        log,
        reads,
    })
}

/// Continue from a run state (or a plain save state: a wallet and a clock,
/// nothing of a run). The file is read whole before anything changes, and
/// a state of another model, image or version is refused as
/// [`Driver::load_state`] refuses it, with nothing changed. Its prefix
/// section, if any.
///
/// With `next`, the state must be a prefix state that goes on at step
/// `next` and whose glyph reads `d`'s font reads alike; otherwise it is
/// refused before anything is loaded, and `d` and `st` are as they were.
pub(super) fn load(
    d: &mut Driver,
    st: &mut State,
    bytes: &[u8],
    next: Option<usize>,
) -> Result<Option<Prefix>, DriveError> {
    let f = StateFile::decode(bytes)?;
    let script = f.section(SCRIPT).map(decode_script).transpose()?;
    let prefix = f.section(PREFIX).map(decode_prefix).transpose()?;
    if let Some(next) = next {
        let refuse = |why: String| DriveError::Failed {
            what: "a prefix state of this run".into(),
            seen: why,
        };
        let p = prefix
            .as_ref()
            .ok_or_else(|| refuse("not a prefix state".into()))?;
        if p.next != next {
            return Err(refuse(format!("not one of step {next}")));
        }
        if let (n @ 1.., Some((was, now))) = d.reads_differ(&p.reads) {
            return Err(refuse(format!(
                "this font reads {n} of the {} glyphs its run read otherwise (one read {was:?} is {now:?} now)",
                p.reads.len()
            )));
        }
    }
    d.load_state_file(bytes)?;
    if let Some(s) = script {
        st.vars = s.vars;
        st.host_timeout = s.host_timeout;
        st.rpc_last = s.rpc_last;
        st.trezor_last = s.trezor_last;
        st.ckcc_last = s.ckcc_last;
        st.snapshots = s.snapshots;
        d.key_down_ns = s.key_down_ns;
        d.key_gap_ns = s.key_gap_ns;
        d.key_settle_ns = s.key_settle_ns;
        d.poll_ns = s.poll_ns;
        if !s.mark.is_empty() {
            d.set_marked_screen(s.mark);
        }
        if let Some((ack, pass, clock)) = s.session {
            let mut sess = Session::new(session_schema(d));
            sess.auto_button_ack = ack;
            sess.passphrase = pass;
            sess.set_clock_ns(clock);
            d.attach(alloc::boxed::Box::new(sess));
        }
    }
    Ok(prefix)
}

/// The schema `trezor start` speaks to this wallet.
pub(super) fn session_schema(d: &Driver) -> &'static Schema {
    crate::drive::keepkey::schema_for(d.wallet().model())
        .unwrap_or(&crate::drive::trezor::schema::SCHEMA)
}

fn put_fields(w: &mut Writer, f: &Fields) {
    w.u32(f.len() as u32);
    for (n, v) in f {
        w.str(n);
        match v {
            Value::Int(i) => {
                w.u8(0);
                w.u64(*i as u64);
            }
            Value::Bool(b) => {
                w.u8(1);
                w.bool(*b);
            }
            Value::Str(s) => {
                w.u8(2);
                w.str(s);
            }
            Value::Bytes(b) => {
                w.u8(3);
                w.bytes(b);
            }
            Value::Enum(name, i) => {
                w.u8(4);
                w.str(name.unwrap_or(""));
                w.u64(*i as u64);
            }
            Value::Msg(m) => {
                w.u8(5);
                put_fields(w, m);
            }
        }
    }
}

fn get_fields(r: &mut Reader<'_>, depth: usize) -> crate::Result<Fields> {
    let bad = |what: &str| crate::Error::State(format!("run state: {what}"));
    if depth > MAX_DEPTH {
        return Err(bad("fields nest too deep"));
    }
    let n = r.u32()?;
    let mut f = Vec::new();
    for _ in 0..n {
        let name = r.str()?;
        let v = match r.u8()? {
            0 => Value::Int(r.u64()? as i64),
            1 => Value::Bool(r.bool()?),
            2 => Value::Str(r.str()?),
            3 => Value::Bytes(r.bytes()?.to_vec()),
            4 => {
                let e = r.str()?;
                Value::Enum(enum_name(&e), r.u64()? as i64)
            }
            5 => Value::Msg(get_fields(r, depth + 1)?),
            t => return Err(bad(&format!("unknown field type {t}"))),
        };
        f.push((name, v));
    }
    Ok(f)
}

/// An enum value's name as the schemas spell it (they hold the `'static`
/// names the decoder gave out).
fn enum_name(name: &str) -> Option<&'static str> {
    if name.is_empty() {
        return None;
    }
    [
        &crate::drive::trezor::schema::SCHEMA,
        &crate::drive::keepkey::schema::SCHEMA,
    ]
    .iter()
    .flat_map(|s| s.enums.iter())
    .flat_map(|e| e.values.iter())
    .find(|(n, _)| *n == name)
    .map(|(n, _)| *n)
}

/// FNV-1a 128 of the steps up to and including `upto`, as parsed (each
/// command's form, not its spelling).
pub(super) fn steps_hash(s: &Scenario, upto: usize) -> u128 {
    let mut t = String::new();
    for st in s.steps.iter().take(upto + 1) {
        t += &format!("{:?}\n", st.command);
    }
    fnv128(t.as_bytes())
}

/// The prefix cache key of the `checkpoint` at step `upto`, for a run on
/// `d` as it is before its first step, started from a state of FNV-1a 128
/// `from` (a `state` header) if any. `None` when the wallet's identity is
/// unknown (a board built directly, not from an image).
pub(super) fn key(s: &Scenario, upto: usize, d: &Driver, from: Option<u128>) -> Option<String> {
    let id = d.wallet().identity();
    if id.image.is_empty() {
        return None;
    }
    let mut t = format!(
        "wltemu prefix state {LAYOUT}.{PREFIX_LAYOUT}\nstate format {FORMAT}\nwltemu {WLTEMU_VERSION}\nrsemu {RSEMU_VERSION}\nmodel {}\n{}\n",
        id.model, id.image
    );
    // The font's templates are not in the key: the prefix section's glyph
    // reads stand for them (module documentation). What else decides a
    // reading is.
    if let Some(f) = d.font() {
        t += &format!("font space {} pitch {}\n", f.space, f.pitch);
    }
    if let Some(h) = from {
        t += &format!("from {h:032x}\n");
    }
    t += &format!(
        "timing {} {} {} {} {} {}\nclock {}\nsteps {:032x}\n",
        d.key_down_ns,
        d.key_gap_ns,
        d.key_settle_ns,
        d.poll_ns,
        d.pump_ns,
        d.watch_ns,
        d.now_ns(),
        steps_hash(s, upto)
    );
    Some(format!("{:032x}", fnv128(t.as_bytes())))
}

/// Whether a step reaches outside the machine, so what follows it is not
/// decided by the steps alone (a prefix through it is not kept). A blank
/// card (`card insert blank`) is made by wltemu, not read, so it does not.
pub(super) fn external(c: &Command) -> bool {
    use super::{CameraOp, CardOp};
    matches!(
        c,
        Command::Bridge(_)
            | Command::HostStart(..)
            | Command::HostRun(..)
            | Command::HostWait(..)
            | Command::HostSend(..)
            | Command::HostType(..)
            | Command::HostKill(_)
            | Command::HostExit(..)
            | Command::HostOutput(..)
            | Command::Rpc(_)
            | Command::Card(_, CardOp::Put(..))
            | Command::Camera(CameraOp::Picture(_))
            | Command::Catcard(
                crate::drive::catcard::Step::Sign { .. } | crate::drive::catcard::Step::Upgrade(..)
            )
    ) || matches!(c, Command::Card(_, CardOp::Insert(f)) if f != "blank")
}

/// The steps a matrix may share between scenarios: the FNV-1a 128 of the
/// steps up to a scenario's first `checkpoint` (and its `state` header),
/// or `None` when it has none. Two scenarios with the same value reach the
/// same prefix state on the same image.
pub fn prefix_group(s: &Scenario) -> Option<u128> {
    let i = s
        .steps
        .iter()
        .position(|st| matches!(st.command, Command::Checkpoint(_)))?;
    let mut t = format!("{:032x}", steps_hash(s, i));
    if let Some(f) = &s.state {
        t += f;
    }
    Some(fnv128(t.as_bytes()))
}
