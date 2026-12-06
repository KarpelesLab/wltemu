//! `wltemu serve`: the library's server (`wltemu::serve`), offering the
//! scenarios under `--scenarios DIR` to the web UI. A scenario is found,
//! loaded and set up here exactly as `wltemu script` does it (`script.rs`:
//! `load`, `image_entry`, `bootloader`, `font`, `open_driver`, `DirHost`);
//! the server runs it with `wltemu::drive::script::run_observed`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use wltemu::serve::run::{ImageChoice, Listing, Prepared, RunRequest, Scenarios, safe_path};

use super::fw::{Cache, take_opt};
use super::script::{self, DirHost};

/// The `.wlt` files under a directory.
#[derive(Debug)]
pub struct DirScenarios {
    root: PathBuf,
    cache: Cache,
}

impl DirScenarios {
    pub fn new(root: &Path, cache: Cache) -> DirScenarios {
        DirScenarios {
            root: std::path::absolute(root).unwrap_or_else(|_| root.to_path_buf()),
            cache,
        }
    }

    fn file(&self, path: &str) -> Result<PathBuf, String> {
        if !safe_path(path) {
            return Err(format!("not a scenario path: {path:?}"));
        }
        Ok(self.root.join(path))
    }
}

/// Every `.wlt` under `dir`, as paths relative to `root`, sorted; hidden
/// entries skipped.
fn walk(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            walk(root, &p, out);
        } else if name.ends_with(".wlt")
            && let Ok(rel) = p.strip_prefix(root)
        {
            let rel: Vec<String> = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            out.push(rel.join("/"));
        }
    }
}

impl Scenarios for DirScenarios {
    fn list(&self) -> Result<Vec<Listing>, String> {
        let mut paths = Vec::new();
        walk(&self.root, &self.root, &mut paths);
        Ok(paths
            .iter()
            .filter(|p| safe_path(p))
            .map(|p| {
                let file = self.root.join(p);
                let text = std::fs::read_to_string(&file).unwrap_or_default();
                let loaded = script::load(&file.to_string_lossy());
                Listing::of(
                    p,
                    &text,
                    loaded.as_ref().map(|l| &l.scenario).map_err(Clone::clone),
                )
            })
            .collect())
    }

    fn source(&self, path: &str) -> Result<String, String> {
        let f = self.file(path)?;
        std::fs::read_to_string(&f).map_err(|e| format!("{path}: {e}"))
    }

    fn prepare(&self, req: RunRequest) -> Result<Prepared, String> {
        let f = self.file(&req.path)?;
        let mut l = script::load(&f.to_string_lossy())?;
        let model = l
            .scenario
            .model
            .clone()
            .ok_or("no model: the scenario has no `model <id>`")?;
        let (label, img, entry) = match req.image {
            None => script::image_entry(&l, &model, &self.cache, None)?,
            Some(ImageChoice::Spec(s)) => script::image_entry(&l, &model, &self.cache, Some(&s))?,
            Some(ImageChoice::Bytes(b)) => ("uploaded image".into(), b, None),
        };
        let boot = script::bootloader(&l, &model, &self.cache, entry.as_ref())?;
        let font = script::font(&l, None)?;
        if req.seed.is_some() {
            l.scenario.seed = req.seed;
        }
        let mut host = DirHost::new(req.out_dir, false, l.dir.clone());
        let driver =
            script::open_driver(&l.scenario, &model, &img, boot.as_deref(), font, &mut host)?;
        Ok(Prepared {
            scenario: l.scenario,
            model,
            image: label,
            driver,
            host: Box::new(host),
        })
    }
}

/// The scenarios directory when `--scenarios` is not given: `scenarios`
/// under the current directory, then under the source tree this binary was
/// built from (as for the web directory).
fn default_scenarios() -> Option<PathBuf> {
    let here = PathBuf::from("scenarios");
    if here.is_dir() {
        return Some(here);
    }
    let built = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/scenarios"));
    built.is_dir().then_some(built)
}

/// `wltemu serve [--scenarios DIR] [--cache DIR] ...` (the rest is the
/// library's: `wltemu::serve::main`).
pub fn main(mut args: Vec<String>) -> ExitCode {
    let dir = take_opt(&mut args, "--scenarios")
        .map(PathBuf::from)
        .or_else(default_scenarios);
    let cache = Cache::new(take_opt(&mut args, "--cache").as_deref());
    let lib: Option<Arc<dyn Scenarios>> = match dir {
        Some(d) if d.is_dir() => {
            eprintln!("scenarios from {}", d.display());
            Some(Arc::new(DirScenarios::new(&d, cache.clone())))
        }
        Some(d) => {
            eprintln!("{}: not a directory", d.display());
            return ExitCode::from(2);
        }
        None => None,
    };
    // The page's published firmware comes through this same cache and
    // fetcher (`wltemu fw`), so the browser need not reach the internet.
    let firmware: Arc<dyn wltemu::serve::Firmware> = Arc::new(cache);
    let rest: Vec<&str> = args.iter().map(String::as_str).collect();
    wltemu::serve::main(&rest, lib, Some(firmware))
}
