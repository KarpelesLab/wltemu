//! The host side of Coinkite's `ckcc` USB protocol, spoken natively: what
//! the `ckcc` tool or a desktop wallet does to a Coldcard, done by the
//! scenario itself, as [`super::trezor`] does for Trezor's wire protocol.
//! Nothing beside wltemu is installed for it, and the browser can do the
//! same.
//!
//! Everything here is from the clean-room specification, hw-reference
//! `usb-ckcc-protocol.md` (cited as §n below); no Coinkite code was read.
//!
//! * **Framing** (§1.2): a message is cut into 64-byte HID reports, each a
//!   flag byte (payload length, `0x40` encrypted, `0x80` last) and up to 63
//!   bytes. [`frame`], [`Reassembly`].
//! * **Messages** (§3): a request is a 4-character opcode and its
//!   arguments, little-endian; a reply is a 4-character code (`okay`,
//!   `asci`, `biny`, `int1`, `mypb`, `smrx`, `strx`, `refu`, `busy`,
//!   `err_`, `fram`) and its payload. [`decode`].
//! * **The encrypted link** (§2.1-§2.3): `ncry` sends the host's ephemeral
//!   secp256k1 key (64 bytes, X‖Y); the device answers `mypb` with its own,
//!   its master fingerprint and master xpub. Both take SHA-256 of the shared
//!   point's X‖Y as an AES-256-CTR key, one keystream each way, both from a
//!   zero counter and running on across messages. Versions 1 and 2 (2 binds
//!   the link: every later request must be encrypted, §2.3).
//! * **Version 3** (§2.4-§2.6), firmware after the Mk3's: the link is bound
//!   as in version 2, and four keys come from the session key by HKDF over
//!   HMAC-SHA256 (salt: SHA-256 of the label `ccncry3`, the version and both
//!   public keys; info: the label): one AES-256-CTR key and one HMAC key
//!   each way. Every message carries a 16-byte HMAC-SHA256 tag over its
//!   direction (`C2D\0`, `D2C\0`), its sequence number in that direction and
//!   its ciphertext's length and bytes (encrypt-then-MAC); a reply whose tag
//!   does not check is refused.
//! * **`mitm`** (§2.8): the device signs the session key with its master
//!   key; [`Session`] checks the signature against the xpub `mypb` gave.
//!
//! A [`Session`] is a driver [`Attachment`], pumped every millisecond of
//! virtual time. A scenario queues [`Op`]s; the session runs them one at a
//! time, one request outstanding (§1.5), and each ends in one [`Outcome`]
//! in [`Session::inbox`]: the reply for a plain request, and for the
//! compound ones (sign a PSBT, sign a message, which wait on the person at
//! the device) what the operation produced once its polls and downloads are
//! done. Polling goes on while the scenario presses the device's keys.
//! Every message both ways is kept in [`Session::history`] (as
//! [`Logged`], the Trezor session's record), for a log or a web page.
//!
//! The host's ephemeral key is derived from a counter, not drawn from a
//! random source: a run is a pure function of its inputs (CLAUDE.md), and
//! the device's own key comes from its emulated TRNG, which is seeded.

use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use purecrypto::cipher::{Aes256, Ctr};
use purecrypto::ec::secp256k1::{AffinePoint, ProjectivePoint, Scalar};
use purecrypto::hash::{HmacSha256, sha256};

use super::Attachment;
use super::proto::{Fields, Value, hex};
use super::trezor::{Dir, Logged};
use crate::wallet::Wallet;

/// A HID report, the unit of the transport.
pub const REPORT: usize = 64;
/// Payload bytes per report, after the framing byte.
pub const PAYLOAD: usize = REPORT - 1;
/// Framing byte: this report ends the message.
pub const LAST: u8 = 0x80;
/// Framing byte: the message is encrypted (set on its last report).
pub const ENCRYPTED: u8 = 0x40;
/// The largest block `upld`/`dwld` move at once that ckcc uses by default
/// (§1.3: the device takes up to 2048).
pub const BLOCK: usize = 1024;
/// How long the session waits between polls of a request that waits on
/// the person at the device (`stok`, `smok`), in virtual nanoseconds.
pub const POLL_NS: u64 = 250_000_000;

/// Address formats (§3.6), by the names a scenario uses.
pub const ADDR_FORMATS: &[(&str, u32)] = &[
    ("p2pkh", 0x01),
    ("classic", 0x01),
    ("p2wpkh", 0x07),
    ("p2sh-p2wpkh", 0x13),
    ("p2wpkh-p2sh", 0x13),
    ("p2tr", 0x27),
];

/// The address format named `s` (one of [`ADDR_FORMATS`], or a number).
pub fn addr_format(s: &str) -> Option<u32> {
    ADDR_FORMATS
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(s))
        .map(|(_, v)| *v)
        .or_else(|| match s.strip_prefix("0x") {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => s.parse().ok(),
        })
}

/// A derivation path as the device takes it: `m/84'/0'/0'/0/0`. `h` and `H`
/// (the scenario's spelling, free of quotes) become `'`.
pub fn device_path(p: &str) -> String {
    p.replace(['h', 'H'], "'")
}

/// A message as the reports that carry it (§1.2): up to 63 payload bytes
/// each behind a framing byte, the last one flagged [`LAST`] (and
/// [`ENCRYPTED`] if `encrypted`), the tail of the last report zero. An
/// empty message is the one report ckcc sends to resynchronise (§1.4).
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

