//! `wltemu matrix`: scenarios against many published firmware versions.
//!
//! Images are fetched (and cached, checked) one after the other, then run in
//! parallel on `--jobs` threads: each `Wallet` is an independent machine, so
//! there is nothing to share but the work queue, and the prefix cache
//! (`checkpoint` steps, docs/automation.md "Prefix states"): scenarios that
//! share their steps up to a checkpoint run that prefix once per version,
//! and the others resume from the state it kept. Writes, under `--out`:
//!
//! ```text
//! report.json          every run: steps, failures, final hash, virtual time
//! junit.xml            one test case per version, for CI
//! contact-sheet.png    the final screens, framed green (pass) / red (fail)
//! <version>/final.png  each final screen; `png` outputs of the scenario too
//! ```
//!
//! With several scenarios, each has those under `--out/<scenario>/`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

use wltemu::drive::glyph::Font;
use wltemu::drive::png;
use wltemu::drive::report::{self, VersionRun};
use wltemu::drive::script::prefix_group;

use super::fw::{self, Cache, take_flag, take_opt};
use super::script::{self as cli_script, DirHost, Loaded, PrefixDir};

fn safe(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Opens once: the runs that share a prefix wait for the first of them to
/// keep its state (or to end without one).
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    cv: Condvar,
}

impl Gate {
    fn release(&self) {
        *self.open.lock().unwrap() = true;
        self.cv.notify_all();
    }
    fn wait(&self) {
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.cv.wait(open).unwrap();
        }
    }
}

/// One scenario on one version.
struct Job {
    scenario: usize,
    version: usize,
    /// The gate this run opens (it runs the shared prefix first).
    opens: Option<Arc<Gate>>,
    /// The gate this run waits for before it starts.
    waits: Option<Arc<Gate>>,
}

