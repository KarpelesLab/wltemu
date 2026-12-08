//! Scenario libraries: what a front end offers to run, and an in-memory one.
//!
//! [`Listing`] is one scenario as a front end lists it (the CLI's server and
//! the browser build answer the page with the same JSON, [`Listing::json`]).
//! [`Bundle`] is a scenario tree held in memory, `{path: text}`: the browser
//! build carries the repository's `scenarios/` that way (the web UI bundles
//! it at build time) and resolves `include` from it. [`BundleHost`] is the
//! [`Host`] for a front end with no file system and no processes: files a
//! scenario saves go to a callback, files it reads come from the bundle,
//! `host` and `bridge` steps are refused with a message saying where they
//! do run.

use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use super::script::{self, Command, Host, Scenario};

/// One scenario as a front end lists it.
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
    /// `font <file>`: the glyph font it reads the screen with.
    pub font: Option<String>,
    /// `bootloader <spec>`.
    pub bootloader: Option<String>,
    /// `state <file>`: the run state it starts from (a front end with no
    /// files asks the user for it).
    pub state: Option<String>,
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
                font: s.font.clone(),
                bootloader: s.bootloader.clone(),
                state: s.state.clone(),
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

    /// As JSON: `{"path","title","model","image","font","bootloader",
    /// "state","steps","hostSteps","error"}`, absent values `null`.
    pub fn json(&self, o: &mut String) {
        let opt = |o: &mut String, v: &Option<String>| match v {
            Some(s) => crate::json::string(o, s),
            None => o.push_str("null"),
        };
        o.push_str("{\"path\":");
        crate::json::string(o, &self.path);
        o.push_str(",\"title\":");
        crate::json::string(o, &self.title);
        o.push_str(",\"model\":");
        opt(o, &self.model);
        o.push_str(",\"image\":");
        opt(o, &self.image);
        o.push_str(",\"font\":");
        opt(o, &self.font);
        o.push_str(",\"bootloader\":");
        opt(o, &self.bootloader);
        o.push_str(",\"state\":");
        opt(o, &self.state);
        o.push_str(&format!(
            ",\"steps\":{},\"hostSteps\":{},\"error\":",
            self.steps, self.host_steps
        ));
        opt(o, &self.error);
        o.push('}');
    }
}

/// A list of listings as a JSON array.
pub fn listings_json(list: &[Listing]) -> String {
    let mut o = String::from("[");
    for (i, l) in list.iter().enumerate() {
        if i > 0 {
            o.push(',');
        }
        l.json(&mut o);
    }
    o.push(']');
    o
}

/// Steps only a front end with processes and sockets can run.
pub fn needs_host(c: &Command) -> bool {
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
/// hidden segment, a `.wlt` file. What a page sends is checked with this
/// before it reaches a library.
pub fn safe_path(path: &str) -> bool {
    path.ends_with(".wlt") && safe_relative(path)
}

/// `path` relative, `/`-separated, without empty, hidden, `..` or odd
/// segments.
fn safe_relative(path: &str) -> bool {
    !path.starts_with('/')
        && path
            .split('/')
            .all(|s| !s.is_empty() && !s.starts_with('.') && !s.contains(['\\', '\0', ':']))
}

/// `name` (relative to the directory `dir`, `/`-separated, empty for the
/// root) as a path from the root: `.` and `..` segments resolved, `None`
/// when it leaves the root or is absolute.
pub fn join(dir: &str, name: &str) -> Option<String> {
    if name.starts_with('/') || name.contains(['\\', '\0', ':']) {
        return None;
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    for seg in name.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            s => parts.push(s),
        }
    }
    let p = parts.join("/");
    safe_relative(&p).then_some(p)
}

/// The directory part of a `/`-separated path (empty at the root).
pub fn dir_of(path: &str) -> &str {
    path.rfind('/').map_or("", |i| &path[..i])
}

/// A scenario tree in memory: `/`-separated paths (`trezor-t1b1/onboarding.wlt`,
/// `trezor-t1b1/recover-abandon.inc`) to their text.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bundle {
    files: BTreeMap<String, String>,
}

impl Bundle {
    /// An empty bundle.
    pub fn new() -> Bundle {
        Bundle::default()
    }

    /// Read `{"path": "text", ...}`; paths that are not [safe](safe_path)
    /// relative paths are skipped.
    pub fn from_json(text: &[u8]) -> Result<Bundle, String> {
        let v = crate::json::parse(text)?;
        Bundle::from_value(&v)
    }

