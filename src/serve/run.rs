//! Scenario runs over the WebSocket: the page picks a `.wlt` file, the server
//! runs it with the same runner as `wltemu script` ([`script::run_observed`])
//! on a thread of its own, and streams what happens: the screen, each step,
//! variables, log lines, host-process output, files, every message of a
//! Trezor host session (through the driver's [`Watch::wire`]), and the report
//! at the end. `docs/automation.md` ("Scenarios from the web UI") has the protocol.
//!
//! Finding, loading and setting up a scenario (its image, `fw:` versions from
//! the firmware cache, the bootloader, the font, the host that runs its host
//! commands) is the front end's: the CLI hands the server a [`Scenarios`]
//! that does it exactly as `wltemu script` does. This module only runs what
//! it is given and reports.

use std::fmt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::session::Event;
use crate::drive::report::{self, VersionRun};
use crate::drive::script::{self, Command, Host, Observer, Scenario, Step, StepResult};
use crate::drive::{Attachment, Driver, Watch};
use crate::json;
use crate::wallet::Wallet;

/// Where the server's scenarios come from, and how one is set up to run.
/// The CLI implements it over a directory (`wltemu serve --scenarios DIR`).
pub trait Scenarios: Send + Sync + fmt::Debug {
    /// Every scenario offered, by path relative to the scenarios root.
    fn list(&self) -> Result<Vec<Listing>, String>;
    /// A scenario's text, for the page to show. `path` is as listed.
    fn source(&self, path: &str) -> Result<String, String>;
    /// Load a scenario and build what runs it: the wallet (in a [`Driver`],
    /// font set) and the [`Host`] for its side effects, files saved under
    /// [`RunRequest::out_dir`]. May take a while (a firmware download).
    fn prepare(&self, req: RunRequest) -> Result<Prepared, String>;
}

/// One scenario in [`Scenarios::list`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    /// Its path under the scenarios root, `/`-separated.
    pub path: String,
    /// The first comment line of the file, if it starts with one.
    pub title: String,
    /// `model <id>`.
    pub model: Option<String>,
    /// `image <spec>`.
    pub image: Option<String>,
    /// How many steps (after `include`).
    pub steps: usize,
    /// Whether it has steps only a front end with processes and sockets can
    /// run (`host ...`, `bridge`): the browser alone cannot.
    pub host_steps: bool,
    /// Why it does not parse, if it does not.
    pub error: Option<String>,
}

impl Listing {
    /// The listing of a scenario at `path` with this text, parsed as `parsed`.
    pub fn of(path: &str, text: &str, parsed: Result<&Scenario, String>) -> Listing {
        let title = text
            .lines()
            .map(str::trim)
            .take_while(|l| l.is_empty() || l.starts_with('#'))
            .find_map(|l| l.strip_prefix('#').map(str::trim))
            .unwrap_or("")
            .to_string();
        match parsed {
            Ok(s) => Listing {
                path: path.into(),
                title,
                model: s.model.clone(),
                image: s.image.clone(),
                steps: s.steps.len(),
                host_steps: s.steps.iter().any(|st| needs_host(&st.command)),
                error: None,
            },
            Err(e) => Listing {
                path: path.into(),
                title,
                error: Some(e),
                ..Listing::default()
            },
        }
    }
}

/// Steps the browser has no way to run.
fn needs_host(c: &Command) -> bool {
    matches!(
        c,
        Command::HostStart(..)
            | Command::HostRun(..)
            | Command::HostWait(..)
            | Command::HostSend(..)
            | Command::HostType(..)
            | Command::HostKill(..)
            | Command::HostExit(..)
            | Command::HostOutput(..)
            | Command::Bridge(..)
    ) || matches!(
        c,
        Command::BreakIf(script::Cond::HostExited(_) | script::Cond::HostOutput(..))
            | Command::Capture {
                from: script::Source::HostOutput(_),
                ..
            }
    )
}

/// Whether `path` may name a scenario: relative, `/`-separated, no `..`, no
/// hidden segment, a `.wlt` file. What the page sends is checked with this
/// before it reaches [`Scenarios`].
pub fn safe_path(path: &str) -> bool {
    path.ends_with(".wlt")
        && !path.starts_with('/')
        && path
            .split('/')
            .all(|s| !s.is_empty() && !s.starts_with('.') && !s.contains(['\\', '\0', ':']))
}

