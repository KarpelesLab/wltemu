//! The `wltemu` command-line tool.
//!
//! ```text
//! wltemu models [--json]           list every model in the catalog
//! wltemu inspect <image>           identify and take apart a firmware image
//! wltemu run <model> <image> [ms]  boot a wallet for `ms` of virtual time
//!                                  (default 2000) and print its screen
//!   [--card FILE|blank] [--bridge ckcc[:PATH]|udp:PORT] [--seed N]
//!                                  keep running, a microSD card in the
//!                                  slot, USB bridged for host tools
//!                                  (src/bin/wltemu/live.rs)
//!   [--load-state FILE] [--save-state FILE]
//!                                  continue from a save state, and write
//!                                  one at the end (docs/automation.md)
//! wltemu serve [--listen ADDR] [--web-dir DIR] [--allow-origin ORIGIN]...
//!   [--scenarios DIR] [--runs-dir DIR] [--cache DIR]
//!                                  the web UI with the emulator running
//!                                  natively (src/serve/), and the scenarios
//!                                  under DIR run from it
//!                                  (src/bin/wltemu/serve.rs)
//! wltemu fw list|fetch ...         published firmware, fetched and checked
//! wltemu script <file.wlt> ...     run an automation scenario
//! wltemu matrix --scenario ...     a scenario across firmware versions
//! wltemu glyphs show|learn ...     glyph templates for reading the screen
//! ```
//!
//! Any command that runs a wallet takes `--engine interp|jit` (or
//! `WLTEMU_ENGINE`): `jit` runs the Cortex-M3/M4/M7 cores on rsemu's
//! translated engine, in a build with the `jit` feature (docs/automation.md,
//! "Engines").
//!
//! The automation commands live in `wltemu/` beside this file
//! (docs/automation.md).
//!
//! Bring-up knobs for `run`:
//! - `WLTEMU_REPLUG=<ms,...>`: power cycles at those instants;
//! - `WLTEMU_TRACE=1`: the diagnostics line every 10 ms;
//! - `WLTEMU_PROFILE=1`: PC samples and MMIO by region
//!   (`WLTEMU_PROFILE_FROM=<ms>` skips the start);
//! - `WLTEMU_FRAMES=<ms>`: the screen every `<ms>`, when it changed;
//! - `WLTEMU_FAULTS=1`: every address the firmware bus-faults on, once each;
//! - `WLTEMU_PEEK=<hex>,...`: the 32-bit words at those addresses, read as
//!   a debugger reads them, added to the diagnostics (Coldcard, Trezor,
//!   KeepKey);
//! - Trezor: `WLTEMU_EXC=1` adds whether the core sleeps and the exceptions
//!   taken (by vector, counted from the first diagnostics line) to the
//!   diagnostics, and `WLTEMU_STEP=<µs>` single-steps the core from that
//!   instant and prints the last 64 instructions before a fault status bit
//!   rises (the rest of the machine nearly stands still meanwhile);
//!   `WLTEMU_TOUCH_I2C=1` prints every transfer with the touch controller
//!   whose board file names its bus (the Safe 5: `touch -> 00`,
//!   `touch <- 000001803c004e`), `WLTEMU_OPTIGA=1` every
//!   one with the OPTIGA;
//! - Coldcard: `WLTEMU_SE1=1` prints every SE1 command and response on the
//!   single wire, `WLTEMU_EXC=1` adds VTOR, the fault status registers,
//!   `PRIMASK`/`BASEPRI`, r0-r4 and the exceptions taken to the
//!   diagnostics; on the Q, `WLTEMU_GPU_I2C=1` prints every address, byte
//!   and acknowledge on the GPU co-processor's I2C bus.

use std::process::ExitCode;

#[path = "wltemu/mod.rs"]
mod cmd;
use cmd::{fw, glyphs, live, matrix, script, serve};

use wltemu::catalog::MODELS;