fn u32le(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// A reply (§3.10) as a name and fields: `okay` {}, `asci` {text}, `biny`
/// {data}, `int1`..`int3` {value, value2, value3}, `mypb` {pubkey, xfp
/// (the fingerprint's bytes as hex), xpub}, `smrx` {address, signature},
/// `strx` {length, sha256}, `refu` {}, `busy` {}, `err_` {text}, `fram`
/// {text}. Anything else is `#xxxx` {raw}.
pub fn decode(msg: &[u8]) -> (String, Fields) {
    let s = |k: &str, v: &[u8]| (k.to_string(), Value::Str(String::from_utf8_lossy(v).into()));
    let b = |k: &str, v: &[u8]| (k.to_string(), Value::Bytes(v.to_vec()));
    let raw = || {
        (
            format!("#{}", hex(msg.get(..4).unwrap_or(msg))),
            alloc::vec![b("raw", msg)],
        )
    };
    let Some(code) = msg.get(..4) else {
        return raw();
    };
    let body = &msg[4..];
    let name = String::from_utf8_lossy(code).into_owned();
    let fields = match code {
        b"okay" | b"refu" | b"busy" => Vec::new(),
        b"asci" | b"err_" | b"fram" => alloc::vec![s("text", body)],
        b"biny" => alloc::vec![b("data", body)],
        b"int1" | b"int2" | b"int3" => {
            let names = ["value", "value2", "value3"];
            let n = usize::from(code[3] - b'0');
            let mut f = Vec::new();
            for (i, k) in names.iter().take(n).enumerate() {
                match u32le(body, 4 * i) {
                    Some(v) => f.push((k.to_string(), Value::Int(i64::from(v)))),
                    None => return raw(),
                }
            }
            f
        }
        b"mypb" => {
            let (Some(pk), Some(len)) = (body.get(..64), u32le(body, 68)) else {
                return raw();
            };
            let Some(xpub) = body.get(72..72 + len as usize) else {
                return raw();
            };
            alloc::vec![
                b("pubkey", pk),
                s("xfp", hex(&body[64..68]).as_bytes()),
                s("xpub", xpub)
            ]
        }
        b"smrx" => {
            let Some(len) = u32le(body, 0) else {
                return raw();
            };
            let (Some(addr), Some(sig)) =
                (body.get(4..4 + len as usize), body.get(4 + len as usize..))
            else {
                return raw();
            };
            alloc::vec![s("address", addr), b("signature", sig)]
        }
        b"strx" => {
            let (Some(len), Some(sha)) = (u32le(body, 0), body.get(4..36)) else {
                return raw();
            };
            alloc::vec![
                ("length".to_string(), Value::Int(i64::from(len))),
                b("sha256", sha)
            ]
        }
        _ => return raw(),
    };
    (name, fields)
}

/// One request, as the opcode and its arguments.
fn req(op: &[u8; 4], args: &[&[u8]]) -> Vec<u8> {
    let mut v = op.to_vec();
    for a in args {
        v.extend_from_slice(a);
    }
    v
}

/// What a scenario asks the session to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Op {
    /// `ncry` with this link version (1, 2 or 3): set up the encrypted link
    /// (§2.1, §2.4). Ends in `mypb`.
    Encrypt(u32),
    /// One request as is (opcode and arguments): ends in its reply.
    Raw(Vec<u8>),
    /// `xpub` for a path (§3.6): ends in `xpub` {xpub}.
    Xpub(String),
    /// `show` an address of this format at this path (§3.6): ends in
    /// `addr` {address}.
    Show(u32, String),
    /// `mitm` (§2.8): ends in `mitm` {signature}, once the signature is
    /// checked against the session key and the master xpub.
    Mitm,
    /// `smsg` (§3.4), then `smok` polled until the person at the device
    /// answers: ends in `msg` {address, signature}.
    SignMessage(u32, String, Vec<u8>),
    /// `pass` (§3.8): apply a BIP-39 passphrase, then `pwok` polled until
    /// the person at the device confirms: ends in `pass` {xpub}, the new
    /// master xpub. Needs the encrypted link.
    Passphrase(String),
    /// A PSBT uploaded (`upld`, §3.2), `stxn` with these flags (§3.3),
    /// `stok` polled until the person at the device answers, and the result
    /// downloaded (`dwld`): ends in `psbt` {psbt, sha256}, or `tx` {tx}
    /// when the flags ask for a finalized transaction.
    SignPsbt(Vec<u8>, u32),
    /// `back` (§3.5), `bkok` polled until the person at the device has
    /// taken the backup's password down, and the file downloaded: ends in
    /// `backup` {backup, sha256}. Needs the encrypted link.
    Backup,
    /// A multisig setup file uploaded and `enrl` sent with its length and
    /// digest (§3.7): ends in the reply, `okay` once the device has put the
    /// wallet in front of the person to approve.
    Enroll(Vec<u8>),
    /// `p2sh` with these arguments ([`p2sh_args`], §3.6): ends in `addr`
    /// {address}.
    P2sh(Vec<u8>),
    /// A backup file uploaded and `rest` sent with its length, digest and
    /// this flag byte (§3.5): ends in the reply, `okay` once the device has
    /// taken the file and asks the person at it for the password.
    Restore(Vec<u8>, u8),
}

