//! `Noise_XX_25519_ChaChaPoly_SHA256`, the initiator's side: what a BitBox02
//! host speaks to the device's HWW interface (BitBox's Apache-2.0 Python
//! library, `bitbox_api_protocol.py`, names the protocol and its prologue).
//!
//! Written from The Noise Protocol Framework, revision 34 (Trevor Perrin,
//! public domain): §5.1 `CipherState`, §5.2 `SymmetricState`, §5.3
//! `HandshakeState`, §7.5 the `XX` pattern, §12.1 25519, §12.3 ChaChaPoly
//! (the nonce: 32 zero bits, then the counter little-endian), §12.5 SHA-256
//! and §4.3's HKDF over HMAC-SHA-256. The primitives are purecrypto's.

use alloc::vec::Vec;

use purecrypto::cipher::ChaCha20Poly1305;
use purecrypto::ec::x25519::{BASE_POINT, x25519};
use purecrypto::hash::{HmacSha256, sha256};

/// The protocol name, which is also the prologue a BitBox host sets.
pub const NAME: &[u8; 32] = b"Noise_XX_25519_ChaChaPoly_SHA256";

/// A public key from a private one (X25519 with the base point).
pub fn public(private: &[u8; 32]) -> [u8; 32] {
    x25519(private, &BASE_POINT)
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut m = HmacSha256::new(key);
    for p in parts {
        m.update(p);
    }
    let out = m.finalize();
    let mut r = [0u8; 32];
    r.copy_from_slice(out.as_ref());
    r
}

/// §4.3 `HKDF(chaining_key, input_key_material, 2)`.
fn hkdf2(ck: &[u8; 32], ikm: &[u8]) -> ([u8; 32], [u8; 32]) {
    let temp = hmac(ck, &[ikm]);
    let a = hmac(&temp, &[&[1]]);
    let b = hmac(&temp, &[&a, &[2]]);
    (a, b)
}

/// §5.1: a key and its nonce.
#[derive(Clone)]
pub struct Cipher {
    k: Option<[u8; 32]>,
    n: u64,
}

impl core::fmt::Debug for Cipher {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Cipher")
            .field("keyed", &self.k.is_some())
            .field("n", &self.n)
            .finish()
    }
}

impl Cipher {
    fn new(k: Option<[u8; 32]>) -> Cipher {
        Cipher { k, n: 0 }
    }

    fn nonce(&self) -> [u8; 12] {
        let mut nonce = [0u8; 12];
        nonce[4..].copy_from_slice(&self.n.to_le_bytes());
        nonce
    }

    /// `EncryptWithAd`: plaintext as is while there is no key.
    pub fn encrypt(&mut self, ad: &[u8], plain: &[u8]) -> Vec<u8> {
        let Some(k) = self.k else {
            return plain.to_vec();
        };
        let mut buf = plain.to_vec();
        let tag = ChaCha20Poly1305::new(&k).encrypt(&self.nonce(), ad, &mut buf);
        buf.extend_from_slice(&tag);
        self.n += 1;
        buf
    }

    /// `DecryptWithAd`; `None` when the tag does not hold.
    pub fn decrypt(&mut self, ad: &[u8], data: &[u8]) -> Option<Vec<u8>> {
        let Some(k) = self.k else {
            return Some(data.to_vec());
        };
        let split = data.len().checked_sub(16)?;
        let mut buf = data[..split].to_vec();
        let mut tag = [0u8; 16];
        tag.copy_from_slice(&data[split..]);
        ChaCha20Poly1305::new(&k)
            .decrypt(&self.nonce(), ad, &mut buf, &tag)
            .ok()?;
        self.n += 1;
        Some(buf)
    }
}

/// The channel once the handshake is done: one cipher each way (§5.2
/// `Split`).
#[derive(Debug, Clone)]
pub struct Transport {
    /// Host to device.
    pub send: Cipher,
    /// Device to host.
    pub recv: Cipher,
}

impl Transport {
    /// Encrypt a message to the device.
    pub fn encrypt(&mut self, plain: &[u8]) -> Vec<u8> {
        self.send.encrypt(&[], plain)
    }

