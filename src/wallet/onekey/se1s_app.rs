//! The wallet application behind the Classic 1S SE's session
//! ([`super::se1s`]): a protocol-level **stand-in** for OneKey's encrypted
//! applet, answering the commands the 1S application 3.21.0 sends (each
//! learned *from the image's code*, docs/wallets/onekey.md, *Classic 1S: the
//! SE protocol*): two storage areas, the PIN, the mnemonic, sessions with
//! their BIP-39 seed, BIP-32 derivation and ECDSA signing. Anything else is
//! refused `6D 00`. Deterministic: its random numbers are splitmix64's,
//! seeded per device.

use alloc::vec;
use alloc::vec::Vec;

use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};

use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPrivateKey;
use purecrypto::hash::Sha256;

use super::se1s::UNKNOWN;
use super::se1s_keys as keys;

// ISO 7816-4 status words.
const SW_OK: u16 = 0x9000;
const SW_WRONG_LENGTH: u16 = 0x6700;
const SW_WRONG_P1P2: u16 = 0x6B00;
const SW_CONDITIONS: u16 = 0x6985;
const SW_SECURITY: u16 = 0x6982;
const SW_WRONG_DATA: u16 = 0x6A80;

/// The size of each storage area (`E3`/`E4`, by `P2`).
const AREA: usize = 0x800;

/// The application's non-volatile state.
#[derive(Debug)]
pub struct App {
    seed: u64,
    /// The two storage areas the MCU reads and writes by offset (`P2` 0 and
    /// 1).
    areas: [Vec<u8>; 2],
    pin: Option<Vec<u8>>,
    /// Wrong PINs since the last right one.
    fails: u8,
    /// The PIN was verified (volatile: a power cycle forgets it).
    unlocked: bool,
    /// The BIP-39 mnemonic, as the MCU stored it.
    mnemonic: Option<Vec<u8>>,
    /// The seed's "needs backup" flag (`E2 00 03` / `04`), which 3.7.1 asks
    /// at every `Features`.
    backup: u8,
    /// splitmix64 state for session ids.
    rng: u64,
    /// The session open, by id.
    current: Option<Vec<u8>>,
    /// Each session's BIP-39 seed, once computed (volatile).
    sessions: Vec<(Vec<u8>, [u8; 64])>,
    /// The node derived last, which `E8` signs with (volatile).
    node: Option<keys::Node>,
    /// A third storage area, `P2` 2: the OneKey Pro's fingerprint SE keeps
    /// its templates there (`se_fp_read`/`se_fp_write`, *from the image's
    /// code*: pro 4.21.0's 0x0811D090 / 0x0811CF30), addressed past 64 KiB.
    /// Only what was written is kept; the rest reads [`FP_BLANK`].
    fp: Vec<u8>,
    /// Wrong PINs that wipe the wallet, and what `E5 00 05` answers on a
    /// fresh count: [`PIN_TRIES`] on the 1S, [`PIN_TRIES_PRO`] on the Pro.
    tries: u8,
}

/// What the fingerprint store reads where nothing was written [?].
const FP_BLANK: u8 = 0xFF;
/// The fingerprint store's size [?]: the largest offset the model takes.
const FP_AREA: usize = 1 << 20;

/// The fingerprint store's header (`E3`/`E4 00 02`): offset and length,
/// BE16 each (4 bytes), or past 64 KiB the offset BE32, two bytes the MCU
/// sets to a counter, and the length BE16 (8 bytes). The offset, the length
/// and what follows.
fn fp_header(data: &[u8]) -> Option<(usize, usize, &[u8])> {
    match data {
        [a, b, c, d, rest @ ..] if rest.is_empty() || rest.len() == be16(&[*c, *d]) => {
            Some((be16(&[*a, *b]), be16(&[*c, *d]), rest))
        }
        [a, b, c, d, _, _, g, h, rest @ ..] => {
            let off = u32::from_be_bytes([*a, *b, *c, *d]) as usize;
            Some((off, be16(&[*g, *h]), rest))
        }
        _ => None,
    }
}