/// The arguments of `p2sh` (§3.6) for the address of `ms` at `sub`:
/// `<IBBH` address format, M, N, script length, the script (the witness
/// script for P2WSH, the redeem script for P2SH), then for each key in
/// script order its length in 32-bit words and its fingerprint and path
/// from that master key, little-endian.
pub fn p2sh_args(
    ms: &super::btc::multisig::Multisig,
    sub: &[u32],
) -> Result<Vec<u8>, super::btc::Error> {
    let (script, order) = ms.script(sub)?;
    let mut v = ms.format.ckcc_code().to_le_bytes().to_vec();
    v.push(ms.m as u8);
    v.push(ms.n() as u8);
    v.extend_from_slice(&(script.len() as u16).to_le_bytes());
    v.extend_from_slice(&script);
    for i in order {
        let k = &ms.keys[i];
        v.push((1 + k.path.len() + sub.len()) as u8);
        v.extend_from_slice(&k.xfp);
        for x in k.path.iter().chain(sub) {
            v.extend_from_slice(&x.to_le_bytes());
        }
    }
    Ok(v)
}

/// Where a running operation is.
#[derive(Debug)]
enum Stage {
    /// The one request sent; its reply ends the operation.
    Once,
    /// Waiting for the poll answer (`smok` / `stok`).
    Poll(&'static [u8; 4]),
    /// Uploading; the next offset.
    Upload(usize),
    /// `stxn` sent.
    Sign,
    /// Downloading `len` bytes with this digest; what came so far.
    Download(usize, [u8; 32], Vec<u8>),
}

/// The result of an [`Op`].
pub type Outcome = Logged;

/// The encrypted link's state.
struct Link {
    /// The session key (§2.2), which `mitm` signs.
    key: [u8; 32],
    enc: Ctr<Aes256>,
    dec: Ctr<Aes256>,
    /// Version 3's message authentication.
    auth: Option<Auth>,
}

/// Version 3's per-direction HMAC keys and sequence numbers (§2.4, §2.6).
struct Auth {
    /// Host to device: the key and the next message's number.
    h2d_mac: [u8; 32],
    tx_seq: u32,
    /// Device to host.
    d2h_mac: [u8; 32],
    rx_seq: u32,
}

/// Version 3's label (§2.4 table: `USB_V3_KDF_LABEL`).
const V3_LABEL: &[u8] = b"ccncry3";
/// The bytes of a version 3 tag (`USB_V3_TAG_LEN`).
pub const V3_TAG: usize = 16;

/// A version 3 tag (§2.6): the first 16 bytes of HMAC-SHA256 under `key`
/// of the direction, the sequence number and the ciphertext's length (both
/// 32-bit little-endian), then the ciphertext.
pub fn v3_tag(key: &[u8; 32], direction: &[u8; 4], seq: u32, ct: &[u8]) -> [u8; V3_TAG] {
    let mac = HmacSha256::new(key)
        .chain(direction)
        .chain(&seq.to_le_bytes())
        .chain(&(ct.len() as u32).to_le_bytes())
        .chain(ct)
        .finalize();
    let mut tag = [0u8; V3_TAG];
    tag.copy_from_slice(&mac.as_ref()[..V3_TAG]);
    tag
}

/// HKDF-Expand over HMAC-SHA256 (RFC 5869 §2.3): `T(i) = HMAC(prk, T(i-1)
/// || info || i)` from `i = 1`, concatenated and cut to `len` bytes (at most
/// 255 blocks).
pub fn hkdf_expand(prk: &[u8], info: &[u8], len: usize) -> Vec<u8> {
    let mut okm = Vec::with_capacity(len + 32);
    let mut prev: Vec<u8> = Vec::new();
    let mut i = 1u8;
    while okm.len() < len {
        let block = HmacSha256::new(prk)
            .chain(&prev)
            .chain(info)
            .chain(&[i])
            .finalize();
        prev = block.as_ref().to_vec();
        okm.extend_from_slice(&prev);
        i = i.wrapping_add(1);
    }
    okm.truncate(len);
    okm
}

/// Version 3's four keys (§2.5), in the order h2d_enc, h2d_mac, d2h_enc,
/// d2h_mac: HKDF-Extract with the transcript hash as salt and the session
/// key as input, then HKDF-Expand (RFC 5869) to 128 bytes with the label as
/// info.
pub fn v3_keys(session: &[u8; 32], host_pk: &[u8], dev_pk: &[u8]) -> [[u8; 32]; 4] {
    let mut t = V3_LABEL.to_vec();
    t.extend_from_slice(&3u32.to_le_bytes());
    t.extend_from_slice(host_pk);
    t.extend_from_slice(dev_pk);
    let transcript = sha256(&t);
    let prk = HmacSha256::mac(&transcript, session);
    let okm = hkdf_expand(prk.as_ref(), V3_LABEL, 128);
    let mut keys = [[0u8; 32]; 4];
    for (k, chunk) in keys.iter_mut().zip(okm.chunks(32)) {
        k.copy_from_slice(chunk);
    }
    keys
}

impl fmt::Debug for Link {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Link { .. }")
    }
}

