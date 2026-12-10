//! A scenario run as front ends watch it: the steps run with the same runner
//! as `wltemu script` ([`script::run_observed`]) and everything that happens
//! is reported as it happens, as the `{"push":"run",...}` messages
//! `docs/automation.md` ("Scenarios from the web UI") documents: the screen,
//! each step, variables, log lines, host-process output, files, every
//! message of a Trezor host session (through the driver's [`Watch::wire`]),
//! and the report at the end.
//!
//! Where the messages go, and the wall clock they are paced and throttled
//! by, is the front end's [`Sink`]: `wltemu serve` runs [`execute`] on a
//! thread and forwards to its WebSocket; the browser build runs it in a Web
//! Worker and posts to the page. One runner, one protocol, two transports.
//! The wall clock only decides how often the screen is sent and how fast a
//! paced run goes, never what the machine does.

use std::fmt;
use std::sync::{Arc, Mutex};

use super::glyph::Font;
use super::report::{self, VersionRun};
use super::script::{self, Host, Observer, Scenario, Step, StepResult};
use super::{Attachment, Driver, Watch};
use crate::json;
use crate::wallet::{Engine, EngineUsed, Wallet};

/// Where a run's messages go, and the front end's clock.
pub trait Sink: Send + Sync {
    /// A run message (a complete `{"push":"run",...}` JSON text).
    fn text(&self, msg: String);
    /// The last message of the run (`"event":"done"`).
    fn done(&self, msg: String);
    /// The screen changed.
    fn frame(&self, wallet: &dyn Wallet);
    /// The URL a saved file is shown at (the `url` of a `file` message).
    fn file_url(&self, name: &str) -> String;
    /// Wall-clock milliseconds since some fixed point (monotonic).
    fn wall_ms(&self) -> f64;
    /// Whether the front end asked the run to stop.
    fn stopped(&self) -> bool;
    /// Wait up to `ms` of wall time (a paced run ahead of the clock). The
    /// default returns at once: the caller then polls [`Sink::wall_ms`].
    fn nap(&self, ms: f64) {
        let _ = ms;
    }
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
    /// The engine its cores run on, asked for and in effect
    /// ([`open_driver`] answers it); reported in `started` and `done`.
    pub engine: EngineUsed,
    /// Its side effects.
    pub host: Box<dyn Host + Send>,
    /// The font's file, where the front end read it from one (the CLI's
    /// glyph directory; the browser keeps its fonts in the page): named by
    /// the note on glyphs the font lacks ([`script::UnknownGlyphs::note`]).
    pub font_file: Option<String>,
    /// Where the host saves the run's `final.png` on disk, if it does
    /// (`wltemu serve`'s run directory): named by the same note.
    pub final_png: Option<String>,
}

impl fmt::Debug for Prepared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prepared")
            .field("model", &self.model)
            .field("image", &self.image)
            .field("engine", &self.engine)
            .field("steps", &self.scenario.steps.len())
            .finish_non_exhaustive()
    }
}

/// The engine a run asks for: the front end's choice when it has one (the
/// page's per-run `engine`, `--engine`, `WLTEMU_ENGINE`, the matrix's
/// `--engine`), else the scenario's `engine` header, else the interpreter.
pub fn engine_for(chosen: Option<Engine>, s: &Scenario) -> Engine {
    chosen.or(s.engine).unwrap_or_default()
}