/// The MCU's `HDNode` less its curve pointer (176 bytes), *from the image's
/// code* (`hdnode_fill_public_key` at 0x0807498C, the CKD at 0x08074932):
/// depth and child number (u32 LE) at 0 and 4, the chain code at 44, the
/// private key at 76, its extension at 108, the compressed public key at
/// 140; 8..44 is not seen read [?]. The private key is not given out: the
/// MCU signs through `E8` [?].
fn hdnode(n: &keys::Node) -> Vec<u8> {
    let mut v = vec![0u8; 176];
    v[0..4].copy_from_slice(&n.depth.to_le_bytes());
    v[4..8].copy_from_slice(&n.child.to_le_bytes());
    v[44..76].copy_from_slice(&n.chain);
    v[140..173].copy_from_slice(&n.public_key());
    v
}

/// PIN attempts before the wallet is wiped [?].
pub const PIN_TRIES: u8 = 10;

/// The OneKey Pro's: its PIN pad warns "Incorrect PIN, N attempts left"
/// unless `E5 00 05` answers `storage.device.PIN_MAX_ATTEMPTS`, which is 5
/// (*from the image's code*: pro 4.21.0's frozen `storage/device.py` and
/// `request_pin_on_device`; `config.get_pin_rem`, 0x08064188, hands the
/// SE's byte up as it is). Whether the SE wipes at the fifth [?].
pub const PIN_TRIES_PRO: u8 = 5;

/// `55` for yes, `00` for no [?] (the MCU takes only `55` as yes).
fn yes(b: bool) -> u8 {
    if b { 0x55 } else { 0x00 }
}

/// A length-prefixed field (`len bytes..`) and what follows it.
fn lv(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&n, rest) = data.split_first()?;
    (rest.len() >= usize::from(n)).then(|| rest.split_at(usize::from(n)))
}

fn be16(b: &[u8]) -> usize {
    usize::from(u16::from_be_bytes([b[0], b[1]]))
}

impl App {
    pub fn new(seed: u64) -> App {
        App {
            seed,
            areas: [vec![0; AREA], vec![0; AREA]],
            pin: None,
            fails: 0,
            unlocked: false,
            mnemonic: None,
            backup: 0,
            rng: seed ^ 0x6170_706c_6574,
            current: None,
            sessions: Vec::new(),
            node: None,
            fp: Vec::new(),
            tries: PIN_TRIES,
        }
    }

    /// A wallet that is wiped after `tries` wrong PINs.
    pub fn with_tries(seed: u64, tries: u8) -> App {
        App {
            tries,
            ..App::new(seed)
        }
    }

