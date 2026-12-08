//! The `wltemu` subcommands beyond `models`/`inspect`/`run`: the firmware
//! fetcher (PLAN phase 1) and the automation front ends (PLAN §6, phase 4).
//! docs/automation.md is the user guide.

pub mod fw;
pub mod glyphs;
pub mod live;
pub mod matrix;
pub mod pgp;
pub mod script;
pub mod serve;

use std::sync::OnceLock;

use wltemu::wallet::Engine;

/// The run's engine, set once by `main` ([`take_engine`]) when one is named.
static ENGINE: OnceLock<Engine> = OnceLock::new();

/// Take `--engine interp|jit` out of `args` (any subcommand), or else read
/// `WLTEMU_ENGINE`, and make it the engine every wallet this process opens
/// runs on ([`engine`]). Notes on stderr when the JIT is asked for and this
/// host interprets instead.
pub fn take_engine(args: &mut Vec<String>) -> Result<(), String> {
    let name = match fw::take_opt(args, "--engine") {
        Some(n) => Some(n),
        None => std::env::var("WLTEMU_ENGINE")
            .ok()
            .filter(|v| !v.is_empty()),
    };
    let Some(n) = name else {
        return Ok(());
    };
    let engine = Engine::parse(&n).ok_or(format!("--engine {n:?}: `interp` or `jit`"))?;
    if engine == Engine::Jit && !cfg!(feature = "jit") {
        return Err(
            "--engine jit: this wltemu was built without the `jit` feature (cargo build --release --features jit)"
                .into(),
        );
    }
    if !engine.native() {
        eprintln!("note: --engine {engine}: no host code generator here; the cores interpret");
    }
    let _ = ENGINE.set(engine);
    Ok(())
}

/// The engine `--engine` chose ([`take_engine`]); the interpreter if none.
pub fn engine() -> Engine {
    engine_given().unwrap_or_default()
}

/// The engine `--engine` or `WLTEMU_ENGINE` named, if either did: a
/// scenario's `engine` header applies only when neither does
/// (`wltemu::drive::runner::engine_for`).
pub fn engine_given() -> Option<Engine> {
    ENGINE.get().copied()
}
