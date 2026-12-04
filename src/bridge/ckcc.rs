//! Coinkite's `ckcc` tools, bridged to a Coldcard's emulated USB.
//!
//! `ckcc` (the `ckcc-protocol` package, MIT) reaches a real Coldcard over
//! USB HID, and Coinkite's own simulator over a Unix datagram socket; its
//! `-x` flag picks the socket at `/tmp/ckcc-simulator.sock`, and `-s <path>`
//! another one. What that transport is, from `ckcc/client.py`
//! (`UnixSimulatorPipe`, ckcc-protocol 1.6.0) and hw-reference
//! usb-ckcc-protocol.md §1.1-§1.2:
//!
//! * the simulator **binds** the socket path; the client binds a path of its
//!   own (`/tmp/ckcc-client-<pid>-<n>.sock`) and connects to the simulator's;
//! * each datagram is **one 64-byte HID report**: what the host would write
//!   to the device's interrupt OUT endpoint, its leading HID report number
//!   dropped, so byte 0 is ckcc's framing byte (`len | 0x40 encrypted |
//!   0x80 last`). Answers are 64-byte datagrams too, exactly the device's
//!   interrupt IN reports.
//!
//! So the bridge is a cable, like the UDP one for trezorlib: a datagram
//! becomes one OUT report ([`Wallet::usb_send`]), and what the device sends
//! on its IN endpoint ([`Wallet::usb_take`]) goes back, 64 bytes at a time,
//! to the client that last wrote. Nothing in between parses ckcc's protocol,
//! so the same bridge carries stock firmware's protocol or CatCard's in its
//! ckcc mode. [`frame`] and [`Reassembly`] are that framing, for tests and
//! scripts that speak it themselves.
//!
//! **Timeouts.** ckcc gives a reply 3 s of wall time (`CKCC_DEFAULT_TIMEOUT`,
//! in ms, overrides it), and the emulator runs slower than the device
//! (docs/wallets/coldcard.md), so give it longer: `CKCC_DEFAULT_TIMEOUT=600000`.
//! Reports that arrive before the host side has the device configured
//! ([`Wallet::usb_ready`]) are dropped, as a real host would have no device
//! to write them to, and counted.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use std::io::ErrorKind;
use std::os::unix::fs::FileTypeExt;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;

use super::Bridge;
use crate::wallet::Wallet;

/// The socket `ckcc -x` talks to (`DEFAULT_SIM_SOCKET` in ckcc's client).
pub const DEFAULT_SOCKET: &str = "/tmp/ckcc-simulator.sock";
/// A HID report, the unit of the transport.
pub const REPORT: usize = 64;
/// Payload bytes per report, after the framing byte.
pub const PAYLOAD: usize = REPORT - 1;
/// Framing byte: this report ends the message.
pub const LAST: u8 = 0x80;
/// Framing byte: the message is encrypted (set on its last report).
pub const ENCRYPTED: u8 = 0x40;

/// A message as the reports that carry it (usb-ckcc-protocol.md §1.2): up
/// to 63 payload bytes each behind a framing byte, the last one flagged
/// [`LAST`] (and [`ENCRYPTED`] if `encrypted`), the tail of the last report
/// zero. An empty message is the one report ckcc sends to resynchronise
/// (§1.4).
pub fn frame(msg: &[u8], encrypted: bool) -> Vec<[u8; REPORT]> {
    let mut out = Vec::new();
    let mut chunks = msg.chunks(PAYLOAD).peekable();
    if chunks.peek().is_none() {
        let mut r = [0u8; REPORT];
        r[0] = LAST;
        out.push(r);
    }
    while let Some(c) = chunks.next() {
        let mut r = [0u8; REPORT];
        r[0] = c.len() as u8;
        if chunks.peek().is_none() {
            r[0] |= LAST | if encrypted { ENCRYPTED } else { 0 };
        }
        r[1..=c.len()].copy_from_slice(c);
        out.push(r);
    }
    out
}

/// Reports back into messages, as ckcc's reader does: `flag & 0x3F` payload
/// bytes from each, until one has [`LAST`].
#[derive(Debug, Default, Clone)]
pub struct Reassembly {
    buf: Vec<u8>,
}