/// The image a run uses instead of the scenario's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImageChoice {
    /// A published image, `fw:<version>[:factory]`.
    Spec(String),
    /// Bytes the page sent (a file the user picked).
    Bytes(Vec<u8>),
}

/// What the page asked to run.
#[derive(Debug, Clone)]
pub struct RunRequest {
    /// The scenario, as listed ([`safe_path`] holds).
    pub path: String,
    /// The image, if not the scenario's.
    pub image: Option<ImageChoice>,
    /// The machine seed, if not the scenario's `seed`.
    pub seed: Option<u64>,
    /// Where the run's files go (`png`, `card get`, `final.png`); the server
    /// serves them at `/runs/<id>/<name>`.
    pub out_dir: PathBuf,
}

/// A scenario ready to run.
pub struct Prepared {
    /// The steps.
    pub scenario: Scenario,
    /// The model it runs on.
    pub model: String,
    /// The image, as a label (`3.0.6`, a file name).
    pub image: String,
    /// The wallet, booted from the image, font set.
    pub driver: Driver,
    /// Its side effects.
    pub host: Box<dyn Host + Send>,
}

impl fmt::Debug for Prepared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prepared")
            .field("model", &self.model)
            .field("image", &self.image)
            .field("steps", &self.scenario.steps.len())
            .finish_non_exhaustive()
    }
}

/// What a run sends to its session.
#[derive(Debug)]
pub(super) enum RunMsg {
    /// A `{"push":"run",...}` message.
    Text(String),
    /// The last one of the run.
    Done(String),
    /// The screen.
    Frame {
        /// Width.
        width: u16,
        /// Height.
        height: u16,
        /// Frame generation.
        generation: u64,
        /// RGBA8888.
        rgba: Vec<u8>,
    },
}

/// Minimum wall time between screen updates (~60 Hz), as for a session.
const FRAME_EVERY: Duration = Duration::from_millis(16);
/// Wall time between status messages and polls of host-process output.
const STATUS_EVERY: Duration = Duration::from_millis(200);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A run in progress, as its session holds it.
#[derive(Debug)]
pub(super) struct Handle {
    /// Its id: the `run` of its messages, the `<id>` of its files' URLs.
    pub id: u64,
    stop: Arc<AtomicBool>,
}

impl Handle {
    /// Ask it to stop: it ends within one watch slice (10 ms of virtual time)
    /// or before its next step, failing with `stopped`.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Options of a run beyond the [`RunRequest`].
#[derive(Debug, Clone, Copy)]
pub(super) struct Pace {
    /// Virtual seconds per wall second; 0 = as fast as the host goes.
    pub factor: f64,
}

/// Start a run on its own thread; what happens goes to `tx` as
/// [`Event::Run`]. `runs_dir/<id>` is its output directory.
pub(super) fn start(
    lib: Arc<dyn Scenarios>,
    mut req: RunRequest,
    runs_dir: &std::path::Path,
    pace: Pace,
    tx: Sender<Event>,
) -> Handle {
    let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
    req.out_dir = runs_dir.join(id.to_string());
    let stop = Arc::new(AtomicBool::new(false));
    let h = Handle {
        id,
        stop: stop.clone(),
    };
    std::thread::spawn(move || {
        let tx2 = tx.clone();
        let out = Out { tx, id };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            execute(lib, req, &out, stop, pace)
        }));
        if r.is_err() {
            let _ = tx2.send(Event::Run(RunMsg::Done(format!(
                "{{\"push\":\"run\",\"run\":{id},\"event\":\"done\",\"passed\":false,\"error\":\"the run panicked\"}}"
            ))));
        }
    });
    h
}

/// The channel to the session, with the run's id.
#[derive(Clone)]
struct Out {
    tx: Sender<Event>,
    id: u64,
}

impl Out {
    /// Send `{"push":"run","run":id,"event":<event>` + `rest` + `}`; `rest`
    /// is `,"key":value...` or empty.
    fn event(&self, event: &str, rest: &str) {
        let _ = self.tx.send(Event::Run(RunMsg::Text(format!(
            "{{\"push\":\"run\",\"run\":{},\"event\":\"{event}\"{rest}}}",
            self.id
        ))));
    }

