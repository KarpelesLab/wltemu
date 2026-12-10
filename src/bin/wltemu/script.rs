//! `wltemu script <file>`: run one scenario (docs/automation.md).

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use wltemu::drive::Attachment;

use wltemu::drive::glyph::Font;
use wltemu::drive::script::{self, Host, Observer, Outcome, Scenario, StepResult};
use wltemu::drive::{Driver, frame_hash};
use wltemu::wallet::{Engine, EngineUsed};

use super::fw::{self, Cache, take_flag, take_opt};

/// A scenario file and the directory its relative paths are read from.
pub struct Loaded {
    pub scenario: Scenario,
    pub dir: PathBuf,
    pub name: String,
}

pub fn load(path: &str) -> Result<Loaded, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    // `include <file>`: relative to the including scenario's directory.
    let base = Path::new(path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let mut read = |f: &str| {
        let p = if Path::new(f).is_absolute() {
            PathBuf::from(f)
        } else {
            base.join(f)
        };
        std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))
    };
    let scenario = script::parse_with(&text, &mut read).map_err(|errs| {
        errs.iter()
            .map(|e| format!("{path}:{}: {}", e.line, e.msg))
            .collect::<Vec<_>>()
            .join("\n")
    })?;
    let p = Path::new(path);
    Ok(Loaded {
        scenario,
        dir: p.parent().map(Path::to_path_buf).unwrap_or_default(),
        name: p
            .file_name()
            .map_or_else(|| path.to_string(), |n| n.to_string_lossy().into_owned()),
    })
}

/// Where learned glyph fonts live when a scenario names one by a bare
/// relative path that is not beside it: `$XDG_DATA_HOME/wltemu/glyphs`
/// (or `~/.local/share/wltemu/glyphs`). Learned templates are renders of
/// vendor fonts, so they stay out of the repository.
pub fn glyph_dir() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| Path::new(&h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("wltemu")
        .join("glyphs")
}