impl Reassembly {
    /// Take one report; a whole message comes back with whether it was
    /// encrypted. A report shorter than its own length byte is an error.
    pub fn push(&mut self, report: &[u8]) -> Result<Option<(Vec<u8>, bool)>, String> {
        let flag = *report.first().ok_or("an empty report")?;
        let n = usize::from(flag & 0x3F);
        let payload = report
            .get(1..1 + n)
            .ok_or_else(|| format!("a report of {} bytes says it carries {n}", report.len()))?;
        self.buf.extend_from_slice(payload);
        Ok((flag & LAST != 0).then(|| (core::mem::take(&mut self.buf), flag & ENCRYPTED != 0)))
    }
}

/// ckcc's simulator socket, bridged to a wallet's USB endpoints.
#[derive(Debug)]
pub struct CkccBridge {
    sock: UnixDatagram,
    path: PathBuf,
    /// The client that wrote last: answers go there.
    peer: Option<PathBuf>,
    /// Bytes from the device not yet sent.
    pending: Vec<u8>,
    /// Reports sent to the device.
    pub to_device: u64,
    /// Reports sent to the host.
    pub to_host: u64,
    /// Reports dropped because the device was not configured yet.
    pub dropped: u64,
}

impl CkccBridge {
    /// Bind the simulator socket at `path`. A socket left there by an
    /// earlier run is removed first; one that something still listens on,
    /// or any other file, is an error.
    pub fn bind(path: &str) -> Result<CkccBridge, String> {
        let p = PathBuf::from(path);
        if let Ok(meta) = std::fs::symlink_metadata(&p) {
            if !meta.file_type().is_socket() {
                return Err(format!("{path}: exists and is not a socket"));
            }
            let probe = UnixDatagram::unbound().map_err(|e| format!("{path}: {e}"))?;
            if probe.connect(&p).is_ok() {
                return Err(format!(
                    "{path}: another simulator (or bridge) is listening there"
                ));
            }
            std::fs::remove_file(&p).map_err(|e| format!("{path}: {e}"))?;
        }
        let sock = UnixDatagram::bind(&p).map_err(|e| format!("{path}: {e}"))?;
        sock.set_nonblocking(true)
            .map_err(|e| format!("{path}: {e}"))?;
        Ok(CkccBridge {
            sock,
            path: p,
            peer: None,
            pending: Vec::new(),
            to_device: 0,
            to_host: 0,
            dropped: 0,
        })
    }
}