    /// Decrypt a message from it.
    pub fn decrypt(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        self.recv.decrypt(&[], data)
    }
}

/// The initiator's handshake state for `XX`.
#[derive(Clone)]
pub struct Handshake {
    ck: [u8; 32],
    h: [u8; 32],
    c: Cipher,
    s: [u8; 32],
    e: [u8; 32],
    re: [u8; 32],
    rs: Option<[u8; 32]>,
}

impl core::fmt::Debug for Handshake {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Handshake").finish_non_exhaustive()
    }
}

impl Handshake {
    /// `Initialize`, with the static key `s` and the ephemeral key `e` (the
    /// caller's: a run draws nothing from outside), prologue [`NAME`].
    pub fn new(s: [u8; 32], e: [u8; 32]) -> Handshake {
        // The name is exactly HASHLEN bytes: h is the name itself.
        let h = *NAME;
        let mut hs = Handshake {
            ck: h,
            h,
            c: Cipher::new(None),
            s,
            e,
            re: [0; 32],
            rs: None,
        };
        hs.mix_hash(NAME);
        hs
    }

    fn mix_hash(&mut self, data: &[u8]) {
        let mut buf = self.h.to_vec();
        buf.extend_from_slice(data);
        self.h = sha256(&buf);
    }

    fn mix_key(&mut self, ikm: &[u8]) {
        let (ck, k) = hkdf2(&self.ck, ikm);
        self.ck = ck;
        self.c = Cipher::new(Some(k));
    }

    fn encrypt_and_hash(&mut self, plain: &[u8]) -> Vec<u8> {
        let h = self.h;
        let out = self.c.encrypt(&h, plain);
        self.mix_hash(&out);
        out
    }

    fn decrypt_and_hash(&mut self, data: &[u8]) -> Option<Vec<u8>> {
        let h = self.h;
        let out = self.c.decrypt(&h, data)?;
        self.mix_hash(data);
        Some(out)
    }

    /// `-> e`, with an empty payload.
    pub fn write_first(&mut self) -> Vec<u8> {
        let e = public(&self.e);
        self.mix_hash(&e);
        let mut out = e.to_vec();
        out.extend(self.encrypt_and_hash(&[]));
        out
    }

    /// `<- e, ee, s, es`: the device's message; its payload.
    pub fn read_second(&mut self, msg: &[u8]) -> Option<Vec<u8>> {
        if msg.len() < 32 + 48 {
            return None;
        }
        self.re.copy_from_slice(&msg[..32]);
        let re = self.re;
        self.mix_hash(&re);
        self.mix_key(&x25519(&self.e, &re));
        let rs_bytes = self.decrypt_and_hash(&msg[32..80])?;
        let mut rs = [0u8; 32];
        rs.copy_from_slice(&rs_bytes);
        self.rs = Some(rs);
        self.mix_key(&x25519(&self.e, &rs));
        self.decrypt_and_hash(&msg[80..])
    }

    /// `-> s, se`, with an empty payload: the last message, the channel,
    /// and the handshake hash (from which a BitBox host derives the pairing
    /// code).
    pub fn write_third(mut self) -> (Vec<u8>, Transport, [u8; 32]) {
        let s = public(&self.s);
        let mut out = self.encrypt_and_hash(&s);
        let re = self.re;
        self.mix_key(&x25519(&self.s, &re));
        out.extend(self.encrypt_and_hash(&[]));
        let (k1, k2) = hkdf2(&self.ck, &[]);
        (
            out,
            Transport {
                send: Cipher::new(Some(k1)),
                recv: Cipher::new(Some(k2)),
            },
            self.h,
        )
    }

    /// The responder's static key, once [`Handshake::read_second`] has it.
    pub fn remote_static(&self) -> Option<[u8; 32]> {
        self.rs
    }
}