impl Link {
    /// Versions 1 and 2: one key, a keystream each way from a zero counter.
    fn new(key: [u8; 32]) -> Link {
        Link {
            key,
            enc: Ctr::new(Aes256::new(&key), &[0; 16]),
            dec: Ctr::new(Aes256::new(&key), &[0; 16]),
            auth: None,
        }
    }

    /// Version 3: a key and a MAC key each way.
    fn v3(key: [u8; 32], host_pk: &[u8], dev_pk: &[u8]) -> Link {
        let [h2d_enc, h2d_mac, d2h_enc, d2h_mac] = v3_keys(&key, host_pk, dev_pk);
        Link {
            key,
            enc: Ctr::new(Aes256::new(&h2d_enc), &[0; 16]),
            dec: Ctr::new(Aes256::new(&d2h_enc), &[0; 16]),
            auth: Some(Auth {
                h2d_mac,
                tx_seq: 0,
                d2h_mac,
                rx_seq: 0,
            }),
        }
    }

    /// Encrypt a request in place, and tag it under version 3.
    fn seal(&mut self, msg: &mut Vec<u8>) {
        self.enc.apply_keystream(msg);
        if let Some(a) = self.auth.as_mut() {
            let tag = v3_tag(&a.h2d_mac, b"C2D\0", a.tx_seq, msg);
            a.tx_seq = a.tx_seq.wrapping_add(1);
            msg.extend_from_slice(&tag);
        }
    }

    /// Check a reply's version 3 tag and take it off, then decrypt.
    fn open(&mut self, msg: &mut Vec<u8>) -> Result<(), String> {
        if let Some(a) = self.auth.as_mut() {
            if msg.len() <= V3_TAG {
                return Err(format!(
                    "a v3 reply of {} bytes has no room for its tag",
                    msg.len()
                ));
            }
            let at = msg.len() - V3_TAG;
            let want = v3_tag(&a.d2h_mac, b"D2C\0", a.rx_seq, &msg[..at]);
            if msg[at..] != want {
                return Err(format!("the v3 reply number {} fails its tag", a.rx_seq));
            }
            a.rx_seq = a.rx_seq.wrapping_add(1);
            msg.truncate(at);
        }
        self.dec.apply_keystream(msg);
        Ok(())
    }
}

/// What the device said in `mypb`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// Its ephemeral public key, X‖Y.
    pub pubkey: Vec<u8>,
    /// Its master fingerprint, as hex of the bytes (`73c5da0a`).
    pub xfp: String,
    /// Its master xpub (empty with no seed yet).
    pub xpub: String,
}

/// The session's ephemeral key number `n`: a hash of the counter, hashed
/// again until it is a valid secret (deterministic, see the module doc).
fn host_secret(n: u32) -> [u8; 32] {
    let mut seed = b"wltemu ckcc host key ".to_vec();
    seed.extend_from_slice(&n.to_le_bytes());
    let mut h = sha256(&seed);
    while scalar(&h).is_err() {
        h = sha256(&h);
    }
    h
}

/// A secret as a non-zero scalar.
fn scalar(secret: &[u8; 32]) -> Result<Scalar, String> {
    match Scalar::from_bytes_be(secret) {
        Ok(s) if !bool::from(s.is_zero()) => Ok(s),
        _ => Err("a secret out of range".into()),
    }
}

/// X‖Y of a point.
fn xy(p: &AffinePoint) -> [u8; 64] {
    let mut o = [0u8; 64];
    o[..32].copy_from_slice(&p.x_bytes());
    o[32..].copy_from_slice(&p.y_bytes());
    o
}

/// The session key both ends compute (§2.2): SHA-256 of X‖Y of
/// `secret · peer`, `peer` as X‖Y.
pub fn session_key(secret: &[u8; 32], peer: &[u8]) -> Result<[u8; 32], String> {
    let s = scalar(secret)?;
    if peer.len() != 64 {
        return Err(format!("a public key of {} bytes, not 64", peer.len()));
    }
    let mut sec1 = alloc::vec![4u8];
    sec1.extend_from_slice(peer);
    let p = AffinePoint::from_sec1(&sec1).map_err(|_| "a public key not on the curve")?;
    let q = p
        .to_projective()
        .mul(&s)
        .to_affine()
        .ok_or("the shared point is the identity")?;
    Ok(sha256(&xy(&q)))
}

/// The public key (X‖Y) of a secret.
pub fn public_key(secret: &[u8; 32]) -> Result<[u8; 64], String> {
    let p = ProjectivePoint::mul_generator(&scalar(secret)?)
        .to_affine()
        .ok_or("a zero secret")?;
    Ok(xy(&p))
}

/// A host session with the device.
#[derive(Debug)]
pub struct Session {
    queue: VecDeque<Op>,
    /// The operation running and where it is.
    current: Option<(Op, Stage)>,
    /// A request due at this virtual time (a poll waits [`POLL_NS`]).
    due: Option<(u64, Vec<u8>)>,
    /// A request is on the wire and its reply not in yet.
    awaiting: bool,
    rx: Reassembly,
    pending: Vec<u8>,
    link: Option<Link>,
    /// The `ncry` version in force.
    version: u32,
    /// Keys made so far (the next one's counter).
    keys_made: u32,
    /// The host's secret for an `ncry` on the wire.
    secret: Option<[u8; 32]>,
    /// What the device said in its last `mypb`.
    pub identity: Option<Identity>,
    /// Outcomes the scenario has not consumed, oldest first.
    pub inbox: VecDeque<Outcome>,
    /// Every message both ways (uploads and downloads one entry a block).
    pub history: Vec<Logged>,
    /// Lines not yet given to the scenario's log.
    pub log: Vec<String>,
    now_ns: u64,
    /// History entries [`Session::take_new`] has not returned yet.
    reported: usize,
}