fn usage() -> ExitCode {
    eprintln!(
        "usage: wltemu [--engine interp|jit] <command> ...\n  wltemu models [--json]\n  wltemu inspect <image>\n  wltemu run <model> <image> [ms] [--card FILE|blank] [--bridge ckcc[:PATH]|udp:PORT] [--seed N] [--load-state FILE] [--save-state FILE]\n  wltemu serve [--listen 127.0.0.1:8080] [--web-dir web/dist] [--allow-origin ORIGIN]... [--scenarios DIR] [--runs-dir DIR]\n  wltemu fw list|fetch ...\n  wltemu script <file.wlt> ...\n  wltemu matrix --scenario <file.wlt> ...\n  wltemu glyphs show|learn ..."
    );
    ExitCode::from(2)
}

/// A subcommand's result as the exit code: 1 for a failed run or an error.
fn done(r: Result<bool, String>) -> ExitCode {
    match r {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    // `--engine interp|jit`, for every subcommand that runs a wallet.
    if let Err(e) = cmd::take_engine(&mut args) {
        eprintln!("{e}");
        return ExitCode::from(2);
    }
    // `run`'s save-state options, for both of its forms.
    let states = if args.first().is_some_and(|a| a == "run") {
        live::States {
            load: fw::take_opt(&mut args, "--load-state"),
            save: fw::take_opt(&mut args, "--save-state"),
        }
    } else {
        live::States::default()
    };
    let rest = || args[1..].to_vec();
    match args.first().map(String::as_str) {
        Some("fw") => return done(fw::main(rest()).map(|()| true)),
        Some("script") => return done(script::main(rest())),
        Some("matrix") => return done(matrix::main(rest())),
        Some("glyphs") => return done(glyphs::main(rest()).map(|()| true)),
        Some("serve") => return serve::main(rest()),
        Some("run")
            if args
                .iter()
                .any(|a| a == "--bridge" || a == "--card" || a == "--seed") =>
        {
            return run_live(rest(), states);
        }
        _ => {}
    }
    match args
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .as_slice()
    {
        ["models"] => {
            for m in MODELS {
                println!(
                    "{:<18} {:<24} {:<10} {:<26} {}x{} {}  [{}]",
                    m.id,
                    m.name,
                    m.internal,
                    m.mcu.part,
                    m.display.width,
                    m.display.height,
                    m.display.controller,
                    m.status.id()
                );
            }
            ExitCode::SUCCESS
        }
        ["models", "--json"] => {
            println!("{}", wltemu::json::catalog());
            ExitCode::SUCCESS
        }
        ["inspect", path] => match std::fs::read(path) {
            Ok(b) => {
                println!("{}", wltemu::json::image_report(&b));
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("{path}: {e}");
                ExitCode::FAILURE
            }
        },
        ["run", model, path] => run(model, path, 2000, &states),
        ["run", model, path, ms] => match ms.parse() {
            Ok(ms) => run(model, path, ms, &states),
            Err(_) => usage(),
        },
        _ => usage(),
    }
}

/// `run` with `--bridge SPEC`, `--card FILE` and/or `--seed N`: the wallet
/// keeps running (for `ms` if given, else until `quit`) with its USB bridged
/// and the card in its slot (src/bin/wltemu/live.rs).
fn run_live(mut args: Vec<String>, states: live::States) -> ExitCode {
    let mut opts = match live::take_options(&mut args) {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            return usage();
        }
    };
    opts.states = states;
    let (model, path) = match args.as_slice() {
        [m, p] => (m.clone(), p.clone()),
        [m, p, ms] => match ms.parse() {
            Ok(ms) => {
                opts.ms = Some(ms);
                (m.clone(), p.clone())
            }
            Err(_) => return usage(),
        },
        _ => return usage(),
    };
    match open_cli(&model, &path, opts.seed) {
        Ok(w) => live::serve(w, &opts),
        Err(code) => code,
    }
}

fn run(model: &str, path: &str, ms: u64, states: &live::States) -> ExitCode {
    let mut w = match open_cli(model, path, None) {
        Ok(w) => w,
        Err(code) => return code,
    };
    if let Err(e) = states.load_into(w.as_mut()) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    let code = run_wallet(w.as_mut(), ms);
    if let Err(e) = states.save_from(w.as_ref()) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    code
}

