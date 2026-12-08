//! The Classic 1S secure element's application, at its protocol: the
//! session, the encrypted command envelope, and the wallet behind it.
//!
//! A **stand-in**: OneKey's applet for the THD89 is published only
//! encrypted (`thd89_app_*.enc*.bin`), so it cannot run. Everything here was
//! learned black-box from the 1S application 3.21.0's machine code (*from the
//! image's code*: the routines named below, by address) and from what the
//! application does with the model's answers (docs/wallets/onekey.md,
//! *Classic 1S: the SE protocol*). Nothing is from OneKey's source. The
//! keys are minted by the emulator from the board's seed, never a real
//! device's.
//!
//! # Session (`se_sync_session_key`, 0x0803A5AC)
//!
//! 1. The MCU keeps the SE's ECDH public key (secp256k1, X ‖ Y) in its flash
//!    OTP blocks 12 and 13, read once from the SE (`00 F5 00 05`) and locked
//!    there (`00 F5 00 06`) on first boot.
//! 2. `00 84 00 00 02 00 10`: a 16-byte challenge `cs` from the SE.
//! 3. The MCU draws a 16-byte challenge `ch` and an ephemeral key pair, and
//!    takes the ECDH point `S` (X ‖ Y, 64 bytes) with the SE's key.
//! 4. Keys (0x0803D544), each SHA-256 over `S ‖ cs ‖ ch ‖ label`:
//!    `ENC` (the first 16 bytes, label `THD89 SESSION ENC`), `MAC` (16,
//!    `THD89 SESSION MAC`), `CONFIRM` (32, `THD89 SESSION CONFIRM`).
//! 5. `00 FA 01 00 60` + `ch ‖ AES-128-ECB(ENC, cs) ‖ Q` (Q the MCU's
//!    ephemeral public key, X ‖ Y): 96 bytes. The SE answers 32 bytes,
//!    which the MCU checks against HMAC-SHA256(`CONFIRM`, `THD89 SESSION
//!    RESPONSE V2` ‖ `00 FA 01 00 60` ‖ `cs` ‖ the 96 bytes) (0x0803D5E0).
//!
//! # The envelope (0x08039F10)
//!
//! Every application command goes in two exchanges:
//!
//! 1. `A4 84 00 00 02 00 10`: the SE answers a fresh 16-byte nonce `n` as
//!    `AES-128-ECB(ENC, pad(n))` (32 bytes) and a 4-byte MAC.
//! 2. `84 INS P1 P2 Lc` (`84 INS P1 P2 00 Lc_hi Lc_lo` past 255) then
//!    `AES-128-CBC(ENC, iv = n, pad(data))`, then a 4-byte MAC: the first
//!    four bytes of an AES-CBC-MAC under `MAC` over `n ‖ header ‖
//!    ciphertext`, padded (0x0803D64C). `Lc` counts the ciphertext only.
//!
//! An answer is `AES-128-CBC(ENC, iv = n, pad(data))` (possibly empty), a
//! 4-byte MAC, and the status words. Its MAC is the first four bytes of an
//! AES-CBC-MAC under `MAC` over `THD89-RSP-MAC-V1` ‖ `n` (zeros for the
//! nonce's own answer) ‖ `CLA INS P1 P2 ‖ len(ciphertext) (BE16) ‖ 80 00..`
//! ‖ ciphertext ‖ `SW1 SW2 80 00..` (0x0803D724). `pad` is ISO/IEC 9797-1
//! method 2 (`80`, then zeros, to the next multiple of 16; always at least
//! one byte).
//!
//! # Before 3.21.0
//!
//! Every earlier 1S release (3.7.1 to 3.20.0; *from the image's code*,
//! 3.20.0's 0x0802E27C, 0x0802DFDC, 0x0802DE30) opens the session with
//! `00 FA 00 00 60` and the same 96 bytes, but:
//!
//! - one key, `K`, the first 16 bytes of `S`'s X, both encrypts and MACs;
//! - the SE answers 64 bytes, its ECDSA signature (`r ‖ s`, by its static
//!   key) of SHA-256(`ch`), which the MCU checks with the key in its OTP;
//! - every MAC is the first four bytes of AES-CBC-MAC(`K`, pad(x)) over
//!   `x` alone: the nonce's ciphertext; a command's header and ciphertext
//!   (no nonce); an answer's ciphertext (no header, no status words);
//! - a command without data is `84 INS P1 P2 00` with no MAC, and an answer
//!   without data is its status words alone.
//!
//! Which of the two a session speaks follows `P1` of `00 FA`; whether the
//! real applet takes both, or each release pairs with its own applet, is not
//! known [?].

