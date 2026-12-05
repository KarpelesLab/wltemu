//! `wltemu matrix`: one scenario against many published firmware versions.
//!
//! Images are fetched (and cached, checked) one after the other, then run in
//! parallel on `--jobs` threads: each `Wallet` is an independent machine, so
//! there is nothing to share but the work queue. Writes, under `--out`:
//!
//! ```text
//! report.json          every run: steps, failures, final hash, virtual time
//! junit.xml            one test case per version, for CI
//! contact-sheet.png    the final screens, framed green (pass) / red (fail)
//! <version>/final.png  each final screen; `png` outputs of the scenario too
//! ```

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Instant;

use wltemu::drive::png;
use wltemu::drive::report::{self, VersionRun};

use super::fw::{self, Cache, take_flag, take_opt};
use super::script::{self as cli_script, DirHost};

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

pub fn main(mut args: Vec<String>) -> Result<bool, String> {
    let model = take_opt(&mut args, "--model");
    let scenario = take_opt(&mut args, "--scenario").ok_or(USAGE)?;
    let versions = take_opt(&mut args, "--versions").unwrap_or_else(|| "all".into());
    let jobs: usize = take_opt(&mut args, "--jobs")
        .map(|j| j.parse().map_err(|_| "--jobs wants a number"))
        .transpose()?
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, |n| n.get()));
    let out = PathBuf::from(take_opt(&mut args, "--out").unwrap_or_else(|| "matrix-out".into()));
    let cache = Cache::new(take_opt(&mut args, "--cache").as_deref());
    let source = take_opt(&mut args, "--source");
    let font_over = take_opt(&mut args, "--font");
    let factory = take_flag(&mut args, "--factory");
    let edge = take_flag(&mut args, "--edge");
    if !args.is_empty() {
        return Err(format!("unexpected {args:?}\n{USAGE}"));
    }

    let l = cli_script::load(&scenario)?;
    let model = model
        .or_else(|| l.scenario.model.clone())
        .ok_or("no model: --model or `model` in the scenario")?;
    if let Some(m) = &l.scenario.model
        && *m != model
    {
        eprintln!("note: the scenario says model {m}; running it on {model} as asked");
    }
    let m = wltemu::catalog::model(&model).ok_or_else(|| format!("{model}: unknown model"))?;
    let font = cli_script::font(&l, font_over.as_deref())?;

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
    eprintln!(
        "{}: {model}, {} versions from {src}, {jobs} jobs",
        l.name,
        chosen.len()
    );

    // Fetch first, sequentially: the network is the slow, flaky part, and a
    // failed fetch is a reported result, not a crash.
    // Per version: the image and the boot code its scenario asks for.
    type Fetched = Result<(Vec<u8>, Option<Vec<u8>>), String>;
    let mut images: Vec<(fw::Entry, Fetched)> = Vec::new();
    for e in chosen {
        let r = fw::fetch(&cache, &e).and_then(|(_, b)| {
            cli_script::bootloader(&l, &model, &cache, Some(&e)).map(|boot| (b, boot))
        });
        if let Err(err) = &r {
            eprintln!("  {}: {err}", e.label());
        }
        images.push((e, r));
    }

    let queue = Mutex::new((0..images.len()).collect::<Vec<_>>());
    let results: Mutex<Vec<Option<VersionRun>>> = Mutex::new(vec![None; images.len()]);
    std::thread::scope(|s| {
        for _ in 0..jobs.clamp(1, images.len()) {
            s.spawn(|| {
                loop {
                    let Some(i) = queue.lock().unwrap().pop() else {
                        break;
                    };
                    let (e, img) = &images[i];
                    let started = Instant::now();
                    let dir = out.join(safe(&e.label()));
                    let mut host = DirHost::new(dir.clone(), false, l.dir.clone());
                    let outcome = img.as_ref().map_err(Clone::clone).and_then(|(b, boot)| {
                        cli_script::run_one(
                            &l.scenario,
                            &model,
                            b,
                            boot.as_deref(),
                            font.clone(),
                            &mut host,
                            &mut (),
                        )
                    });
                    let (outcome, screen) = match outcome {
                        Ok((o, d)) => {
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
                    };
                    eprintln!(
                        "  {:<18} {}  {:.1?}",
                        run.version,
                        match run.failure() {
                            None => "pass".to_string(),
                            Some(f) => format!("FAIL  {f}"),
                        },
                        started.elapsed()
                    );
                    results.lock().unwrap()[i] = Some(run);
                }
            });
        }
    });
    let runs: Vec<VersionRun> = results
        .into_inner()
        .unwrap()
        .into_iter()
        .flatten()
        .collect();

    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let write = |name: &str, b: &[u8]| {
        std::fs::write(out.join(name), b).map_err(|e| format!("{}: {e}", out.join(name).display()))
    };
    write(
        "report.json",
        report::json(&model, &l.name, &runs).as_bytes(),
    )?;
    write(
        "junit.xml",
        report::junit(&model, &l.name, &runs).as_bytes(),
    )?;
    let cols = (runs.len() as f64).sqrt().ceil() as usize;
    let (w, h, px) = report::contact_sheet(&runs, cols.max(1));
    write("contact-sheet.png", &png::encode(w, h, &px))?;
    let passed = runs.iter().filter(|r| r.passed()).count();
    eprintln!(
        "{passed}/{} passed; reports in {}",
        runs.len(),
        out.display()
    );
    Ok(passed == runs.len())
}

const USAGE: &str = "usage: wltemu matrix --scenario <file.wlt> [--model ID] [--versions a,b,...|all] [--jobs N] [--out DIR] [--source S] [--factory] [--edge] [--font FILE] [--cache DIR]";
