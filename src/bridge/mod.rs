//! Bridges: the emulated device's USB link, offered to real host software.
//!
//! A bridge sits between a [`Wallet`](crate::wallet::Wallet)'s USB endpoints
//! ([`usb_send`](crate::wallet::Wallet::usb_send) /
//! [`usb_take`](crate::wallet::Wallet::usb_take)) and something on the host
//! that vendor tools know how to talk to. The emulator owns the clock, so a
//! bridge never runs on its own: whoever runs the wallet calls
//! [`Bridge::pump`] between slices of virtual time (the CLI's
//! `run --bridge`, a `wltemu serve` session, the scenario driver, for which a
//! bridge is a [`crate::drive::Attachment`]). Nothing is buffered across a
//! pump beyond what the socket itself holds.
//!
//! | bridge | for | module |
//! |---|---|---|
//! | `ckcc[:<path>]` | Coinkite's `ckcc` CLI and library, through their simulator transport (`ckcc -x`) | [`ckcc`] |
//! | `udp:<port>` | trezorlib / `trezorctl -p udp:127.0.0.1:<port>` (Trezor's emulator transport) | [`udp`] |
//!
//! docs/automation.md ("Bridges") is the user guide.

use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;

#[cfg(unix)]
pub mod ckcc;
pub mod udp;

/// Something that moves a wallet's USB traffic to and from the host: a
/// [`crate::drive::Attachment`], so the scenario driver pumps it as virtual
/// time passes. [`Bridge::pump`] moves whatever is waiting, both ways, and
/// never blocks; `describe` is one line for logs; `endpoint` says where
/// host software reaches it.
pub use crate::drive::Attachment as Bridge;

/// Open a bridge from its spec: `ckcc` (ckcc's default simulator socket,
/// `/tmp/ckcc-simulator.sock`) or `ckcc:<path>`; `udp:<port>`,
/// `udp:<addr>:<port>` (`127.0.0.1` when only a port is given; `udp:0` takes
/// a free port).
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
        "udp" => {
            let addr = if rest.contains(':') {
                String::from(rest)
            } else if rest.is_empty() {
                format!("127.0.0.1:{}", udp::DEFAULT_PORT)
            } else {
                format!("127.0.0.1:{rest}")
            };
            Ok(Box::new(udp::UdpBridge::bind(&addr)?))
        }
        _ => Err(format!(
            "unknown bridge {spec:?}: the bridges are ckcc[:<socket path>] (Coinkite's ckcc, simulator mode) and udp:<port> (trezorlib's emulator transport)"
        )),
    }
}
