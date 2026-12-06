//! `wltemu run <model> <image> [ms] --bridge <spec> --card <file>`: run a
//! wallet with its USB bridged to the host and a microSD card in its slot,
//! and keep serving (docs/automation.md, "Bridges" and "Cards").
//!
//! The emulator runs flat out (it is slower than the device), in 1 ms slices
//! of virtual time; the bridge is pumped after each. The screen is printed to
//! stderr when it changes (at most twice a second), and lines on stdin press
//! keys and handle the card, so a person can answer the device's prompts
//! while a host tool talks to it:
//!
//! ```text
//! <key>                   press a key by its catalog label (ok, x, 0-9 on a
//!                         Coldcard; left, right on a Trezor)
//! both | b                press every button together (Trezor's "both")
//! hold <key>, release <key>
//! card insert <file> | card insert blank | card eject
//! card put <name> <file>  take the card out, write a file on it, put it back
//! card get <glob> <file>  copy a file off the card in the slot
//! card save <file>        the whole card image
//! show                    print the screen and the diagnostics line now
//! png <file>              save the screen
//! save <file>             write a save state (`.wltstate`) now
//! load <file>             continue from a save state
//! quit | q                stop
//! ```

use std::io::BufRead;
use std::process::ExitCode;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use wltemu::fat;
use wltemu::wallet::{InputEvent, Wallet};

/// Virtual time per slice.
const SLICE_NS: u64 = 1_000_000;
/// How long a key press is held, in virtual time.
const PRESS_NS: u64 = 80_000_000;

pub struct Options {
    pub bridge: Option<String>,
    pub card: Option<String>,
    /// The machine seed (`wallet::OpenOptions::seed`).
    pub seed: Option<u64>,
    pub ms: Option<u64>,
    /// `--load-state`, `--save-state`.
    pub states: States,
}

/// `run`'s `--load-state FILE` (continue from a save state) and
/// `--save-state FILE` (write one when the run ends), for both forms of
/// `run` (docs/automation.md, "Save states").
#[derive(Debug, Default)]
pub struct States {
    pub load: Option<String>,
    pub save: Option<String>,
}

impl States {
    /// Load `--load-state` into `w`, if given.
    pub fn load_into(&self, w: &mut dyn Wallet) -> Result<(), String> {
        match &self.load {
            Some(f) => load_state(w, f).map(|m| eprintln!("{m}")),
            None => Ok(()),
        }
    }

    /// Write `--save-state` from `w`, if given.
    pub fn save_from(&self, w: &dyn Wallet) -> Result<(), String> {
        match &self.save {
            Some(f) => save_state(w, f).map(|m| eprintln!("{m}")),
            None => Ok(()),
        }
    }
}

fn load_state(w: &mut dyn Wallet, file: &str) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    w.load_state(&bytes).map_err(|e| format!("{file}: {e}"))?;
    Ok(format!("state: continued from {file}"))
}

fn save_state(w: &dyn Wallet, file: &str) -> Result<String, String> {
    let bytes = w.save_state().map_err(|e| format!("{file}: {e}"))?;
    std::fs::write(file, &bytes).map_err(|e| format!("{file}: {e}"))?;
    Ok(format!("state: {} bytes -> {file}", bytes.len()))
}

/// Take `--bridge SPEC`, `--card FILE` and `--seed N` out of `run`'s
/// arguments.
pub fn take_options(args: &mut Vec<String>) -> Result<Options, String> {
    let seed = match super::fw::take_opt(args, "--seed") {
        Some(s) => Some(
            s.parse()
                .map_err(|_| format!("--seed {s:?}: not a number"))?,
        ),
        None => None,
    };
    Ok(Options {
        bridge: super::fw::take_opt(args, "--bridge"),
        card: super::fw::take_opt(args, "--card"),
        seed,
        ms: None,
        states: States::default(),
    })
}

fn key_index(w: &dyn Wallet, name: &str) -> Option<u8> {
    let mut i = 0u8;
    for inp in w.model().input {
        if let wltemu::catalog::Input::Buttons(l) | wltemu::catalog::Input::Keypad(l) = inp {
            for k in l.iter() {
                if k.eq_ignore_ascii_case(name)
                    || (name.len() == 1 && k.to_ascii_lowercase().starts_with(name))
                {
                    return Some(i);
                }
                i += 1;
            }
        }
    }
    None
}