    /// One application command: `INS P1 P2` and its data, the status word
    /// and the answer's data out.
    pub fn command(&mut self, ins: u8, p1: u8, p2: u8, data: &[u8]) -> (u16, Vec<u8>) {
        match (ins, p1, p2) {
            // Read a storage area: offset and length (BE16 each).
            (0xE3, 0x00, 0 | 1) => {
                let [off, len] = match data {
                    [a, b, c, d] => [be16(&[*a, *b]), be16(&[*c, *d])],
                    _ => return (SW_WRONG_LENGTH, Vec::new()),
                };
                match self.areas[usize::from(p2)].get(off..off + len) {
                    Some(b) => (SW_OK, b.to_vec()),
                    None => (SW_WRONG_P1P2, Vec::new()),
                }
            }
            // Write a storage area: offset, length, bytes.
            (0xE4, 0x00, 0 | 1) => {
                if data.len() < 4 || data.len() != 4 + be16(&data[2..4]) {
                    return (SW_WRONG_LENGTH, Vec::new());
                }
                let off = be16(&data[..2]);
                match self.areas[usize::from(p2)].get_mut(off..off + data.len() - 4) {
                    Some(b) => {
                        b.copy_from_slice(&data[4..]);
                        (SW_OK, Vec::new())
                    }
                    None => (SW_WRONG_P1P2, Vec::new()),
                }
            }
            // The fingerprint store (the Pro's fingerprint SE).
            (0xE3, 0x00, 2) => match fp_header(data) {
                Some((off, len, [])) if off + len <= FP_AREA => {
                    let mut out = vec![FP_BLANK; len];
                    if let Some(have) = self.fp.get(off..self.fp.len().min(off + len)) {
                        out[..have.len()].copy_from_slice(have);
                    }
                    (SW_OK, out)
                }
                _ => (SW_WRONG_LENGTH, Vec::new()),
            },
            (0xE4, 0x00, 2) => match fp_header(data) {
                Some((off, len, bytes)) if bytes.len() == len && off + len <= FP_AREA => {
                    if self.fp.len() < off + len {
                        self.fp.resize(off + len, FP_BLANK);
                    }
                    self.fp[off..off + len].copy_from_slice(bytes);
                    (SW_OK, Vec::new())
                }
                _ => (SW_WRONG_LENGTH, Vec::new()),
            },
            // Whether a PIN is set: `55` for yes.
            (0xE5, 0x00, 0x00) => (SW_OK, vec![yes(self.pin.is_some())]),
            // Set the PIN: `len pin`.
            (0xE5, 0x00, 0x01) => match lv(data) {
                Some((pin, [])) if self.pin.is_none() => {
                    self.pin = Some(pin.to_vec());
                    self.unlocked = true;
                    self.fails = 0;
                    (SW_OK, Vec::new())
                }
                Some(_) => (SW_CONDITIONS, Vec::new()),
                None => (SW_WRONG_LENGTH, Vec::new()),
            },
            // Change the PIN: `len old len new`.
            (0xE5, 0x00, 0x02) => match lv(data).and_then(|(old, r)| Some((old, lv(r)?))) {
                Some((old, (new, []))) => {
                    if self.check_pin(old) {
                        self.pin = Some(new.to_vec());
                        (SW_OK, Vec::new())
                    } else {
                        (SW_CONDITIONS, Vec::new())
                    }
                }
                _ => (SW_WRONG_LENGTH, Vec::new()),
            },
            // Verify the PIN: `len pin mode`; one byte back, which PIN it
            // was (1 the user's).
            (0xE5, 0x00, 0x03) => match lv(data) {
                Some((pin, &[mode])) => {
                    if mode != 3 && self.check_pin(pin) {
                        (SW_OK, vec![if mode == 4 { 0 } else { 1 }])
                    } else {
                        (SW_CONDITIONS, Vec::new())
                    }
                }
                _ => (SW_WRONG_LENGTH, Vec::new()),
            },
            // Whether the PIN was verified in this power cycle.
            (0xE5, 0x00, 0x04) => (SW_OK, vec![yes(self.unlocked)]),
            // The PIN attempts left.
            (0xE5, 0x00, 0x05) => (SW_OK, vec![self.tries - self.fails]),
            // Lock: forget the verification.
            (0xE5, 0x00, 0x06) => {
                self.unlocked = false;
                (SW_OK, Vec::new())
            }
            // Whether a wipe code is set, `55` for yes (*from the image's
            // code*: 3.21.0's 0x0803B708, asked before "disable wipe code"
            // / "set a new wipe code?"). Setting one is not modelled: never.
            (0xE5, 0x00, 0x07) => (SW_OK, vec![yes(false)]),
            // The hidden-wallet PINs ("Attach to PIN": a passphrase tied to
            // a PIN of its own, "3 PINs max"), one byte (*from the image's
            // code*: 3.21.0's 0x0803D2CC; above 29 the application takes
            // it as none attached, 27 or less as the limit hit). Attaching
            // is not modelled: none, answered 30 [?].
            (0xE5, 0x00, 0x0C) => (SW_OK, vec![30]),
            // Random bytes (GET CHALLENGE inside the envelope): their count,
            // BE16; the MCU's entropy for a new wallet comes from here
            // (*from the image's code*, 0x0803A528). The model's are
            // splitmix64's, seeded per device.
            (0x84, 0x00, 0x00) => match data {
                &[hi, lo] if (1..=1024).contains(&u16::from_be_bytes([hi, lo])) => {
                    let n = usize::from(u16::from_be_bytes([hi, lo]));
                    let mut v = Vec::with_capacity(n + 8);
                    while v.len() < n {
                        v.extend_from_slice(&self.next().to_le_bytes());
                    }
                    v.truncate(n);
                    (SW_OK, v)
                }
                _ => (SW_WRONG_LENGTH, Vec::new()),
            },
            // Store the mnemonic (its words, space-separated).
            (0xE2, 0x00, 0x00) => {
                if data.is_empty() || data.len() > 240 {
                    return (SW_WRONG_LENGTH, Vec::new());
                }
                self.mnemonic = Some(data.to_vec());
                self.sessions.clear();
                (SW_OK, Vec::new())
            }
            // Whether a mnemonic is the stored one: `55` for yes.
            (0xE2, 0x00, 0x01) => (SW_OK, vec![yes(self.mnemonic.as_deref() == Some(data))]),
            // The seed's "needs backup" flag, set (one byte) and read (`1`
            // for yes; *from the image's code*: 3.7.1's 0x08034112,
            // 0x0803413C, whose callers answer "Seed already backed up"
            // unless it is 1; 3.9.0-3.12.0 hold the same wrapper). Blank:
            // 0 [?].
            (0xE2, 0x00, 0x03) => match data {
                &[b] => {
                    self.backup = b;
                    (SW_OK, Vec::new())
                }
                _ => (SW_WRONG_LENGTH, Vec::new()),
            },
            (0xE2, 0x00, 0x04) => (SW_OK, vec![self.backup]),
            // A new session id (32 bytes).
            (0xE6, 0x00, 0x00) => {
                let mut id = [0u8; 32];
                for c in id.chunks_mut(8) {
                    c.copy_from_slice(&self.next().to_le_bytes());
                }
                (SW_OK, id.to_vec())
            }
            // Open (or resume) the session with this id; its id back.
            (0xE6, 0x00, 0x01) if data.len() == 32 => {
                self.current = Some(data.to_vec());
                (SW_OK, data.to_vec())
            }
            // End the current session.
            (0xE6, 0x00, 0x02 | 0x03) => {
                self.current = None;
                (SW_OK, Vec::new())
            }
            // The session's state: bit 7 its seed is computed [?].
            (0xE6, 0x00, 0x04) => {
                let id = self.current.clone().unwrap_or_default();
                let done = self.sessions.iter().any(|(i, _)| *i == id);
                (SW_OK, vec![if done { 0x80 } else { 0x00 }])
            }
            // Whether the session open is a hidden wallet's, unlocked by
            // its own PIN [?], `55` for yes (*from the image's code*:
            // 3.21.0's 0x0803BA7A, asked once the PIN is verified, before
            // a session is opened or resumed). No hidden-wallet PINs here:
            // never.
            (0xE6, 0x00, 0x07) => (SW_OK, vec![yes(false)]),
            // Compute the session's seed with this passphrase (BIP-39).
            (0xE6, 0x00, 0x05) => match self.mnemonic.clone() {
                Some(m) => {
                    let id = self.current.clone().unwrap_or_default();
                    let seed = keys::bip39_seed(&m, data);
                    self.sessions.retain(|(i, _)| *i != id);
                    if self.sessions.len() >= 16 {
                        self.sessions.remove(0);
                    }
                    self.sessions.push((id, seed));
                    (SW_OK, Vec::new())
                }
                None => (SW_CONDITIONS, Vec::new()),
            },
            // Derive a node: `len curve-name path (u32 LE each)`; the parent's
            // fingerprint and the node (the MCU's HDNode, less its curve
            // pointer) back. The node stays the one E8 signs with.
            (0xE7, 0x00, 0x00) => self.derive(data),
            // Sign a digest with the node derived last: `curve canonical
            // digest`; the recovery id and r ‖ s back.
            (0xE8, 0x00, 0x01) => self.sign(data),
            // The session seed's SLIP-21 master node, 64 bytes (*from the
            // image's code*: the OneKey Pro 4.21.0's
            // `se_thd89.slip21_node`, 0x08065474 -> 0x0811CBFC, `EB 00
            // 00` with no data and a 64-byte answer; its Bitcoin keychain
            // asks it for every address, for SLIP-19's ownership key).
            // `EB 00 01` (`slip21_fido_node`, FIDO's) is not modelled.
            (0xEB, 0x00, 0x00) => {
                if !self.unlocked {
                    return (SW_SECURITY, Vec::new());
                }
                match self.session_seed() {
                    Some(seed) => (SW_OK, keys::slip21_master(&seed).to_vec()),
                    None => (SW_CONDITIONS, Vec::new()),
                }
            }
            _ => (UNKNOWN, Vec::new()),
        }
    }