/// The font a scenario names (or the override), and the file it was read
/// from: what a failure on glyphs it does not know names, to learn them
/// ([`wltemu::drive::script::UnknownGlyphs::note`]).
pub fn font_at(l: &Loaded, over: Option<&str>) -> Result<Option<(PathBuf, Font)>, String> {
    let Some(name) = over.map(str::to_string).or_else(|| l.scenario.font.clone()) else {
        return Ok(None);
    };
    let candidates = if Path::new(&name).is_absolute() || over.is_some() {
        vec![PathBuf::from(&name)]
    } else {
        vec![l.dir.join(&name), glyph_dir().join(&name)]
    };
    for c in &candidates {
        if let Ok(t) = std::fs::read_to_string(c) {
            return Font::parse(&t)
                .map(|f| Some((c.clone(), f)))
                .map_err(|e| format!("{}: {e}", c.display()));
        }
    }
    Err(format!(
        "font {name:?} not found (looked in {}); learn one with `wltemu glyphs learn`",
        candidates
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

/// The image a scenario names: a path (relative to the scenario), or
/// `fw:<version>[:factory]` from the firmware cache.
/// Also the published entry it came from (for `fw:`).
pub fn image_entry(
    l: &Loaded,
    model: &str,
    cache: &Cache,
    over: Option<&str>,
) -> Result<(String, Vec<u8>, Option<fw::Entry>), String> {
    let spec = over
        .map(str::to_string)
        .or_else(|| l.scenario.image.clone())
        .ok_or("no image: give `image <path|fw:version>` in the scenario or --image")?;
    if let Some((v, factory)) = wltemu::firmware::sources::fw_spec(&spec) {
        let (e, b) = published(model, cache, v, factory)?;
        return Ok((e.label(), b, Some(e)));
    }
    let p = if over.is_some() || Path::new(&spec).is_absolute() {
        PathBuf::from(&spec)
    } else {
        l.dir.join(&spec)
    };
    std::fs::read(&p)
        .map(|b| (spec.clone(), b, None))
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// The published image `version` of `model` (its factory image with
/// `factory`), fetched into the cache, and its manifest entry.
pub fn published(
    model: &str,
    cache: &Cache,
    version: &str,
    factory: bool,
) -> Result<(fw::Entry, Vec<u8>), String> {
    let m = wltemu::catalog::model(model).ok_or_else(|| format!("{model}: unknown model"))?;
    let mut warn = Vec::new();
    let list = fw::list(cache, m, &mut warn)?;
    for w in warn {
        eprintln!("warning: {w}");
    }
    let e = fw::find(&list, version, factory, None)
        .ok_or_else(|| format!("{model}: no published image {version:?}"))?;
    let (_, b) = fw::fetch(cache, e)?;
    Ok((e.clone(), b))
}

/// The boot code a scenario's `bootloader` line asks for: `None` (the board
/// chooses), a file (relative to the scenario), `none` (direct boot, an
/// empty slice), or `auto`: the bootloader file Trezor publishes for the
/// version the image's manifest entry names ([`fw::bootloader_auto`],
/// docs/firmware.md), or `fw:<version>[:factory]`: a published release of
/// the model whose boot code is taken (CatCard on a stock Coldcard
/// release's bootloader: `bootloader fw:3.0.6`).
pub fn bootloader(
    l: &Loaded,
    model: &str,
    cache: &Cache,
    entry: Option<&fw::Entry>,
) -> Result<Option<Vec<u8>>, String> {
    let Some(spec) = l.scenario.bootloader.as_deref() else {
        return Ok(None);
    };
    match spec {
        "none" | "direct" => Ok(Some(Vec::new())),
        "auto" => {
            let e = entry.ok_or("`bootloader auto` needs a published image (`image fw:...`)")?;
            let m = wltemu::catalog::model(model).ok_or("unknown model")?;
            fw::bootloader_auto(cache, m, e).map(|(_, bytes)| Some(bytes))
        }
        path => {
            if let Some((v, factory)) = wltemu::firmware::sources::fw_spec(path) {
                return published(model, cache, v, factory).map(|(_, bytes)| Some(bytes));
            }
            let p = if Path::new(path).is_absolute() {
                PathBuf::from(path)
            } else {
                l.dir.join(path)
            };
            std::fs::read(&p)
                .map(Some)
                .map_err(|e| format!("{}: {e}", p.display()))
        }
    }
}

/// The files a scenario's `resources` line asks for: `None`, a file
/// (relative to the scenario), or `auto`: the package the vendor publishes
/// for the image's version ([`fw::resources_auto`], docs/firmware.md).
pub fn resources(
    l: &Loaded,
    model: &str,
    cache: &Cache,
    entry: Option<&fw::Entry>,
) -> Result<Option<Vec<u8>>, String> {
    let Some(spec) = l.scenario.resources.as_deref() else {
        return Ok(None);
    };
    match spec {
        "auto" => {
            let e = entry.ok_or("`resources auto` needs a published image (`image fw:...`)")?;
            let m = wltemu::catalog::model(model).ok_or("unknown model")?;
            fw::resources_auto(cache, m, e).map(|(_, bytes)| Some(bytes))
        }
        path => {
            if let Some((v, factory)) = wltemu::firmware::sources::fw_spec(path) {
                return published(model, cache, v, factory).map(|(_, bytes)| Some(bytes));
            }
            let p = if Path::new(path).is_absolute() {
                PathBuf::from(path)
            } else {
                l.dir.join(path)
            };
            std::fs::read(&p)
                .map(Some)
                .map_err(|e| format!("{}: {e}", p.display()))
        }
    }
}

/// A prefix cache on disk (`--prefix-state DIR`, docs/automation.md
/// "Prefix states"): one `.wltstate` per key, named by
/// [`script::prefix_name`] with the hash of the running executable as the
/// salt, so a rebuilt wltemu (whose emulation may differ while its version
/// does not) never resumes from an older build's states, and pruning can
/// tell this build's states from others'.
#[derive(Clone)]
pub struct PrefixDir {
    pub dir: PathBuf,
    /// Called once a state is kept or found (the matrix starts the
    /// scenarios that share the prefix then).
    pub on_ready: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The size the directory is pruned to after each state kept
    /// ([`PrefixDir::prune`]), least recently used first; 0 = no cap.
    pub cap: u64,
}

/// The default size cap of a prefix cache: 2 GiB (a Model One's state is
/// about 0.5 MB, a Coldcard's 1.5 MB).
pub const PREFIX_CAP: u64 = 2048 << 20;

/// States of another build not used for this long go at the automatic
/// prune (another worktree's build may still be using its own).
const OTHER_BUILD_TTL: std::time::Duration = std::time::Duration::from_secs(24 * 3600);

/// What [`PrefixDir::prune`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Pruned {
    /// States deleted (other builds', then the least recently used).
    pub removed: usize,
    /// Their bytes.
    pub freed: u64,
    /// States left.
    pub kept: usize,
    /// Their bytes.
    pub bytes: u64,
}

impl PrefixDir {
    pub fn new(dir: PathBuf) -> PrefixDir {
        PrefixDir {
            dir,
            on_ready: None,
            cap: PREFIX_CAP,
        }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir
            .join(format!("{}.wltstate", script::prefix_name(exe_salt(), key)))
    }

    /// Prune the directory: delete other builds' states (all of them with
    /// `others`, else those unused for a day), half-written files older
    /// than an hour, then the least recently used states until what is
    /// left fits in `cap` bytes (0: no cap). A state's modification time is
    /// when it was last kept or resumed from.
    pub fn prune(&self, others: bool, cap: u64) -> Pruned {
        prune_dir(&self.dir, &salt_prefix(exe_salt()), others, cap)
    }
}

/// The part of a state's file name that names its build.
fn salt_prefix(salt: &str) -> String {
    let short: String = salt.chars().take(16).collect();
    format!("{short}-")
}

/// [`PrefixDir::prune`] for the build whose file names start with `mine`.
fn prune_dir(dir: &Path, mine: &str, others: bool, cap: u64) -> Pruned {
    let mut out = Pruned::default();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    let now = std::time::SystemTime::now();
    let age = |m: &std::fs::Metadata| {
        m.modified()
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .unwrap_or_default()
    };
    let mut kept: Vec<(std::time::SystemTime, u64, PathBuf)> = Vec::new();
    for e in rd.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Ok(m) = e.metadata() else { continue };
        if !m.is_file() {
            continue;
        }
        let p = e.path();
        let drop = if name.contains(".tmp.") {
            age(&m) > std::time::Duration::from_secs(3600)
        } else if !name.ends_with(".wltstate") {
            continue;
        } else if name.starts_with(mine) {
            kept.push((m.modified().unwrap_or(now), m.len(), p.clone()));
            false
        } else {
            others || age(&m) > OTHER_BUILD_TTL
        };
        if drop && std::fs::remove_file(&p).is_ok() {
            out.removed += 1;
            out.freed += m.len();
        } else if !drop && !name.starts_with(mine) && name.ends_with(".wltstate") {
            // Another build's, kept for now: it counts against the cap.
            kept.push((m.modified().unwrap_or(now), m.len(), p));
        }
    }
    // Most recently used first; what does not fit goes.
    kept.sort_by_key(|k| std::cmp::Reverse(k.0));
    for (_, len, p) in kept {
        if cap == 0 || out.bytes + len <= cap {
            out.kept += 1;
            out.bytes += len;
        } else if std::fs::remove_file(&p).is_ok() {
            out.removed += 1;
            out.freed += len;
        }
    }
    out
}

/// FNV-1a 128 of the running executable (once per process), hex.
fn exe_salt() -> &'static str {
    static SALT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SALT.get_or_init(|| {
        let bytes = std::env::current_exe()
            .and_then(std::fs::read)
            .unwrap_or_default();
        format!("{:032x}", wltemu::wallet::state::fnv128(&bytes))
    })
}

/// `--prefix-cap MB`: the size a prefix cache is pruned to; the default
/// otherwise ([`PREFIX_CAP`]); 0 = no cap.
pub fn take_prefix_cap(args: &mut Vec<String>) -> Result<u64, String> {
    match take_opt(args, "--prefix-cap") {
        None => Ok(PREFIX_CAP),
        Some(v) => v
            .parse::<u64>()
            .map(|mb| mb << 20)
            .map_err(|_| format!("--prefix-cap {v}: a size in MB")),
    }
}

/// Saves `png` outputs under a directory; runs host commands (`host ...`)
/// from the scenario's directory; opens bridges (`bridge ...`).
pub struct DirHost {
    pub dir: PathBuf,
    pub echo: bool,
    /// Where host commands run: the scenario's directory.
    pub cwd: PathBuf,
    /// The prefix cache, if one is kept.
    pub prefix: Option<PrefixDir>,
    /// Whether a prefix state was found in it for this run.
    pub prefix_hit: bool,
    /// The model and firmware cache a `fw:VERSION` file name is fetched
    /// from ([`Host::load`]: `trezor upload fw:2.13.1`).
    pub firmware: Option<(String, Cache)>,
    procs: HashMap<String, Proc>,
}

/// A host command started by a scenario.
struct Proc {
    child: Child,
    stdin: Option<ChildStdin>,
    out: Arc<Mutex<String>>,
    readers: Vec<std::thread::JoinHandle<()>>,
    code: Option<i32>,
}

impl DirHost {
    pub fn new(dir: PathBuf, echo: bool, cwd: PathBuf) -> DirHost {
        DirHost {
            dir,
            echo,
            cwd,
            prefix: None,
            prefix_hit: false,
            firmware: None,
            procs: HashMap::new(),
        }
    }

    fn proc(&mut self, name: &str) -> Result<&mut Proc, String> {
        self.procs
            .get_mut(name)
            .ok_or_else(|| format!("no host process {name:?} was started"))
    }
}

impl Drop for DirHost {
    fn drop(&mut self) {
        for p in self.procs.values_mut() {
            if p.code.is_none() {
                kill_group(&mut p.child);
                let _ = p.child.wait();
            }
        }
    }
}

/// Stop a host command and everything it started: its process group on
/// Unix (it leads one, see `start`), the process itself elsewhere.
fn kill_group(child: &mut Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .arg("-KILL")
            .arg(format!("-{}", child.id()))
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
}

/// Copy a pipe into the shared output, as it arrives.
fn reader(
    mut r: impl Read + Send + 'static,
    out: Arc<Mutex<String>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            if let Ok(mut o) = out.lock() {
                o.push_str(&String::from_utf8_lossy(&buf[..n]));
            }
        }
    })
}

