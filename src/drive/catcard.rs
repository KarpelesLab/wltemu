//! The host side of CatCard's own USB protocol and its paired encrypted
//! channel (`ncry` v2): what CatCard's `tools/usbclient.py hid --pair` does,
//! done by the scenario itself, as [`super::ckcc`] does for Coinkite's
//! protocol. CatCard is our firmware (MIT, `TibaneLabs/catcard`); this
//! follows its `docs/USB.md` ("The protocol", "The encrypted channel"),
//! cited as USB.md below.
//!
//! * **Framing** (USB.md, "The protocol"): 64-byte HID reports. A START
//!   report is kind `01`, a sequence byte, a little-endian `u16` opcode (a
//!   request) or status (a reply), a `u32` payload length and the first 56
//!   payload bytes; a CONT report is kind `02`, the sequence byte and 62
//!   more. The sequence byte counts the frames of one message.
//! * **Pairing** (USB.md, "The encrypted channel"): the host commits to an
//!   ephemeral X25519 key (`PairCommit`, `SHA-256("catcard-pair-v2/commit"
//!   ‖ host_pub)`), the device answers with its own key, the host reveals
//!   (`PairReveal`). With the transcript `commit ‖ device_pub ‖ host_pub` as
//!   salt, HKDF-SHA256 over the X25519 secret gives the two directional keys
//!   (`catcard-ncry-v2`, 64 bytes: host→device then device→host) and the
//!   **pairing code** (`catcard-pair-v2/code`, 8 bytes, big-endian `u64`
//!   mod 10^6, shown `123 456`). The device shows the code; a person
//!   compares it with the host's and accepts on the device; the host's
//!   sealed `PairConfirm` is answered `Ok` once both have.
//! * **Records**: `NcryMsg` carries `[ciphertext][16-byte tag]`,
//!   ChaCha20-Poly1305 under the direction's key, the nonce the
//!   direction's message count little-endian in its low eight bytes, no
//!   AAD; the plaintext is `[u16 opcode][payload]` in and `[u16
//!   status][payload]` out. A record that fails its tag tears the session
//!   down on the device.
//!
//! The host's ephemeral scalar is derived from a counter, not drawn from a
//! random source: a run is a pure function of its inputs (CLAUDE.md). The
//! device's comes from its own DRBG, seeded from the emulated TRNGs.
//!
//! Steps (docs/automation.md, "Host steps"):
//!
//! ```text
//! catcard pair [within T]            PairCommit, PairReveal; the code for `capture X catcard code`
//! catcard confirm [within T]         sealed PairConfirm, again while the device answers NotNow
//! catcard send OPCODE [HEX]          a sealed request (a name below, or 4 hex digits)
//! catcard tamper OPCODE [HEX]        the same with one bit of its tag flipped
//! catcard clear OPCODE [HEX]         a request in the clear
//! catcard expect [clear] STATUS [HEX] [within T]   the next reply: its status, its payload's start
//! catcard abort                      PairAbort, in the clear
//! catcard result [STATUS] [within T] HostResult polled, then paged; fields for `capture`
//! catcard address CHAIN FORMAT PATH [show]           HostAddressAt
//! catcard message CHAIN FORMAT SCHEME PATH TEXT      HostSignMessage
//! catcard sign CHAIN FILE PATH...    HostSignBegin, HostSignData..., HostSignCommit
//! catcard upgrade FILE [within T]    UpgradeOffer in the clear (a DfuSe file unwrapped)
//! ```
//!
//! The host-wallet commands follow USB.md, "Host-wallet commands": every
//! request sealed, the person answering on the device, the result fetched
//! with `HostResult` ([`result_fields`] names its parts).

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

/// A HID report.
pub const REPORT: usize = 64;
/// Payload bytes in a START report.
pub const START_PAYLOAD: usize = REPORT - 8;
/// Payload bytes in a CONT report.
pub const CONT_PAYLOAD: usize = REPORT - 2;
/// Report kinds.
pub const KIND_START: u8 = 0x01;
/// A report after the first of its message.
pub const KIND_CONT: u8 = 0x02;
/// The AEAD tag after a sealed record's ciphertext.
pub const TAG: usize = 16;

/// Opcodes by name (USB.md, "The protocol"; CatCard's `catcard_usb::Opcode`).
pub const OPCODES: &[(&str, u16)] = &[
    ("Ping", 0x0001),
    ("Identify", 0x0002),
    ("UpgradeOffer", 0x0010),
    ("UpgradeCommit", 0x0011),
    ("ReadLog", 0x0012),
    ("UpgradePacked", 0x0013),
    ("NcryMsg", 0x0041),
    ("PairCommit", 0x0042),
    ("PairReveal", 0x0043),
    ("PairConfirm", 0x0044),
    ("PairAbort", 0x0045),
    ("HostAddresses", 0x0050),
    ("HostSignBegin", 0x0051),
    ("HostSignData", 0x0052),
    ("HostSignCommit", 0x0053),
    ("HostResult", 0x0054),
    ("HostAbort", 0x0055),
    ("HostAddressAt", 0x0056),
    ("HostSignMessage", 0x0057),
    ("HostInfo", 0x0058),
    ("RngSample", 0x0060),
    ("RngHealth", 0x0061),
];

/// Chains by name (USB.md, "Host-wallet commands": CatCard's
/// `catcard_wallet::chain::ChainId`).
pub const CHAINS: &[(&str, u8)] = &[
    ("btc", 1),
    ("eth", 2),
    ("sol", 3),
    ("ltc", 4),
    ("doge", 5),
    ("bch", 6),
    ("mona", 7),
    ("xep", 8),
    ("trx", 9),
    ("nmc", 10),
];

/// Address formats by name (USB.md, "Getting addresses").
pub const FORMATS: &[(&str, u8)] = &[
    ("p2pkh", 1),
    ("p2sh-p2wpkh", 2),
    ("p2wpkh", 3),
    ("p2tr", 4),
    ("evm", 5),
    ("tron", 6),
    ("solana", 7),
];

/// Message signature schemes by name (USB.md, "Signing a message").
pub const SCHEMES: &[(&str, u8)] = &[
    ("bip137", 1),
    ("bip322", 2),
    ("bip322-full", 3),
    ("eip191", 4),
    ("tip191", 5),
    ("eip712", 6),
    ("solana-offchain", 7),
    ("solana-offchain-v0", 8),
];

fn small(table: &[(&str, u8)], what: &str, w: &str) -> Result<u8, String> {
    table
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(w))
        .map(|&(_, v)| v)
        .or_else(|| w.parse().ok())
        .ok_or_else(|| format!("catcard: no {what} {w}"))
}