use alloc::vec;
use alloc::vec::Vec;

use purecrypto::cipher::{Aes128, BlockCipher, Cbc};
use purecrypto::ec::secp256k1::{AffinePoint, ProjectivePoint, Scalar};
use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPrivateKey;
use purecrypto::hash::Digest;
use purecrypto::hash::{HmacSha256, Sha256, sha256};

use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};

/// ISO 7816-4 status words.
pub const SW_OK: u16 = 0x9000;
const SW_SECURITY: u16 = 0x6982;
const SW_CONDITIONS: u16 = 0x6985;
const SW_WRONG_DATA: u16 = 0x6A80;
const SW_INS_UNKNOWN: u16 = 0x6D00;
const SW_WRONG_LENGTH: u16 = 0x6700;

const RSP_MAC_LABEL: &[u8; 16] = b"THD89-RSP-MAC-V1";
const SESSION_HEADER: [u8; 5] = [0x00, 0xFA, 0x01, 0x00, 0x60];

/// One live session: its keys, and the nonce the next command uses.
#[derive(Debug, Clone, Default)]
struct Session {
    enc: [u8; 16],
    mac: [u8; 16],
    nonce: Option<[u8; 16]>,
    /// The releases before 3.21.0's session and envelope (`00 FA 00 00
    /// 60`): one key, MACs over the ciphertext alone (module docs, *Before
    /// 3.21.0*).
    v1: bool,
}

/// The SE's application state.
#[derive(Debug)]
pub struct Secure {
    /// The SE's static ECDH key (secp256k1, big-endian), minted from the
    /// board's seed.
    key: [u8; 32],
    /// splitmix64 state for the SE's random numbers (challenges, nonces).
    rng: u64,
    /// The challenge of a session being set up (`00 84 00 00 02 00 10`).
    challenge: Option<[u8; 16]>,
    session: Option<Session>,
    /// Whether `00 F5 00 06` locked the public key.
    pub locked: bool,
    /// The wallet behind the session.
    pub app: super::se1s_app::App,
    /// Bring-up: the plaintext of every application command (`INS P1 P2
    /// data`) and its answer (`SW data`).
    pub trace: Vec<(Vec<u8>, Vec<u8>)>,
}

/// The SE's ECDH key from the board's seed: SHA-256 of a label and the seed,
/// re-hashed until it is a valid scalar.
fn mint_key(seed: u64) -> [u8; 32] {
    let mut m = b"wltemu onekey thd89 ecdh key".to_vec();
    m.extend_from_slice(&seed.to_le_bytes());
    let mut k = sha256(&m);
    while Scalar::from_bytes_be(&k).is_err() || k == [0; 32] {
        k = sha256(&k);
    }
    k
}

fn xy(p: &AffinePoint) -> [u8; 64] {
    let mut o = [0u8; 64];
    o[..32].copy_from_slice(&p.x_bytes());
    o[32..].copy_from_slice(&p.y_bytes());
    o
}

/// ISO/IEC 9797-1 padding method 2.
pub fn pad(data: &[u8]) -> Vec<u8> {
    let mut v = data.to_vec();
    v.push(0x80);
    while !v.len().is_multiple_of(16) {
        v.push(0);
    }
    v
}

