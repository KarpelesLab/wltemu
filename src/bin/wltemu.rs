//! The `wltemu` command-line tool.
//!
//! ```text
//! wltemu models [--json]           list every model in the catalog
//! wltemu inspect <image>           identify and take apart a firmware image
//! wltemu run <model> <image>       boot a wallet (not yet)
//! ```
//!
//! Planned (docs/PLAN.md): `serve` (the local WebSocket server the web UI
//! connects to), `script` (run an automation scenario), `matrix` (a scenario
//! across every published firmware version).

use std::process::ExitCode;

use wltemu::catalog::MODELS;

fn usage() -> ExitCode {
    eprintln!(
        "usage:\n  wltemu models [--json]\n  wltemu inspect <image>\n  wltemu run <model> <image>"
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
        ["run", model, path] => {
            let bytes = match std::fs::read(path) {
                Ok(b) => b,
                Err(e) => {
                    eprintln!("{path}: {e}");
                    return ExitCode::FAILURE;
                }
            };
            match wltemu::wallet::open(model, &bytes) {
                Ok(_) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("{model}: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => usage(),
    }
}