    fn frame(&self, w: &dyn Wallet) {
        let f = w.frame();
        let _ = self.tx.send(Event::Run(RunMsg::Frame {
            width: f.width,
            height: f.height,
            generation: f.generation,
            rgba: f.rgba.to_vec(),
        }));
    }

    fn url(&self, name: &str) -> String {
        format!("/runs/{}/{name}", self.id)
    }
}

impl fmt::Debug for Out {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "run {}", self.id)
    }
}

fn js(s: &str) -> String {
    let mut o = String::new();
    json::string(&mut o, s);
    o
}

fn ms(ns: u64) -> u64 {
    ns / 1_000_000
}

fn execute(lib: Arc<dyn Scenarios>, req: RunRequest, out: &Out, stop: Arc<AtomicBool>, pace: Pace) {
    let wall = Instant::now();
    out.event("preparing", &format!(",\"path\":{}", js(&req.path)));
    let path = req.path.clone();
    let seed = req.seed;
    let p = match lib.prepare(req) {
        Ok(p) => p,
        Err(e) => {
            let _ = out.tx.send(Event::Run(RunMsg::Done(format!(
                "{{\"push\":\"run\",\"run\":{},\"event\":\"done\",\"passed\":false,\"error\":{}}}",
                out.id,
                js(&e)
            ))));
            return;
        }
    };
    let Prepared {
        scenario,
        model,
        image,
        mut driver,
        host,
    } = p;
    let mut steps = String::from("[");
    for (i, st) in scenario.steps.iter().enumerate() {
        if i > 0 {
            steps.push(',');
        }
        steps += &format!(
            "{{\"index\":{i},\"line\":{},\"source\":{}}}",
            st.line,
            js(&st.source)
        );
    }
    steps.push(']');
    out.event(
        "started",
        &format!(
            ",\"path\":{},\"model\":{},\"image\":{},\"seed\":{},\"files\":{},\"steps\":{steps}",
            js(&path),
            js(&model),
            js(&image),
            seed.or(scenario.seed)
                .map_or_else(|| "null".into(), |s| format!("\"{s}\"")),
            js(&out.url(""))
        ),
    );
    out.frame(driver.wallet());

    let shared = Arc::new(Mutex::new(Shared {
        host,
        procs: Vec::new(),
        out: out.clone(),
    }));
    driver.set_watch(Some(Box::new(Live {
        out: out.clone(),
        stop: stop.clone(),
        shared: shared.clone(),
        pace,
        wall: Instant::now(),
        last_frame: Instant::now(),
        sent_gen: driver.wallet().frame().generation,
        last_status: Instant::now(),
        status_ns: 0,
        wire: 0,
    })));
    let mut proxy = Proxy(shared.clone());
    let mut obs = Steps {
        out: out.clone(),
        stop: stop.clone(),
        shared: shared.clone(),
    };
    let o = script::run_observed(&scenario, &mut driver, &mut proxy, &mut obs);
    driver.set_watch(None);
    out.frame(driver.wallet());
    // The last screen, as `wltemu script` keeps it.
    let _ = proxy.save("final.png", &o.final_png);
    let mut sh = shared.lock().unwrap_or_else(|e| e.into_inner());
    sh.poll();
    let cancelled = stop.load(Ordering::Relaxed);
    let wall_ms = wall.elapsed().as_millis() as u64;
    let failure = o.failure().map_or_else(
        || "null".to_string(),
        |f| {
            format!(
                "{{\"line\":{},\"source\":{},\"error\":{}}}",
                f.line,
                js(&f.source),
                js(f.error.as_deref().unwrap_or(""))
            )
        },
    );
    let passed = o.passed();
    let (virtual_ms, final_hash) = (ms(o.virtual_ns), o.final_hash);
    // The report `wltemu matrix` writes, for a matrix of one.
    let run = VersionRun {
        version: image,
        sha256: String::new(),
        verified: false,
        outcome: Ok(o),
        wall_ms,
        screen: None,
    };
    let rep = report::json(&model, &path, &[run]);
    let _ = sh.host.save("report.json", rep.as_bytes());
    // Host processes still running are stopped (the host's drop).
    drop(sh);
    drop(proxy);
    drop(obs);
    drop(driver);
    drop(shared);
    let _ = out.tx.send(Event::Run(RunMsg::Done(format!(
        "{{\"push\":\"run\",\"run\":{},\"event\":\"done\",\"passed\":{passed},\"cancelled\":{cancelled},\"virtualMs\":{virtual_ms},\"wallMs\":{wall_ms},\"finalHash\":\"{final_hash:016x}\",\"failure\":{failure},\"report\":{rep}}}",
        out.id
    ))));
}

