//! Scenario runs over the WebSocket: the page picks a `.wlt` file, the server
//! runs it on a thread of its own with the runner every front end shares
//! ([`crate::drive::runner::execute`]: the same steps as `wltemu script`, the
//! same `{"push":"run",...}` messages as the browser build's in-tab runs) and
//! forwards what happens to the session. `docs/automation.md` ("Scenarios
//! from the web UI") has the protocol.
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
use crate::drive::runner::{self, Options, Sink};
use crate::wallet::Wallet;

pub use crate::drive::library::{Listing, safe_path};
pub use crate::drive::runner::Prepared;

/// Where the server's scenarios come from, and how one is set up to run.
/// The CLI implements it over a directory (`wltemu serve --scenarios DIR`).
pub trait Scenarios: Send + Sync + fmt::Debug {
    /// Every scenario offered, by path relative to the scenarios root.
    fn list(&self) -> Result<Vec<Listing>, String>;
    /// A scenario's text, for the page to show. `path` is as listed.
    fn source(&self, path: &str) -> Result<String, String>;
    /// Load a scenario and build what runs it: the wallet (in a
    /// [`crate::drive::Driver`], font set) and the
    /// [`crate::drive::script::Host`] for its side effects, files saved under
    /// [`RunRequest::out_dir`]. May take a while (a firmware download).
    fn prepare(&self, req: RunRequest) -> Result<Prepared, String>;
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
    /// The engine the page chose for this run (`runScenario`'s `engine`);
    /// `None`: the front end's own (`wltemu --engine`), else the scenario's
    /// `engine` header, else the interpreter
    /// ([`crate::drive::runner::engine_for`]).
    pub engine: Option<crate::wallet::Engine>,
    /// Where the run's files go (`png`, `card get`, `final.png`); the server
    /// serves them at `/runs/<id>/<name>`.
    pub out_dir: PathBuf,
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

/// The session's channel as a run's [`Sink`].
struct Channel {
    tx: Mutex<Sender<Event>>,
    id: u64,
    stop: Arc<AtomicBool>,
    t0: Instant,
}

impl Channel {
    fn send(&self, e: Event) {
        let _ = self.tx.lock().unwrap_or_else(|e| e.into_inner()).send(e);
    }
}

impl Sink for Channel {
    fn text(&self, msg: String) {
        self.send(Event::Run(RunMsg::Text(msg)));
    }
    fn done(&self, msg: String) {
        self.send(Event::Run(RunMsg::Done(msg)));
    }
    fn frame(&self, w: &dyn Wallet) {
        let f = w.frame();
        self.send(Event::Run(RunMsg::Frame {
            width: f.width,
            height: f.height,
            generation: f.generation,
            rgba: f.rgba.to_vec(),
        }));
    }
    fn file_url(&self, name: &str) -> String {
        format!("/runs/{}/{name}", self.id)
    }
    fn wall_ms(&self) -> f64 {
        self.t0.elapsed().as_secs_f64() * 1000.0
    }
    fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    fn nap(&self, ms: f64) {
        std::thread::sleep(Duration::from_secs_f64(ms.max(0.0) / 1000.0));
    }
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
        let sink = Arc::new(Channel {
            tx: Mutex::new(tx),
            id,
            stop,
            t0: Instant::now(),
        });
        let path = req.path.clone();
        let opts = Options {
            id,
            seed: req.seed,
            pace: pace.factor,
        };
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            runner::execute(sink, &path, opts, || lib.prepare(req))
        }));
        if r.is_err() {
            let _ = tx2.send(Event::Run(RunMsg::Done(format!(
                "{{\"push\":\"run\",\"run\":{id},\"event\":\"done\",\"passed\":false,\"error\":\"the run panicked\"}}"
            ))));
        }
    });
    h
}