    /// The seed of the session open (BIP-39, no passphrase unless the
    /// session was given one), computed on first use.
    fn session_seed(&mut self) -> Option<[u8; 64]> {
        let m = self.mnemonic.clone()?;
        let id = self.current.clone().unwrap_or_default();
        if let Some((_, s)) = self.sessions.iter().find(|(i, _)| *i == id) {
            return Some(*s);
        }
        let s = keys::bip39_seed(&m, b"");
        if self.sessions.len() >= 16 {
            self.sessions.remove(0);
        }
        self.sessions.push((id, s));
        Some(s)
    }

    fn derive(&mut self, data: &[u8]) -> (u16, Vec<u8>) {
        let Some((curve, path)) = lv(data) else {
            return (SW_WRONG_LENGTH, Vec::new());
        };
        if curve != b"secp256k1" {
            return (SW_WRONG_DATA, Vec::new());
        }
        if path.len() % 4 != 0 {
            return (SW_WRONG_LENGTH, Vec::new());
        }
        if !self.unlocked {
            return (SW_SECURITY, Vec::new());
        }
        let Some(seed) = self.session_seed() else {
            return (SW_CONDITIONS, Vec::new());
        };
        let path: Vec<u32> = path
            .chunks(4)
            .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect();
        let Some(node) = keys::Node::master(&seed).and_then(|m| m.derive(&path)) else {
            return (SW_WRONG_DATA, Vec::new());
        };
        let mut out = node.parent_fp.to_le_bytes().to_vec();
        out.extend_from_slice(&hdnode(&node));
        // The master node (an empty path) answers without becoming the
        // node `E8` signs with [?]: the OneKey Pro 4.21.0 derives the
        // input's path, then the master (its keychain's root
        // fingerprint), then signs the input (seen running it), and the
        // signature must be the input key's.
        if !path.is_empty() {
            self.node = Some(node);
        }
        (SW_OK, out)
    }

