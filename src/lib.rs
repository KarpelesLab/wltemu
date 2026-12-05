//! wltemu — a hardware-level emulator for cryptocurrency hardware wallets.
//!
//! Each supported wallet is an [rsemu](https://github.com/KarpelesLab/rsemu)
//! machine: the real MCU core and its peripherals, the secure element(s), the
//! display controller, the buttons/keypad/touch panel, USB and the rest of the
//! board, so an **unmodified, vendor-signed firmware image boots** — bootloader
//! included where the vendor ships one — and behaves the way the device does.
//!
//! Three goals shape the crate (`docs/PLAN.md`):
//!
//! 1. **Accuracy**: chips are modelled from their datasheets and reference
//!    manuals, and the board from documented pin maps; firmware runs as
//!    machine code, never as a high-level simulation of the wallet's logic.
//! 2. **The same emulator everywhere**: native (CLI, a local WebSocket server
//!    the web UI connects to) and in the browser (wasm on GitHub Pages). One
//!    code path, deterministic, so a session recorded on one replays on the
//!    other.
//! 3. **Automation**: a scripted driver presses buttons, reads the screen and
//!    talks USB, so every firmware version can be exercised and regression
//!    tested in CI.
//!
//! # Status
//!
//! Scaffold. The model [`catalog`] and the firmware image parsers in
//! [`firmware`] work; the boards in [`wallet`] do not boot anything yet.
//! `docs/PLAN.md` is the phase order.

#![cfg_attr(not(feature = "std"), no_std)]

extern crate alloc;

pub mod board;
#[cfg(feature = "cli")]
pub mod bridge;
pub mod catalog;
pub mod drive;
pub mod error;
#[cfg(feature = "fat")]
pub mod fat;
pub mod firmware;
#[cfg(feature = "cli")]
pub mod http;
pub mod json;
pub mod wallet;

#[cfg(feature = "cli")]
pub mod serve;
#[cfg(feature = "wasm")]
pub mod wasm;

pub use error::{Error, Result};

/// The rsemu framework this build is linked against, re-exported so a
/// downstream crate names exactly the same version.
pub use rsemu;