impl Drop for CkccBridge {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Bridge for CkccBridge {
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String> {
        let mut buf = [0u8; 2048];
        loop {
            match self.sock.recv_from(&mut buf) {
                Ok((n, from)) => {
                    if let Some(p) = from.as_pathname() {
                        self.peer = Some(p.to_path_buf());
                    }
                    if n == 0 {
                        continue;
                    }
                    if wallet.usb_ready() {
                        // One report per datagram: ckcc sends exactly 64.
                        wallet.usb_send(&buf[..n.min(REPORT)]);
                        self.to_device += 1;
                    } else {
                        self.dropped += 1;
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(format!("ckcc socket: {e}")),
            }
        }
        self.pending.extend_from_slice(&wallet.usb_take());
        let mut at = 0;
        while at + REPORT <= self.pending.len() || (at < self.pending.len() && self.peer.is_none())
        {
            let end = (at + REPORT).min(self.pending.len());
            let Some(peer) = &self.peer else {
                // Nobody to answer: what the device said goes nowhere, as
                // reports a host never reads.
                at = self.pending.len();
                break;
            };
            match self.sock.send_to(&self.pending[at..end], peer) {
                Ok(_) => self.to_host += 1,
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                // The client went away (its socket file is gone): drop it.
                Err(_) => self.peer = None,
            }
            at = end;
        }
        self.pending.drain(..at);
        Ok(())
    }

    fn endpoint(&self) -> Option<String> {
        Some(format!("ckcc:{}", self.path.display()))
    }

    fn describe(&self) -> String {
        format!(
            "ckcc {}: {} reports to the device, {} to the host, {} dropped before the device was configured",
            self.path.display(),
            self.to_device,
            self.to_host,
            self.dropped
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::{EntropyCount, Frame, InputEvent};
    use alloc::boxed::Box;

    #[test]
    fn framing_is_ckccs() {
        // `ping` with 70 bytes: 63 in a report flagged 63, the rest in a
        // last report (usb-ckcc-protocol.md §1.2).
        let msg: Vec<u8> = b"ping".iter().copied().chain(0..66u8).collect();
        let r = frame(&msg, false);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0][0], 63);
        assert_eq!(&r[0][1..5], b"ping");
        assert_eq!(r[1][0], LAST | 7);
        assert!(r[1][8..].iter().all(|&b| b == 0));
        let e = frame(b"vers", true);
        assert_eq!(e[0][0], LAST | ENCRYPTED | 4);
        // The resync report: no payload, last.
        assert_eq!(frame(&[], false)[0][0], LAST);

        let mut re = Reassembly::default();
        assert_eq!(re.push(&r[0]).unwrap(), None);
        assert_eq!(re.push(&r[1]).unwrap(), Some((msg, false)));
        assert_eq!(re.push(&e[0]).unwrap(), Some((b"vers".to_vec(), true)));
        assert!(re.push(&[5, 1, 2]).is_err());
    }

    /// A device that answers each report with the same report, flags and
    /// all, once it is "configured".
    #[derive(Debug)]
    struct Echo {
        ready: bool,
        out: Vec<u8>,
        rgba: Vec<u8>,
    }

    impl Wallet for Echo {
        fn model(&self) -> &'static crate::catalog::Model {
            crate::catalog::model("coldcard-mk3").unwrap()
        }
        fn run_for(&mut self, _: u64) -> crate::Result<()> {
            Ok(())
        }
        fn frame(&self) -> Frame<'_> {
            Frame {
                width: 1,
                height: 1,
                rgba: &self.rgba,
                generation: 0,
            }
        }
        fn input(&mut self, _: InputEvent) {}
        fn entropy(&self) -> Vec<EntropyCount> {
            Vec::new()
        }
        fn usb_take(&mut self) -> Box<[u8]> {
            core::mem::take(&mut self.out).into_boxed_slice()
        }
        fn usb_send(&mut self, data: &[u8]) {
            self.out.extend_from_slice(data);
        }
        fn usb_ready(&self) -> bool {
            self.ready
        }
    }

    #[test]
    fn a_ckcc_client_reaches_the_device_and_back() {
        let dir = std::env::temp_dir().join(format!("wltemu-ckcc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let sim = dir.join("ckcc-simulator.sock");
        let mut bridge = CkccBridge::bind(sim.to_str().unwrap()).unwrap();
        // A second bridge on a live socket is refused.
        drop(CkccBridge::bind(sim.to_str().unwrap()).unwrap_err());
        let mut w = Echo {
            ready: false,
            out: Vec::new(),
            rgba: alloc::vec![0; 4],
        };

        // The client end, as ckcc's UnixSimulatorPipe makes it.
        let client_path = dir.join("ckcc-client-1-0.sock");
        let _ = std::fs::remove_file(&client_path);
        let client = UnixDatagram::bind(&client_path).unwrap();
        client.connect(&sim).unwrap();
        client
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();

        // Before the device is configured, reports are dropped.
        client.send(&frame(b"vers", false)[0]).unwrap();
        bridge.pump(&mut w).unwrap();
        assert_eq!((bridge.to_device, bridge.dropped), (0, 1));

        w.ready = true;
        let msg: Vec<u8> = b"ping".iter().copied().chain(0..100u8).collect();
        for r in frame(&msg, false) {
            client.send(&r).unwrap();
        }
        bridge.pump(&mut w).unwrap();
        assert_eq!((bridge.to_device, bridge.to_host), (2, 2));
        let mut re = Reassembly::default();
        let mut got = None;
        for _ in 0..2 {
            let mut b = [0u8; 128];
            let n = client.recv(&mut b).unwrap();
            assert_eq!(n, REPORT);
            got = re.push(&b[..n]).unwrap();
        }
        assert_eq!(got, Some((msg, false)));
        assert!(bridge.describe().contains("2 reports to the device"));
        drop(bridge);
        assert!(!sim.exists(), "the socket is removed when the bridge goes");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