/// Build the wallet a scenario runs on: the model, image and boot code, its
/// `seed`, its `resources`, the font, the cores on `engine`
/// ([`engine_for`]). Every front end's scenario runs start here. A `seed`
/// the board cannot take yet is logged to `host` and left out; so is an
/// `engine` it cannot run (the JIT on a board with no ARMv7-M core, in a
/// build without it, or on a host rsemu has no code generator for): the
/// engine is a speed knob and the run is the same on the interpreter. The
/// answer says which engine the cores run on, and why not the one asked.
#[allow(clippy::too_many_arguments)]
pub fn open_driver(
    s: &Scenario,
    model: &str,
    image: &[u8],
    boot: Option<&[u8]>,
    resources: Option<&[u8]>,
    font: Option<Font>,
    engine: Engine,
    host: &mut dyn Host,
) -> Result<(Driver, EngineUsed), String> {
    let mut opts = crate::wallet::OpenOptions {
        boot,
        seed: s.seed,
        resources,
        engine,
    };
    let mut used = EngineUsed {
        asked: engine,
        running: engine,
        why: None,
    };
    let w = loop {
        match crate::wallet::open_opts(model, image, opts) {
            Err(crate::Error::Unimplemented(why))
                if opts.engine != Engine::Interp && why.starts_with("the JIT") =>
            {
                host.log(&format!("note: running on the interpreter: no {why}"));
                opts.engine = Engine::Interp;
                used.running = Engine::Interp;
                used.why = Some(why);
            }
            Err(crate::Error::Unimplemented(why))
                if opts.seed.is_some() && why.starts_with("a machine seed") =>
            {
                host.log(&format!(
                    "note: `seed` is recorded but not applied: no {why}"
                ));
                opts.seed = None;
            }
            r => break r,
        }
    }
    .map_err(|e| format!("{model}: {e}"))?;
    if used.running == Engine::Jit && !Engine::Jit.native() {
        let why = "the JIT on this host (rsemu has no code generator for it; the cores interpret)";
        host.log(&format!("note: running on the interpreter: no {why}"));
        used.running = Engine::Interp;
        used.why = Some(why);
    }
    let mut d = Driver::new(w);
    d.set_font(font);
    Ok((d, used))
}

/// What a run is asked to do beyond the scenario.
#[derive(Debug, Clone, Copy, Default)]
pub struct Options {
    /// The run's id: the `run` of its messages.
    pub id: u64,
    /// The machine seed, if not the scenario's (only reported here: the
    /// [`Prepared`] wallet was built with it).
    pub seed: Option<u64>,
    /// Virtual seconds per wall second; 0 = as fast as the host goes.
    pub pace: f64,
}

/// Minimum wall time between screen updates (~60 Hz).
const FRAME_EVERY_MS: f64 = 16.0;
/// Wall time between status messages and polls of host-process output.
const STATUS_EVERY_MS: f64 = 200.0;