/// The run's host, shared by the [`Proxy`] the steps use and the [`Live`]
/// watch that polls host-process output while the wallet runs.
struct Shared {
    host: Box<dyn Host + Send>,
    /// Host processes started, and how much of their output was sent.
    procs: Vec<(String, usize)>,
    out: Out,
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?} host, processes {:?}", self.out, self.procs)
    }
}

impl Shared {
    /// Send what host processes wrote since the last poll.
    fn poll(&mut self) {
        for (name, sent) in &mut self.procs {
            let Ok(o) = self.host.output(name) else {
                continue;
            };
            if o.len() > *sent && o.is_char_boundary(*sent) {
                self.out.event(
                    "output",
                    &format!(",\"proc\":{},\"text\":{}", js(name), js(&o[*sent..])),
                );
                *sent = o.len();
            }
        }
    }
}

/// The [`Host`] the steps see: the front end's, reporting as it goes.
#[derive(Debug)]
struct Proxy(Arc<Mutex<Shared>>);

impl Proxy {
    fn with<T>(&self, f: impl FnOnce(&mut Shared) -> T) -> T {
        f(&mut self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

impl Host for Proxy {
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        self.with(|s| {
            s.host.save(name, bytes)?;
            s.out.event(
                "file",
                &format!(
                    ",\"name\":{},\"url\":{},\"bytes\":{}",
                    js(name),
                    js(&s.out.url(name)),
                    bytes.len()
                ),
            );
            Ok(())
        })
    }
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.with(|s| s.host.load(name))
    }
    fn log(&mut self, line: &str) {
        self.with(|s| {
            s.host.log(line);
            // The runner logs a process's output as `[name] <line>` once it
            // exits; the page has had it already, as `output`, live. Its
            // `[name] exit <code>` line is news.
            let echo = s.procs.iter().any(|(n, _)| {
                line.strip_prefix('[')
                    .and_then(|l| l.strip_prefix(n.as_str()))
                    .and_then(|l| l.strip_prefix("] "))
                    .is_some_and(|rest| !rest.starts_with("exit "))
            });
            if !echo {
                s.out.event("log", &format!(",\"line\":{}", js(line)));
            }
        })
    }
    fn start(&mut self, name: &str, cmd: &str, env: &[(String, String)]) -> Result<(), String> {
        self.with(|s| {
            s.host.start(name, cmd, env)?;
            match s.procs.iter_mut().find(|(n, _)| n == name) {
                Some(p) => p.1 = 0,
                None => s.procs.push((name.into(), 0)),
            }
            s.out.event(
                "proc",
                &format!(",\"proc\":{},\"cmd\":{}", js(name), js(cmd)),
            );
            Ok(())
        })
    }
    fn exited(&mut self, name: &str) -> Result<Option<i32>, String> {
        self.with(|s| s.host.exited(name))
    }
    fn output(&mut self, name: &str) -> Result<String, String> {
        self.with(|s| s.host.output(name))
    }
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        self.with(|s| s.host.write(name, text))
    }
    fn kill(&mut self, name: &str) -> Result<(), String> {
        self.with(|s| s.host.kill(name))
    }
    fn bridge(&mut self, spec: &str) -> Result<Box<dyn Attachment>, String> {
        self.with(|s| s.host.bridge(spec))
    }
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        self.with(|s| s.host.post(url, body, headers))
    }
}

/// Watches the wallet inside steps: the screen, the clock, host output, the
/// stop button, and the pace.
#[derive(Debug)]
struct Live {
    out: Out,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    pace: Pace,
    /// Pacing baseline (virtual 0).
    wall: Instant,
    last_frame: Instant,
    sent_gen: u64,
    last_status: Instant,
    status_ns: u64,
    /// Trezor wire messages sent so far (the next one's `index`).
    wire: usize,
}

