//! The OneKey Pro's secure elements, at their protocol: the session, the
//! encrypted command envelope, and the wallet behind it.
//!
//! A **stand-in**: OneKey's applet for the THD89 is published only
//! encrypted, so it cannot run. Everything here was learned black-box from
//! the Pro bootloader 2.8.4's and application 4.21.0's machine code (*from
//! the image's code*: the routines named below, by address, bootloader
//! first; the application holds the same `se_thd89.c`) and from what the
//! firmware does with the model's answers (docs/wallets/onekey.md, *Pro:
//! the SE protocol*). Nothing is from OneKey's source. The keys are minted
//! by the emulator from the board's seed and the SE's address, never a real
//! device's.
//!
//! The Pro has four THD89s on I2C4: the *master* (0x10), which holds the
//! wallet, a *2nd* (0x11) and a *3rd* (0x12), and the *fingerprint* SE
//! (0x13). The firmware opens sessions with the master and the fingerprint
//! SE only; the other two are asked their state, versions and key.
//!
//! # Transport
//!
//! The Classic 1S's ([`super::thd89`]): `LEN APDU XOR`, answered `LEN DATA
//! SW1 SW2 XOR` (`LEN` counting the status words), the receive buffer's
//! size set per command (0x08043194).
//!
//! # Raw commands
//!
//! | APDU | answer |
//! |---|---|
//! | `80 CA 00 00 00` | the state: `55` the application runs (`00` "in boot") (0x080432E8) |
//! | `00 F7 00 P2 00` | `P2` 0: the applet's version (ASCII, ≤ 16), 1: its build id (8), 2: its hash (32), 3-5 the same of the SE's boot (0x080436F0) |
//! | `00 F5 00 05 01 01` | the SE's ECDH public key, X ‖ Y (secp256k1), 64 bytes (0x080442BC) |
//! | `00 F5 00 05 01 02` | lock that key (0x080442F0) |
//!
//! # Session (`_se_sync_session_key`, 0x080437F0)
//!
//! 1. The MCU keeps each SE's public key in two flash-OTP blocks (16/17 for
//!    the master, 18/19, 20/21, 22/23 for the others), read and locked on
//!    first boot.
//! 2. `00 84 00 00 02 00 10`: a 16-byte challenge `cs` from the SE.
//! 3. The MCU draws a 16-byte challenge `ch` and an ephemeral secp256k1
//!    key; the session key `K` is the first 16 bytes of the X coordinate of
//!    the ECDH point with the SE's key.
//! 4. `00 FA 00 00 60` + `ch ‖ AES-128-ECB(K, cs) ‖ Q` (Q the ephemeral
//!    public key, X ‖ Y). The SE answers a 64-byte ECDSA signature `r ‖ s`
//!    by its static key over SHA-256(`ch`), which the MCU verifies against
//!    the key it pinned.
//!
//! # The envelope (`se_transmit_mac_ex`, 0x08043ADC)
//!
//! 1. `A4 84 00 00 02 00 10` (0x080439A4): a fresh nonce `n`, answered
//!    `AES-128-ECB(K, pad(n))` ‖ MAC.
//! 2. `84 INS P1 P2 Lc` (`84 INS P1 P2 00 Lc_hi Lc_lo` past 255), then
//!    `AES-128-CBC(K, iv = n, pad(data))`, then a MAC over all of it. A
//!    command without data is `84 INS P1 P2 00` alone, with no MAC.
//!
//! An answer is `AES-128-CBC(K, iv = n, pad(data))` and its MAC (nothing at
//! all when there is no data), then the status words. Every MAC is the first
//! four bytes of an AES-CBC-MAC under `K`, zero IV, over the bytes padded
//! (0x0804373C). `pad` is ISO/IEC 9797-1 method 2.
//!
//! This session and envelope are, byte for byte, the Classic 1S's before
//! 3.21.0 (`00 FA 00 00 60`), so the model is [`super::se1s::Secure`]'s with
//! a key minted per SE, and so is the wallet behind it (the Pro sends the
//! 1S applet's instructions: `se_hasPin` is `E5 00 00`, ...). What is the
//! Pro's own is here: its raw commands, the factory's attestation key and
//! certificate, and GET CHALLENGE of any length.