impl Default for Session {
    fn default() -> Self {
        Session::new()
    }
}

impl Session {
    /// A session with nothing queued, the link in the clear.
    pub fn new() -> Session {
        Session {
            queue: VecDeque::new(),
            current: None,
            due: None,
            awaiting: false,
            rx: Reassembly::default(),
            pending: Vec::new(),
            link: None,
            version: 0,
            keys_made: 0,
            secret: None,
            identity: None,
            inbox: VecDeque::new(),
            history: Vec::new(),
            log: Vec::new(),
            now_ns: 0,
            reported: 0,
        }
    }

    /// Queue an operation; it runs once those before it are done and the
    /// device is configured.
    pub fn queue(&mut self, op: Op) {
        self.queue.push_back(op);
    }

    /// Whether the link is encrypted.
    pub fn encrypted(&self) -> bool {
        self.link.is_some()
    }

    /// Whether nothing is queued or running.
    pub fn idle(&self) -> bool {
        self.queue.is_empty() && self.current.is_none()
    }

    /// Take the oldest unconsumed outcome.
    pub fn take(&mut self) -> Option<Outcome> {
        self.inbox.pop_front()
    }

    /// History entries added since the last call (for streaming to a UI).
    pub fn take_new(&mut self) -> &[Logged] {
        let from = self.reported;
        self.reported = self.history.len();
        &self.history[from..]
    }

    fn record(&mut self, dir: Dir, name: String, fields: Fields, auto: bool) {
        let l = Logged {
            dir,
            at_ns: self.now_ns,
            name,
            wire_id: 0,
            fields,
            auto,
        };
        // A poll and its `okay`, every quarter second while the person at
        // the device reads: the first of a run goes to the log, the rest
        // only to the history.
        let n = self.history.len();
        let repeat = l.auto
            && n >= 2
            && self.history[n - 2].auto
            && self.history[n - 2].name == l.name
            && self.history[n - 2].dir == l.dir;
        if !repeat {
            self.log.push(line(&l));
        }
        self.history.push(l);
    }

    /// Finish the running operation with this outcome.
    fn done(&mut self, name: &str, fields: Fields) {
        self.current = None;
        self.due = None;
        let l = Logged {
            dir: Dir::In,
            at_ns: self.now_ns,
            name: name.into(),
            wire_id: 0,
            fields,
            auto: false,
        };
        // The outcome of a plain request is its reply, logged already.
        let same = self
            .history
            .last()
            .is_some_and(|h| h.dir == Dir::In && h.name == l.name && h.fields == l.fields);
        if !same {
            self.log.push(format!(
                "ckcc => {} {}",
                l.name,
                Value::Msg(l.fields.clone()).text()
            ));
        }
        self.inbox.push_back(l);
    }

    /// Start the next queued operation, if none runs.
    fn start(&mut self) {
        if self.current.is_some() {
            return;
        }
        let Some(op) = self.queue.pop_front() else {
            return;
        };
        let (first, stage) = match &op {
            Op::Encrypt(v) => {
                let s = host_secret(self.keys_made);
                self.keys_made += 1;
                let pk = match public_key(&s) {
                    Ok(pk) => pk,
                    Err(e) => return self.fail(&e),
                };
                self.secret = Some(s);
                (req(b"ncry", &[&v.to_le_bytes(), &pk]), Stage::Once)
            }
            Op::Raw(r) => (r.clone(), Stage::Once),
            Op::Xpub(p) => (req(b"xpub", &[device_path(p).as_bytes()]), Stage::Once),
            Op::Show(f, p) => (
                req(b"show", &[&f.to_le_bytes(), device_path(p).as_bytes()]),
                Stage::Once,
            ),
            Op::Mitm => (req(b"mitm", &[]), Stage::Once),
            Op::SignMessage(f, p, m) => {
                let p = device_path(p);
                (
                    req(
                        b"smsg",
                        &[
                            &f.to_le_bytes(),
                            &(p.len() as u32).to_le_bytes(),
                            &(m.len() as u32).to_le_bytes(),
                            p.as_bytes(),
                            m,
                        ],
                    ),
                    Stage::Poll(b"smok"),
                )
            }
            Op::Passphrase(p) => {
                if self.link.is_none() {
                    return self.fail("`pass` needs the encrypted link (`ckcc start`)");
                }
                (req(b"pass", &[p.as_bytes()]), Stage::Poll(b"pwok"))
            }
            Op::SignPsbt(data, _) => {
                if self.link.is_none() {
                    return self.fail("signing a PSBT downloads it, which needs the encrypted link (`ckcc start`)");
                }
                (self.upload_block(data, 0), Stage::Upload(0))
            }
            Op::Enroll(data) | Op::Restore(data, _) => {
                (self.upload_block(data, 0), Stage::Upload(0))
            }
            Op::Backup => {
                if self.link.is_none() {
                    return self.fail(
                        "a backup is downloaded, which needs the encrypted link (`ckcc start`)",
                    );
                }
                (req(b"back", &[]), Stage::Poll(b"bkok"))
            }
            Op::P2sh(args) => (req(b"p2sh", &[args]), Stage::Once),
        };
        self.current = Some((op, stage));
        self.due = Some((self.now_ns, first));
    }