/// Build the wallet `run` runs: the image from `path`, `WLTEMU_BOOTLOADER`,
/// the machine seed.
fn open_cli(
    model: &str,
    path: &str,
    seed: Option<u64>,
) -> Result<Box<dyn wltemu::wallet::Wallet>, ExitCode> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{path}: {e}");
            return Err(ExitCode::FAILURE);
        }
    };
    // `WLTEMU_BOOTLOADER=<file>`: boot code for an image that carries none
    // (a Trezor bootloader file, or a firmware image that carries one);
    // `WLTEMU_BOOTLOADER=direct`: no bootloader at all (direct boot).
    let boot = match std::env::var_os("WLTEMU_BOOTLOADER") {
        Some(v) if v == "direct" => Some(Ok(Vec::new())),
        v => v.map(std::fs::read),
    };
    let boot = match boot {
        Some(Ok(b)) => Some(b),
        Some(Err(e)) => {
            eprintln!("WLTEMU_BOOTLOADER: {e}");
            return Err(ExitCode::FAILURE);
        }
        None => None,
    };
    // `WLTEMU_RESOURCES=<file>`: the OneKey Touch's resource package
    // (`res-<version>.zip`), on its eMMC as from the factory.
    let resources = match std::env::var_os("WLTEMU_RESOURCES").map(std::fs::read) {
        Some(Ok(r)) => Some(r),
        Some(Err(e)) => {
            eprintln!("WLTEMU_RESOURCES: {e}");
            return Err(ExitCode::FAILURE);
        }
        None => None,
    };
    let opts = wltemu::wallet::OpenOptions {
        boot: boot.as_deref(),
        seed,
        resources: resources.as_deref(),
        engine: cmd::engine(),
    };
    wltemu::wallet::open_opts(model, &bytes, opts).map_err(|e| {
        eprintln!("{model}: {e}");
        ExitCode::FAILURE
    })
}