use alloc::vec::Vec;

use purecrypto::ec::secp256k1::{AffinePoint, ProjectivePoint, Scalar};
use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPrivateKey;
use purecrypto::hash::{Sha256, sha256};

use rsemu::core::state::{ChunkReader, ChunkWriter, Sink, Source};

/// ISO 7816-4 status words.
const SW_OK: u16 = 0x9000;
const SW_WRONG_DATA: u16 = 0x6A80;
const SW_WRONG_LENGTH: u16 = 0x6700;
const SW_INS_UNKNOWN: u16 = 0x6D00;
const SW_NOT_FOUND: u16 = 0x6A88;

/// The applet's state byte in application mode.
const STATE_APP: u8 = 0x55;

/// What `00 F7 00 P2` answers, by `P2`: the applet's version, build id and
/// hash, then its boot's. The version is the one OneKey ships with 4.21.0
/// (`thd89_app_PROD_20250813_1.1.7` for 0x10 and the fingerprint SE, in
/// its update service's file name); the boot's version, the build ids and
/// the hashes are ours [?].
const VERSION: &[u8] = b"1.1.7";
const BOOT_VERSION: &[u8] = b"1.0.0";

/// One SE: its session and wallet (the 1S's), and what is the Pro's own.
#[derive(Debug)]
pub struct Pro {
    /// Its seven-bit address: 0x10 master, 0x11, 0x12, 0x13 fingerprint.
    address: u8,
    /// The session, the envelope and the wallet behind them.
    pub secure: super::se1s::Secure,
    /// splitmix64 state for GET CHALLENGE of other lengths.
    rng: u64,
    /// The device's attestation key (secp256k1 [?]), minted, whose public
    /// half the factory reads (`00 F5 00 01`) and certifies.
    attest: [u8; 32],
    /// The factory's certificate (`00 F6 00 01`), non-volatile.
    cert: Option<Vec<u8>>,
}

/// An SE's key from the board's seed and its address: SHA-256 of a label,
/// the address and the seed, re-hashed until it is a valid scalar.
fn mint_key(seed: u64, address: u8, label: &[u8]) -> [u8; 32] {
    let mut m = label.to_vec();
    m.push(address);
    m.extend_from_slice(&seed.to_le_bytes());
    let mut k = sha256(&m);
    while Scalar::from_bytes_be(&k).is_err() || k == [0; 32] {
        k = sha256(&k);
    }
    k
}

/// A key's public half, X ‖ Y.
fn public(key: &[u8; 32]) -> [u8; 64] {
    let s = Scalar::from_bytes_be(key).expect("minted in range");
    let p: AffinePoint = ProjectivePoint::mul_generator(&s)
        .to_affine()
        .expect("a nonzero key");
    let mut o = [0u8; 64];
    o[..32].copy_from_slice(&p.x_bytes());
    o[32..].copy_from_slice(&p.y_bytes());
    o
}

/// An ECDSA signature `r ‖ s` (RFC 6979, low s) over a digest.
fn sign(key: &[u8; 32], digest: &[u8]) -> Option<[u8; 64]> {
    let key = Secp256k1EcdsaPrivateKey::from_bytes(key).ok()?;
    let (sig, _) = key.sign_prehash_recoverable::<Sha256>(digest).ok()?;
    Some(sig.to_bytes())
}

/// Data and status words, as the transport frames them.
fn answer(data: &[u8], sw: u16) -> Vec<u8> {
    let mut v = data.to_vec();
    v.extend_from_slice(&sw.to_be_bytes());
    v
}