impl Watch for Live {
    fn wire(&mut self, l: &crate::drive::trezor::Logged) {
        let mut o = String::from(",\"entry\":");
        crate::drive::trezor::live::logged_json(&mut o, self.wire, l);
        self.wire += 1;
        self.out.event("wire", &o);
    }

    fn tick(&mut self, w: &dyn Wallet, now_ns: u64) -> Result<(), String> {
        if self.stop.load(Ordering::Relaxed) {
            return Err("by the front end".into());
        }
        let g = w.frame().generation;
        if g != self.sent_gen && self.last_frame.elapsed() >= FRAME_EVERY {
            self.sent_gen = g;
            self.last_frame = Instant::now();
            self.out.frame(w);
        }
        if self.last_status.elapsed() >= STATUS_EVERY {
            let wall = self.last_status.elapsed().as_secs_f64();
            let speed = (now_ns - self.status_ns) as f64 / 1e9 / wall;
            self.last_status = Instant::now();
            self.status_ns = now_ns;
            self.out.event(
                "status",
                &format!(
                    ",\"virtualMs\":{},\"speed\":{speed:.4},\"entropy\":{}",
                    ms(now_ns),
                    json::entropy(&w.entropy())
                ),
            );
            self.shared.lock().unwrap_or_else(|e| e.into_inner()).poll();
        }
        if self.pace.factor > 0.0 {
            // Ahead of the wall clock: wait (in short naps, so a stop is
            // seen promptly).
            let due = Duration::from_secs_f64(now_ns as f64 / 1e9 / self.pace.factor);
            while self.wall.elapsed() < due {
                if self.stop.load(Ordering::Relaxed) {
                    return Err("by the front end".into());
                }
                std::thread::sleep((due - self.wall.elapsed()).min(Duration::from_millis(20)));
            }
        }
        Ok(())
    }
}

/// Reports steps as they start and end.
#[derive(Debug)]
struct Steps {
    out: Out,
    stop: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
}

impl Observer for Steps {
    fn step_started(&mut self, index: usize, step: &Step, at_ns: u64) {
        self.out.event(
            "step",
            &format!(
                ",\"index\":{index},\"line\":{},\"state\":\"running\",\"atMs\":{}",
                step.line,
                ms(at_ns)
            ),
        );
    }
    fn step_finished(&mut self, index: usize, r: &StepResult) {
        self.shared.lock().unwrap_or_else(|e| e.into_inner()).poll();
        let (state, err) = match &r.error {
            None => ("passed", String::new()),
            Some(e) => ("failed", format!(",\"error\":{}", js(e))),
        };
        self.out.event(
            "step",
            &format!(
                ",\"index\":{index},\"line\":{},\"state\":\"{state}\",\"atMs\":{}{err}",
                r.line,
                ms(r.at_ns)
            ),
        );
    }
    fn variable(&mut self, name: &str, value: &str) {
        self.out.event(
            "variable",
            &format!(",\"name\":{},\"value\":{}", js(name), js(value)),
        );
    }
    fn stop_requested(&mut self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        for p in ["a.wlt", "coldcard-mk3/onboarding.wlt", "x/y/z.wlt"] {
            assert!(safe_path(p), "{p}");
        }
        for p in [
            "",
            "/etc/x.wlt",
            "../x.wlt",
            "a/../b.wlt",
            ".hidden/x.wlt",
            "a//b.wlt",
            "a.inc",
            "c:\\x.wlt",
            "a\\..\\b.wlt",
        ] {
            assert!(!safe_path(p), "{p}");
        }
    }

    #[test]
    fn listings() {
        let text = "# Boot it\n# more\nmodel coldcard-mk3\nhost run tool\nrun 1s\n";
        let s = script::parse(text).unwrap();
        let l = Listing::of("a.wlt", text, Ok(&s));
        assert_eq!(l.title, "Boot it");
        assert_eq!(l.model.as_deref(), Some("coldcard-mk3"));
        assert_eq!(l.steps, 2);
        assert!(l.host_steps);
        let l = Listing::of("b.wlt", "model x\n# late\n", Err("line 1: bad".into()));
        assert_eq!(l.title, "");
        assert_eq!(l.error.as_deref(), Some("line 1: bad"));
    }
}