    /// The operation cannot start: an `error` outcome.
    fn fail(&mut self, why: &str) {
        self.done(
            "error",
            alloc::vec![("text".into(), Value::Str(why.into()))],
        );
    }

    fn upload_block(&self, data: &[u8], at: usize) -> Vec<u8> {
        let end = (at + BLOCK).min(data.len());
        req(
            b"upld",
            &[
                &(at as u32).to_le_bytes(),
                &(data.len() as u32).to_le_bytes(),
                &data[at..end],
            ],
        )
    }

    /// A whole reply arrived for the running operation.
    fn reply(&mut self, name: String, fields: Fields) {
        let Some((op, stage)) = self.current.take() else {
            self.log
                .push(format!("ckcc: a reply nobody asked for ({name})"));
            return;
        };
        let get = |k: &str| super::proto::get(&fields, k).cloned();
        let bytes = |k: &str| match get(k) {
            Some(Value::Bytes(b)) => b,
            _ => Vec::new(),
        };
        // The replies that end any operation (§3.9, §3.10). `okay` is a
        // result too, except while a compound operation waits.
        let failing =
            matches!(name.as_str(), "err_" | "refu" | "busy" | "fram") || name.starts_with('#');
        if failing {
            return self.done(&name, fields);
        }
        match (op, stage) {
            (Op::Encrypt(v), Stage::Once) if name == "mypb" => {
                let pk = bytes("pubkey");
                let host_pk = self.secret.and_then(|s| public_key(&s).ok());
                let key = self
                    .secret
                    .take()
                    .ok_or_else(|| "no secret".to_string())
                    .and_then(|s| session_key(&s, &pk));
                match key {
                    Ok(k) => {
                        self.link = Some(match (v, host_pk) {
                            (3, Some(hpk)) => Link::v3(k, &hpk, &pk),
                            _ => Link::new(k),
                        });
                        self.version = v;
                        let text = |k: &str| get(k).map(|v| v.text()).unwrap_or_default();
                        self.identity = Some(Identity {
                            pubkey: pk,
                            xfp: text("xfp"),
                            xpub: text("xpub"),
                        });
                        self.done(&name, fields);
                    }
                    Err(e) => self.done("error", alloc::vec![("text".into(), Value::Str(e))]),
                }
            }
            (Op::Xpub(_), Stage::Once) if name == "asci" => {
                let x = get("text").unwrap_or(Value::Str(String::new()));
                self.done("xpub", alloc::vec![("xpub".into(), x)]);
            }
            (Op::Show(..) | Op::P2sh(_), Stage::Once) if name == "asci" => {
                let x = get("text").unwrap_or(Value::Str(String::new()));
                self.done("addr", alloc::vec![("address".into(), x)]);
            }
            (Op::Mitm, Stage::Once) if name == "biny" => {
                let sig = bytes("data");
                match self.check_mitm(&sig) {
                    Ok(()) => {
                        self.done("mitm", alloc::vec![("signature".into(), Value::Bytes(sig))])
                    }
                    Err(e) => self.done(
                        "error",
                        alloc::vec![("text".into(), Value::Str(format!("mitm: {e}")))],
                    ),
                }
            }
            (op @ (Op::SignMessage(..) | Op::Passphrase(_) | Op::Backup), Stage::Poll(p)) => {
                match name.as_str() {
                    "okay" => {
                        self.current = Some((op, Stage::Poll(p)));
                        self.due = Some((self.now_ns + POLL_NS, req(p, &[])));
                    }
                    "smrx" => self.done("msg", fields),
                    "strx" if p == b"bkok" => {
                        let len = get("length").and_then(|v| v.as_int()).unwrap_or(0) as usize;
                        let sha: [u8; 32] = bytes("sha256").try_into().unwrap_or([0; 32]);
                        self.due = Some((self.now_ns, dwld(0, len, result_file(&op))));
                        self.current = Some((op, Stage::Download(len, sha, Vec::new())));
                    }
                    "asci" if p == b"pwok" => {
                        let x = get("text").unwrap_or(Value::Str(String::new()));
                        self.done("pass", alloc::vec![("xpub".into(), x)]);
                    }
                    _ => self.done(&name, fields),
                }
            }
            (op @ (Op::SignPsbt(..) | Op::Enroll(_) | Op::Restore(..)), Stage::Upload(at))
                if name == "int1" =>
            {
                let data = match &op {
                    Op::SignPsbt(d, _) | Op::Enroll(d) | Op::Restore(d, _) => d,
                    _ => unreachable!(),
                };
                let next = (at + BLOCK).min(data.len());
                let len = (data.len() as u32).to_le_bytes();
                let r = if next < data.len() {
                    let r = self.upload_block(data, next);
                    self.current = Some((op, Stage::Upload(next)));
                    r
                } else if let Op::SignPsbt(_, flags) = &op {
                    let r = req(b"stxn", &[&len, &flags.to_le_bytes(), &sha256(data)]);
                    self.current = Some((op, Stage::Sign));
                    r
                } else if let Op::Restore(_, flag) = &op {
                    let r = req(b"rest", &[&len, &sha256(data), &[*flag]]);
                    self.current = Some((op, Stage::Once));
                    r
                } else {
                    let r = req(b"enrl", &[&len, &sha256(data)]);
                    self.current = Some((op, Stage::Once));
                    r
                };
                self.due = Some((self.now_ns, r));
            }
            (op @ Op::SignPsbt(..), Stage::Sign | Stage::Poll(_)) if name == "okay" => {
                self.current = Some((op, Stage::Poll(b"stok")));
                self.due = Some((self.now_ns + POLL_NS, req(b"stok", &[])));
            }
            (op @ Op::SignPsbt(..), Stage::Poll(_)) if name == "strx" => {
                let len = get("length").and_then(|v| v.as_int()).unwrap_or(0) as usize;
                let sha: [u8; 32] = bytes("sha256").try_into().unwrap_or([0; 32]);
                self.due = Some((self.now_ns, dwld(0, len, result_file(&op))));
                self.current = Some((op, Stage::Download(len, sha, Vec::new())));
            }
            (op @ (Op::SignPsbt(..) | Op::Backup), Stage::Download(len, sha, mut got))
                if name == "biny" =>
            {
                got.extend_from_slice(&bytes("data"));
                if got.len() < len && !bytes("data").is_empty() {
                    let r = dwld(got.len(), len, result_file(&op));
                    self.current = Some((op, Stage::Download(len, sha, got)));
                    self.due = Some((self.now_ns, r));
                    return;
                }
                let finalized = matches!(op, Op::SignPsbt(_, f) if f & 1 != 0);
                if sha256(&got) != sha || got.len() != len {
                    return self.done(
                        "error",
                        alloc::vec![(
                            "text".into(),
                            Value::Str(format!(
                                "the download ({} bytes) does not match strx ({len} bytes, sha256 {})",
                                got.len(),
                                hex(&sha)
                            ))
                        )],
                    );
                }
                let what = match op {
                    Op::Backup => "backup",
                    _ if finalized => "tx",
                    _ => "psbt",
                };
                self.done(
                    what,
                    alloc::vec![
                        (what.into(), Value::Bytes(got)),
                        ("sha256".into(), Value::Bytes(sha.to_vec())),
                    ],
                );
            }
            // A plain request ends in its reply, whatever it is; a compound
            // one meeting a reply it does not expect ends there too, with
            // that reply.
            _ => self.done(&name, fields),
        }
    }