/// The pairing code a BitBox host shows: the handshake hash in RFC 4648
/// base 32, its first 20 characters as `XXXXX XXXXX\nXXXXX XXXXX`
/// (BitBox's `bitbox_api_protocol.py`, `_create_noise_channel`). Returned
/// on one line, the halves separated by a space.
pub fn pairing_code(hash: &[u8; 32]) -> alloc::string::String {
    const ALPHABET: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut s = alloc::string::String::new();
    let mut acc: u32 = 0;
    let mut bits = 0;
    for &b in hash {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            s.push(ALPHABET[((acc >> bits) & 31) as usize] as char);
        }
    }
    let c: Vec<char> = s.chars().take(20).collect();
    let part = |a: usize| c[a..a + 5].iter().collect::<alloc::string::String>();
    alloc::format!("{} {} {} {}", part(0), part(5), part(10), part(15))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A responder for the test: the same primitives the other way round.
    struct Responder {
        hs: Handshake,
    }

    impl Responder {
        fn read_first(&mut self, msg: &[u8]) {
            self.hs.re.copy_from_slice(&msg[..32]);
            let re = self.hs.re;
            self.hs.mix_hash(&re);
            assert_eq!(self.hs.decrypt_and_hash(&msg[32..]).unwrap(), b"");
        }
        fn write_second(&mut self) -> Vec<u8> {
            let e = public(&self.hs.e);
            self.hs.mix_hash(&e);
            let mut out = e.to_vec();
            let re = self.hs.re;
            self.hs.mix_key(&x25519(&self.hs.e, &re));
            let s = public(&self.hs.s);
            out.extend(self.hs.encrypt_and_hash(&s));
            self.hs.mix_key(&x25519(&self.hs.s, &re));
            out.extend(self.hs.encrypt_and_hash(b""));
            out
        }
        fn read_third(mut self, msg: &[u8]) -> (Transport, [u8; 32]) {
            let rs = self.hs.decrypt_and_hash(&msg[..48]).unwrap();
            let mut k = [0u8; 32];
            k.copy_from_slice(&rs);
            self.hs.mix_key(&x25519(&self.hs.e, &k));
            assert_eq!(self.hs.decrypt_and_hash(&msg[48..]).unwrap(), b"");
            let (k1, k2) = hkdf2(&self.hs.ck, &[]);
            (
                Transport {
                    send: Cipher::new(Some(k2)),
                    recv: Cipher::new(Some(k1)),
                },
                self.hs.h,
            )
        }
    }

    #[test]
    fn both_ends_agree() {
        let mut i = Handshake::new([1; 32], [2; 32]);
        let mut r = Responder {
            hs: Handshake::new([3; 32], [4; 32]),
        };
        let m1 = i.write_first();
        assert_eq!(m1.len(), 32);
        r.read_first(&m1);
        let m2 = r.write_second();
        assert_eq!(m2.len(), 32 + 48 + 16);
        assert_eq!(i.read_second(&m2).unwrap(), b"");
        assert_eq!(i.remote_static(), Some(public(&[3; 32])));
        let (m3, mut it, ih) = i.write_third();
        assert_eq!(m3.len(), 48 + 16);
        let (mut rt, rh) = r.read_third(&m3);
        assert_eq!(ih, rh);
        let c = it.encrypt(b"hello");
        assert_eq!(rt.decrypt(&c).unwrap(), b"hello");
        let c = rt.encrypt(b"back");
        assert_eq!(it.decrypt(&c).unwrap(), b"back");
        // A second message uses the next nonce.
        let c2 = it.encrypt(b"hello");
        assert_ne!(c2, it.clone().encrypt(b"hello"));
        assert_eq!(rt.decrypt(&c2).unwrap(), b"hello");
    }

    #[test]
    fn hkdf_matches_rfc5869_case_1_shape() {
        // §4.3's HKDF is RFC 5869 with an empty info and outputs chained;
        // RFC 5869 A.1's PRK/OKM use info, so check against HMAC directly.
        let ck = [0x0bu8; 32];
        let (a, b) = hkdf2(&ck, b"ikm");
        let t = hmac(&ck, &[b"ikm"]);
        assert_eq!(a, hmac(&t, &[&[1]]));
        assert_eq!(b, hmac(&t, &[&a, &[2]]));
    }

    #[test]
    fn base32_pairing_code() {
        // RFC 4648 §10: BASE32("foobar") = "MZXW6YTBOI======".
        let mut h = [0u8; 32];
        h[..6].copy_from_slice(b"foobar");
        assert!(pairing_code(&h).starts_with("MZXW6 YTBOI"));
    }
}
