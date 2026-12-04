//! Bridges: the emulated device's USB link, offered to real host software.
//!
//! A bridge sits between a [`Wallet`]'s USB endpoints
//! ([`Wallet::usb_send`] / [`Wallet::usb_take`]) and something on the host
//! that vendor tools know how to talk to. The emulator owns the clock, so a
//! bridge never runs on its own: whoever runs the wallet calls
//! [`Bridge::pump`] between slices of virtual time (the CLI's
//! `run --bridge`). Nothing is buffered across a pump beyond what the socket
//! itself holds.
//!
//! | bridge | for | module |
//! |---|---|---|
//! | `ckcc[:<path>]` | Coinkite's `ckcc` CLI and library, through their simulator transport (`ckcc -x`) | [`ckcc`] |
//!
//! docs/automation.md ("Bridges") is the user guide.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;

use crate::wallet::Wallet;

#[cfg(unix)]
pub mod ckcc;

/// Something that moves a wallet's USB traffic to and from the host.
pub trait Bridge: Send + core::fmt::Debug {
    /// Move whatever is waiting, both ways. Never blocks.
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String>;
    /// One line for logs: what it is bound to and what it moved.
    fn describe(&self) -> String;
}

/// Open a bridge from its spec: `ckcc` (ckcc's default simulator socket,
/// `/tmp/ckcc-simulator.sock`) or `ckcc:<path>`.
pub fn open(spec: &str) -> Result<Box<dyn Bridge>, String> {
    let (kind, rest) = spec.split_once(':').unwrap_or((spec, ""));
    match kind {
        #[cfg(unix)]
        "ckcc" => {
            let path = if rest.is_empty() {
                ckcc::DEFAULT_SOCKET
            } else {
                rest
            };
            Ok(Box::new(ckcc::CkccBridge::bind(path)?))
        }
        _ => Err(format!(
            "unknown bridge {spec:?}: the bridges are ckcc[:<socket path>] (Coinkite's ckcc, simulator mode)"
        )),
    }
}