    /// The `mitm` signature is the master key's over the session key
    /// (§2.8): 65 bytes, a recovery header then r and s.
    fn check_mitm(&self, sig: &[u8]) -> Result<(), String> {
        use outscript::bip32::ExtendedKey;
        let link = self.link.as_ref().ok_or("no encrypted link")?;
        let id = self.identity.as_ref().ok_or("no mypb")?;
        if sig.len() != 65 {
            return Err(format!("a signature of {} bytes, not 65", sig.len()));
        }
        let (_, k) = ExtendedKey::decode(&id.xpub).map_err(|e| format!("the xpub: {e:?}"))?;
        let pk = k.to_public();
        let r: [u8; 32] = sig[1..33].try_into().unwrap_or([0; 32]);
        let s: [u8; 32] = sig[33..65].try_into().unwrap_or([0; 32]);
        if pk.public_key().verify(&link.key, &r, &s) {
            Ok(())
        } else {
            Err("the signature is not the master key's over the session key".into())
        }
    }

    /// One whole message from the device.
    fn received(&mut self, mut msg: Vec<u8>, encrypted: bool) {
        if encrypted {
            match self.link.as_mut() {
                Some(l) => {
                    if let Err(e) = l.open(&mut msg) {
                        self.log.push(format!("ckcc: {e}"));
                        self.awaiting = false;
                        return self.done("error", alloc::vec![("text".into(), Value::Str(e))]);
                    }
                }
                None => {
                    self.log
                        .push("ckcc: an encrypted reply with no link set up".into());
                }
            }
        }
        let (name, fields) = decode(&msg);
        let polling = matches!(&self.current, Some((_, Stage::Poll(_))));
        self.record(
            Dir::In,
            name.clone(),
            fields.clone(),
            polling && name == "okay",
        );
        self.awaiting = false;
        self.reply(name, fields);
    }

    /// Advance the session's clock (the driver's virtual time).
    pub fn tick(&mut self, ns: u64) {
        self.now_ns += ns;
    }

    /// The request, framed (and encrypted when the link is).
    fn wire(&mut self, msg: &[u8]) -> Vec<u8> {
        let (name, fields) = summary(msg);
        // The session's own requests: polls and the blocks of a transfer.
        let auto = matches!(
            msg.get(..4),
            Some(b"smok" | b"stok" | b"pwok" | b"bkok" | b"upld" | b"dwld")
        );
        let mut m = msg.to_vec();
        let encrypt = self.link.is_some();
        if let Some(l) = self.link.as_mut() {
            l.seal(&mut m);
        }
        self.record(Dir::Out, name, fields, auto);
        frame(&m, encrypt).concat()
    }
}

/// The staging region an operation's result is downloaded from (§3.2:
/// `file_number` 0 is the upload region, 1 the result region). A signed
/// PSBT is in 1. A backup, on a stock Mk3 (v4.2.0), is in 0: file 1 then
/// holds other bytes, and their digest is not `strx`'s (found black-box).
fn result_file(op: &Op) -> u32 {
    match op {
        Op::Backup => 0,
        _ => 1,
    }
}