    /// [`Bundle::from_json`] from a parsed value.
    pub fn from_value(v: &crate::json::Value) -> Result<Bundle, String> {
        let crate::json::Value::Obj(m) = v else {
            return Err("a scenario bundle is a JSON object of {path: text}".into());
        };
        let mut b = Bundle::new();
        for (k, v) in m {
            if let Some(t) = v.str() {
                b.insert(k, t);
            }
        }
        Ok(b)
    }

    /// Add or replace a file. Paths that are not safe relative paths are
    /// ignored.
    pub fn insert(&mut self, path: &str, text: &str) {
        if safe_relative(path) {
            self.files.insert(path.into(), text.into());
        }
    }

    /// A file's text.
    pub fn get(&self, path: &str) -> Option<&str> {
        self.files.get(path).map(String::as_str)
    }

    /// A scenario's text (`path` as listed).
    pub fn source(&self, path: &str) -> Result<&str, String> {
        if !safe_path(path) {
            return Err(format!("not a scenario path: {path:?}"));
        }
        self.get(path)
            .ok_or_else(|| format!("{path}: no such scenario"))
    }

    /// Parse the scenario at `path`, its `include`s read from the bundle
    /// relative to the including file.
    pub fn load(&self, path: &str) -> Result<Scenario, String> {
        let text = self.source(path)?;
        let dir = dir_of(path);
        let mut read = |f: &str| {
            let p = join(dir, f).ok_or_else(|| format!("{f}: not a path inside the bundle"))?;
            self.get(&p)
                .map(str::to_string)
                .ok_or_else(|| format!("{p}: not in the bundle"))
        };
        script::parse_with(text, &mut read).map_err(|errs| {
            errs.iter()
                .map(|e| format!("{path}:{}: {}", e.line, e.msg))
                .collect::<Vec<_>>()
                .join("\n")
        })
    }

    /// [`Bundle::load`] for a front end that gathers what the bundle lacks:
    /// an `include` the bundle does not hold is read from `extra` (texts the
    /// front end gathered, by path in the bundle), else stands in empty.
    /// Also the includes not in the bundle, in the order read, each once:
    /// as written, as a path in the bundle, and whether `extra` held it.
    /// An include outside the bundle is still an error.
    pub fn load_gathering(&self, path: &str, extra: &Bundle) -> Result<Gathered, String> {
        let text = self.source(path)?;
        let dir = dir_of(path);
        let mut includes: Vec<(String, String, bool)> = Vec::new();
        let mut read = |f: &str| {
            let p = join(dir, f).ok_or_else(|| format!("{f}: not a path inside the bundle"))?;
            if let Some(t) = self.get(&p) {
                return Ok(t.to_string());
            }
            let t = extra.get(&p);
            if !includes.iter().any(|(_, q, _)| *q == p) {
                includes.push((f.into(), p, t.is_some()));
            }
            Ok(t.unwrap_or("").to_string())
        };
        let scenario = script::parse_with(text, &mut read).map_err(|errs| {
            errs.iter()
                .map(|e| format!("{path}:{}: {}", e.line, e.msg))
                .collect::<Vec<_>>()
                .join("\n")
        })?;
        Ok(Gathered { scenario, includes })
    }

    /// Every `.wlt` in the bundle, sorted by path. An `include` the bundle
    /// does not hold reads empty here ([`Bundle::load_gathering`]): the
    /// front end gathers it before a run.
    pub fn list(&self) -> Vec<Listing> {
        let none = Bundle::new();
        self.files
            .iter()
            .filter(|(p, _)| safe_path(p))
            .map(|(p, text)| {
                let parsed = self.load_gathering(p, &none).map(|g| g.scenario);
                Listing::of(p, text, parsed.as_ref().map_err(Clone::clone))
            })
            .collect()
    }
}

/// A scenario parsed by [`Bundle::load_gathering`].
#[derive(Debug, Clone)]
pub struct Gathered {
    /// The scenario, includes neither the bundle nor the extra files hold
    /// read as empty.
    pub scenario: Scenario,
    /// The includes the bundle does not hold: as written, as a path in the
    /// bundle, whether the extra files held it.
    pub includes: Vec<(String, String, bool)>,
}

/// Why a `host` step cannot run in a [`BundleHost`].
pub const NO_PROCESSES: &str = "host commands need a front end that can start processes \
     (`wltemu script`, or the scenarios tab of a local `wltemu serve`); this one cannot";

/// Why a `bridge` step cannot run in a [`BundleHost`].
pub const NO_BRIDGES: &str = "bridges need sockets: run this scenario with `wltemu script` \
     or a local `wltemu serve`";