impl Pro {
    pub fn new(seed: u64, address: u8) -> Pro {
        let per = seed ^ (u64::from(address) << 56);
        let key = mint_key(seed, address, b"wltemu onekey pro thd89 ecdh key");
        let mut secure = super::se1s::Secure::with_key(per, key);
        secure.app = super::se1s_app::App::with_tries(per, super::se1s_app::PIN_TRIES_PRO);
        Pro {
            address,
            secure,
            rng: per ^ 0x5052_4F53_4553_5300,
            attest: mint_key(seed, address, b"wltemu onekey pro thd89 attestation key"),
            cert: None,
        }
    }

    /// A power cycle: no session survives, nor what the applet keeps in RAM;
    /// the keys, the certificate and the wallet do.
    pub fn power_cycle(&mut self) {
        self.secure.power_cycle();
    }

    fn next(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// The SE's ECDH public key, X ‖ Y.
    pub fn public_key(&self) -> [u8; 64] {
        self.secure.public_key()
    }

    /// One APDU in, data and status words out.
    pub fn apdu(&mut self, apdu: &[u8]) -> Vec<u8> {
        let Some(&[cla, ins, p1, p2]) = apdu.get(..4).map(|h| <&[u8; 4]>::try_from(h).unwrap())
        else {
            return answer(&[], SW_WRONG_LENGTH);
        };
        let body = &apdu[4..];
        match (cla, ins, p1, p2, body) {
            // The session and the envelope: the 1S's (module docs).
            (0x84, ..) => self.secure.command(apdu),
            (0xA4, 0x84, 0x00, 0x00, [0x02, 0x00, 0x10]) => self.secure.nonce(apdu),
            (0x00, 0x84, 0x00, 0x00, [0x02, 0x00, 0x10]) => self.secure.challenge(),
            (0x00, 0xFA, 0x00, 0x00, [0x60, data @ ..]) => self.secure.open_session(0, data),
            // GET CHALLENGE of another length (the application's factory
            // "SE test" asks 32): random bytes, no session's challenge.
            (0x00, 0x84, 0x00, 0x00, [0x02, hi, lo]) => {
                let n = usize::from(u16::from_be_bytes([*hi, *lo]));
                if n == 0 || n > 0x400 {
                    return answer(&[], SW_WRONG_LENGTH);
                }
                let c: Vec<u8> = (0..n.div_ceil(8))
                    .flat_map(|_| self.next().to_le_bytes())
                    .take(n)
                    .collect();
                answer(&c, SW_OK)
            }
            (0x80, 0xCA, 0x00, 0x00, _) => answer(&[STATE_APP], SW_OK),
            (0x00, 0xF7, 0x00, p2, _) => {
                let v = match p2 {
                    0 => VERSION.to_vec(),
                    3 => BOOT_VERSION.to_vec(),
                    // Build ids (8 bytes) and hashes (32), ours.
                    1 | 4 => b"wltemu00".to_vec(),
                    2 | 5 => sha256(&[b"wltemu onekey pro se".as_slice(), &[p2]].concat()).to_vec(),
                    _ => return answer(&[], SW_WRONG_DATA),
                };
                answer(&v, SW_OK)
            }
            (0x00, 0xF5, 0x00, 0x05, [0x01, 0x01]) => answer(&self.public_key(), SW_OK),
            (0x00, 0xF5, 0x00, 0x05, [0x01, 0x02]) => {
                self.secure.locked = true;
                answer(&[], SW_OK)
            }
            // Whether the wallet holds a seed, `55` for yes (raw, as the
            // 1S's).
            (0x00, 0xF8, 0x00, 0x00, _) => answer(&[self.secure.app.initialized()], SW_OK),
            // The factory's commands (the bootloader's Factory Mode,
            // 0x08044318-0x08044444): the attestation key's public half,
            // the certificate written and read back, and a signature over a
            // SHA-256 digest with the attestation key.
            (0x00, 0xF5, 0x00, 0x01, _) => answer(&public(&self.attest), SW_OK),
            (0x00, 0xF6, 0x00, 0x01, _) => {
                let cert = match body {
                    [0, hi, lo, rest @ ..]
                        if rest.len() == usize::from(u16::from_be_bytes([*hi, *lo])) =>
                    {
                        rest
                    }
                    [n, rest @ ..] if rest.len() == usize::from(*n) => rest,
                    _ => return answer(&[], SW_WRONG_LENGTH),
                };
                self.cert = Some(cert.to_vec());
                answer(&[], SW_OK)
            }
            (0x00, 0xF5, 0x00, 0x02, _) => match &self.cert {
                Some(c) => answer(c, SW_OK),
                None => answer(&[], SW_NOT_FOUND),
            },
            (0x00, 0xF5, 0x00, 0x03, [0x20, digest @ ..]) if digest.len() == 32 => {
                match sign(&self.attest, digest) {
                    Some(sig) => answer(&sig, SW_OK),
                    None => answer(&[], SW_WRONG_DATA),
                }
            }
            _ => answer(&[], SW_INS_UNKNOWN),
        }
    }

    pub fn save(&self, w: &mut ChunkWriter<'_>) -> rsemu::Result<()> {
        w.write_u32(u32::from(self.address))?;
        w.write_u64(self.rng)?;
        w.write_bytes(self.cert.as_deref().unwrap_or(&[]))?;
        self.secure.save(w)
    }

    pub fn load(&mut self, r: &mut ChunkReader<'_>) -> rsemu::Result<()> {
        let _address = r.read_u32()?;
        self.rng = r.read_u64()?;
        let cert = r.read_bytes()?;
        self.cert = (!cert.is_empty()).then(|| cert.to_vec());
        self.secure.load(r)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::vec;
    use purecrypto::cipher::{Aes128, BlockCipher, Cbc};
    use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPublicKey;

    use super::super::se1s::pad;

    /// The firmware's MAC (0x0804373C): AES-CBC-MAC, zero IV, over the
    /// bytes padded; the first four bytes.
    fn mac(key: &[u8; 16], data: &[u8]) -> [u8; 4] {
        let aes = Aes128::new(key);
        let mut state = [0u8; 16];
        for b in pad(data).chunks(16) {
            for (s, x) in state.iter_mut().zip(b) {
                *s ^= x;
            }
            aes.encrypt_block(&mut state);
        }
        [state[0], state[1], state[2], state[3]]
    }

    fn unpad(d: &[u8]) -> &[u8] {
        let i = d.iter().rposition(|&b| b == 0x80).unwrap();
        &d[..i]
    }

    /// A fresh PIN count answers the application's `PIN_MAX_ATTEMPTS`
    /// (5), so its PIN pad shows no "Incorrect PIN, N attempts left".
    #[test]
    fn a_fresh_pin_count_is_the_applications_maximum() {
        let mut se = Pro::new(7, 0x10);
        assert_eq!(se.secure.app.command(0xE5, 0, 5, &[]), (0x9000, vec![5]));
        assert_eq!(se.secure.app.command(0xE5, 0, 1, b"\x041234").0, 0x9000);
        assert_ne!(se.secure.app.command(0xE5, 0, 3, b"\x041235\x00").0, 0x9000);
        assert_eq!(se.secure.app.command(0xE5, 0, 5, &[]), (0x9000, vec![4]));
    }

    /// The MCU's side of the protocol, as the Pro's firmware does it
    /// (module docs), against the model: the key read, a session, then a
    /// command in its envelope and its answer checked and decrypted; the
    /// factory's certificate written and read back.
    #[test]
    fn a_session_and_an_enveloped_command_round_trip() {
        let mut se = Pro::new(7, 0x10);
        let pk = se.apdu(&[0x00, 0xF5, 0x00, 0x05, 0x01, 0x01]);
        assert_eq!((pk.len(), &pk[64..]), (66, &[0x90, 0x00][..]));
        let other = Pro::new(7, 0x11).apdu(&[0x00, 0xF5, 0x00, 0x05, 0x01, 0x01]);
        assert_ne!(pk, other, "one key per SE");
        let mut sec1 = [4u8; 65];
        sec1[1..].copy_from_slice(&pk[..64]);
        let a = se.apdu(&[0x00, 0x84, 0x00, 0x00, 0x02, 0x00, 0x10]);
        let cs: [u8; 16] = a[..16].try_into().unwrap();
        let eph = Scalar::from_bytes_be(&[0x11; 32]).unwrap();
        let shared = AffinePoint::from_sec1(&sec1)
            .unwrap()
            .to_projective()
            .mul(&eph)
            .to_affine()
            .unwrap();
        let k: [u8; 16] = shared.x_bytes()[..16].try_into().unwrap();
        let ch = [0x22u8; 16];
        let mut proof = cs;
        Aes128::new(&k).encrypt_block(&mut proof);
        let mut apdu = vec![0x00, 0xFA, 0x00, 0x00, 0x60];
        apdu.extend_from_slice(&ch);
        apdu.extend_from_slice(&proof);
        apdu.extend_from_slice(&public(&[0x11; 32]));
        let a = se.apdu(&apdu);
        assert_eq!(a.len(), 66);
        let sig = purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaSignature::from_bytes(
            a[..64].try_into().unwrap(),
        );
        Secp256k1EcdsaPublicKey::from_sec1(&sec1)
            .unwrap()
            .verify_prehash(&sha256(&ch), &sig)
            .unwrap();
        // A nonce, then E3 (read storage) 00 00, 4 bytes.
        let nonce_apdu = [0xA4, 0x84, 0x00, 0x00, 0x02, 0x00, 0x10];
        let a = se.apdu(&nonce_apdu);
        assert_eq!(a.len(), 32 + 4 + 2);
        assert_eq!(mac(&k, &a[..32]), a[32..36]);
        let mut n = a[..32].to_vec();
        let aes = Aes128::new(&k);
        for b in n.chunks_mut(16) {
            aes.decrypt_block(b.try_into().unwrap());
        }
        let nonce: [u8; 16] = unpad(&n).try_into().unwrap();
        let mut ct = pad(&[0x00, 0x10, 0x00, 0x04]);
        Cbc::new(Aes128::new(&k), &nonce).encrypt(&mut ct).unwrap();
        let mut apdu = vec![0x84, 0xE3, 0x00, 0x00, ct.len() as u8];
        apdu.extend_from_slice(&ct);
        let m = mac(&k, &apdu);
        apdu.extend_from_slice(&m);
        let a = se.apdu(&apdu);
        let (body, sw) = a.split_at(a.len() - 2);
        assert_eq!(sw, [0x90, 0x00]);
        let (ct, tag) = body.split_at(body.len() - 4);
        assert_eq!(mac(&k, ct), tag);
        let mut pt = ct.to_vec();
        Cbc::new(Aes128::new(&k), &nonce).decrypt(&mut pt).unwrap();
        assert_eq!(unpad(&pt), &[0u8; 4][..], "a blank storage area");
        // The factory's certificate goes in and comes back.
        assert_eq!(se.apdu(&[0x00, 0xF5, 0x00, 0x02, 0x00]), [0x6A, 0x88]);
        let w = se.apdu(&[0x00, 0xF6, 0x00, 0x01, 0x02, 0xAB, 0xCD]);
        assert_eq!(w, [0x90, 0x00]);
        let r = se.apdu(&[0x00, 0xF5, 0x00, 0x02, 0x00]);
        assert_eq!(r, [0xAB, 0xCD, 0x90, 0x00]);
    }
}