pub fn main(mut args: Vec<String>) -> Result<bool, String> {
    let model = take_opt(&mut args, "--model");
    let mut paths = Vec::new();
    while let Some(s) = take_opt(&mut args, "--scenario") {
        paths.extend(
            s.split(',')
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(String::from),
        );
    }
    let cache = Cache::new(take_opt(&mut args, "--cache").as_deref());
    let prefix_dir = take_opt(&mut args, "--prefix-state")
        .map(PathBuf::from)
        .unwrap_or_else(|| cache.root.join("prefix-states"));
    let no_prefix = take_flag(&mut args, "--no-prefix-state");
    let prune = take_flag(&mut args, "--prune-prefix-states");
    let cap = cli_script::take_prefix_cap(&mut args)?;
    if prune {
        // Every other build's states, then the least recently used above
        // the cap. Alone, that is all; with scenarios, they run after.
        let p = PrefixDir::new(prefix_dir.clone()).prune(true, cap);
        eprintln!(
            "prefix states in {}: {} removed ({} MiB), {} kept ({} MiB)",
            prefix_dir.display(),
            p.removed,
            p.freed >> 20,
            p.kept,
            p.bytes >> 20
        );
        if paths.is_empty() && args.is_empty() {
            return Ok(true);
        }
    }
    if paths.is_empty() {
        return Err(USAGE.into());
    }
    let versions = take_opt(&mut args, "--versions").unwrap_or_else(|| "all".into());
    let jobs: usize = take_opt(&mut args, "--jobs")
        .map(|j| j.parse().map_err(|_| "--jobs wants a number"))
        .transpose()?
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    let out = PathBuf::from(take_opt(&mut args, "--out").unwrap_or_else(|| "matrix-out".into()));
    let source = take_opt(&mut args, "--source");
    let font_over = take_opt(&mut args, "--font");
    let factory = take_flag(&mut args, "--factory");
    let edge = take_flag(&mut args, "--edge");
    if !args.is_empty() {
        return Err(format!("unexpected {args:?}\n{USAGE}"));
    }

    let ls: Vec<Loaded> = paths
        .iter()
        .map(|p| cli_script::load(p))
        .collect::<Result<_, _>>()?;
    let model = model
        .or_else(|| ls.iter().find_map(|l| l.scenario.model.clone()))
        .ok_or("no model: --model or `model` in the scenario")?;
    for l in &ls {
        if let Some(m) = &l.scenario.model
            && *m != model
        {
            eprintln!(
                "note: {} says model {m}; running it on {model} as asked",
                l.name
            );
        }
    }
    let m = wltemu::catalog::model(&model).ok_or_else(|| format!("{model}: unknown model"))?;
    // Each scenario's font, and the file it came from (what a run failing
    // on glyphs the font lacks names, to teach them).
    let fonts: Vec<Option<(std::path::PathBuf, Font)>> = ls
        .iter()
        .map(|l| cli_script::font_at(l, font_over.as_deref()))
        .collect::<Result<_, _>>()?;

    let mut warn = Vec::new();
    let all = fw::list(&cache, m, &mut warn)?;
    for w in warn {
        eprintln!("warning: {w}");
    }
    // The vendor's own source unless --source says otherwise.
    let src = source.unwrap_or_else(|| all.first().map(|e| e.source.clone()).unwrap_or_default());
    let mut chosen: Vec<fw::Entry> = Vec::new();
    if versions == "all" {
        for e in all.iter().filter(|e| e.source.eq_ignore_ascii_case(&src)) {
            if e.factory == factory
                && (edge || e.note != "edge")
                && !chosen
                    .iter()
                    .any(|c| c.version == e.version && c.note == e.note)
            {
                chosen.push(e.clone());
            }
        }
        chosen.reverse(); // oldest first
    } else {
        for v in versions.split(',').map(str::trim).filter(|v| !v.is_empty()) {
            match fw::find(&all, v, factory, Some(&src)) {
                Some(e) => chosen.push(e.clone()),
                None => {
                    return Err(format!(
                        "{model}: no {src} image {v:?} (see `wltemu fw list {model}`)"
                    ));
                }
            }
        }
    }
    if chosen.is_empty() {
        return Err(format!("{model}: no {src} images to run"));
    }
    let names: Vec<&str> = ls.iter().map(|l| l.name.as_str()).collect();
    eprintln!(
        "{}: {model}, {} versions from {src}, {jobs} jobs{}",
        names.join(", "),
        chosen.len(),
        if no_prefix {
            String::new()
        } else {
            format!(", prefix states in {}", prefix_dir.display())
        }
    );

    // Fetch first, sequentially: the network is the slow, flaky part, and a
    // failed fetch is a reported result, not a crash.
    // Per version: the image; per scenario and version, the boot code and
    // the resources the scenario asks for.
    type Extras = (Option<Vec<u8>>, Option<Vec<u8>>);
    type Fetched = Result<(Vec<u8>, Vec<Extras>), String>;
    let mut images: Vec<(fw::Entry, Fetched)> = Vec::new();
    for e in chosen {
        let r = fw::fetch(&cache, &e).and_then(|(_, b)| {
            ls.iter()
                .map(|l| {
                    Ok((
                        cli_script::bootloader(l, &model, &cache, Some(&e))?,
                        cli_script::resources(l, &model, &cache, Some(&e))?,
                    ))
                })
                .collect::<Result<Vec<_>, String>>()
                .map(|boots| (b, boots))
        });
        if let Err(err) = &r {
            eprintln!("  {}: {err}", e.label());
        }
        images.push((e, r));
    }

    // The work, oldest version first; per version, the first scenario of
    // each prefix group runs ahead and the rest of its group waits until it
    // kept the prefix state (all leaders are queued before any follower, so
    // a waiting run never holds back the one it waits for).
    let groups: Vec<Option<u128>> = ls.iter().map(|l| prefix_group(&l.scenario)).collect();
    let mut leaders = Vec::new();
    let mut followers = Vec::new();
    for v in 0..images.len() {
        let mut gates: HashMap<u128, Arc<Gate>> = HashMap::new();
        for (s, g) in groups.iter().enumerate() {
            let job = Job {
                scenario: s,
                version: v,
                opens: None,
                waits: None,
            };
            match g.filter(|_| !no_prefix) {
                None => leaders.push(job),
                Some(g) => match gates.get(&g) {
                    Some(gate) => followers.push(Job {
                        waits: Some(gate.clone()),
                        ..job
                    }),
                    None => {
                        let gate = Arc::new(Gate::default());
                        gates.insert(g, gate.clone());
                        leaders.push(Job {
                            opens: Some(gate),
                            ..job
                        });
                    }
                },
            }
        }
    }
    let total = leaders.len() + followers.len();
    leaders.extend(followers);
    leaders.reverse(); // popped from the end
    let queue = Mutex::new(leaders);
    let multi = ls.len() > 1;
    let base = |s: usize| {
        if multi {
            out.join(safe(
                ls[s]
                    .name
                    .strip_suffix(".wlt")
                    .unwrap_or(ls[s].name.as_str()),
            ))
        } else {
            out.clone()
        }
    };
    let results: Mutex<Vec<Vec<Option<VersionRun>>>> =
        Mutex::new(vec![vec![None; images.len()]; ls.len()]);
    let started_all = Instant::now();
    std::thread::scope(|sc| {
        for _ in 0..jobs.clamp(1, total) {
            sc.spawn(|| {
                loop {
                    let Some(job) = queue.lock().unwrap().pop() else {
                        break;
                    };
                    if let Some(g) = &job.waits {
                        g.wait();
                    }
                    let (l, (e, img)) = (&ls[job.scenario], &images[job.version]);
                    let started = Instant::now();
                    let dir = base(job.scenario).join(safe(&e.label()));
                    let mut host = DirHost::new(dir.clone(), false, l.dir.clone());
                    host.firmware = Some((model.clone(), cache.clone()));
                    if !no_prefix {
                        let mut p = PrefixDir::new(prefix_dir.clone());
                        p.cap = cap;
                        if let Some(g) = job.opens.clone() {
                            p.on_ready = Some(Arc::new(move || g.release()));
                        }
                        host.prefix = Some(p);
                    }
                    let outcome = img.as_ref().map_err(Clone::clone).and_then(|(b, boots)| {
                        cli_script::run_one(
                            &l.scenario,
                            &model,
                            b,
                            boots[job.scenario].0.as_deref(),
                            boots[job.scenario].1.as_deref(),
                            fonts[job.scenario].as_ref().map(|(_, f)| f.clone()),
                            &mut host,
                            &mut (),
                        )
                    });
                    if let Some(g) = &job.opens {
                        g.release();
                    }
                    let resumed = host.prefix_hit;
                    drop(host);
                    let mut engine = None;
                    let (outcome, screen) = match outcome {
                        Ok((o, d, e)) => {
                            engine = Some(e);
                            let f = d.frame();
                            let scr = (u32::from(f.width), u32::from(f.height), f.rgba.to_vec());
                            let _ = std::fs::create_dir_all(&dir);
                            let _ = std::fs::write(dir.join("final.png"), &o.final_png);
                            (Ok(o), Some(scr))
                        }
                        Err(err) => (Err(err), None),
                    };
                    let run = VersionRun {
                        version: e.label(),
                        sha256: e.sha256.clone().unwrap_or_default(),
                        verified: e.sha256.is_some(),
                        outcome,
                        wall_ms: started.elapsed().as_millis() as u64,
                        screen,
                        engine,
                    };
                    eprintln!(
                        "  {:<18} {}{}  {:.1?}{}",
                        run.version,
                        if multi {
                            format!("{:<20} ", l.name)
                        } else {
                            String::new()
                        },
                        match run.failure() {
                            None => "pass".to_string(),
                            Some(f) => format!("FAIL  {f}"),
                        },
                        started.elapsed(),
                        if resumed {
                            " (from a prefix state)"
                        } else {
                            ""
                        }
                    );
                    // The note `wltemu script` prints for a failure on
                    // glyphs the font lacks, for this row's final screen.
                    if let Ok(o) = &run.outcome
                        && let Some(u) = &o.unknown_glyphs
                    {
                        let file = fonts[job.scenario]
                            .as_ref()
                            .map(|(p, _)| p.display().to_string());
                        eprintln!(
                            "  {:<18} {}",
                            run.version,
                            u.note(
                                file.as_deref(),
                                Some(&dir.join("final.png").display().to_string())
                            )
                        );
                    }
                    results.lock().unwrap()[job.scenario][job.version] = Some(run);
                }
            });
        }
    });
    let all_runs = results.into_inner().unwrap();

    let mut passed = 0;
    let mut count = 0;
    for (s, runs) in all_runs.into_iter().enumerate() {
        let runs: Vec<VersionRun> = runs.into_iter().flatten().collect();
        let dir = base(s);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let write = |name: &str, b: &[u8]| {
            std::fs::write(dir.join(name), b)
                .map_err(|e| format!("{}: {e}", dir.join(name).display()))
        };
        let name = &ls[s].name;
        write("report.json", report::json(&model, name, &runs).as_bytes())?;
        write("junit.xml", report::junit(&model, name, &runs).as_bytes())?;
        let cols = (runs.len() as f64).sqrt().ceil() as usize;
        let (w, h, px) = report::contact_sheet(&runs, cols.max(1));
        write("contact-sheet.png", &png::encode(w, h, &px))?;
        passed += runs.iter().filter(|r| r.passed()).count();
        count += runs.len();
    }
    eprintln!(
        "{passed}/{count} passed in {:.1?}; reports in {}",
        started_all.elapsed(),
        out.display()
    );
    Ok(passed == count)
}

const USAGE: &str = "usage: wltemu matrix --scenario <file.wlt>[,<file.wlt>...] [--scenario ...] [--model ID] [--versions a,b,...|all] [--jobs N] [--out DIR] [--source S] [--factory] [--edge] [--font FILE] [--cache DIR] [--prefix-state DIR | --no-prefix-state] [--prefix-cap MB] [--prune-prefix-states]\n       wltemu matrix --prune-prefix-states [--prefix-state DIR] [--prefix-cap MB] [--cache DIR]";