/// Saves a file: its name and bytes.
pub type SaveFn = Box<dyn FnMut(&str, &[u8]) + Send>;
/// Takes a log line.
pub type LogFn = Box<dyn FnMut(&str) + Send>;
/// `POST`s a JSON body with extra headers; the reply's body.
pub type PostFn = Box<dyn FnMut(&str, &[u8], &[(&str, &str)]) -> Result<Vec<u8>, String> + Send>;

/// A prefix cache kept by the front end of a [`BundleHost`] (the
/// browser's IndexedDB): the states it found for this run before it
/// started (by [`script::prefix_name`]: the front end looked up the names
/// [`script::prefix_keys`] gave), and where a state kept now goes.
pub struct Prefixes {
    /// The build's identity: the salt of [`script::prefix_name`].
    pub salt: String,
    /// States found, by name.
    pub found: Vec<(String, Vec<u8>)>,
    /// Keeps a state: its name and bytes.
    pub keep: SaveFn,
}

impl fmt::Debug for Prefixes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prefixes")
            .field("salt", &self.salt)
            .field("found", &self.found.len())
            .finish_non_exhaustive()
    }
}

/// The [`Host`] of a front end with no file system and no processes (the
/// browser build): files saved go to `save`, files read come from the
/// files the front end handed over ([`BundleHost::add_input`]: a `state`
/// header's file the user picked) or the [`Bundle`] (relative to the
/// scenario), log lines to `log`, `rpc` steps to `post` when there is one,
/// prefix states to its [`Prefixes`] when it has them; `host` and `bridge`
/// steps are refused with [`NO_PROCESSES`] and [`NO_BRIDGES`].
pub struct BundleHost {
    bundle: Bundle,
    /// The scenario's directory in the bundle.
    dir: String,
    save: SaveFn,
    log: LogFn,
    post: Option<PostFn>,
    /// Files handed over by name, as the scenario names them.
    inputs: Vec<(String, Vec<u8>)>,
    /// Files the front end could not supply, by name, with why.
    missing: Vec<(String, String)>,
    prefixes: Option<Prefixes>,
}

impl fmt::Debug for BundleHost {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BundleHost")
            .field("dir", &self.dir)
            .field("post", &self.post.is_some())
            .field("inputs", &self.inputs.len())
            .field("prefixes", &self.prefixes.as_ref().map(|p| p.found.len()))
            .finish_non_exhaustive()
    }
}

impl BundleHost {
    /// A host for the scenario at `path` in `bundle`.
    pub fn new(bundle: Bundle, path: &str, save: SaveFn, log: LogFn, post: Option<PostFn>) -> Self {
        BundleHost {
            bundle,
            dir: dir_of(path).into(),
            save,
            log,
            post,
            inputs: Vec::new(),
            missing: Vec::new(),
            prefixes: None,
        }
    }

    /// A file the scenario may read under `name` exactly as it names it
    /// (a `state` header's file, a file a step reads: what the bundle of
    /// texts does not hold).
    pub fn add_input(&mut self, name: &str, bytes: Vec<u8>) {
        self.inputs.retain(|(n, _)| n != name);
        self.inputs.push((name.into(), bytes));
    }

    /// A file the scenario names that the front end looked for and could
    /// not supply (a `trezor upload fw:VERSION` the page could neither find
    /// stored nor fetch): reading it fails saying `why`.
    pub fn add_missing(&mut self, name: &str, why: &str) {
        self.missing.retain(|(n, _)| n != name);
        self.missing.push((name.into(), why.into()));
    }

    /// Keep prefix states (`checkpoint`) in `p`.
    pub fn set_prefixes(&mut self, p: Prefixes) {
        self.prefixes = Some(p);
    }
}