fn run_wallet(w: &mut dyn wltemu::wallet::Wallet, ms: u64) -> ExitCode {
    let started = std::time::Instant::now();
    if std::env::var_os("WLTEMU_PROFILE").is_some() {
        return profile(w, ms, started);
    }
    if std::env::var_os("WLTEMU_FAULTS").is_some() {
        return faults(w, ms, started);
    }
    // `WLTEMU_REPLUG=1500,4000`: power-cycle the wallet at those instants (ms).
    let replug: Vec<u64> = std::env::var("WLTEMU_REPLUG")
        .ok()
        .map(|s| s.split(',').filter_map(|t| t.trim().parse().ok()).collect())
        .unwrap_or_default();
    // In 10 ms slices, so a framework error is reported near where it happened.
    let mut done = 0;
    let mut shown = u64::MAX;
    while done < ms {
        if replug.contains(&done)
            && let Err(e) = w.power_cycle()
        {
            eprintln!("at {done} ms: {e}");
        }
        let step = (ms - done).min(10);
        if let Err(e) = w.run_for(step * 1_000_000) {
            eprintln!("at {done} ms: {e}");
            break;
        }
        done += step;
        if std::env::var_os("WLTEMU_TRACE").is_some() {
            eprintln!("{done:>6} ms  {}", w.diag());
        }
        // WLTEMU_FRAMES=<ms>: the screen every <ms> of virtual time, when it
        // changed, so a long run shows the screens it passed through.
        if let Some(every) = std::env::var("WLTEMU_FRAMES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&e| e > 0 && done % e == 0)
        {
            let g = w.frame().generation;
            if g != shown {
                shown = g;
                println!("at {done} ms (every {every} ms):");
                print_frame(&w.frame());
            }
        }
    }
    eprintln!("{done} ms of virtual time in {:.2?}", started.elapsed());
    eprintln!("{}", w.diag());
    for (src, c) in w.model().entropy_sources().zip(w.entropy()) {
        eprintln!(
            "entropy {:<18} {:>8} draws {:>10} B delivered {:>8} B internal",
            src.part, c.draws, c.delivered, c.internal
        );
    }
    print_frame(&w.frame());
    ExitCode::SUCCESS
}

/// The screen in the terminal: two pixel rows per character cell, lit where
/// the pixel is not near black (a dim OLED contrast, such as the Mk5's, still
/// shows). Enough to read a 128x64 OLED.
fn print_frame(f: &wltemu::wallet::Frame<'_>) {
    let (w, h) = (usize::from(f.width), usize::from(f.height));
    let lit = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        y < h
            && f.rgba
                .get(i..i + 3)
                .is_some_and(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 96)
    };
    println!("+{}+", "-".repeat(w));
    for y in (0..h).step_by(2) {
        let row: String = (0..w)
            .map(|x| match (lit(x, y), lit(x, y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            })
            .collect();
        println!("|{row}|");
    }
    println!("+{}+ frame {}", "-".repeat(w), f.generation);
}

/// `WLTEMU_FAULTS=1`: run in 10 µs slices and print each bus fault the
/// firmware takes, by the address it faulted on (and the PC after it), once
/// per address: the unmapped blocks an image touches, in one run, even when
/// its handlers carry on past them. A bring-up aid.
fn faults(w: &mut dyn wltemu::wallet::Wallet, ms: u64, started: std::time::Instant) -> ExitCode {
    let field = |d: &str, key: &str| -> Option<String> {
        d.split_whitespace()
            .find_map(|t| t.strip_prefix(key).map(String::from))
    };
    let mut count = 0u64;
    let mut seen = std::collections::BTreeSet::new();
    for slice in 0..ms * 100 {
        if let Err(e) = w.run_for(10_000) {
            eprintln!("{e}");
            break;
        }
        let d = w.diag();
        let n: u64 = field(&d, "bus-faults=")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        if n != count {
            count = n;
            let at = d
                .split("(last at ")
                .nth(1)
                .and_then(|r| r.split(')').next())
                .unwrap_or("?")
                .to_string();
            if seen.insert(at.clone()) {
                let pc = field(&d, "pc=").unwrap_or_default();
                let lr = field(&d, "lr=").unwrap_or_default();
                eprintln!(
                    "{:>9.2} ms  fault #{n} at {at}  pc={pc} lr={lr}",
                    slice as f64 / 100.0
                );
            }
        }
    }
    eprintln!(
        "{ms} ms in {:.2?}: {count} bus faults, {} addresses",
        started.elapsed(),
        seen.len()
    );
    eprintln!("{}", w.diag());
    print_frame(&w.frame());
    ExitCode::SUCCESS
}

/// `WLTEMU_PROFILE=1`: sample the guest PC every 100 µs of virtual time and
/// print where the firmware spends it, and how much host time each region of
/// virtual time cost. A bring-up aid, not a profiler of the host.
fn profile(w: &mut dyn wltemu::wallet::Wallet, ms: u64, started: std::time::Instant) -> ExitCode {
    use std::collections::BTreeMap;
    use wltemu::rsemu::core::trace;
    // WLTEMU_PROFILE_FROM=<ms>: run that long unobserved first, so a late
    // stage of a boot is profiled on its own.
    let from: u64 = std::env::var("WLTEMU_PROFILE_FROM")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
        .min(ms);
    for _ in 0..from {
        if let Err(e) = w.run_for(1_000_000) {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    }
    trace::enable(trace::Channel::MMIO);
    let mut pcs: BTreeMap<String, u64> = BTreeMap::new();
    for _ in 0..(ms - from) * 10 {
        if let Err(e) = w.run_for(100_000) {
            eprintln!("{e}");
            break;
        }
        let d = w.diag();
        let pc = d
            .split_whitespace()
            .next()
            .unwrap_or("?")
            .trim_start_matches("pc=");
        // Bucket by 64-byte block: a loop shows as one line.
        let pc = u32::from_str_radix(pc.trim_start_matches("0x"), 16)
            .map_or(String::from("?"), |p| format!("{:#010x}", p & !63));
        *pcs.entry(pc).or_default() += 1;
    }
    let mut v: Vec<_> = pcs.into_iter().collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.1));
    let total: u64 = v.iter().map(|x| x.1).sum();
    eprintln!(
        "{ms} ms of virtual time in {:.2?}; PC samples by 64-byte block:",
        started.elapsed()
    );
    for (pc, n) in v.iter().take(15) {
        eprintln!("  {pc}  {:5.1}%", *n as f64 * 100.0 / total as f64);
    }
    // What the firmware touched, by MMIO region: a black-box view of the hot
    // code, like a logic analyser on the bus.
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
    ExitCode::SUCCESS
}