fn all_buttons(w: &dyn Wallet) -> Vec<u8> {
    let n: usize = w
        .model()
        .input
        .iter()
        .map(|i| match i {
            wltemu::catalog::Input::Buttons(l) => l.len(),
            _ => 0,
        })
        .sum();
    (0..n as u8).collect()
}

/// A `card ...` line.
fn card(w: &mut dyn Wallet, words: &[&str]) -> Result<String, String> {
    let blank = || fat::format(fat::DEFAULT_CARD, "").map_err(|e| e.to_string());
    match words {
        ["insert", "blank"] => {
            w.insert_card(0, &blank()?).map_err(|e| e.to_string())?;
            Ok("a blank card is in".into())
        }
        ["insert", file] => {
            let img = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            w.insert_card(0, &img).map_err(|e| e.to_string())?;
            Ok(format!("{file} is in"))
        }
        ["eject"] => {
            w.eject_card(0).map_err(|e| e.to_string())?;
            Ok("the card is out".into())
        }
        ["put", name, file] => {
            let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
            let mut img = match w.card(0) {
                Some(_) => w.eject_card(0).map_err(|e| e.to_string())?,
                None => blank()?,
            };
            fat::write(&mut img, name, &data).map_err(|e| e.to_string())?;
            w.insert_card(0, &img).map_err(|e| e.to_string())?;
            Ok(format!("{name} ({} bytes) is on the card, and it is in", data.len()))
        }
        ["get", pattern, file] => {
            let img = w.card(0).ok_or("the slot is empty")?;
            let name = fat::find(&img, pattern).map_err(|e| e.to_string())?;
            let data = fat::read(&img, &name).map_err(|e| e.to_string())?;
            std::fs::write(file, &data).map_err(|e| format!("{file}: {e}"))?;
            Ok(format!("{name} ({} bytes) -> {file}", data.len()))
        }
        ["save", file] => {
            let img = w.card(0).ok_or("the slot is empty")?;
            std::fs::write(file, &img).map_err(|e| format!("{file}: {e}"))?;
            Ok(format!("the card -> {file}"))
        }
        ["ls"] => {
            let img = w.card(0).ok_or("the slot is empty")?;
            let l = fat::list(&img, "/").map_err(|e| e.to_string())?;
            Ok(l.iter()
                .map(|e| format!("{:>9} {}{}", e.len, e.name, if e.dir { "/" } else { "" }))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        _ => Err("card insert <file>|blank, card eject, card put <name> <file>, card get <glob> <file>, card save <file>, card ls".into()),
    }
}

/// Serve until `quit`, or until `ms` elapse.
pub fn serve(mut w: Box<dyn Wallet>, opts: &Options) -> ExitCode {
    let mut bridge = match opts.bridge.as_deref().map(wltemu::bridge::open) {
        Some(Ok(b)) => Some(b),
        Some(Err(e)) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
        None => None,
    };
    if let Some(b) = &bridge {
        eprintln!("bridge: {}", b.describe());
    }
    if let Some(file) = &opts.card {
        let words = if file == "blank" {
            ["insert", "blank"]
        } else {
            ["insert", file.as_str()]
        };
        match card(w.as_mut(), &words) {
            Ok(m) => eprintln!("card: {m}"),
            Err(e) => {
                eprintln!("--card: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if let Err(e) = opts.states.load_into(w.as_mut()) {
        eprintln!("{e}");
        return ExitCode::FAILURE;
    }
    let (tx, rx) = mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(l) = line else { break };
            if tx.send(l).is_err() {
                break;
            }
        }
    });
    let started = Instant::now();
    let mut virt: u64 = 0;
    let mut shown_gen = u64::MAX;
    let mut shown_at = Instant::now() - Duration::from_secs(1);
    let mut last_usb = String::new();
    // Releases due: (virtual instant, key).
    let mut releases: Vec<(u64, u8)> = Vec::new();
    let mut last_report = Instant::now();
    loop {
        if opts.ms.is_some_and(|ms| virt >= ms * 1_000_000) {
            break;
        }
        while let Ok(line) = rx.try_recv() {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                [] => {}
                ["q" | "quit" | "exit"] => {
                    eprintln!(
                        "{} ms of virtual time in {:.1?}",
                        virt / 1_000_000,
                        started.elapsed()
                    );
                    return match opts.states.save_from(w.as_ref()) {
                        Ok(()) => ExitCode::SUCCESS,
                        Err(e) => {
                            eprintln!("{e}");
                            ExitCode::FAILURE
                        }
                    };
                }
                ["save", file] => match save_state(w.as_ref(), file) {
                    Ok(m) | Err(m) => eprintln!("{m}"),
                },
                ["load", file] => match load_state(w.as_mut(), file) {
                    Ok(m) | Err(m) => eprintln!("{m}"),
                },
                ["show"] => {
                    crate::print_frame(&w.frame());
                    eprintln!("{}", w.diag());
                }
                ["png", file] => {
                    let f = w.frame();
                    let png =
                        wltemu::drive::png::encode(u32::from(f.width), u32::from(f.height), f.rgba);
                    if let Err(e) = std::fs::write(file, png) {
                        eprintln!("{file}: {e}");
                    }
                }
                ["card", rest @ ..] => match card(w.as_mut(), rest) {
                    Ok(m) => eprintln!("card: {m}"),
                    Err(e) => eprintln!("card: {e}"),
                },
                ["b" | "both"] => {
                    for index in all_buttons(w.as_ref()) {
                        w.input(InputEvent::Button { index, down: true });
                        releases.push((virt + PRESS_NS, index));
                    }
                }
                ["hold", k] | ["release", k] => match key_index(w.as_ref(), k) {
                    Some(index) => w.input(InputEvent::Button {
                        index,
                        down: words[0] == "hold",
                    }),
                    None => eprintln!("no key {k:?}"),
                },
                [k] => match key_index(w.as_ref(), k) {
                    Some(index) => {
                        w.input(InputEvent::Button { index, down: true });
                        releases.push((virt + PRESS_NS, index));
                    }
                    None => eprintln!("no key {k:?} (a key label, card ..., show, png F, quit)"),
                },
                _ => eprintln!("? {line}"),
            }
        }
        if let Err(e) = w.run_for(SLICE_NS) {
            eprintln!("at {} ms: {e}", virt / 1_000_000);
            eprintln!("{}", w.diag());
            return ExitCode::FAILURE;
        }
        virt += SLICE_NS;
        releases.retain(|&(at, index)| {
            if at <= virt {
                w.input(InputEvent::Button { index, down: false });
                false
            } else {
                true
            }
        });
        if let Some(b) = bridge.as_mut()
            && let Err(e) = b.pump(w.as_mut())
        {
            eprintln!("bridge: {e}");
        }
        let g = w.frame().generation;
        if g != shown_gen && shown_at.elapsed() >= Duration::from_millis(500) {
            shown_gen = g;
            shown_at = Instant::now();
            eprintln!("t={} ms", virt / 1_000_000);
            crate::print_frame(&w.frame());
        }
        // The USB state, when it changes (enumeration, resets); looked at
        // every 20 ms, as the diagnostics line is not free.
        if virt.is_multiple_of(20_000_000) {
            let d = w.diag();
            // (The reset countdown, `reset(3)`, is one state.)
            let usb = d.split(" usb=").nth(1).unwrap_or("");
            let usb = if usb.starts_with("reset(") {
                String::from("reset")
            } else {
                usb.to_string()
            };
            if usb != last_usb {
                eprintln!("t={} ms usb={usb}", virt / 1_000_000);
                last_usb = usb;
            }
        }
        if let Some(b) = &bridge
            && last_report.elapsed() >= Duration::from_secs(30)
        {
            last_report = Instant::now();
            eprintln!(
                "t={} ms ({:.3}x) bridge: {}",
                virt / 1_000_000,
                virt as f64 / 1e9 / started.elapsed().as_secs_f64(),
                b.describe()
            );
        }
    }
    eprintln!(
        "{} ms of virtual time in {:.1?}",
        virt / 1_000_000,
        started.elapsed()
    );
    eprintln!("{}", w.diag());
    crate::print_frame(&w.frame());
    match opts.states.save_from(w.as_ref()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