fn small_name(table: &[(&str, u8)], v: u8) -> String {
    table
        .iter()
        .find(|&&(_, x)| x == v)
        .map_or_else(|| format!("{v}"), |(n, _)| String::from(*n))
}

/// Reply statuses by name (CatCard's `catcard_usb::Status`).
pub const STATUSES: &[(&str, u16)] = &[
    ("Ok", 0x0000),
    ("UnknownOpcode", 0x0001),
    ("NotNow", 0x0002),
    ("BadRequest", 0x0003),
    ("Declined", 0x0004),
    ("Refused", 0x0005),
    ("Busy", 0x0006),
    ("RetryUncompressed", 0x0007),
];

fn by_name(table: &[(&str, u16)], w: &str) -> Option<u16> {
    table
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(w))
        .map(|&(_, v)| v)
        .or_else(|| {
            (w.len() == 4)
                .then(|| u16::from_str_radix(w, 16).ok())
                .flatten()
        })
}

/// A status's name, or its number.
pub fn status_name(s: u16) -> String {
    STATUSES
        .iter()
        .find(|&&(_, v)| v == s)
        .map_or_else(|| format!("{s:04x}"), |(n, _)| String::from(*n))
}

/// A `catcard` step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// `catcard pair [within T]`.
    Pair(u64),
    /// `catcard confirm [within T]`.
    Confirm(u64),
    /// `catcard send|tamper|clear OPCODE [HEX]`: the opcode, the payload,
    /// how it goes.
    Send(u16, Vec<u8>, Mode),
    /// `catcard expect [clear] STATUS [HEX] [within T]`.
    Expect {
        /// A reply in the clear to a sealed request (the device refused
        /// the record).
        clear: bool,
        /// The status.
        status: u16,
        /// The payload starts with these bytes.
        payload: Vec<u8>,
        /// How long to wait for it (ns).
        within: u64,
    },
    /// `catcard abort`.
    Abort,
    /// `catcard result [STATUS] [within T]`: `HostResult` polled while
    /// the person decides, then paged until whole.
    Result(u16, u64),
    /// `catcard address CHAIN FORMAT PATH [show]`: `HostAddressAt`.
    AddressAt {
        /// [`CHAINS`].
        chain: u8,
        /// [`FORMATS`].
        format: u8,
        /// `m/84h/0h/0h/0/0`.
        path: String,
        /// Flag bit 0: the address on the device's screen too.
        show: bool,
    },
    /// `catcard message CHAIN FORMAT SCHEME PATH TEXT`: `HostSignMessage`.
    Message {
        /// [`CHAINS`].
        chain: u8,
        /// [`FORMATS`].
        format: u8,
        /// [`SCHEMES`].
        scheme: u8,
        /// The key that signs.
        path: String,
        /// The message.
        text: String,
    },
    /// `catcard sign CHAIN FILE PATH...`: the sign blob uploaded
    /// (`HostSignBegin`, `HostSignData`, `HostSignCommit`).
    Sign {
        /// [`CHAINS`].
        chain: u8,
        /// The transaction (a PSBT: binary, Base64 or hex).
        file: String,
        /// The keys that must sign.
        paths: Vec<String>,
    },
    /// `catcard upgrade FILE [within T]`: the image (a DfuSe file's
    /// element, or a raw image) offered in the clear (`UpgradeOffer`).
    Upgrade(String, u64),
}

/// A path as the host-wallet commands carry it: `[u8 depth][depth × u32]`,
/// little-endian, the hardened bit set on hardened steps (USB.md,
/// "Host-wallet commands").
pub fn path_bytes(indexes: &[u32]) -> Result<Vec<u8>, String> {
    if indexes.is_empty() || indexes.len() > 8 {
        return Err(format!(
            "catcard: a path of {} steps (1 to 8)",
            indexes.len()
        ));
    }
    let mut b = alloc::vec![indexes.len() as u8];
    for i in indexes {
        b.extend_from_slice(&i.to_le_bytes());
    }
    Ok(b)
}

/// Bytes read off the front of a host-wallet result.
struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.0.len() < n {
            return Err(format!(
                "a result cut short ({} bytes left, {n} wanted)",
                self.0.len()
            ));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> Result<u32, String> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn short(&mut self) -> Result<&'a [u8], String> {
        let n = self.u8()?;
        self.take(n.into())
    }
    fn path(&mut self) -> Result<String, String> {
        let n = self.u8()?;
        let mut s = String::from("m");
        for _ in 0..n {
            let i = self.u32()?;
            if i & 0x8000_0000 != 0 {
                s += &format!("/{}h", i & 0x7fff_ffff);
            } else {
                s += &format!("/{i}");
            }
        }
        Ok(s)
    }
    fn text(&mut self) -> Result<String, String> {
        Ok(String::from_utf8_lossy(self.short()?).into_owned())
    }
}