    fn sign(&mut self, data: &[u8]) -> (u16, Vec<u8>) {
        // `1` secp256k1 (`0` is nist256p1, not modelled), then whether the
        // MCU wants a canonical signature (its `is_canonical` callback set:
        // *from the image's code*, 0x0803C288); low s always is.
        let [1, 0 | 1, digest @ ..] = data else {
            return (SW_WRONG_DATA, Vec::new());
        };
        if digest.len() != 32 {
            return (SW_WRONG_LENGTH, Vec::new());
        }
        let Some(node) = &self.node else {
            return (SW_CONDITIONS, Vec::new());
        };
        let Ok(key) = Secp256k1EcdsaPrivateKey::from_bytes(&node.key) else {
            return (SW_WRONG_DATA, Vec::new());
        };
        // RFC 6979 nonces, low s (BIP-62), as the MCU's own signer does.
        let Ok((sig, recid)) = key.sign_prehash_recoverable::<Sha256>(digest) else {
            return (SW_WRONG_DATA, Vec::new());
        };
        let mut out = vec![recid];
        out.extend_from_slice(&sig.to_bytes());
        (SW_OK, out)
    }

    fn next(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A power cycle: the PIN's verification, the sessions and the node go.
    pub fn power_cycle(&mut self) {
        self.unlocked = false;
        self.current = None;
        self.sessions.clear();
        self.node = None;
    }

    /// `00 F8 00 00`'s answer: `55` once a mnemonic is stored.
    pub fn initialized(&self) -> u8 {
        yes(self.mnemonic.is_some())
    }

    /// Check a PIN, counting failures; the tenth wipes the wallet.
    fn check_pin(&mut self, pin: &[u8]) -> bool {
        if self.pin.as_deref() == Some(pin) {
            self.unlocked = true;
            self.fails = 0;
            return true;
        }
        self.unlocked = false;
        self.fails += 1;
        if self.fails >= self.tries {
            self.wipe();
        }
        false
    }

    /// Everything the user put in goes; the storage areas too.
    fn wipe(&mut self) {
        *self = App::with_tries(self.seed, self.tries);
    }

    pub fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        w.write_u64(self.seed)?;
        for a in &self.areas {
            w.write_bytes(a)?;
        }
        put_opt(w, self.pin.as_deref())?;
        w.write_u32(u32::from(self.fails))?;
        w.write_u32(u32::from(self.unlocked))?;
        put_opt(w, self.mnemonic.as_deref())?;
        w.write_u64(self.rng)?;
        put_opt(w, self.current.as_deref())?;
        w.write_u32(self.sessions.len() as u32)?;
        for (id, seed) in &self.sessions {
            w.write_bytes(id)?;
            w.write_bytes(seed)?;
        }
        w.write_u32(u32::from(self.backup))?;
        w.write_bytes(&self.fp)?;
        // The node derived last, which `E8` signs with: the SE's RAM, so a
        // state saved between a derivation and its signature (a review
        // screen) signs the same once loaded.
        match &self.node {
            Some(n) => {
                w.write_u32(1)?;
                w.write_u32(n.depth)?;
                w.write_u32(n.child)?;
                w.write_u32(n.parent_fp)?;
                w.write_bytes(&n.chain)?;
                w.write_bytes(&n.key)
            }
            None => w.write_u32(0),
        }
    }