impl Host for DirHost {
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        wltemu::http::post(url, "application/json", body, headers).map(|r| r.body)
    }

    fn start(&mut self, name: &str, cmd: &str, env: &[(String, String)]) -> Result<(), String> {
        if let Some(p) = self.procs.get_mut(name)
            && p.code.is_none()
            && p.child.try_wait().ok().flatten().is_none()
        {
            return Err(format!("host process {name:?} is still running"));
        }
        let out_dir = std::path::absolute(&self.dir).unwrap_or_else(|_| self.dir.clone());
        let _ = std::fs::create_dir_all(&out_dir);
        let mut c = Command::new("sh");
        c.arg("-c")
            .arg(cmd)
            .current_dir(if self.cwd.as_os_str().is_empty() {
                Path::new(".")
            } else {
                &self.cwd
            })
            .env("WLT_OUT", &out_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in env {
            c.env(k, v);
        }
        // Its own process group, so stopping it stops what it started too
        // (`sh -c`, `script`, the tool under them).
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        let mut child = c.spawn().map_err(|e| format!("{cmd}: {e}"))?;
        let out = Arc::new(Mutex::new(String::new()));
        let mut readers = Vec::new();
        if let Some(o) = child.stdout.take() {
            readers.push(reader(o, Arc::clone(&out)));
        }
        if let Some(e) = child.stderr.take() {
            readers.push(reader(e, Arc::clone(&out)));
        }
        let stdin = child.stdin.take();
        if self.echo {
            eprintln!("  [{name}] $ {cmd}");
        }
        self.procs.insert(
            name.into(),
            Proc {
                child,
                stdin,
                out,
                readers,
                code: None,
            },
        );
        Ok(())
    }

    fn exited(&mut self, name: &str) -> Result<Option<i32>, String> {
        let p = self.proc(name)?;
        if p.code.is_none()
            && let Some(st) = p.child.try_wait().map_err(|e| e.to_string())?
        {
            // Everything it wrote is in once the pipes close.
            for r in p.readers.drain(..) {
                let _ = r.join();
            }
            p.code = Some(st.code().unwrap_or(-1));
        }
        Ok(p.code)
    }

    fn output(&mut self, name: &str) -> Result<String, String> {
        let p = self.proc(name)?;
        Ok(p.out.lock().map(|o| o.clone()).unwrap_or_default())
    }

    fn write(&mut self, name: &str, line: &str) -> Result<(), String> {
        let echo = self.echo;
        let p = self.proc(name)?;
        let w = p
            .stdin
            .as_mut()
            .ok_or_else(|| format!("{name}: standard input is closed"))?;
        if echo {
            eprintln!("  [{name}] < {:?}", line);
        }
        w.write_all(line.as_bytes())
            .and_then(|()| w.flush())
            .map_err(|e| format!("{name}: {e}"))
    }

    fn kill(&mut self, name: &str) -> Result<(), String> {
        let p = self.proc(name)?;
        if p.code.is_none() {
            kill_group(&mut p.child);
            let st = p.child.wait().map_err(|e| e.to_string())?;
            for r in p.readers.drain(..) {
                let _ = r.join();
            }
            p.code = Some(st.code().unwrap_or(-1));
        }
        Ok(())
    }

    fn bridge(&mut self, spec: &str) -> Result<Box<dyn Attachment>, String> {
        wltemu::bridge::open(spec)
    }

    /// Files a scenario names (`card insert`, `card put`), relative to it;
    /// `fw:VERSION` is the model's published image, from the cache.
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        if let Some((v, factory)) = wltemu::firmware::sources::fw_spec(name) {
            let (model, cache) = self
                .firmware
                .as_ref()
                .ok_or_else(|| format!("{name}: no firmware cache here"))?;
            return published(model, cache, v, factory).map(|(_, b)| b);
        }
        let p = if Path::new(name).is_absolute() {
            PathBuf::from(name)
        } else {
            self.cwd.join(name)
        };
        std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
    }

    fn prefix_enabled(&self) -> bool {
        self.prefix.is_some()
    }

    fn prefix_load(&mut self, key: &str) -> Option<Vec<u8>> {
        let p = self.prefix.as_ref()?;
        let path = p.path(key);
        let b = std::fs::read(&path).ok()?;
        // Used now: the least recently used states are the ones pruned.
        if let Ok(f) = std::fs::File::options().write(true).open(&path) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        self.prefix_hit = true;
        if let Some(f) = &p.on_ready {
            f();
        }
        Some(b)
    }

    fn prefix_save(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let p = self.prefix.as_ref().ok_or("no prefix cache")?;
        let path = p.path(key);
        std::fs::create_dir_all(&p.dir).map_err(|e| format!("{}: {e}", p.dir.display()))?;
        // Written aside and renamed, so a concurrent run never reads half.
        let tmp = path.with_extension(format!(
            "tmp.{}.{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::write(&tmp, bytes)
            .and_then(|()| std::fs::rename(&tmp, &path))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        if self.echo {
            eprintln!("  prefix state: {}", path.display());
        }
        if let Some(f) = &p.on_ready {
            f();
        }
        // The automatic prune: other builds' states unused for a day, then
        // the least recently used above the cap.
        let pruned = p.prune(false, p.cap);
        if self.echo && pruned.removed > 0 {
            eprintln!(
                "  prefix cache: pruned {} state(s), {} MiB",
                pruned.removed,
                pruned.freed >> 20
            );
        }
        Ok(())
    }

    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if name.contains("..") {
            return Err("file names may not contain `..`".into());
        }
        std::fs::create_dir_all(&self.dir).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join(name), bytes).map_err(|e| e.to_string())
    }
    fn log(&mut self, line: &str) {
        if self.echo {
            eprintln!("  {line}");
        }
    }
}