/// A host-wallet result (USB.md, "Getting addresses", "One address, by
/// its path", "Signing", "Signing a message") as named fields, for
/// `capture NAME catcard FIELD`:
///
/// - addresses (kind 1): `xfp`, `account`, `count`, and for each entry
///   `xpub:FORMAT:CHAIN`, `address:FORMAT:CHAIN`, `path:FORMAT:CHAIN`
///   (the account's), `pubkey:FORMAT:CHAIN`, with `:CHAIN` optional for
///   Bitcoin;
/// - one address (kind 5): `xfp`, `chain`, `format`, `path`, `address`,
///   `pubkey`;
/// - a Bitcoin signature (kind 2): `psbt` (Base64), `psbt-version`, `tx`
///   (hex, empty when not final); EVM (kind 3): `tx`; Solana (kind 4):
///   `signatures`, `tx`;
/// - a message signature (kind 6): `chain`, `scheme`, `path`, `address`,
///   `signature` (as the device wrote it when it is text, else hex).
pub fn result_fields(b: &[u8]) -> Result<Vec<(String, String)>, String> {
    let mut c = Cursor(b);
    let mut f: Vec<(String, String)> = Vec::new();
    let mut put = |k: String, v: String| f.push((k, v));
    let kind = c.u8()?;
    put("kind".into(), format!("{kind}"));
    match kind {
        1 => {
            let _version = c.u8()?;
            put("xfp".into(), hex(c.take(4)?));
            put("account".into(), format!("{}", c.u32()?));
            let n = c.u8()?;
            put("count".into(), format!("{n}"));
            for _ in 0..n {
                let shape = c.u8()?;
                let chain = small_name(CHAINS, c.u8()?);
                let format = small_name(FORMATS, c.u8()?);
                let account = c.path()?;
                let _address_path = c.path()?;
                let xpub = if shape == 1 { Some(c.text()?) } else { None };
                let address = c.text()?;
                let pubkey = hex(c.short()?);
                let mut keys = alloc::vec![format!("{format}:{chain}")];
                if chain == "btc" {
                    keys.push(format.clone());
                }
                for k in keys {
                    put(format!("path:{k}"), account.clone());
                    if let Some(x) = &xpub {
                        put(format!("xpub:{k}"), x.clone());
                    }
                    put(format!("address:{k}"), address.clone());
                    put(format!("pubkey:{k}"), pubkey.clone());
                }
            }
        }
        5 => {
            let _version = c.u8()?;
            put("xfp".into(), hex(c.take(4)?));
            put("chain".into(), small_name(CHAINS, c.u8()?));
            put("format".into(), small_name(FORMATS, c.u8()?));
            put("path".into(), c.path()?);
            put("address".into(), c.text()?);
            put("pubkey".into(), hex(c.short()?));
        }
        2 => {
            put("psbt-version".into(), format!("{}", c.u8()?));
            let n = c.u32()? as usize;
            put("psbt".into(), base64(c.take(n)?));
            let n = c.u32()? as usize;
            put("tx".into(), hex(c.take(n)?));
        }
        3 => {
            let n = c.u32()? as usize;
            put("tx".into(), hex(c.take(n)?));
        }
        4 => {
            let n = c.u8()?;
            let mut sigs = Vec::new();
            for _ in 0..n {
                let slot = c.u8()?;
                sigs.push(format!("{slot}:{}", hex(c.take(64)?)));
            }
            put("signatures".into(), sigs.join(" "));
            let n = c.u32()? as usize;
            put("tx".into(), base64(c.take(n)?));
        }
        6 => {
            let _version = c.u8()?;
            put("chain".into(), small_name(CHAINS, c.u8()?));
            put("scheme".into(), small_name(SCHEMES, c.u8()?));
            put("path".into(), c.path()?);
            put("address".into(), c.text()?);
            let n = c.u16()?;
            let sig = c.take(n.into())?;
            let text = sig.iter().all(u8::is_ascii_graphic);
            put(
                "signature".into(),
                if text {
                    String::from_utf8_lossy(sig).into_owned()
                } else {
                    hex(sig)
                },
            );
        }
        k => return Err(format!("a result of kind {k}")),
    }
    if !c.0.is_empty() {
        return Err(format!("{} bytes after the result", c.0.len()));
    }
    Ok(f)
}

/// Base64 (RFC 4648, padded).
fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in data.chunks(3) {
        let n = c.len();
        let v = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= n {
                s.push(char::from(A[(v >> (18 - 6 * i) & 63) as usize]));
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// How [`Step::Send`] sends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Sealed inside `NcryMsg`.
    Sealed,
    /// Sealed, then one bit of the tag flipped.
    Tampered,
    /// In the clear.
    Clear,
}

const USAGE: &str = "catcard pair|confirm [within T] | catcard send|tamper|clear OPCODE [HEX] | catcard expect [clear] STATUS [HEX] [within T] | catcard abort | catcard result [STATUS] [within T] | catcard address CHAIN FORMAT PATH [show] | catcard message CHAIN FORMAT SCHEME PATH TEXT | catcard sign CHAIN FILE PATH... | catcard upgrade FILE [within T]";

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok())
        .collect()
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Parse a `catcard` step's words (the first is `catcard`). `dur` reads a
/// duration (`5s`, `300ms`) in ns.
pub fn parse(w: &[String], dur: &dyn Fn(&str) -> Result<u64, String>) -> Result<Step, String> {
    // A trailing `within T`.
    let (w, t) = match w {
        [rest @ .., k, t] if k == "within" => (rest, Some(dur(t)?)),
        _ => (w, None),
    };
    let t_or = |d: u64| t.unwrap_or(d);
    let t = t.unwrap_or(super::ms(10_000));
    let payload = |h: &[String]| hex_bytes(&h.concat()).ok_or_else(|| String::from(USAGE));
    let w: Vec<&str> = w.iter().map(String::as_str).collect();
    Ok(match w.as_slice() {
        [_, "pair"] => Step::Pair(t),
        [_, "confirm"] => Step::Confirm(t),
        [_, "abort"] => Step::Abort,
        [_, "result"] => Step::Result(0, t),
        [_, "result", st] => Step::Result(
            by_name(STATUSES, st).ok_or_else(|| format!("catcard: no status {st}"))?,
            t,
        ),
        [_, "address", chain, format, path, rest @ ..] if rest.is_empty() || rest == ["show"] => {
            Step::AddressAt {
                chain: small(CHAINS, "chain", chain)?,
                format: small(FORMATS, "format", format)?,
                path: String::from(*path),
                show: !rest.is_empty(),
            }
        }
        [_, "message", chain, format, scheme, path, text] => Step::Message {
            chain: small(CHAINS, "chain", chain)?,
            format: small(FORMATS, "format", format)?,
            scheme: small(SCHEMES, "scheme", scheme)?,
            path: String::from(*path),
            text: String::from(*text),
        },
        [_, "sign", chain, file, paths @ ..] if !paths.is_empty() => Step::Sign {
            chain: small(CHAINS, "chain", chain)?,
            file: String::from(*file),
            paths: paths.iter().map(|p| String::from(*p)).collect(),
        },
        [_, "upgrade", file] => Step::Upgrade(String::from(*file), t_or(super::ms(300_000))),
        [_, m @ ("send" | "tamper" | "clear"), op, rest @ ..] => {
            let op = by_name(OPCODES, op).ok_or_else(|| format!("catcard: no opcode {op}"))?;
            let rest: Vec<String> = rest.iter().map(|s| String::from(*s)).collect();
            let mode = match *m {
                "send" => Mode::Sealed,
                "tamper" => Mode::Tampered,
                _ => Mode::Clear,
            };
            Step::Send(op, payload(&rest)?, mode)
        }
        [_, "expect", rest @ ..] => {
            let (clear, rest) = match rest {
                ["clear", r @ ..] => (true, r),
                r => (false, r),
            };
            let [s, h @ ..] = rest else {
                return Err(USAGE.into());
            };
            let status = by_name(STATUSES, s).ok_or_else(|| format!("catcard: no status {s}"))?;
            let h: Vec<String> = h.iter().map(|s| String::from(*s)).collect();
            Step::Expect {
                clear,
                status,
                payload: payload(&h)?,
                within: t,
            }
        }
        _ => return Err(USAGE.into()),
    })
}