/// Undo [`pad`] (at most 16 bytes of it, as the firmware checks).
fn unpad(data: &[u8]) -> Option<&[u8]> {
    if data.is_empty() || !data.len().is_multiple_of(16) {
        return None;
    }
    for i in (data.len().saturating_sub(16)..data.len()).rev() {
        match data[i] {
            0x80 => return Some(&data[..i]),
            0 => continue,
            _ => return None,
        }
    }
    None
}

/// AES-CBC-MAC with zero IV over whole blocks; the first four bytes.
fn cbc_mac(key: &[u8; 16], blocks: &[u8]) -> [u8; 4] {
    debug_assert_eq!(blocks.len() % 16, 0);
    let aes = Aes128::new(key);
    let mut state = [0u8; 16];
    for b in blocks.chunks(16) {
        for (s, x) in state.iter_mut().zip(b) {
            *s ^= x;
        }
        aes.encrypt_block(&mut state);
    }
    [state[0], state[1], state[2], state[3]]
}

/// The MAC of an answer (0x0803D724).
fn response_mac(key: &[u8; 16], iv: &[u8; 16], hdr: &[u8], ct: &[u8], sw: u16) -> [u8; 4] {
    let mut m = RSP_MAC_LABEL.to_vec();
    m.extend_from_slice(iv);
    let mut b = [0u8; 16];
    b[..4].copy_from_slice(&hdr[..4]);
    b[4..6].copy_from_slice(&(ct.len() as u16).to_be_bytes());
    b[6] = 0x80;
    m.extend_from_slice(&b);
    m.extend_from_slice(ct);
    let mut b = [0u8; 16];
    b[..2].copy_from_slice(&sw.to_be_bytes());
    b[2] = 0x80;
    m.extend_from_slice(&b);
    cbc_mac(key, &m)
}

/// The MAC of a command (0x0803D64C).
fn command_mac(key: &[u8; 16], nonce: &[u8; 16], apdu: &[u8]) -> [u8; 4] {
    let mut m = nonce.to_vec();
    m.extend_from_slice(&pad(apdu));
    cbc_mac(key, &m)
}

/// Data and status words, as the transport frames them.
fn answer(data: &[u8], sw: u16) -> Vec<u8> {
    let mut v = data.to_vec();
    v.extend_from_slice(&sw.to_be_bytes());
    v
}

impl Secure {
    pub fn new(seed: u64) -> Secure {
        Secure {
            key: mint_key(seed),
            rng: seed ^ 0x5345_5353_494F_4E00,
            challenge: None,
            session: None,
            locked: false,
            app: super::se1s_app::App::new(seed),
            trace: Vec::new(),
        }
    }

    /// [`Secure::new`] with a static key the caller minted: the OneKey Pro's
    /// SEs, one per address ([`super::sepro`]), which speak the session and
    /// envelope of the 1S releases before 3.21.0.
    pub fn with_key(seed: u64, key: [u8; 32]) -> Secure {
        Secure {
            key,
            ..Secure::new(seed)
        }
    }

    /// A power cycle: no session survives, nor what the applet keeps in RAM;
    /// the wallet (storage, PIN, mnemonic, keys) does.
    pub fn power_cycle(&mut self) {
        self.challenge = None;
        self.session = None;
        self.app.power_cycle();
    }