/// Build the wallet and run the steps, telling `obs` as they go.
#[allow(clippy::too_many_arguments)]
pub fn run_one(
    s: &Scenario,
    model: &str,
    image: &[u8],
    boot: Option<&[u8]>,
    resources: Option<&[u8]>,
    font: Option<Font>,
    host: &mut dyn Host,
    obs: &mut dyn Observer,
) -> Result<(Outcome, Driver, EngineUsed), String> {
    let (mut d, engine) = open_driver(s, model, image, boot, resources, font, None, host)?;
    let o = script::run_observed(s, &mut d, host, obs);
    Ok((o, d, engine))
}

/// Build the wallet a scenario runs on: the model, image and boot code, its
/// `seed`, the font, the cores on `engine` (the page's per-run choice), else
/// `--engine`, else the scenario's `engine` header. `wltemu script`, `wltemu
/// matrix` and `wltemu serve`'s scenario runs all start here.
#[allow(clippy::too_many_arguments)]
pub fn open_driver(
    s: &Scenario,
    model: &str,
    image: &[u8],
    boot: Option<&[u8]>,
    resources: Option<&[u8]>,
    font: Option<Font>,
    engine: Option<Engine>,
    host: &mut dyn Host,
) -> Result<(Driver, EngineUsed), String> {
    // `WLTEMU_BOOTLOADER=<file>`, as for `wltemu run`: boot code for an
    // image that carries none (CatCard on a stock Coldcard bootloader), when
    // the scenario names none.
    let env_boot = match (boot, std::env::var_os("WLTEMU_BOOTLOADER")) {
        (None, Some(p)) => Some(std::fs::read(&p).map_err(|e| format!("WLTEMU_BOOTLOADER: {e}"))?),
        _ => None,
    };
    let boot = boot.or(env_boot.as_deref());
    // `WLTEMU_RESOURCES=<file>`, likewise: the OneKey Touch's resource
    // package, when the scenario names none.
    let env_res = match (resources, std::env::var_os("WLTEMU_RESOURCES")) {
        (None, Some(p)) => Some(std::fs::read(&p).map_err(|e| format!("WLTEMU_RESOURCES: {e}"))?),
        _ => None,
    };
    let resources = resources.or(env_res.as_deref());
    let engine = wltemu::drive::runner::engine_for(engine.or(super::engine_given()), s);
    let r =
        wltemu::drive::runner::open_driver(s, model, image, boot, resources, font, engine, host)?;
    if r.1.running == Engine::Jit {
        host.log("engine: jit");
    }
    Ok(r)
}