/// A message's reports: START, then CONT, the sequence byte counting them.
pub fn frames(opcode: u16, payload: &[u8]) -> Vec<[u8; REPORT]> {
    let mut out = Vec::new();
    let mut f = [0u8; REPORT];
    f[0] = KIND_START;
    f[2..4].copy_from_slice(&opcode.to_le_bytes());
    f[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
    let n = payload.len().min(START_PAYLOAD);
    f[8..8 + n].copy_from_slice(&payload[..n]);
    out.push(f);
    let mut seq = 1u8;
    for chunk in payload[n..].chunks(CONT_PAYLOAD) {
        let mut f = [0u8; REPORT];
        f[0] = KIND_CONT;
        f[1] = seq;
        f[2..2 + chunk.len()].copy_from_slice(chunk);
        out.push(f);
        seq = seq.wrapping_add(1);
    }
    out
}

/// Replies put back together from the reports the device sends.
#[derive(Debug, Default)]
pub struct Reassembly {
    /// Bytes not yet a whole report.
    buf: Vec<u8>,
    /// The message being received: status, length, payload so far.
    open: Option<(u16, usize, Vec<u8>)>,
    /// Whole replies, oldest first.
    pub done: Vec<(u16, Vec<u8>)>,
}

impl Reassembly {
    /// Take bytes off the IN endpoint. A report that breaks the framing is
    /// an error.
    pub fn push(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.buf.extend_from_slice(bytes);
        while self.buf.len() >= REPORT {
            let r: Vec<u8> = self.buf.drain(..REPORT).collect();
            match (r[0], self.open.take()) {
                (KIND_START, None) => {
                    let status = u16::from_le_bytes([r[2], r[3]]);
                    let len = u32::from_le_bytes([r[4], r[5], r[6], r[7]]) as usize;
                    let n = len.min(START_PAYLOAD);
                    self.open = Some((status, len, r[8..8 + n].to_vec()));
                }
                (KIND_CONT, Some((s, len, mut p))) => {
                    let n = (len - p.len()).min(CONT_PAYLOAD);
                    p.extend_from_slice(&r[2..2 + n]);
                    self.open = Some((s, len, p));
                }
                (k, open) => {
                    return Err(format!(
                        "catcard: report kind {k:02x} with {} message open: {}",
                        if open.is_some() { "a" } else { "no" },
                        hex(&r)
                    ));
                }
            }
            if let Some((s, len, p)) = self.open.take() {
                if p.len() >= len {
                    self.done.push((s, p));
                } else {
                    self.open = Some((s, len, p));
                }
            }
        }
        Ok(())
    }
}

#[cfg(feature = "btc")]
pub use host::*;

#[cfg(feature = "btc")]
mod host {
    use alloc::format;
    use alloc::string::String;
    use alloc::vec::Vec;

    use purecrypto::cipher::ChaCha20Poly1305;
    use purecrypto::ec::x25519::x25519;
    use purecrypto::hash::{Sha256, sha256};
    use purecrypto::kdf::hkdf;

    use super::{Mode, Reassembly, Step, TAG, frames, hex, path_bytes, result_fields, status_name};
    use crate::drive::{DriveError, Driver};

    const COMMIT_LABEL: &[u8] = b"catcard-pair-v2/commit";
    const INFO: &[u8] = b"catcard-ncry-v2";
    const CODE_INFO: &[u8] = b"catcard-pair-v2/code";
    const NCRY_MSG: u16 = 0x0041;
    const PAIR_COMMIT: u16 = 0x0042;
    const PAIR_REVEAL: u16 = 0x0043;
    const PAIR_CONFIRM: u16 = 0x0044;
    const PAIR_ABORT: u16 = 0x0045;
    const UPGRADE_OFFER: u16 = 0x0010;
    const HOST_SIGN_BEGIN: u16 = 0x0051;
    const HOST_SIGN_DATA: u16 = 0x0052;
    const HOST_SIGN_COMMIT: u16 = 0x0053;
    const HOST_RESULT: u16 = 0x0054;
    const HOST_ADDRESS_AT: u16 = 0x0056;
    const HOST_SIGN_MESSAGE: u16 = 0x0057;
    /// The most a `HostSignData` chunk carries (USB.md, "Signing").
    const SIGN_CHUNK: usize = 1018;
    const OK: u16 = 0x0000;
    const NOT_NOW: u16 = 0x0002;
    /// How long `catcard confirm` waits before asking again.
    const CONFIRM_GAP_NS: u64 = 250_000_000;

    /// The base point's u-coordinate (RFC 7748 §4.1).
    const BASE: [u8; 32] = {
        let mut b = [0u8; 32];
        b[0] = 9;
        b
    };

    /// `SHA-256(COMMIT_LABEL ‖ host_pub)`.
    pub fn commitment(host_pub: &[u8; 32]) -> [u8; 32] {
        let mut m = Vec::with_capacity(COMMIT_LABEL.len() + 32);
        m.extend_from_slice(COMMIT_LABEL);
        m.extend_from_slice(host_pub);
        sha256(&m)
    }

    /// The pairing code as the device shows it: `123 456`.
    pub fn code_text(code: u32) -> String {
        format!("{:03} {:03}", code / 1000 % 1000, code % 1000)
    }

    /// An established channel, the host's end.
    #[derive(Debug)]
    pub struct Channel {
        send: [u8; 32],
        recv: [u8; 32],
        send_ctr: u64,
        recv_ctr: u64,
        /// The pairing code.
        pub code: u32,
    }

    fn nonce(ctr: u64) -> [u8; 12] {
        let mut n = [0u8; 12];
        n[..8].copy_from_slice(&ctr.to_le_bytes());
        n
    }

    impl Channel {
        /// The host's side of the handshake: its scalar, the device's key.
        pub fn derive(host_priv: &[u8; 32], device_pub: &[u8; 32]) -> Channel {
            let host_pub = x25519(host_priv, &BASE);
            let commit = commitment(&host_pub);
            let dh = x25519(host_priv, device_pub);
            let mut t = Vec::with_capacity(96);
            t.extend_from_slice(&commit);
            t.extend_from_slice(device_pub);
            t.extend_from_slice(&host_pub);
            let mut okm = [0u8; 64];
            hkdf::<Sha256>(&t, &dh, INFO, &mut okm);
            let mut c = [0u8; 8];
            hkdf::<Sha256>(&t, &dh, CODE_INFO, &mut c);
            let mut send = [0u8; 32];
            let mut recv = [0u8; 32];
            send.copy_from_slice(&okm[..32]);
            recv.copy_from_slice(&okm[32..]);
            Channel {
                send,
                recv,
                send_ctr: 0,
                recv_ctr: 0,
                code: (u64::from_be_bytes(c) % 1_000_000) as u32,
            }
        }

        /// Seal a plaintext under the next send nonce: `[ciphertext][tag]`.
        pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
            let mut b = plain.to_vec();
            let tag = ChaCha20Poly1305::new(&self.send).encrypt(&nonce(self.send_ctr), &[], &mut b);
            self.send_ctr += 1;
            b.extend_from_slice(&tag);
            b
        }

        /// Open a record under the next receive nonce.
        pub fn open(&mut self, record: &[u8]) -> Option<Vec<u8>> {
            let n = record.len().checked_sub(TAG)?;
            let mut b = record[..n].to_vec();
            let mut tag = [0u8; TAG];
            tag.copy_from_slice(&record[n..]);
            ChaCha20Poly1305::new(&self.recv)
                .decrypt(&nonce(self.recv_ctr), &[], &mut b, &tag)
                .ok()?;
            self.recv_ctr += 1;
            Some(b)
        }
    }

    /// The host: its handshakes so far, the channel, the replies.
    #[derive(Debug, Default)]
    pub struct Host {
        /// Handshakes started (the host scalar's counter).
        handshakes: u64,
        /// The channel, once the handshake is done.
        pub channel: Option<Channel>,
        /// Replies received.
        rx: Reassembly,
        /// Whether the last request went sealed (its reply is sealed when
        /// its status is `Ok`).
        sealed: bool,
        /// The last reply taken: status, payload (opened).
        pub last: Option<(u16, Vec<u8>)>,
        /// The last host-wallet result `catcard result` fetched, as fields
        /// ([`result_fields`]).
        pub result: Vec<(String, String)>,
    }

    /// The indexes of a path written `m/84h/0h/0h/0/0` (or with `'`).
    fn indexes(path: &str) -> Result<Vec<u32>, DriveError> {
        let p = outscript::bip32::DerivationPath::parse(path)
            .map_err(|e| fail(format!("a derivation path ({path})"), format!("{e:?}")))?;
        Ok(p.iter().collect())
    }

    fn path_of(path: &str) -> Result<Vec<u8>, DriveError> {
        path_bytes(&indexes(path)?).map_err(|e| fail("a path", e))
    }

    /// The image `UpgradeOffer` carries: a DfuSe file's one element (the
    /// host unwraps the container: USB.md, "The device takes a raw image"),
    /// or the file itself.
    fn raw_image(file: &[u8]) -> Result<Vec<u8>, DriveError> {
        if !file.starts_with(crate::firmware::dfuse::MAGIC) {
            return Ok(file.to_vec());
        }
        let d = crate::firmware::dfuse::parse(file)
            .map_err(|e| fail("a DfuSe file", format!("{e}")))?;
        let e: Vec<_> = d.elements().collect();
        match e.as_slice() {
            [one] => Ok(one.data.clone()),
            _ => Err(fail(
                "a DfuSe file of one element (a CatCard image)",
                format!("{} elements", e.len()),
            )),
        }
    }

    fn fail(what: impl Into<String>, seen: impl Into<String>) -> DriveError {
        DriveError::Failed {
            what: what.into(),
            seen: seen.into(),
        }
    }

    impl Host {
        fn send(&mut self, d: &mut Driver, opcode: u16, payload: &[u8]) {
            for f in frames(opcode, payload) {
                d.wallet_mut().usb_send(&f);
            }
        }

        fn reply(
            &mut self,
            d: &mut Driver,
            what: &str,
            t: u64,
        ) -> Result<(u16, Vec<u8>), DriveError> {
            let start = d.now_ns();
            loop {
                let b = d.wallet_mut().usb_take();
                self.rx.push(&b).map_err(|e| fail(what, e))?;
                if !self.rx.done.is_empty() {
                    return Ok(self.rx.done.remove(0));
                }
                if d.now_ns() - start >= t {
                    return Err(DriveError::Timeout {
                        what: format!("catcard {what}"),
                        waited_ns: d.now_ns() - start,
                        seen: d.describe(),
                    });
                }
                d.run(d.poll_ns)?;
            }
        }

        /// Seal `[u16 opcode][payload]` and send it in `NcryMsg`.
        fn send_sealed(
            &mut self,
            d: &mut Driver,
            opcode: u16,
            payload: &[u8],
            tamper: bool,
        ) -> Result<(), DriveError> {
            let ch = self
                .channel
                .as_mut()
                .ok_or_else(|| fail("a CatCard channel (`catcard pair` first)", "none"))?;
            let mut plain = opcode.to_le_bytes().to_vec();
            plain.extend_from_slice(payload);
            let mut rec = ch.seal(&plain);
            if tamper {
                let n = rec.len() - TAG;
                rec[n] ^= 1;
            }
            self.sealed = true;
            self.send(d, NCRY_MSG, &rec);
            Ok(())
        }

        /// The next reply, opened when it is a sealed one.
        fn take(
            &mut self,
            d: &mut Driver,
            what: &str,
            t: u64,
        ) -> Result<(u16, Vec<u8>, bool), DriveError> {
            let (s, p) = self.reply(d, what, t)?;
            if self.sealed && s == OK {
                let ch = self
                    .channel
                    .as_mut()
                    .ok_or_else(|| fail(what, "a sealed reply with no channel"))?;
                let plain = ch.open(&p).ok_or_else(|| {
                    fail(
                        what,
                        format!("a sealed reply that does not open: {}", hex(&p)),
                    )
                })?;
                if plain.len() < 2 {
                    return Err(fail(
                        what,
                        format!("a sealed reply of {} bytes", plain.len()),
                    ));
                }
                let inner = u16::from_le_bytes([plain[0], plain[1]]);
                Ok((inner, plain[2..].to_vec(), true))
            } else {
                Ok((s, p, false))
            }
        }

        /// Whether a step has used the host: its channel and counters are
        /// not in a run state, so a prefix state is not kept past it.
        pub fn in_use(&self) -> bool {
            self.handshakes > 0 || self.last.is_some()
        }

        /// A sealed request and its sealed reply's status and payload.
        fn ask(
            &mut self,
            d: &mut Driver,
            op: u16,
            payload: &[u8],
            what: &str,
            t: u64,
        ) -> Result<(u16, Vec<u8>), DriveError> {
            self.send_sealed(d, op, payload, false)?;
            let (st, p, sealed) = self.take(d, what, t)?;
            if !sealed {
                return Err(fail(
                    format!("catcard {what}: a sealed reply"),
                    format!("{} {}", status_name(st), hex(&p)),
                ));
            }
            Ok((st, p))
        }

        /// [`Host::ask`], which must be answered `Ok`.
        fn ask_ok(
            &mut self,
            d: &mut Driver,
            op: u16,
            payload: &[u8],
            what: &str,
            t: u64,
            log: &mut Vec<String>,
        ) -> Result<Vec<u8>, DriveError> {
            let (st, p) = self.ask(d, op, payload, what, t)?;
            log.push(format!("catcard: {what}: {} {}", status_name(st), hex(&p)));
            if st != OK {
                return Err(fail(
                    format!("catcard {what}: Ok"),
                    format!("{} {:?}", status_name(st), String::from_utf8_lossy(&p)),
                ));
            }
            Ok(p)
        }

        /// `HostResult` polled every 250 ms while the person decides, then
        /// paged from rising offsets until the whole result is in.
        fn fetch(
            &mut self,
            d: &mut Driver,
            want: u16,
            t: u64,
            log: &mut Vec<String>,
        ) -> Result<(), DriveError> {
            let start = d.now_ns();
            let mut buf: Vec<u8> = Vec::new();
            loop {
                let off = (buf.len() as u32).to_le_bytes();
                let (st, p) = self.ask(d, HOST_RESULT, &off, "HostResult", t)?;
                match st {
                    NOT_NOW if buf.is_empty() => {
                        if d.now_ns() - start >= t {
                            return Err(DriveError::Timeout {
                                what: format!("catcard result (stage {})", hex(&p)),
                                waited_ns: d.now_ns() - start,
                                seen: d.describe(),
                            });
                        }
                        d.run(CONFIRM_GAP_NS)?;
                    }
                    OK if p.len() >= 4 => {
                        let total = u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize;
                        buf.extend_from_slice(&p[4..]);
                        if buf.len() >= total || p.len() == 4 {
                            break;
                        }
                    }
                    s => {
                        let shown = format!("{} {:?}", status_name(s), String::from_utf8_lossy(&p));
                        log.push(format!("catcard: result: {shown}"));
                        self.last = Some((s, p));
                        self.result.clear();
                        return if s == want && buf.is_empty() {
                            Ok(())
                        } else {
                            Err(fail(format!("catcard result {}", status_name(want)), shown))
                        };
                    }
                }
            }
            self.last = Some((OK, buf.clone()));
            if want != OK {
                return Err(fail(
                    format!("catcard result {}", status_name(want)),
                    format!("Ok, {} bytes", buf.len()),
                ));
            }
            let f = result_fields(&buf).map_err(|e| fail("a host-wallet result", e))?;
            log.push(format!("catcard: result, {} bytes", buf.len()));
            for (k, v) in &f {
                log.push(format!("catcard:   {k} = {v}"));
            }
            self.result = f;
            Ok(())
        }

        /// Run one step; log lines go to `log`, files (`sign`, `upgrade`)
        /// come from `load`.
        pub fn step(
            &mut self,
            d: &mut Driver,
            s: &Step,
            log: &mut Vec<String>,
            load: &mut dyn FnMut(&str) -> Result<Vec<u8>, String>,
        ) -> Result<(), DriveError> {
            match s {
                Step::Result(want, t) => self.fetch(d, *want, *t, log),
                Step::AddressAt {
                    chain,
                    format,
                    path,
                    show,
                } => {
                    let mut b = alloc::vec![*chain, *format, u8::from(*show)];
                    b.extend_from_slice(&path_of(path)?);
                    self.ask_ok(
                        d,
                        HOST_ADDRESS_AT,
                        &b,
                        "HostAddressAt",
                        super::super::ms(10_000),
                        log,
                    )
                    .map(|_| ())
                }
                Step::Message {
                    chain,
                    format,
                    scheme,
                    path,
                    text,
                } => {
                    let mut b = alloc::vec![1, *chain, *format, *scheme];
                    b.extend_from_slice(&path_of(path)?);
                    b.extend_from_slice(&(text.len() as u16).to_le_bytes());
                    b.extend_from_slice(text.as_bytes());
                    self.ask_ok(
                        d,
                        HOST_SIGN_MESSAGE,
                        &b,
                        "HostSignMessage",
                        super::super::ms(10_000),
                        log,
                    )
                    .map(|_| ())
                }
                Step::Sign { chain, file, paths } => {
                    let raw =
                        load(file).map_err(|e| fail(format!("a transaction file ({file})"), e))?;
                    let tx = if *chain == 1 {
                        crate::drive::btc::psbt::decode_file(&raw)
                            .map_err(|e| fail("a PSBT file", format!("{e}")))?
                    } else {
                        raw
                    };
                    let mut blob = alloc::vec![1, *chain, paths.len() as u8];
                    for p in paths {
                        blob.extend_from_slice(&path_of(p)?);
                    }
                    blob.extend_from_slice(&(tx.len() as u32).to_le_bytes());
                    blob.extend_from_slice(&tx);
                    let t = super::super::ms(10_000);
                    let mut begin = alloc::vec![*chain];
                    begin.extend_from_slice(&(blob.len() as u32).to_le_bytes());
                    let p = self.ask_ok(d, HOST_SIGN_BEGIN, &begin, "HostSignBegin", t, log)?;
                    let largest = p
                        .get(..4)
                        .map_or(SIGN_CHUNK, |b| {
                            u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize
                        })
                        .clamp(1, SIGN_CHUNK);
                    for (i, c) in blob.chunks(largest).enumerate() {
                        let mut b = ((i * largest) as u32).to_le_bytes().to_vec();
                        b.extend_from_slice(c);
                        self.ask_ok(d, HOST_SIGN_DATA, &b, "HostSignData", t, log)?;
                    }
                    self.ask_ok(d, HOST_SIGN_COMMIT, &[], "HostSignCommit", t, log)
                        .map(|_| ())
                }
                Step::Upgrade(file, t) => {
                    let raw = load(file).map_err(|e| fail(format!("an image ({file})"), e))?;
                    let img = raw_image(&raw)?;
                    self.sealed = false;
                    self.send(d, UPGRADE_OFFER, &img);
                    let (st, p) = self.reply(d, "UpgradeOffer", *t)?;
                    let shown = format!("{} {}", status_name(st), hex(&p));
                    log.push(format!(
                        "catcard: UpgradeOffer of {} bytes: {shown}",
                        img.len()
                    ));
                    self.last = Some((st, p));
                    if st != OK {
                        return Err(fail("catcard UpgradeOffer: Ok", shown));
                    }
                    Ok(())
                }
                Step::Pair(t) => {
                    self.channel = None;
                    self.handshakes += 1;
                    let mut seed = b"wltemu catcard host".to_vec();
                    seed.extend_from_slice(&self.handshakes.to_le_bytes());
                    let host_priv = sha256(&seed);
                    let host_pub = x25519(&host_priv, &BASE);
                    self.sealed = false;
                    self.send(d, PAIR_COMMIT, &commitment(&host_pub));
                    let (st, dev) = self.reply(d, "PairCommit", *t)?;
                    let dev: [u8; 32] = match (st, <[u8; 32]>::try_from(dev.as_slice())) {
                        (OK, Ok(k)) => k,
                        _ => {
                            return Err(fail(
                                "catcard PairCommit: Ok and the device's key",
                                format!("{} {}", status_name(st), String::from_utf8_lossy(&dev)),
                            ));
                        }
                    };
                    self.send(d, PAIR_REVEAL, &host_pub);
                    let (st, p) = self.reply(d, "PairReveal", *t)?;
                    if st != OK {
                        return Err(fail(
                            "catcard PairReveal: Ok",
                            format!("{} {}", status_name(st), hex(&p)),
                        ));
                    }
                    let ch = Channel::derive(&host_priv, &dev);
                    log.push(format!(
                        "catcard: device key {}, pairing code {}",
                        hex(&dev),
                        code_text(ch.code)
                    ));
                    self.channel = Some(ch);
                    Ok(())
                }
                Step::Confirm(t) => {
                    let start = d.now_ns();
                    loop {
                        self.send_sealed(d, PAIR_CONFIRM, &[], false)?;
                        let (st, p, sealed) = self.take(d, "PairConfirm", *t)?;
                        match (st, sealed) {
                            (OK, true) => {
                                log.push("catcard: paired".into());
                                return Ok(());
                            }
                            (NOT_NOW, true) if d.now_ns() - start < *t => {
                                d.run(CONFIRM_GAP_NS)?;
                            }
                            _ => {
                                return Err(fail(
                                    "catcard PairConfirm: a sealed Ok",
                                    format!(
                                        "{}{} {}",
                                        if sealed { "sealed " } else { "" },
                                        status_name(st),
                                        hex(&p)
                                    ),
                                ));
                            }
                        }
                    }
                }
                Step::Send(op, payload, mode) => match mode {
                    Mode::Clear => {
                        self.sealed = false;
                        self.send(d, *op, payload);
                        Ok(())
                    }
                    m => self.send_sealed(d, *op, payload, *m == Mode::Tampered),
                },
                Step::Abort => {
                    self.sealed = false;
                    self.channel = None;
                    self.send(d, PAIR_ABORT, &[]);
                    Ok(())
                }
                Step::Expect {
                    clear,
                    status,
                    payload,
                    within,
                } => {
                    let was_sealed = self.sealed;
                    let (st, p, sealed) = self.take(d, "expect", *within)?;
                    let shown = format!(
                        "{}{} {}",
                        if sealed { "sealed " } else { "" },
                        status_name(st),
                        hex(&p)
                    );
                    log.push(format!("catcard: {shown}"));
                    let form_ok = !was_sealed || sealed != *clear;
                    let ok = form_ok && st == *status && p.starts_with(payload);
                    self.last = Some((st, p));
                    if !ok {
                        return Err(fail(
                            format!(
                                "catcard {}{} {}",
                                if *clear || !was_sealed { "" } else { "sealed " },
                                status_name(*status),
                                hex(payload)
                            ),
                            shown,
                        ));
                    }
                    Ok(())
                }
            }
        }

        /// `capture NAME catcard code|payload|text|FIELD`, FIELD one of the
        /// last result's ([`result_fields`]).
        pub fn field(&self, f: &str) -> Option<String> {
            if let Some((_, v)) = self.result.iter().find(|(k, _)| k == f) {
                return Some(v.clone());
            }
            match f {
                "code" => self.channel.as_ref().map(|c| code_text(c.code)),
                "payload" => self.last.as_ref().map(|(_, p)| hex(p)),
                "text" => self
                    .last
                    .as_ref()
                    .map(|(_, p)| String::from_utf8_lossy(p).into_owned()),
                _ => None,
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        // CatCard's own known-answer vector (catcard-usb `ncry::tests`,
        // `known_answer_pins_the_wire_format`; MIT, ours): the RFC 7748
        // §6.1 scalars as host and device.
        const HOST_PRIV: [u8; 32] = [
            0x77, 0x07, 0x6d, 0x0a, 0x73, 0x18, 0xa5, 0x7d, 0x3c, 0x16, 0xc1, 0x72, 0x51, 0xb2,
            0x66, 0x45, 0xdf, 0x4c, 0x2f, 0x87, 0xeb, 0xc0, 0x99, 0x2a, 0xb1, 0x77, 0xfb, 0xa5,
            0x1d, 0xb9, 0x2c, 0x2a,
        ];
        const DEV_PRIV: [u8; 32] = [
            0x5d, 0xab, 0x08, 0x7e, 0x62, 0x4a, 0x8a, 0x4b, 0x79, 0xe1, 0x7f, 0x8b, 0x83, 0x80,
            0x0e, 0xe6, 0x6f, 0x3b, 0xb1, 0x29, 0x26, 0x18, 0xb6, 0xfd, 0x1c, 0x2f, 0x8b, 0x27,
            0xff, 0x88, 0xe0, 0xeb,
        ];
        const KAT_COMMIT: [u8; 32] = [
            65, 181, 194, 108, 161, 34, 111, 179, 156, 98, 166, 84, 21, 115, 147, 169, 108, 1, 121,
            169, 26, 246, 122, 111, 98, 247, 189, 154, 215, 47, 20, 74,
        ];
        const KAT_RECORD: [u8; 7 + TAG] = [
            128, 168, 83, 37, 40, 20, 198, 221, 119, 225, 110, 89, 217, 140, 246, 68, 129, 191, 40,
            248, 83, 179, 22,
        ];

        #[test]
        fn the_known_answer_vector() {
            let host_pub = x25519(&HOST_PRIV, &BASE);
            assert_eq!(commitment(&host_pub), KAT_COMMIT);
            let dev_pub = x25519(&DEV_PRIV, &BASE);
            let mut ch = Channel::derive(&HOST_PRIV, &dev_pub);
            assert_eq!(ch.code, 398_660);
            assert_eq!(code_text(ch.code), "398 660");
            assert_eq!(ch.seal(b"catcard"), KAT_RECORD);
        }

        #[test]
        fn codes_are_zero_padded() {
            assert_eq!(code_text(7), "000 007");
            assert_eq!(code_text(120_045), "120 045");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(ToString::to_string).collect()
    }

    fn dur(s: &str) -> Result<u64, String> {
        s.strip_suffix('s')
            .and_then(|n| n.parse::<u64>().ok())
            .map(|n| n * 1_000_000_000)
            .ok_or_else(|| "bad".into())
    }

    #[test]
    fn steps_parse() {
        assert_eq!(
            parse(&words("catcard pair within 5s"), &dur),
            Ok(Step::Pair(5_000_000_000))
        );
        assert_eq!(
            parse(&words("catcard send Ping 0102"), &dur),
            Ok(Step::Send(1, alloc::vec![1, 2], Mode::Sealed))
        );
        assert_eq!(
            parse(&words("catcard tamper 0058"), &dur),
            Ok(Step::Send(0x58, Vec::new(), Mode::Tampered))
        );
        assert_eq!(
            parse(&words("catcard expect clear BadRequest within 2s"), &dur),
            Ok(Step::Expect {
                clear: true,
                status: 3,
                payload: Vec::new(),
                within: 2_000_000_000
            })
        );
        assert!(parse(&words("catcard send Nope"), &dur).is_err());
        assert!(parse(&words("catcard expect"), &dur).is_err());
    }

    #[test]
    fn host_wallet_steps_parse() {
        assert_eq!(
            parse(&words("catcard result Declined within 30s"), &dur),
            Ok(Step::Result(4, 30_000_000_000))
        );
        assert_eq!(
            parse(
                &words("catcard address btc p2wpkh m/84h/0h/0h/0/3 show"),
                &dur
            ),
            Ok(Step::AddressAt {
                chain: 1,
                format: 3,
                path: "m/84h/0h/0h/0/3".into(),
                show: true
            })
        );
        assert_eq!(
            parse(&words("catcard sign btc tx.psbt m/84h/0h/0h/0/0"), &dur),
            Ok(Step::Sign {
                chain: 1,
                file: "tx.psbt".into(),
                paths: alloc::vec!["m/84h/0h/0h/0/0".into()]
            })
        );
        assert_eq!(
            parse(
                &words("catcard message btc p2wpkh bip137 m/84h/0h/0h/0/0 hi"),
                &dur
            ),
            Ok(Step::Message {
                chain: 1,
                format: 3,
                scheme: 1,
                path: "m/84h/0h/0h/0/0".into(),
                text: "hi".into()
            })
        );
        assert_eq!(
            parse(&words("catcard upgrade fw.dfu"), &dur),
            Ok(Step::Upgrade("fw.dfu".into(), 300_000_000_000))
        );
        assert!(parse(&words("catcard address btc p2wpkh m/0 loud"), &dur).is_err());
        assert!(parse(&words("catcard sign xyz f m/0"), &dur).is_err());
        assert_eq!(
            path_bytes(&[0x8000_0054, 0]).unwrap(),
            [2, 0x54, 0, 0, 0x80, 0, 0, 0, 0]
        );
        assert!(path_bytes(&[]).is_err());
    }

    /// Results laid out as USB.md's "Host-wallet commands" gives them.
    #[test]
    fn results_read_as_fields() {
        let path = |p: &[u32]| path_bytes(p).unwrap();
        let short = |b: &[u8]| {
            let mut v = alloc::vec![b.len() as u8];
            v.extend_from_slice(b);
            v
        };
        // Addresses: one Bitcoin P2WPKH entry and one Ethereum one.
        let mut r = alloc::vec![1, 1, 0x5d, 0xb1, 0xe9, 0x91, 0, 0, 0, 0, 2];
        r.extend_from_slice(&[1, 1, 3]);
        r.extend(path(&[0x8000_0054, 0x8000_0000, 0x8000_0000]));
        r.extend(path(&[0x8000_0054, 0x8000_0000, 0x8000_0000, 0, 0]));
        r.extend(short(b"xpub6C"));
        r.extend(short(b"bc1qa"));
        r.extend(short(&[2; 33]));
        r.extend_from_slice(&[2, 2, 5]);
        r.extend(path(&[0x8000_002c, 0x8000_003c, 0x8000_0000, 0, 0]));
        r.extend(path(&[0x8000_002c, 0x8000_003c, 0x8000_0000, 0, 0]));
        r.extend(short(b"0xAb"));
        r.extend(short(&[3; 33]));
        let f = result_fields(&r).unwrap();
        let get = |k: &str| f.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
        assert_eq!(get("xfp"), Some("5db1e991"));
        assert_eq!(get("xpub:p2wpkh"), Some("xpub6C"));
        assert_eq!(get("xpub:p2wpkh:btc"), Some("xpub6C"));
        assert_eq!(get("path:p2wpkh"), Some("m/84h/0h/0h"));
        assert_eq!(get("address:evm:eth"), Some("0xAb"));
        assert_eq!(get("xpub:evm:eth"), None);
        // A byte too many, or one too few: refused.
        r.push(0);
        assert!(result_fields(&r).is_err());
        assert!(result_fields(&r[..r.len() - 2]).is_err());
        // A Bitcoin signature: the PSBT in Base64, the transaction in hex.
        let mut r = alloc::vec![2, 0, 5, 0, 0, 0];
        r.extend_from_slice(b"psbt\xff");
        r.extend_from_slice(&[2, 0, 0, 0, 0xab, 0xcd]);
        let f = result_fields(&r).unwrap();
        assert!(f.contains(&("psbt".into(), "cHNidP8=".into())));
        assert!(f.contains(&("tx".into(), "abcd".into())));
        // A message signature, its signature as the device wrote it.
        let mut r = alloc::vec![6, 1, 1, 1];
        r.extend(path(&[0x8000_0054, 0x8000_0000, 0x8000_0000, 0, 0]));
        r.extend(short(b"bc1qa"));
        r.extend_from_slice(&[4, 0]);
        r.extend_from_slice(b"SGk=");
        let f = result_fields(&r).unwrap();
        assert!(f.contains(&("signature".into(), "SGk=".into())));
        assert!(f.contains(&("scheme".into(), "bip137".into())));
        assert!(f.contains(&("path".into(), "m/84h/0h/0h/0/0".into())));
    }

    #[test]
    fn frames_and_reassembly_round_trip() {
        let payload: Vec<u8> = (0..150u8).collect();
        let f = frames(0x0001, &payload);
        assert_eq!(f.len(), 3);
        assert_eq!(f[1][..2], [KIND_CONT, 1]);
        let mut r = Reassembly::default();
        for x in &f {
            r.push(&x[..30]).unwrap();
            r.push(&x[30..]).unwrap();
        }
        assert_eq!(r.done, alloc::vec![(0x0001, payload)]);
        assert!(r.push(&[0x07; REPORT]).is_err());
    }
}