    pub fn load(&mut self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        self.seed = r.read_u64()?;
        for a in &mut self.areas {
            let b = r.read_bytes()?;
            a.clear();
            a.extend_from_slice(b);
            a.resize(AREA, 0);
        }
        self.pin = get_opt(r)?;
        self.fails = r.read_u32()?.min(u32::from(self.tries)) as u8;
        self.unlocked = r.read_u32()? != 0;
        self.mnemonic = get_opt(r)?;
        self.rng = r.read_u64()?;
        self.current = get_opt(r)?;
        self.sessions.clear();
        for _ in 0..r.read_u32()?.min(64) {
            let id = r.read_bytes()?.to_vec();
            let mut seed = [0u8; 64];
            let b = r.read_bytes()?;
            if b.len() == 64 {
                seed.copy_from_slice(b);
            }
            self.sessions.push((id, seed));
        }
        self.backup = r.read_u32()? as u8;
        self.fp = r.read_bytes()?.to_vec();
        self.fp.truncate(FP_AREA);
        self.node = match r.read_u32()? {
            0 => None,
            _ => {
                let depth = r.read_u32()?;
                let child = r.read_u32()?;
                let parent_fp = r.read_u32()?;
                let b32 = |b: &[u8]| -> [u8; 32] { b.try_into().unwrap_or([0; 32]) };
                let chain = b32(r.read_bytes()?);
                let key = b32(r.read_bytes()?);
                Some(keys::Node {
                    depth,
                    child,
                    parent_fp,
                    chain,
                    key,
                })
            }
        };
        Ok(())
    }
}

/// An optional byte string: a presence flag, then the bytes.
fn put_opt(w: &mut ChunkWriter<'_>, v: Option<&[u8]>) -> rsemu::Result<()> {
    w.write_u32(u32::from(v.is_some()))?;
    w.write_bytes(v.unwrap_or(&[]))
}