/// Prepare and run a scenario, reporting everything to `sink`: `preparing`,
/// then (if `prepare` succeeds) `started`, the steps and the rest, and
/// always `done` last.
pub fn execute(
    sink: Arc<dyn Sink>,
    path: &str,
    opts: Options,
    prepare: impl FnOnce() -> Result<Prepared, String>,
) {
    let out = Out {
        sink: sink.clone(),
        id: opts.id,
    };
    let wall0 = sink.wall_ms();
    out.event("preparing", &format!(",\"path\":{}", js(path)));
    let p = match prepare() {
        Ok(p) => p,
        Err(e) => {
            sink.done(format!(
                "{{\"push\":\"run\",\"run\":{},\"event\":\"done\",\"passed\":false,\"error\":{}}}",
                out.id,
                js(&e)
            ));
            return;
        }
    };
    let Prepared {
        scenario,
        model,
        image,
        mut driver,
        engine,
        host,
        font_file,
        final_png,
    } = p;
    // `,"engine":...,"engineAsked":...[,"engineNote":...]`, in `started`
    // and `done`.
    let mut eng = String::new();
    engine.json_fields(&mut eng);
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
            ",\"path\":{},\"model\":{},\"image\":{},\"seed\":{},\"files\":{}{eng},\"steps\":{steps}",
            js(path),
            js(&model),
            js(&image),
            opts.seed
                .or(scenario.seed)
                .map_or_else(|| "null".into(), |s| format!("\"{s}\"")),
            js(&sink.file_url(""))
        ),
    );
    sink.frame(driver.wallet());

    let shared = Arc::new(Mutex::new(Shared {
        host,
        procs: Vec::new(),
        out: out.clone(),
    }));
    let now = sink.wall_ms();
    driver.set_watch(Some(Box::new(Live {
        out: out.clone(),
        shared: shared.clone(),
        pace: opts.pace,
        wall: now,
        last_frame: now,
        sent_gen: driver.wallet().frame().generation,
        last_status: now,
        status_ns: 0,
        wire: 0,
    })));
    let mut proxy = Proxy(shared.clone());
    // The run's log says which engine ran it, and why not the one asked.
    proxy.log(&match engine.why {
        None => format!("engine: {}", engine.running),
        Some(why) => format!(
            "engine: {} ({} asked; no {why})",
            engine.running, engine.asked
        ),
    });
    let mut obs = Steps {
        out: out.clone(),
        shared: shared.clone(),
        resumed: None,
    };
    let o = script::run_observed(&scenario, &mut driver, &mut proxy, &mut obs);
    driver.set_watch(None);
    sink.frame(driver.wallet());
    // The last screen, as `wltemu script` keeps it.
    let _ = proxy.save("final.png", &o.final_png);
    // Glyphs on the final screen the font lacks: the note `wltemu script`
    // and `wltemu matrix` print, in the run's log (before `sh` below takes
    // the lock `log` needs) and in `done` (the page puts it in its log).
    let unknown = o.unknown_glyphs.as_ref().map_or_else(String::new, |u| {
        let note = u.note(font_file.as_deref(), final_png.as_deref());
        proxy.log(&note);
        format!(
            ",\"unknownGlyphs\":{{\"count\":{},\"font\":{},\"note\":{}}}",
            u.count,
            js(&u.font),
            js(&note)
        )
    });
    let mut sh = shared.lock().unwrap_or_else(|e| e.into_inner());
    sh.poll();
    let cancelled = sink.stopped();
    let wall_ms = (sink.wall_ms() - wall0).max(0.0) as u64;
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
    let resumed = obs.resumed.take().unwrap_or_else(|| "null".into());
    let (virtual_ms, final_hash) = (ms(o.virtual_ns), o.final_hash);
    // The report `wltemu matrix` writes, for a matrix of one.
    let run = VersionRun {
        version: image,
        sha256: String::new(),
        verified: false,
        outcome: Ok(o),
        wall_ms,
        screen: None,
        engine: Some(engine),
    };
    let rep = report::json(&model, path, &[run]);
    let _ = sh.host.save("report.json", rep.as_bytes());
    // Host processes still running are stopped (the host's drop).
    drop(sh);
    drop(proxy);
    drop(obs);
    drop(driver);
    drop(shared);
    sink.done(format!(
        "{{\"push\":\"run\",\"run\":{},\"event\":\"done\",\"passed\":{passed},\"cancelled\":{cancelled},\"virtualMs\":{virtual_ms},\"wallMs\":{wall_ms},\"finalHash\":\"{final_hash:016x}\",\"resumed\":{resumed}{eng}{unknown},\"failure\":{failure},\"report\":{rep}}}",
        out.id
    ));
}

/// The sink, with the run's id.
#[derive(Clone)]
struct Out {
    sink: Arc<dyn Sink>,
    id: u64,
}

impl Out {
    /// Send `{"push":"run","run":id,"event":<event>` + `rest` + `}`; `rest`
    /// is `,"key":value...` or empty.
    fn event(&self, event: &str, rest: &str) {
        self.sink.text(format!(
            "{{\"push\":\"run\",\"run\":{},\"event\":\"{event}\"{rest}}}",
            self.id
        ));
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
                    js(&s.out.sink.file_url(name)),
                    bytes.len()
                ),
            );
            Ok(())
        })
    }
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.with(|s| s.host.load(name))
    }
    fn prefix_enabled(&self) -> bool {
        self.with(|s| s.host.prefix_enabled())
    }
    fn prefix_load(&mut self, key: &str) -> Option<Vec<u8>> {
        self.with(|s| s.host.prefix_load(key))
    }
    fn prefix_save(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
        self.with(|s| s.host.prefix_save(key, bytes))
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
    shared: Arc<Mutex<Shared>>,
    /// Virtual seconds per wall second; 0 = flat out.
    pace: f64,
    /// Pacing baseline (virtual 0), wall ms.
    wall: f64,
    last_frame: f64,
    sent_gen: u64,
    last_status: f64,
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
        let sink = &self.out.sink;
        if sink.stopped() {
            return Err("by the front end".into());
        }
        let now = sink.wall_ms();
        let g = w.frame().generation;
        if g != self.sent_gen && now - self.last_frame >= FRAME_EVERY_MS {
            self.sent_gen = g;
            self.last_frame = now;
            sink.frame(w);
        }
        if now - self.last_status >= STATUS_EVERY_MS {
            let wall_s = (now - self.last_status) / 1000.0;
            let speed = (now_ns - self.status_ns) as f64 / 1e9 / wall_s;
            self.last_status = now;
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
        if self.pace > 0.0 {
            // Ahead of the wall clock: wait (in short naps, so a stop is
            // seen promptly).
            let due = self.wall + now_ns as f64 / 1e6 / self.pace;
            loop {
                let left = due - sink.wall_ms();
                if left <= 0.0 {
                    break;
                }
                if sink.stopped() {
                    return Err("by the front end".into());
                }
                sink.nap(left.min(20.0));
            }
        }
        Ok(())
    }
}