/// MMIO accesses by region since tracing was enabled, busiest first.
fn print_mmio() {
    use wltemu::rsemu::core::trace;
    let (names, _) = trace::mmio_regions();
    let mut io: Vec<(u64, u64, &String)> = names
        .iter()
        .enumerate()
        .map(|(i, n)| {
            (
                trace::mmio_get(i as u16, false),
                trace::mmio_get(i as u16, true),
                n,
            )
        })
        .filter(|(r, w, _)| r + w > 0)
        .collect();
    io.sort_by_key(|x| std::cmp::Reverse(x.0 + x.1));
    eprintln!("MMIO accesses by region (reads, writes):");
    for (r, w, n) in io.iter().take(15) {
        eprintln!("  {n:<24} {r:>12} {w:>12}");
    }
}

/// Prints each step as it finishes: `ok`/`FAIL`, its line, the virtual time.
/// Inside a `repeat`, a passing line is printed once (as the outcome keeps
/// it); failures always.
#[derive(Default)]
struct Progress {
    printed: Vec<usize>,
}

impl Observer for Progress {
    fn step_finished(&mut self, _: usize, st: &StepResult) {
        match &st.error {
            None if self.printed.contains(&st.line) => {}
            None => {
                self.printed.push(st.line);
                eprintln!(
                    "  ok    {:>4}  {:>8} ms  {}",
                    st.line,
                    st.at_ns / 1_000_000,
                    st.source
                );
            }
            Some(e) => {
                eprintln!(
                    "  FAIL  {:>4}  {:>8} ms  {}",
                    st.line,
                    st.at_ns / 1_000_000,
                    st.source
                );
                eprintln!("        {e}");
            }
        }
    }
}