fn get_opt(r: &mut ChunkReader<'_>) -> rsemu::Result<Option<Vec<u8>>> {
    let some = r.read_u32()? != 0;
    let b = r.read_bytes()?.to_vec();
    Ok(some.then_some(b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use purecrypto::ec::secp256k1_ecdsa::{Secp256k1EcdsaPublicKey, Secp256k1EcdsaSignature};

    const MNEMONIC: &[u8] = b"abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn storage_reads_back_what_was_written() {
        let mut a = App::new(1);
        let w = [0x00, 0x20, 0x00, 0x02, 0x65, 0x6E];
        assert_eq!(a.command(0xE4, 0, 1, &w).0, SW_OK);
        let r = [0x00, 0x20, 0x00, 0x02];
        assert_eq!(a.command(0xE3, 0, 1, &r), (SW_OK, b"en".to_vec()));
        assert_eq!(a.command(0xE3, 0, 0, &r), (SW_OK, vec![0, 0]));
        let past = [0x07, 0xFF, 0x00, 0x02];
        assert_eq!(a.command(0xE3, 0, 0, &past).0, SW_WRONG_P1P2);
    }

    /// The status questions: no wipe code, no hidden-wallet PINs, not a
    /// hidden wallet's session; the "needs backup" flag kept.
    #[test]
    fn status_questions_and_the_backup_flag() {
        let mut a = App::new(1);
        assert_eq!(a.command(0xE5, 0, 7, &[]), (SW_OK, vec![0x00]));
        assert_eq!(a.command(0xE5, 0, 0x0C, &[]), (SW_OK, vec![30]));
        assert_eq!(a.command(0xE6, 0, 7, &[]), (SW_OK, vec![0x00]));
        assert_eq!(a.command(0xE2, 0, 4, &[]), (SW_OK, vec![0]));
        assert_eq!(a.command(0xE2, 0, 3, &[1]).0, SW_OK);
        assert_eq!(a.command(0xE2, 0, 4, &[]), (SW_OK, vec![1]));
    }

    #[test]
    fn a_pin_a_mnemonic_a_derivation_and_a_signature() {
        let mut a = App::new(1);
        assert_eq!(a.command(0xE5, 0, 0, &[]), (SW_OK, vec![0x00]));
        assert_eq!(a.command(0xE5, 0, 1, b"\x041234").0, SW_OK);
        assert_eq!(a.command(0xE5, 0, 0, &[]), (SW_OK, vec![0x55]));
        a.power_cycle();
        assert_eq!(a.command(0xE5, 0, 3, b"\x041235\x00").0, SW_CONDITIONS);
        assert_eq!(a.command(0xE5, 0, 5, &[]), (SW_OK, vec![PIN_TRIES - 1]));
        assert_eq!(a.command(0xE5, 0, 3, b"\x041234\x00"), (SW_OK, vec![1]));
        assert_eq!(a.command(0xE5, 0, 4, &[]), (SW_OK, vec![0x55]));
        assert_eq!(a.command(0xE2, 0, 0, MNEMONIC).0, SW_OK);
        assert_eq!(a.initialized(), 0x55);
        let (_, id) = a.command(0xE6, 0, 0, &[]);
        assert_eq!(a.command(0xE6, 0, 1, &id), (SW_OK, id.clone()));
        assert_eq!(a.command(0xE6, 0, 5, b"").0, SW_OK);
        assert_eq!(a.command(0xE6, 0, 4, &[]), (SW_OK, vec![0x80]));
        // m/84'/0'/0'/0/0, as the MCU asks for it.
        let path = [0x8000_0054u32, 0x8000_0000, 0x8000_0000, 0, 0];
        let mut req = b"\x09secp256k1".to_vec();
        for i in path {
            req.extend_from_slice(&i.to_le_bytes());
        }
        let (sw, node) = a.command(0xE7, 0, 0, &req);
        assert_eq!((sw, node.len()), (SW_OK, 4 + 176));
        let want = keys::Node::master(&keys::bip39_seed(MNEMONIC, b""))
            .and_then(|m| m.derive(&path))
            .unwrap();
        assert_eq!(&node[4 + 140..4 + 173], &want.public_key()[..]);
        assert_eq!(&node[4 + 44..4 + 76], &want.chain[..]);
        assert_eq!(&node[4 + 76..4 + 108], &[0; 32][..], "no private key");
        // Signed with that node: it verifies against its public key.
        let digest = [0x5Au8; 32];
        let mut msg = vec![1, 0];
        msg.extend_from_slice(&digest);
        let (sw, sig) = a.command(0xE8, 0, 1, &msg);
        assert_eq!((sw, sig.len()), (SW_OK, 65));
        let pk = Secp256k1EcdsaPublicKey::from_sec1(&want.public_key()).unwrap();
        let s = Secp256k1EcdsaSignature::from_bytes(&sig[1..].try_into().unwrap());
        assert!(pk.verify_prehash(&digest, &s).is_ok());
        // The master node (an empty path) between the derivation and the
        // signature, as the Pro asks it: the input's key still signs.
        let (sw, master) = a.command(0xE7, 0, 0, b"\x09secp256k1");
        assert_eq!((sw, master.len()), (SW_OK, 4 + 176));
        let (_, sig) = a.command(0xE8, 0, 1, &msg);
        let s = Secp256k1EcdsaSignature::from_bytes(&sig[1..].try_into().unwrap());
        assert!(pk.verify_prehash(&digest, &s).is_ok());
    }
}