    fn next(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn random16(&mut self) -> [u8; 16] {
        let mut o = [0u8; 16];
        o[..8].copy_from_slice(&self.next().to_le_bytes());
        o[8..].copy_from_slice(&self.next().to_le_bytes());
        o
    }

    /// The SE's ECDH public key, X ‖ Y.
    pub fn public_key(&self) -> [u8; 64] {
        let s = Scalar::from_bytes_be(&self.key).expect("minted in range");
        xy(&ProjectivePoint::mul_generator(&s)
            .to_affine()
            .expect("a nonzero key"))
    }

    /// `00 84 00 00 02 00 10`: a session's challenge.
    pub fn challenge(&mut self) -> Vec<u8> {
        let c = self.random16();
        self.challenge = Some(c);
        self.session = None;
        answer(&c, SW_OK)
    }

    /// `00 FA P1 00 60` + 96 bytes: the MCU's half of the key agreement;
    /// `P1` 1 from 3.21.0 on, 0 before (module docs).
    pub fn open_session(&mut self, p1: u8, data: &[u8]) -> Vec<u8> {
        let Some(cs) = self.challenge.take() else {
            return answer(&[], SW_CONDITIONS);
        };
        if data.len() != 96 {
            return answer(&[], SW_WRONG_LENGTH);
        }
        let ch = &data[..16];
        let mut sec1 = [4u8; 65];
        sec1[1..].copy_from_slice(&data[32..96]);
        let Ok(q) = AffinePoint::from_sec1(&sec1) else {
            return answer(&[], SW_WRONG_DATA);
        };
        let s = Scalar::from_bytes_be(&self.key).expect("minted in range");
        let Some(shared) = q.to_projective().mul(&s).to_affine() else {
            return answer(&[], SW_WRONG_DATA);
        };
        let shared = xy(&shared);
        if p1 == 0 {
            return self.open_session_v1(cs, data, &shared);
        }
        let derive = |label: &[u8]| {
            let mut h = Sha256::new();
            h.update(&shared);
            h.update(&cs);
            h.update(ch);
            h.update(label);
            let d = h.finalize();
            let mut o = [0u8; 32];
            o.copy_from_slice(d.as_ref());
            o
        };
        let enc = derive(b"THD89 SESSION ENC");
        let mac = derive(b"THD89 SESSION MAC");
        let confirm = derive(b"THD89 SESSION CONFIRM");
        let mut enc16 = [0u8; 16];
        enc16.copy_from_slice(&enc[..16]);
        let mut mac16 = [0u8; 16];
        mac16.copy_from_slice(&mac[..16]);
        // The MCU proves it holds ENC: its encryption of our challenge.
        let mut proof = cs;
        Aes128::new(&enc16).encrypt_block(&mut proof);
        if proof[..] != data[16..32] {
            return answer(&[], SW_SECURITY);
        }
        let rsp = HmacSha256::new(&confirm)
            .chain(b"THD89 SESSION RESPONSE V2")
            .chain(&SESSION_HEADER)
            .chain(&cs)
            .chain(data)
            .finalize();
        self.session = Some(Session {
            enc: enc16,
            mac: mac16,
            nonce: None,
            v1: false,
        });
        answer(rsp.as_ref(), SW_OK)
    }

    /// The session before 3.21.0 (`00 FA 00 00 60`; *from the image's
    /// code*, 3.20.0's 0x0802E27C): the key is the first 16 bytes of the
    /// shared point's X; the MCU proves it with AES-128-ECB(key, `cs`) as
    /// later, and the SE answers its ECDSA signature (`r ‖ s`, 64 bytes,
    /// with its static key) of SHA-256(`ch`), which the MCU verifies with
    /// the key pinned in its OTP.
    fn open_session_v1(&mut self, cs: [u8; 16], data: &[u8], shared: &[u8; 64]) -> Vec<u8> {
        let mut k = [0u8; 16];
        k.copy_from_slice(&shared[..16]);
        let mut proof = cs;
        Aes128::new(&k).encrypt_block(&mut proof);
        if proof[..] != data[16..32] {
            return answer(&[], SW_SECURITY);
        }
        let Ok(key) = Secp256k1EcdsaPrivateKey::from_bytes(&self.key) else {
            return answer(&[], SW_WRONG_DATA);
        };
        let Ok((sig, _)) = key.sign_prehash_recoverable::<Sha256>(&sha256(&data[..16])) else {
            return answer(&[], SW_WRONG_DATA);
        };
        self.session = Some(Session {
            enc: k,
            mac: k,
            nonce: None,
            v1: true,
        });
        answer(&sig.to_bytes(), SW_OK)
    }

    /// `A4 84 00 00 02 00 10`: the next command's nonce, encrypted.
    pub fn nonce(&mut self, apdu: &[u8]) -> Vec<u8> {
        let n = self.random16();
        let Some(s) = self.session.as_mut() else {
            return answer(&[], SW_CONDITIONS);
        };
        s.nonce = Some(n);
        let mut ct = pad(&n);
        let aes = Aes128::new(&s.enc);
        for b in ct.chunks_mut(16) {
            aes.encrypt_block(b.try_into().unwrap());
        }
        let mac = if s.v1 {
            cbc_mac(&s.mac, &pad(&ct))
        } else {
            response_mac(&s.mac, &[0; 16], apdu, &ct, SW_OK)
        };
        ct.extend_from_slice(&mac);
        answer(&ct, SW_OK)
    }

    /// `84 INS P1 P2 ..`: an application command in its envelope.
    pub fn command(&mut self, apdu: &[u8]) -> Vec<u8> {
        let Some(s) = self.session.as_mut() else {
            return answer(&[], SW_CONDITIONS);
        };
        let Some(nonce) = s.nonce.take() else {
            return answer(&[], SW_CONDITIONS);
        };
        let (enc, mac, v1) = (s.enc, s.mac, s.v1);
        if v1 {
            return self.command_v1(apdu, &enc, &nonce);
        }
        let reply = |data: &[u8], sw: u16| {
            let mut ct = if data.is_empty() {
                Vec::new()
            } else {
                pad(data)
            };
            if !ct.is_empty() {
                Cbc::new(Aes128::new(&enc), &nonce)
                    .encrypt(&mut ct)
                    .expect("whole blocks");
            }
            let m = response_mac(&mac, &nonce, apdu, &ct, sw);
            ct.extend_from_slice(&m);
            answer(&ct, sw)
        };
        if apdu.len() < 9 {
            return reply(&[], SW_WRONG_LENGTH);
        }
        // Short (`Lc` one byte) or extended (`00 Lc_hi Lc_lo`) length.
        let (hdr_len, lc) = if apdu[4] == 0 && apdu.len() > 7 {
            (7, usize::from(u16::from_be_bytes([apdu[5], apdu[6]])))
        } else {
            (5, usize::from(apdu[4]))
        };
        if apdu.len() != hdr_len + lc + 4 || lc % 16 != 0 {
            return reply(&[], SW_WRONG_LENGTH);
        }
        let (body, tag) = apdu.split_at(hdr_len + lc);
        if command_mac(&mac, &nonce, body) != tag {
            return reply(&[], SW_SECURITY);
        }
        let mut pt = body[hdr_len..].to_vec();
        if !pt.is_empty() {
            Cbc::new(Aes128::new(&enc), &nonce)
                .decrypt(&mut pt)
                .expect("whole blocks");
        }
        let data = if pt.is_empty() {
            &[][..]
        } else {
            match unpad(&pt) {
                Some(d) => d,
                None => return reply(&[], SW_WRONG_DATA),
            }
        };
        let (sw, out) = self.run(apdu, data);
        reply(&out, sw)
    }

    /// The application command, traced.
    fn run(&mut self, apdu: &[u8], data: &[u8]) -> (u16, Vec<u8>) {
        let (ins, p1, p2) = (apdu[1], apdu[2], apdu[3]);
        let (sw, out) = self.app.command(ins, p1, p2, data);
        if self.trace.len() < 4096 {
            let mut c = vec![ins, p1, p2];
            c.extend_from_slice(data);
            let mut a = sw.to_be_bytes().to_vec();
            a.extend_from_slice(&out);
            self.trace.push((c, a));
        }
        (sw, out)
    }

    /// The envelope before 3.21.0 (*from the image's code*, 3.20.0's
    /// 0x0802DFDC, its MAC 0x0802DE30): a command with no data is `84 INS
    /// P1 P2 00` alone, with no MAC; one with data is encrypted as later
    /// and MAC'd over its header and ciphertext only (no nonce). An answer
    /// with data is AES-128-CBC(key, iv `n`, pad(data)) and the MAC of that
    /// ciphertext alone; one without is the status words alone.
    fn command_v1(&mut self, apdu: &[u8], key: &[u8; 16], nonce: &[u8; 16]) -> Vec<u8> {
        let data: Vec<u8> = if apdu.len() == 5 && apdu[4] == 0 {
            Vec::new()
        } else {
            let (hdr_len, lc) = if apdu.len() > 7 && apdu[4] == 0 {
                (7, usize::from(u16::from_be_bytes([apdu[5], apdu[6]])))
            } else if apdu.len() > 5 {
                (5, usize::from(apdu[4]))
            } else {
                return answer(&[], SW_WRONG_LENGTH);
            };
            if apdu.len() != hdr_len + lc + 4 || lc == 0 || lc % 16 != 0 {
                return answer(&[], SW_WRONG_LENGTH);
            }
            let (body, tag) = apdu.split_at(hdr_len + lc);
            if cbc_mac(key, &pad(body)) != tag {
                return answer(&[], SW_SECURITY);
            }
            let mut pt = body[hdr_len..].to_vec();
            Cbc::new(Aes128::new(key), nonce)
                .decrypt(&mut pt)
                .expect("whole blocks");
            match unpad(&pt) {
                Some(d) => d.to_vec(),
                None => return answer(&[], SW_WRONG_DATA),
            }
        };
        let (sw, out) = self.run(apdu, &data);
        if out.is_empty() {
            return answer(&[], sw);
        }
        let mut ct = pad(&out);
        Cbc::new(Aes128::new(key), nonce)
            .encrypt(&mut ct)
            .expect("whole blocks");
        let m = cbc_mac(key, &pad(&ct));
        ct.extend_from_slice(&m);
        answer(&ct, sw)
    }

    pub fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        w.write_u64(self.rng)?;
        w.write_bytes(self.challenge.as_ref().map_or(&[][..], |c| &c[..]))?;
        match &self.session {
            Some(s) => {
                w.write_bytes(&s.enc)?;
                w.write_bytes(&s.mac)?;
                w.write_bytes(s.nonce.as_ref().map_or(&[][..], |n| &n[..]))?;
                w.write_u32(u32::from(s.v1))?;
            }
            None => w.write_bytes(&[])?,
        }
        w.write_u32(u32::from(self.locked))?;
        self.app.save(w)
    }