/// Reports steps as they start and end.
#[derive(Debug)]
struct Steps {
    out: Out,
    shared: Arc<Mutex<Shared>>,
    /// The `resumed` event's fields as a JSON object, once the run resumed
    /// from a prefix state (the `done` message repeats it).
    resumed: Option<String>,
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
        self.out.sink.stopped()
    }
    fn resumed(&mut self, index: usize, step: &Step, at_ns: u64) {
        let name = match &step.command {
            script::Command::Checkpoint(n) => n.as_str(),
            _ => "",
        };
        let o = format!(
            "{{\"index\":{index},\"line\":{},\"checkpoint\":{},\"atMs\":{}}}",
            step.line,
            js(name),
            ms(at_ns)
        );
        self.out
            .event("resumed", &format!(",{}", &o[1..o.len() - 1]));
        self.resumed = Some(o);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::library::{Bundle, BundleHost};

    /// Collects what a run reports.
    #[derive(Default)]
    struct Collect {
        texts: Mutex<Vec<String>>,
        done: Mutex<Option<String>>,
    }

    impl Sink for Collect {
        fn text(&self, msg: String) {
            self.texts.lock().unwrap().push(msg);
        }
        fn done(&self, msg: String) {
            *self.done.lock().unwrap() = Some(msg);
        }
        fn frame(&self, _: &dyn Wallet) {}
        fn file_url(&self, name: &str) -> String {
            format!("mem:{name}")
        }
        fn wall_ms(&self) -> f64 {
            0.0
        }
        fn stopped(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_failed_preparation_still_ends_with_done() {
        let c = Arc::new(Collect::default());
        execute(c.clone(), "x/y.wlt", Options::default(), || {
            Err("font \"f.glyphs\" missing".into())
        });
        let texts = c.texts.lock().unwrap();
        assert_eq!(texts.len(), 1);
        assert!(texts[0].contains("\"event\":\"preparing\""));
        let done = c.done.lock().unwrap().clone().unwrap();
        assert!(done.contains("\"passed\":false"), "{done}");
        assert!(done.contains("f.glyphs"), "{done}");
    }

    /// The browser's host refuses a `host` step with a message that says
    /// where it would run, and the run reports it as the failure.
    #[test]
    fn host_steps_fail_clearly_in_a_bundle_host() {
        // Any wallet will do for steps that never touch it; the smallest
        // board we can build without an image is not available, so this
        // checks the host alone through the proxy.
        let mut b = Bundle::new();
        b.insert("a.wlt", "host run x\n");
        let host = BundleHost::new(b, "a.wlt", Box::new(|_, _| {}), Box::new(|_| {}), None);
        let c: Arc<dyn Sink> = Arc::new(Collect::default());
        let shared = Arc::new(Mutex::new(Shared {
            host: Box::new(host),
            procs: Vec::new(),
            out: Out { sink: c, id: 1 },
        }));
        let mut p = Proxy(shared);
        let e = p.start("x", "x", &[]).unwrap_err();
        assert!(e.contains("wltemu serve"), "{e}");
        p.save("shot.png", &[0]).unwrap();
    }
}
