//! trezorlib's UDP transport, bridged to the emulated USB endpoints.
//!
//! trezorlib (and so `trezorctl -p udp:127.0.0.1:21324`) can reach a device
//! over UDP; it is meant for emulators. Its framing was learned **black-box**
//! (no trezorlib or firmware source was read, CLAUDE.md): `trezorctl
//! get-features` was pointed at a UDP socket we controlled and every datagram
//! that arrived was logged. What it sends:
//!
//! * `PINGPING` (8 bytes): "is a device there?". It expects `PONGPONG` back
//!   and gives up on the path ("Could not find device") without it. It pings
//!   from a fresh source port before each connection.
//! * Then one **64-byte datagram per USB packet**, starting `?##`, from a
//!   second source port: exactly the report a Model One's interrupt OUT
//!   endpoint takes. Answers go back as 64-byte datagrams to the address the
//!   last packet came from.
//!
//! So the bridge is a cable: a datagram becomes one OUT packet
//! ([`Wallet::usb_send`]), and what the device sends on its IN endpoint
//! ([`Wallet::usb_take`]) goes back in 64-byte datagrams. `PONGPONG` is
//! answered only while [`Wallet::usb_ready`] says the host side has the
//! device configured, so "a device is there" means what it means on a PC.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use std::io::ErrorKind;
use std::net::{SocketAddr, UdpSocket};

use super::Bridge;
use crate::wallet::Wallet;

/// The port trezorlib's UDP transport uses when none is given.
pub const DEFAULT_PORT: u16 = 21324;
/// A USB full-speed interrupt packet, the unit of the transport.
pub const PACKET: usize = 64;

/// One UDP socket bridged to a wallet's USB endpoints.
#[derive(Debug)]
pub struct UdpBridge {
    sock: UdpSocket,
    peer: Option<SocketAddr>,
    /// Bytes from the device not yet sent.
    pending: Vec<u8>,
    /// Packets sent to the device.
    pub to_device: u64,
    /// Packets sent to the host.
    pub to_host: u64,
    /// `PINGPING`s answered with `PONGPONG`.
    pub pings: u64,
}

impl UdpBridge {
    /// Bind `addr` (`127.0.0.1:21324`). Non-blocking.
    pub fn bind(addr: &str) -> Result<UdpBridge, String> {
        let sock = UdpSocket::bind(addr).map_err(|e| format!("udp {addr}: {e}"))?;
        sock.set_nonblocking(true)
            .map_err(|e| format!("udp {addr}: {e}"))?;
        Ok(UdpBridge {
            sock,
            peer: None,
            pending: Vec::new(),
            to_device: 0,
            to_host: 0,
            pings: 0,
        })
    }

    /// The address it is bound to (useful with port 0).
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.sock.local_addr().ok()
    }
}

impl Bridge for UdpBridge {
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String> {
        let mut buf = [0u8; 2048];
        loop {
            match self.sock.recv_from(&mut buf) {
                Ok((n, from)) => {
                    let d = &buf[..n];
                    if d == b"PINGPING" {
                        if wallet.usb_ready() {
                            self.pings += 1;
                            let _ = self.sock.send_to(b"PONGPONG", from);
                        }
                    } else if !d.is_empty() {
                        self.peer = Some(from);
                        self.to_device += 1;
                        wallet.usb_send(d);
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                // A previous peer went away (ICMP port unreachable surfaces
                // here on Linux): not the bridge's problem.
                Err(e) if e.kind() == ErrorKind::ConnectionRefused => {}
                Err(e) => return Err(format!("udp: {e}")),
            }
        }
        self.pending.extend_from_slice(&wallet.usb_take());
        let mut at = 0;
        while at < self.pending.len() {
            let end = (at + PACKET).min(self.pending.len());
            if let Some(p) = self.peer {
                match self.sock.send_to(&self.pending[at..end], p) {
                    Ok(_) => self.to_host += 1,
                    Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                    Err(_) => {}
                }
            }
            at = end;
        }
        self.pending.drain(..at);
        Ok(())
    }

    fn endpoint(&self) -> Option<String> {
        self.local_addr().map(|a| format!("udp:{a}"))
    }

    fn describe(&self) -> String {
        format!(
            "udp {}: {} packets to the device, {} to the host, {} pings",
            self.local_addr()
                .map_or_else(|| String::from("?"), |a| format!("{a}")),
            self.to_device,
            self.to_host,
            self.pings
        )
    }
}
