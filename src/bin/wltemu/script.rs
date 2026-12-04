//! `wltemu script <file>`: run one scenario (docs/automation.md).

use std::path::{Path, PathBuf};
use std::time::Instant;

use wltemu::drive::glyph::Font;
use wltemu::drive::script::{self, Host, Outcome, Scenario};
use wltemu::drive::{Driver, frame_hash};

use super::fw::{self, Cache, take_flag, take_opt};

/// A scenario file and the directory its relative paths are read from.
pub struct Loaded {
    pub scenario: Scenario,
    pub dir: PathBuf,
    pub name: String,
}

pub fn load(path: &str) -> Result<Loaded, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let scenario = script::parse(&text).map_err(|errs| {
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

/// Load the font a scenario names (or the override).
pub fn font(l: &Loaded, over: Option<&str>) -> Result<Option<Font>, String> {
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
                .map(Some)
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
pub fn image(
    l: &Loaded,
    model: &str,
    cache: &Cache,
    over: Option<&str>,
) -> Result<(String, Vec<u8>), String> {
    let spec = over
        .map(str::to_string)
        .or_else(|| l.scenario.image.clone())
        .ok_or("no image: give `image <path|fw:version>` in the scenario or --image")?;
    if let Some(v) = spec.strip_prefix("fw:") {
        let (v, factory) = match v.strip_suffix(":factory") {
            Some(v) => (v, true),
            None => (v, false),
        };
        let m = wltemu::catalog::model(model).ok_or_else(|| format!("{model}: unknown model"))?;
        let mut warn = Vec::new();
        let list = fw::list(cache, m, &mut warn)?;
        for w in warn {
            eprintln!("warning: {w}");
        }
        let e = fw::find(&list, v, factory, None)
            .ok_or_else(|| format!("{model}: no published image {v:?}"))?;
        let (_, b) = fw::fetch(cache, e)?;
        return Ok((e.label(), b));
    }
    let p = if over.is_some() || Path::new(&spec).is_absolute() {
        PathBuf::from(&spec)
    } else {
        l.dir.join(&spec)
    };
    std::fs::read(&p)
        .map(|b| (spec.clone(), b))
        .map_err(|e| format!("{}: {e}", p.display()))
}

/// Saves `png` outputs under a directory, and reads the files a scenario
/// names (`card insert`, `card put`) relative to the scenario's own.
pub struct DirHost {
    pub dir: PathBuf,
    pub echo: bool,
    pub inputs: PathBuf,
}

impl Host for DirHost {
    fn load(&mut self, name: &str) -> Result<Vec<u8>, String> {
        let p = if Path::new(name).is_absolute() {
            PathBuf::from(name)
        } else {
            self.inputs.join(name)
        };
        std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))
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

/// Build the wallet and run the steps.
pub fn run_one(
    s: &Scenario,
    model: &str,
    image: &[u8],
    font: Option<Font>,
    host: &mut dyn Host,
) -> Result<(Outcome, Driver), String> {
    // `WLTEMU_BOOTLOADER=<file>`, as for `wltemu run`: boot code for an
    // image that carries none (CatCard on a stock Coldcard bootloader).
    let boot = match std::env::var_os("WLTEMU_BOOTLOADER") {
        Some(p) => Some(std::fs::read(&p).map_err(|e| format!("WLTEMU_BOOTLOADER: {e}"))?),
        None => None,
    };
    let w = wltemu::wallet::open_with(model, image, boot.as_deref())
        .map_err(|e| format!("{model}: {e}"))?;
    let mut d = Driver::new(w);
    d.set_font(font);
    let o = script::run(s, &mut d, host);
    Ok((o, d))
}

pub fn print_outcome(o: &Outcome) {
    for st in &o.steps {
        match &st.error {
            None => eprintln!(
                "  ok    {:>4}  {:>8} ms  {}",
                st.line,
                st.at_ns / 1_000_000,
                st.source
            ),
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

/// `wltemu script <file> [--model ID] [--image PATH|fw:V] [--font FILE] [--out DIR] [--cache DIR]`
pub fn main(mut args: Vec<String>) -> Result<bool, String> {
    let model = take_opt(&mut args, "--model");
    let image_over = take_opt(&mut args, "--image");
    let font_over = take_opt(&mut args, "--font");
    let out = take_opt(&mut args, "--out").unwrap_or_else(|| ".".into());
    let cache = Cache::new(take_opt(&mut args, "--cache").as_deref());
    let quiet = take_flag(&mut args, "--quiet");
    let [path] = &args[..] else {
        return Err("usage: wltemu script <file.wlt> [--model ID] [--image PATH|fw:VERSION] [--font FILE] [--out DIR] [--cache DIR]".into());
    };
    let l = load(path)?;
    let model = model
        .or_else(|| l.scenario.model.clone())
        .ok_or("no model: give `model <id>` in the scenario or --model")?;
    let (label, img) = image(&l, &model, &cache, image_over.as_deref())?;
    let f = font(&l, font_over.as_deref())?;
    let mut host = DirHost {
        dir: PathBuf::from(out),
        echo: !quiet,
        inputs: l.dir.clone(),
    };
    eprintln!("{}: {model}, image {label}", l.name);
    let started = Instant::now();
    let (o, d) = run_one(&l.scenario, &model, &img, f, &mut host)?;
    print_outcome(&o);
    eprintln!(
        "{}: {} ms of virtual time in {:.1?}; final screen {:016x}",
        if o.passed() { "PASSED" } else { "FAILED" },
        o.virtual_ns / 1_000_000,
        started.elapsed(),
        frame_hash(&d.frame())
    );
    Ok(o.passed())
}