/// `wltemu script <file> [--model ID] [--image PATH|fw:V] [--font FILE] [--out DIR] [--cache DIR] [--load-state FILE] [--prefix-state DIR] [--prefix-cap MB]`
pub fn main(mut args: Vec<String>) -> Result<bool, String> {
    let model = take_opt(&mut args, "--model");
    let load_state = take_opt(&mut args, "--load-state");
    let prefix = take_opt(&mut args, "--prefix-state");
    let cap = take_prefix_cap(&mut args)?;
    let image_over = take_opt(&mut args, "--image");
    let font_over = take_opt(&mut args, "--font");
    let out = take_opt(&mut args, "--out").unwrap_or_else(|| ".".into());
    let cache = Cache::new(take_opt(&mut args, "--cache").as_deref());
    let quiet = take_flag(&mut args, "--quiet");
    let [path] = &args[..] else {
        return Err("usage: wltemu script <file.wlt> [--model ID] [--image PATH|fw:VERSION] [--font FILE] [--out DIR] [--cache DIR] [--load-state FILE] [--prefix-state DIR] [--prefix-cap MB]".into());
    };
    let mut l = load(path)?;
    // `--load-state FILE`: as a `state FILE` header (relative to here, not
    // to the scenario).
    if let Some(f) = load_state {
        let p = std::path::absolute(&f).map_err(|e| format!("{f}: {e}"))?;
        l.scenario.state = Some(p.to_string_lossy().into_owned());
    }
    let model = model
        .or_else(|| l.scenario.model.clone())
        .ok_or("no model: give `model <id>` in the scenario or --model")?;
    let (label, img, entry) = image_entry(&l, &model, &cache, image_over.as_deref())?;
    let boot = bootloader(&l, &model, &cache, entry.as_ref())?;
    let res = resources(&l, &model, &cache, entry.as_ref())?;
    let (font_file, f) = font_at(&l, font_over.as_deref())?.unzip();
    let out_dir = PathBuf::from(&out);
    let mut host = DirHost::new(PathBuf::from(out), !quiet, l.dir.clone());
    host.firmware = Some((model.clone(), cache.clone()));
    host.prefix = prefix.map(|d| PrefixDir {
        cap,
        ..PrefixDir::new(PathBuf::from(d))
    });
    eprintln!("{}: {model}, image {label}", l.name);
    let started = Instant::now();
    // `WLTEMU_PROFILE=1`: count MMIO accesses by region over the run (a
    // black-box view of what the firmware waits on, as for `wltemu run`).
    let profile = std::env::var_os("WLTEMU_PROFILE").is_some();
    if profile {
        wltemu::rsemu::core::trace::enable(wltemu::rsemu::core::trace::Channel::MMIO);
    }
    let (o, d, _) = run_one(
        &l.scenario,
        &model,
        &img,
        boot.as_deref(),
        res.as_deref(),
        f,
        &mut host,
        &mut Progress::default(),
    )?;
    if profile {
        print_mmio();
    }
    // A failure before the first step (the `state` it starts from).
    if let Some(f) = o.failure().filter(|f| f.line == 0) {
        eprintln!("  FAIL  {}", f.error.as_deref().unwrap_or(""));
    }
    // The last screen, as the matrix keeps it: what a failure looked like.
    let _ = host.save("final.png", &o.final_png);
    // A failure on a screen holding glyphs the font does not know: say
    // which font and how to teach it them, from that very screen (the
    // runner's note, as `wltemu matrix` and `wltemu serve` say it).
    if let Some(u) = &o.unknown_glyphs {
        let frame = out_dir.join("final.png");
        eprintln!(
            "  {}",
            u.note(
                font_file
                    .as_ref()
                    .map(|f| f.display().to_string())
                    .as_deref(),
                Some(&frame.display().to_string())
            )
        );
    }
    eprintln!(
        "{}: {} ms of virtual time in {:.1?}; final screen {:016x}",
        if o.passed() { "PASSED" } else { "FAILED" },
        o.virtual_ns / 1_000_000,
        started.elapsed(),
        frame_hash(&d.frame())
    );
    Ok(o.passed())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// A file of `len` bytes, last used `ago` ago.
    fn put(dir: &Path, name: &str, len: usize, ago: Duration) {
        let p = dir.join(name);
        std::fs::write(&p, vec![0u8; len]).unwrap();
        let f = std::fs::File::options().write(true).open(&p).unwrap();
        f.set_modified(SystemTime::now() - ago).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn the_prefix_cache_is_pruned_by_build_and_by_use() {
        let dir = std::env::temp_dir().join(format!("wltemu-prune-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (h, d) = (Duration::from_secs(3600), Duration::from_secs(86400));
        let mine = "aaaaaaaaaaaaaaaa-";
        put(&dir, &format!("{mine}1.wltstate"), 100, Duration::ZERO);
        put(&dir, &format!("{mine}2.wltstate"), 100, h);
        put(&dir, &format!("{mine}3.wltstate"), 100, 2 * h);
        put(
            &dir,
            "bbbbbbbbbbbbbbbb-1.wltstate",
            100,
            Duration::from_secs(60),
        );
        put(&dir, "bbbbbbbbbbbbbbbb-2.wltstate", 100, 2 * d);
        // An older wltemu's name (no build part).
        put(
            &dir,
            "0123456789abcdef0123456789abcdef.wltstate",
            100,
            3 * d,
        );
        put(&dir, &format!("{mine}9.tmp.1.x"), 10, 2 * h);
        put(&dir, &format!("{mine}8.tmp.1.x"), 10, Duration::ZERO);
        put(&dir, "notes.txt", 10, 9 * d);

        // Automatic: other builds' states unused for a day, stale
        // half-written files; no cap.
        let p = prune_dir(&dir, mine, false, 0);
        assert_eq!((p.removed, p.kept, p.bytes), (3, 4, 400), "{p:?}");
        assert_eq!(
            names(&dir),
            [
                format!("{mine}1.wltstate"),
                format!("{mine}2.wltstate"),
                format!("{mine}3.wltstate"),
                format!("{mine}8.tmp.1.x"),
                "bbbbbbbbbbbbbbbb-1.wltstate".into(),
                "notes.txt".into(),
            ]
        );
        // A cap: the least recently used go first, whoever's they are.
        let p = prune_dir(&dir, mine, false, 250);
        assert_eq!((p.removed, p.kept, p.bytes), (2, 2, 200), "{p:?}");
        assert!(dir.join(format!("{mine}1.wltstate")).exists());
        assert!(dir.join("bbbbbbbbbbbbbbbb-1.wltstate").exists());
        // `--prune-prefix-states`: every other build's state.
        let p = prune_dir(&dir, mine, true, 0);
        assert_eq!((p.removed, p.kept), (1, 1), "{p:?}");
        assert_eq!(
            names(&dir),
            [
                format!("{mine}1.wltstate"),
                format!("{mine}8.tmp.1.x"),
                "notes.txt".into()
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefix_states_are_named_for_the_build() {
        let p = PrefixDir::new(PathBuf::from("/x"));
        let n = p
            .path("k")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            n,
            format!("{}.wltstate", script::prefix_name(exe_salt(), "k"))
        );
        assert!(n.starts_with(&salt_prefix(exe_salt())), "{n}");
    }
}