/// A `dwld` request for `len - at` more bytes of `file` from `at`.
fn dwld(at: usize, len: usize, file: u32) -> Vec<u8> {
    let n = (len - at.min(len)).min(BLOCK);
    req(
        b"dwld",
        &[
            &(at as u32).to_le_bytes(),
            &(n as u32).to_le_bytes(),
            &file.to_le_bytes(),
        ],
    )
}

/// A request as a name and fields, for the history.
fn summary(msg: &[u8]) -> (String, Fields) {
    let name = String::from_utf8_lossy(msg.get(..4).unwrap_or(msg)).into_owned();
    let args = msg.get(4..).unwrap_or(&[]);
    let int = |k: &str, at: usize| {
        (
            k.to_string(),
            Value::Int(i64::from(u32le(args, at).unwrap_or(0))),
        )
    };
    let fields = match name.as_str() {
        "upld" => alloc::vec![
            int("offset", 0),
            int("total", 4),
            (
                "length".into(),
                Value::Int(args.len().saturating_sub(8) as i64)
            )
        ],
        "dwld" => alloc::vec![int("offset", 0), int("length", 4), int("file", 8)],
        "enrl" => alloc::vec![
            int("length", 0),
            (
                "sha256".into(),
                Value::Bytes(args.get(4..).unwrap_or(&[]).to_vec())
            )
        ],
        "p2sh" => {
            let byte = |i: usize| args.get(i).copied().unwrap_or(0);
            let len = usize::from(u16::from_le_bytes([byte(6), byte(7)]));
            alloc::vec![
                int("format", 0),
                (
                    "policy".into(),
                    Value::Str(format!("{} of {}", byte(4), byte(5)))
                ),
                (
                    "script".into(),
                    Value::Bytes(args.get(8..8 + len).unwrap_or(&[]).to_vec())
                )
            ]
        }
        "stxn" => alloc::vec![
            int("length", 0),
            int("flags", 4),
            (
                "sha256".into(),
                Value::Bytes(args.get(8..).unwrap_or(&[]).to_vec())
            )
        ],
        "ncry" => alloc::vec![
            int("version", 0),
            (
                "pubkey".into(),
                Value::Bytes(args.get(4..).unwrap_or(&[]).to_vec())
            )
        ],
        "show" => alloc::vec![
            int("format", 0),
            (
                "path".into(),
                Value::Str(String::from_utf8_lossy(args.get(4..).unwrap_or(&[])).into())
            )
        ],
        "pass" => alloc::vec![("length".into(), Value::Int(args.len() as i64))],
        "smsg" => {
            let lp = u32le(args, 4).unwrap_or(0) as usize;
            let path = args.get(12..12 + lp).unwrap_or(&[]);
            let m = args.get(12 + lp..).unwrap_or(&[]);
            alloc::vec![
                int("format", 0),
                (
                    "path".into(),
                    Value::Str(String::from_utf8_lossy(path).into())
                ),
                (
                    "message".into(),
                    Value::Str(String::from_utf8_lossy(m).into())
                )
            ]
        }
        _ if args.is_empty() => Vec::new(),
        _ if args.iter().all(|b| (0x20..0x7f).contains(b)) => alloc::vec![(
            "text".into(),
            Value::Str(String::from_utf8_lossy(args).into())
        )],
        _ => alloc::vec![("data".into(), Value::Bytes(args.to_vec()))],
    };
    (name, fields)
}

/// `ckcc -> xpub {text: "m/84'"}`, for logs.
pub fn line(l: &Logged) -> String {
    let arrow = if l.dir == Dir::Out { "->" } else { "<-" };
    let auto = if l.auto { " (auto)" } else { "" };
    format!(
        "ckcc {arrow} {} {}{auto}",
        l.name,
        Value::Msg(l.fields.clone()).text()
    )
}

impl Attachment for Session {
    fn pump(&mut self, wallet: &mut dyn Wallet) -> Result<(), String> {
        self.tick(1_000_000);
        self.pending.extend_from_slice(&wallet.usb_take());
        while self.pending.len() >= REPORT {
            let report: Vec<u8> = self.pending.drain(..REPORT).collect();
            match self.rx.push(&report) {
                Ok(Some((msg, enc))) => self.received(msg, enc),
                Ok(None) => {}
                Err(e) => self.log.push(format!("ckcc: {e}")),
            }
        }
        self.start();
        if wallet.usb_ready()
            && !self.awaiting
            && let Some((at, _)) = &self.due
            && *at <= self.now_ns
            && let Some((_, r)) = self.due.take()
        {
            let bytes = self.wire(&r);
            wallet.usb_send(&bytes);
            self.awaiting = true;
        }
        Ok(())
    }

    fn describe(&self) -> String {
        let link = match (&self.link, self.version) {
            (Some(_), v) => format!("encrypted (ncry v{v})"),
            (None, _) => "in the clear".into(),
        };
        format!("ckcc host session, {link}")
    }

    fn as_any(&mut self) -> Option<&mut dyn core::any::Any> {
        Some(self)
    }

    fn as_any_ref(&self) -> Option<&dyn core::any::Any> {
        Some(self)
    }
}

pub mod backup;

#[cfg(test)]
mod tests;