    pub fn load(&mut self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let b16 = |b: &[u8]| -> Option<[u8; 16]> { b.try_into().ok() };
        self.rng = r.read_u64()?;
        self.challenge = b16(r.read_bytes()?);
        self.session = match b16(r.read_bytes()?) {
            Some(enc) => {
                let mac = b16(r.read_bytes()?).unwrap_or_default();
                let nonce = b16(r.read_bytes()?);
                let v1 = r.read_u32()? != 0;
                Some(Session {
                    enc,
                    mac,
                    nonce,
                    v1,
                })
            }
            None => None,
        };
        self.locked = r.read_u32()? != 0;
        self.app.load(r)
    }
}

/// The SW of an unknown instruction, for the application.
pub const UNKNOWN: u16 = SW_INS_UNKNOWN;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn padding_round_trips() {
        assert_eq!(pad(&[]), {
            let mut v = vec![0x80];
            v.resize(16, 0);
            v
        });
        let p = pad(&[1; 16]);
        assert_eq!((p.len(), p[16]), (32, 0x80));
        assert_eq!(unpad(&p), Some(&[1u8; 16][..]));
    }

    /// The MCU's side of the protocol, as the 1S application does it
    /// (module docs), against the model: a session, then a command in its
    /// envelope and its answer checked and decrypted.
    #[test]
    fn a_session_and_an_enveloped_command_round_trip() {
        let mut se = Secure::new(7);
        let pk = se.public_key();
        // 1. The SE's challenge.
        let a = se.challenge();
        assert_eq!((a.len(), &a[16..]), (18, &[0x90, 0x00][..]));
        let cs = &a[..16];
        // 2. The MCU's ephemeral key, ECDH, the keys.
        let eph = Scalar::from_bytes_be(&[0x11; 32]).unwrap();
        let q = xy(&ProjectivePoint::mul_generator(&eph).to_affine().unwrap());
        let mut sec1 = [4u8; 65];
        sec1[1..].copy_from_slice(&pk);
        let shared = xy(&AffinePoint::from_sec1(&sec1)
            .unwrap()
            .to_projective()
            .mul(&eph)
            .to_affine()
            .unwrap());
        let ch = [0x22u8; 16];
        let k = |label: &[u8]| {
            let mut m = shared.to_vec();
            m.extend_from_slice(cs);
            m.extend_from_slice(&ch);
            m.extend_from_slice(label);
            sha256(&m)
        };
        let (enc, mac, confirm) = (
            k(b"THD89 SESSION ENC"),
            k(b"THD89 SESSION MAC"),
            k(b"THD89 SESSION CONFIRM"),
        );
        let enc: [u8; 16] = enc[..16].try_into().unwrap();
        let mac: [u8; 16] = mac[..16].try_into().unwrap();
        let mut proof: [u8; 16] = cs.try_into().unwrap();
        Aes128::new(&enc).encrypt_block(&mut proof);
        let mut data = ch.to_vec();
        data.extend_from_slice(&proof);
        data.extend_from_slice(&q);
        let a = se.open_session(1, &data);
        let want = HmacSha256::new(&confirm)
            .chain(b"THD89 SESSION RESPONSE V2")
            .chain(&SESSION_HEADER)
            .chain(cs)
            .chain(&data)
            .finalize();
        assert_eq!(&a[..32], want.as_ref());
        // 3. A nonce, then a command: E3 (read storage) 00 00, 4 bytes.
        let nonce_apdu = [0xA4, 0x84, 0x00, 0x00, 0x02, 0x00, 0x10];
        let a = se.nonce(&nonce_apdu);
        assert_eq!(a.len(), 32 + 4 + 2);
        assert_eq!(
            response_mac(&mac, &[0; 16], &nonce_apdu, &a[..32], SW_OK),
            a[32..36]
        );
        let mut n = a[..32].to_vec();
        let aes = Aes128::new(&enc);
        for b in n.chunks_mut(16) {
            aes.decrypt_block(b.try_into().unwrap());
        }
        let nonce: [u8; 16] = unpad(&n).unwrap().try_into().unwrap();
        let mut ct = pad(&[0x00, 0x10, 0x00, 0x04]);
        Cbc::new(Aes128::new(&enc), &nonce)
            .encrypt(&mut ct)
            .unwrap();
        let mut apdu = vec![0x84, 0xE3, 0x00, 0x00, ct.len() as u8];
        apdu.extend_from_slice(&ct);
        let m = command_mac(&mac, &nonce, &apdu);
        apdu.extend_from_slice(&m);
        let a = se.command(&apdu);
        let (body, sw) = a.split_at(a.len() - 2);
        assert_eq!(sw, [0x90, 0x00]);
        let (ct, tag) = body.split_at(body.len() - 4);
        assert_eq!(response_mac(&mac, &nonce, &apdu, ct, SW_OK), tag);
        let mut pt = ct.to_vec();
        Cbc::new(Aes128::new(&enc), &nonce)
            .decrypt(&mut pt)
            .unwrap();
        assert_eq!(unpad(&pt), Some(&[0u8; 4][..]), "a blank storage area");
        // The nonce is spent: the same command again is refused.
        let a = se.command(&apdu);
        assert_eq!(&a[a.len() - 2..], &[0x69, 0x85]);
    }

    /// The session and envelope before 3.21.0, as 3.20.0's application
    /// plays them (module docs, `open_session_v1`, `command_v1`).
    #[test]
    fn the_releases_before_3_21_session_and_envelope_round_trip() {
        use purecrypto::ec::secp256k1_ecdsa::{Secp256k1EcdsaPublicKey, Secp256k1EcdsaSignature};
        let mut se = Secure::new(9);
        let pk = se.public_key();
        let a = se.challenge();
        let cs: [u8; 16] = a[..16].try_into().unwrap();
        let eph = Scalar::from_bytes_be(&[0x33; 32]).unwrap();
        let q = xy(&ProjectivePoint::mul_generator(&eph).to_affine().unwrap());
        let mut sec1 = [4u8; 65];
        sec1[1..].copy_from_slice(&pk);
        let shared = xy(&AffinePoint::from_sec1(&sec1)
            .unwrap()
            .to_projective()
            .mul(&eph)
            .to_affine()
            .unwrap());
        let k: [u8; 16] = shared[..16].try_into().unwrap();
        let ch = [0x44u8; 16];
        let mut proof = cs;
        Aes128::new(&k).encrypt_block(&mut proof);
        let mut data = ch.to_vec();
        data.extend_from_slice(&proof);
        data.extend_from_slice(&q);
        let a = se.open_session(0, &data);
        assert_eq!((a.len(), &a[64..]), (66, &[0x90, 0x00][..]));
        // The SE's signature of SHA-256(ch), with its pinned key.
        let key = Secp256k1EcdsaPublicKey::from_sec1(&sec1).unwrap();
        let sig = Secp256k1EcdsaSignature::from_bytes(&a[..64].try_into().unwrap());
        assert!(key.verify::<Sha256>(&ch, &sig).is_ok());
        // The nonce: AES-ECB(K, pad(n)) and the MAC of that alone.
        let a = se.nonce(&[0xA4, 0x84, 0x00, 0x00, 0x02, 0x00, 0x10]);
        assert_eq!(a.len(), 32 + 4 + 2);
        assert_eq!(cbc_mac(&k, &pad(&a[..32])), a[32..36]);
        let mut n = a[..32].to_vec();
        for b in n.chunks_mut(16) {
            Aes128::new(&k).decrypt_block(b.try_into().unwrap());
        }
        let nonce: [u8; 16] = unpad(&n).unwrap().try_into().unwrap();
        // A command with data: header and ciphertext MAC'd, no nonce.
        let mut ct = pad(&[0x00, 0x10, 0x00, 0x04]);
        Cbc::new(Aes128::new(&k), &nonce).encrypt(&mut ct).unwrap();
        let mut apdu = vec![0x84, 0xE3, 0x00, 0x00, ct.len() as u8];
        apdu.extend_from_slice(&ct);
        let m = cbc_mac(&k, &pad(&apdu));
        apdu.extend_from_slice(&m);
        let a = se.command(&apdu);
        let (body, sw) = a.split_at(a.len() - 2);
        assert_eq!(sw, [0x90, 0x00]);
        let (ct, tag) = body.split_at(body.len() - 4);
        assert_eq!(cbc_mac(&k, &pad(ct)), tag);
        let mut pt = ct.to_vec();
        Cbc::new(Aes128::new(&k), &nonce).decrypt(&mut pt).unwrap();
        assert_eq!(unpad(&pt), Some(&[0u8; 4][..]));
        // A command with no data is its header alone; so is an empty answer.
        se.nonce(&[0xA4, 0x84, 0x00, 0x00, 0x02, 0x00, 0x10]);
        assert_eq!(se.command(&[0x84, 0xE5, 0x00, 0x06, 0x00]), [0x90, 0x00]);
    }
}
