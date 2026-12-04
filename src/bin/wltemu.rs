//! The `wltemu` command-line tool.
//!
//! ```text
//! wltemu models [--json]           list every model in the catalog
//! wltemu inspect <image>           identify and take apart a firmware image
//! wltemu run <model> <image> [ms]  boot a wallet for `ms` of virtual time
//!                                  (default 2000) and print its screen
//! ```
//!
//! Planned (docs/PLAN.md): `serve` (the local WebSocket server the web UI
//! connects to), `script` (run an automation scenario), `matrix` (a scenario
//! across every published firmware version).

use std::process::ExitCode;

use wltemu::catalog::MODELS;

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  wltemu models [--json]\n  wltemu inspect <image>\n  wltemu run <model> <image> [ms]"
    );
    ExitCode::from(2)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
        ["run", model, path] => run(model, path, 2000),
        ["run", model, path, ms] => match ms.parse() {
            Ok(ms) => run(model, path, ms),
            Err(_) => usage(),
        },
        _ => usage(),
    }
}

fn run(model: &str, path: &str, ms: u64) -> ExitCode {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("{path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut w = match wltemu::wallet::open(model, &bytes) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("{model}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let started = std::time::Instant::now();
    // In 10 ms slices, so a framework error is reported near where it happened.
    let mut done = 0;
    while done < ms {
        let step = (ms - done).min(10);
        if let Err(e) = w.run_for(step * 1_000_000) {
            eprintln!("at {done} ms: {e}");
            break;
        }
        done += step;
        if std::env::var_os("WLTEMU_TRACE").is_some() {
            eprintln!("{done:>6} ms  {}", w.diag());
        }
    }
    eprintln!("{done} ms of virtual time in {:.2?}", started.elapsed());
    eprintln!("{}", w.diag());
    print_frame(&w.frame());
    ExitCode::SUCCESS
}

/// The screen in the terminal: two pixel rows per character cell, lit where
/// the pixel is brighter than mid-grey. Enough to read a 128x64 OLED.
fn print_frame(f: &wltemu::wallet::Frame<'_>) {
    let (w, h) = (usize::from(f.width), usize::from(f.height));
    let lit = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        y < h
            && f.rgba
                .get(i..i + 3)
                .is_some_and(|p| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]) > 384)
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