impl Host for BundleHost {
    fn save(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
        if name.contains("..") || name.starts_with('/') {
            return Err("file names may not contain `..` or start with `/`".into());
        }
        (self.save)(name, bytes);
        Ok(())
    }
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        if let Some((_, b)) = self.inputs.iter().find(|(n, _)| n == name) {
            return Ok(b.clone());
        }
        if let Some((_, why)) = self.missing.iter().find(|(n, _)| n == name) {
            return Err(format!("{name}: {why}"));
        }
        let p =
            join(&self.dir, name).ok_or_else(|| format!("{name}: not a path inside the bundle"))?;
        self.bundle
            .get(&p)
            .map(|t| t.as_bytes().to_vec())
            .ok_or_else(|| {
                format!("{p}: not in this page's scenario bundle (only scenario texts are bundled)")
            })
    }
    fn log(&mut self, line: &str) {
        (self.log)(line);
    }
    fn prefix_enabled(&self) -> bool {
        self.prefixes.is_some()
    }
    fn prefix_load(&mut self, key: &str) -> Option<Vec<u8>> {
        let p = self.prefixes.as_ref()?;
        let name = script::prefix_name(&p.salt, key);
        p.found
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, b)| b.clone())
    }
    fn prefix_save(&mut self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let p = self.prefixes.as_mut().ok_or("no prefix cache")?;
        let name = script::prefix_name(&p.salt, key);
        (p.keep)(&name, bytes);
        p.found.retain(|(n, _)| *n != name);
        p.found.push((name, bytes.to_vec()));
        Ok(())
    }
    fn start(&mut self, _: &str, _: &str, _: &[(String, String)]) -> Result<(), String> {
        Err(NO_PROCESSES.into())
    }
    fn exited(&mut self, _: &str) -> Result<Option<i32>, String> {
        Err(NO_PROCESSES.into())
    }
    fn output(&mut self, _: &str) -> Result<String, String> {
        Err(NO_PROCESSES.into())
    }
    fn write(&mut self, _: &str, _: &str) -> Result<(), String> {
        Err(NO_PROCESSES.into())
    }
    fn kill(&mut self, _: &str) -> Result<(), String> {
        Err(NO_PROCESSES.into())
    }
    fn bridge(&mut self, _: &str) -> Result<Box<dyn super::Attachment>, String> {
        Err(NO_BRIDGES.into())
    }
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        match &mut self.post {
            Some(p) => p(url, body, headers),
            None => Err("this front end has no network".into()),
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod tests {
    use super::*;
    use alloc::sync::Arc;
    use alloc::vec;
    use std::sync::Mutex;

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
        assert_eq!(join("a/b", "c.inc").as_deref(), Some("a/b/c.inc"));
        assert_eq!(join("a/b", "../c.inc").as_deref(), Some("a/c.inc"));
        assert_eq!(join("a", "./x/../c.inc").as_deref(), Some("a/c.inc"));
        assert_eq!(join("", "c.inc").as_deref(), Some("c.inc"));
        assert_eq!(join("a", "../../c.inc"), None);
        assert_eq!(join("a", "/etc/passwd"), None);
        assert_eq!(join("a", "../.git/config"), None);
    }

    #[test]
    fn listings() {
        let text = "# Boot it\n# more\nmodel coldcard-mk3\nfont f.glyphs\nhost run tool\nrun 1s\n";
        let s = script::parse(text).unwrap();
        let l = Listing::of("a.wlt", text, Ok(&s));
        assert_eq!(l.title, "Boot it");
        assert_eq!(l.model.as_deref(), Some("coldcard-mk3"));
        assert_eq!(l.font.as_deref(), Some("f.glyphs"));
        assert_eq!(l.steps, 2);
        assert!(l.host_steps);
        let l = Listing::of("b.wlt", "model x\n# late\n", Err("line 1: bad".into()));
        assert_eq!(l.title, "");
        assert_eq!(l.error.as_deref(), Some("line 1: bad"));
        let mut o = String::new();
        l.json(&mut o);
        assert_eq!(
            o,
            r#"{"path":"b.wlt","title":"","model":null,"image":null,"font":null,"bootloader":null,"state":null,"steps":0,"hostSteps":false,"error":"line 1: bad"}"#
        );
    }

    fn sample() -> Bundle {
        Bundle::from_json(
            br##"{
              "t/one.wlt": "# One\nmodel trezor-t1b1\nimage fw:1.14.3\ninclude common.inc\nrun 1s\n",
              "t/common.inc": "font t.glyphs\nrun 2s\n",
              "t/bad.wlt": "include ../../escape.inc\n",
              "t/missing.wlt": "include nope.inc\n",
              "README.md": "not a scenario",
              "../evil.wlt": "run 1s\n"
            }"##,
        )
        .unwrap()
    }

    #[test]
    fn bundle_lists_and_includes() {
        let b = sample();
        let l = b.list();
        let paths: Vec<&str> = l.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(paths, ["t/bad.wlt", "t/missing.wlt", "t/one.wlt"]);
        let one = &l[2];
        assert_eq!(one.title, "One");
        assert_eq!(
            one.font.as_deref(),
            Some("t.glyphs"),
            "header from the include"
        );
        assert_eq!(one.steps, 2);
        assert!(!one.host_steps);
        assert!(l[0].error.as_deref().unwrap().contains("not a path inside"));
        // An include the bundle lacks is for the front end to gather: listed,
        // read empty; a run's strict load still refuses it.
        assert_eq!(l[1].error, None);
        assert!(
            b.load("t/missing.wlt")
                .unwrap_err()
                .contains("t/nope.inc: not in the bundle")
        );
        let mut extra = Bundle::new();
        let g = b.load_gathering("t/missing.wlt", &extra).unwrap();
        assert_eq!(
            g.includes,
            [("nope.inc".into(), "t/nope.inc".into(), false)]
        );
        assert!(g.scenario.steps.is_empty());
        extra.insert("t/nope.inc", "model x\ninclude deeper.inc\nrun 1s\n");
        let g = b.load_gathering("t/missing.wlt", &extra).unwrap();
        assert_eq!(
            g.includes,
            [
                ("nope.inc".into(), "t/nope.inc".into(), true),
                ("deeper.inc".into(), "t/deeper.inc".into(), false)
            ]
        );
        assert_eq!(g.scenario.model.as_deref(), Some("x"));
        assert_eq!(g.scenario.steps.len(), 1);
        assert!(b.load_gathering("t/bad.wlt", &extra).is_err());
        let s = b.load("t/one.wlt").unwrap();
        assert_eq!(s.steps[0].source, "common.inc:2: run 2s");
        assert!(b.source("README.md").is_err());
        assert!(b.source("t/nothere.wlt").is_err());
        assert!(Bundle::from_json(b"[]").is_err());
    }

    #[test]
    fn bundle_host() {
        let saved = Arc::new(Mutex::new(Vec::new()));
        let logged = Arc::new(Mutex::new(Vec::new()));
        let (s2, l2) = (saved.clone(), logged.clone());
        let mut h = BundleHost::new(
            sample(),
            "t/one.wlt",
            Box::new(move |n, b| s2.lock().unwrap().push((n.to_string(), b.to_vec()))),
            Box::new(move |l| l2.lock().unwrap().push(l.to_string())),
            None,
        );
        h.save("a.png", &[1, 2]).unwrap();
        assert!(h.save("../a.png", &[1]).is_err());
        h.log("hello");
        assert_eq!(
            *saved.lock().unwrap(),
            vec![("a.png".to_string(), vec![1, 2])]
        );
        assert_eq!(*logged.lock().unwrap(), vec!["hello".to_string()]);
        assert_eq!(h.load("common.inc").unwrap(), b"font t.glyphs\nrun 2s\n");
        assert!(h.load("../../x").is_err());
        // A file handed over wins; one the front end could not supply says why.
        h.add_input("fw:1.2.3", vec![7]);
        assert_eq!(h.load("fw:1.2.3").unwrap(), [7]);
        h.add_missing("fw:9", "not in this browser");
        assert_eq!(h.load("fw:9").unwrap_err(), "fw:9: not in this browser");
        assert!(
            h.start("p", "ls", &[])
                .unwrap_err()
                .contains("wltemu serve")
        );
        assert!(h.bridge("udp:1").is_err());
        assert_eq!(
            h.post("u", b"{}", &[]).unwrap_err(),
            "this front end has no network"
        );
        let mut h = BundleHost::new(
            Bundle::new(),
            "x.wlt",
            Box::new(|_, _| {}),
            Box::new(|_| {}),
            Some(Box::new(|url, body, _| {
                Ok(format!("{url} {}", body.len()).into_bytes())
            })),
        );
        assert_eq!(
            h.post("https://n/rpc", b"abc", &[]).unwrap(),
            b"https://n/rpc 3"
        );
    }

    /// The repository's own scenarios, bundled as the web UI bundles them,
    /// all parse with their includes.
    #[test]
    fn repository_scenarios_bundle() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scenarios");
        let mut b = Bundle::new();
        fn walk(root: &std::path::Path, dir: &std::path::Path, b: &mut Bundle) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(root, &p, b);
                } else if let Ok(t) = std::fs::read_to_string(&p) {
                    let rel = p
                        .strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
                    b.insert(&rel, &t);
                }
            }
        }
        walk(&root, &root, &mut b);
        let l = b.list();
        assert!(l.iter().any(|x| x.path == "trezor-t1b1/onboarding.wlt"));
        for x in &l {
            assert!(x.error.is_none(), "{}: {:?}", x.path, x.error);
        }
        let restore = l
            .iter()
            .find(|x| x.path == "trezor-t2t1/restore.wlt")
            .unwrap();
        assert!(restore.steps > 10, "the include's steps are counted");
    }
}
