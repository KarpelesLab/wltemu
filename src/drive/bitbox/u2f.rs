//! FIDO U2F on the BitBox02's second HID interface (the multi edition),
//! the host side: what a browser sends, and the checks a relying party
//! makes on the answers. From the FIDO U2F specifications (U2F HID Protocol
//! v1.2: the framing and `U2FHID_INIT`; U2F Raw Message Formats v1.2: the
//! register and authenticate messages and what is signed), and BitBox's
//! Apache-2.0 sources where they say what the device does
//! (`src/u2f.c`, `src/usb/u2f/u2f.h`, `src/usb/u2f/u2f_hid.h`;
//! docs/wallets/bitbox02.md, *U2F*).
//!
//! * **Framing**: the same 64-byte reports as the HWW protocol
//!   ([`super::frame`]), with the U2F commands: `INIT` (`0x86`) on the
//!   broadcast channel `ffffffff` with an 8-byte nonce, answered with the
//!   nonce, a new channel id and versions; `MSG` (`0x83`) carrying one APDU.
//! * **APDUs** (extended length): `00 INS P1 00 00 Lc_hi Lc_lo data`.
//!   `REGISTER` (`01`): challenge parameter ‖ application parameter (32
//!   bytes each, SHA-256 of the client data and of the application id).
//!   `AUTHENTICATE` (`02`, P1 `03` "enforce user presence and sign"): the
//!   two parameters, the key handle's length and the key handle.
//! * **User presence**: the device answers `6985` (conditions not
//!   satisfied) while it asks on its screen; the host sends the same APDU
//!   again until the answer is `9000`, as a browser does.
//! * **Checks**: the registration's signature (over `00 ‖ app ‖ challenge ‖
//!   key handle ‖ public key`) under the attestation certificate's P-256
//!   key; each assertion's (over `app ‖ flags ‖ counter ‖ challenge`) under
//!   the registered key. Both with purecrypto's ECDSA P-256.

use alloc::string::String;
use alloc::vec::Vec;

use purecrypto::ec::ecdsa::{EcdsaPublicKey, Signature};
use purecrypto::hash::{Sha256, sha256};

/// `U2FHID_MSG`.
pub const MSG: u8 = 0x83;
/// `U2FHID_INIT`.
pub const INIT: u8 = 0x86;
/// The broadcast channel `INIT` is sent on.
pub const BROADCAST: u32 = 0xffff_ffff;
/// `U2F_REGISTER`.
pub const REGISTER: u8 = 0x01;
/// `U2F_AUTHENTICATE`.
pub const AUTHENTICATE: u8 = 0x02;
/// Authenticate's P1: enforce user presence and sign.
pub const ENFORCE: u8 = 0x03;
/// The status word for success.
pub const SW_OK: u16 = 0x9000;
/// The status word while the device waits for its user
/// (`SW_CONDITIONS_NOT_SATISFIED`).
pub const SW_WAIT: u16 = 0x6985;

/// An extended-length APDU: `00 INS P1 00`, `00 Lc_hi Lc_lo`, the data,
/// then `Le` `00 00` (U2F Raw Message Formats §3.1.3, "extended length").
pub fn apdu(ins: u8, p1: u8, data: &[u8]) -> Vec<u8> {
    let n = data.len() as u16;
    let mut a = alloc::vec![0, ins, p1, 0, 0, (n >> 8) as u8, n as u8];
    a.extend_from_slice(data);
    a.extend_from_slice(&[0, 0]);
    a
}

/// The application parameter for an application id (a facet such as
/// `https://example.com`): its SHA-256.
pub fn app_param(app_id: &str) -> [u8; 32] {
    sha256(app_id.as_bytes())
}

/// The challenge parameter for a challenge text (standing for the client
/// data a browser would hash): its SHA-256.
pub fn challenge_param(text: &str) -> [u8; 32] {
    sha256(text.as_bytes())
}

/// A `REGISTER` request.
pub fn register(app: &[u8; 32], challenge: &[u8; 32]) -> Vec<u8> {
    let mut d = challenge.to_vec();
    d.extend_from_slice(app);
    apdu(REGISTER, 0, &d)
}

/// An `AUTHENTICATE` request (enforce user presence and sign).
pub fn authenticate(app: &[u8; 32], challenge: &[u8; 32], key_handle: &[u8]) -> Vec<u8> {
    let mut d = challenge.to_vec();
    d.extend_from_slice(app);
    d.push(key_handle.len() as u8);
    d.extend_from_slice(key_handle);
    apdu(AUTHENTICATE, ENFORCE, &d)
}

/// An answer's data and its status word.
pub fn status(resp: &[u8]) -> Option<(&[u8], u16)> {
    let n = resp.len().checked_sub(2)?;
    Some((&resp[..n], u16::from_be_bytes([resp[n], resp[n + 1]])))
}

/// The length of the DER element at the start of `b`, header included.
fn der_len(b: &[u8]) -> Option<usize> {
    let l = *b.get(1)?;
    if l < 0x80 {
        return Some(2 + usize::from(l));
    }
    let n = usize::from(l & 0x7f);
    if n == 0 || n > 2 {
        return None;
    }
    let mut v = 0usize;
    for i in 0..n {
        v = v << 8 | usize::from(*b.get(2 + i)?);
    }
    Some(2 + n + v)
}

/// The P-256 public key of an X.509 certificate: the uncompressed point of
/// its `SubjectPublicKeyInfo`, a BIT STRING (`03 42 00 04 ...`) after the
/// `prime256v1` OID (`06 08 2a 86 48 ce 3d 03 01 07`, RFC 5480 §2.1.1).
pub fn cert_pubkey(cert: &[u8]) -> Option<[u8; 65]> {
    const OID: [u8; 10] = [0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
    let at = cert.windows(OID.len()).position(|w| w == OID)? + OID.len();
    let rest = cert.get(at..)?;
    let bits = rest
        .windows(4)
        .position(|w| w == [0x03, 0x42, 0x00, 0x04])?;
    rest.get(bits + 3..bits + 3 + 65)?.try_into().ok()
}

/// Verify a DER ECDSA signature over SHA-256 of `msg` with the P-256 key
/// `pubkey` (uncompressed).
pub fn verify(pubkey: &[u8], msg: &[u8], der: &[u8]) -> Result<(), String> {
    let k = EcdsaPublicKey::from_sec1(pubkey).map_err(|e| alloc::format!("public key: {e:?}"))?;
    let (r, s) = der_signature(der).ok_or("signature: not a DER Ecdsa-Sig-Value")?;
    k.verify::<Sha256>(msg, &Signature::from_components(&r, &s))
        .map_err(|e| alloc::format!("signature does not verify: {e:?}"))
}

/// `r` and `s` of a DER `Ecdsa-Sig-Value` (`30 L 02 Lr r 02 Ls s`, RFC 3279
/// §2.2.3), each at most 32 bytes once a leading zero is dropped, and
/// nothing after.
pub fn der_signature(der: &[u8]) -> Option<([u8; 32], [u8; 32])> {
    fn int(b: &[u8]) -> Option<([u8; 32], &[u8])> {
        if b.first() != Some(&0x02) {
            return None;
        }
        let n = usize::from(*b.get(1)?);
        let v = b.get(2..2 + n)?;
        let v = match v {
            [0, rest @ ..] if rest.first().is_some_and(|x| x & 0x80 != 0) => rest,
            v => v,
        };
        if v.is_empty() || v.len() > 32 {
            return None;
        }
        let mut out = [0u8; 32];
        out[32 - v.len()..].copy_from_slice(v);
        Some((out, &b[2 + n..]))
    }
    if der.first() != Some(&0x30) || usize::from(*der.get(1)?) != der.len().checked_sub(2)? {
        return None;
    }
    let (r, rest) = int(&der[2..])?;
    let (s, rest) = int(rest)?;
    rest.is_empty().then_some((r, s))
}

/// A DER `Ecdsa-Sig-Value` of `r ‖ s` (the inverse of [`der_signature`]).
pub fn der_encode(rs: &[u8; 64]) -> Vec<u8> {
    fn int(v: &[u8]) -> Vec<u8> {
        let mut v = v;
        while v.len() > 1 && v[0] == 0 {
            v = &v[1..];
        }
        let mut out = alloc::vec![0x02];
        if v[0] & 0x80 != 0 {
            out.push(v.len() as u8 + 1);
            out.push(0);
        } else {
            out.push(v.len() as u8);
        }
        out.extend_from_slice(v);
        out
    }
    let body = [int(&rs[..32]), int(&rs[32..])].concat();
    let mut out = alloc::vec![0x30, body.len() as u8];
    out.extend_from_slice(&body);
    out
}

/// A registration, read and checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// The new credential's public key (uncompressed P-256).
    pub pubkey: [u8; 65],
    /// Its key handle.
    pub key_handle: Vec<u8>,
    /// The attestation certificate (DER).
    pub cert: Vec<u8>,
}

/// Read a `REGISTER` answer's data (U2F Raw Message Formats §4.3: `05`,
/// the public key, the key handle's length and the key handle, the
/// attestation certificate, the signature) and check the signature under
/// the certificate's key.
pub fn read_registration(
    data: &[u8],
    app: &[u8; 32],
    challenge: &[u8; 32],
) -> Result<Registration, String> {
    if data.first() != Some(&0x05) || data.len() < 67 {
        return Err("not a registration (no 05 and a public key)".into());
    }
    let pubkey: [u8; 65] = data[1..66].try_into().expect("65 bytes");
    let khl = usize::from(data[66]);
    let kh = data
        .get(67..67 + khl)
        .ok_or("the key handle runs past the end")?;
    let rest = &data[67 + khl..];
    let cl = der_len(rest).ok_or("no certificate")?;
    let cert = rest.get(..cl).ok_or("the certificate runs past the end")?;
    let sig = &rest[cl..];
    let key = cert_pubkey(cert).ok_or("no P-256 key in the attestation certificate")?;
    let mut signed = alloc::vec![0u8];
    signed.extend_from_slice(app);
    signed.extend_from_slice(challenge);
    signed.extend_from_slice(kh);
    signed.extend_from_slice(&pubkey);
    verify(&key, &signed, sig).map_err(|e| alloc::format!("attestation: {e}"))?;
    EcdsaPublicKey::from_sec1(&pubkey).map_err(|e| alloc::format!("credential key: {e:?}"))?;
    Ok(Registration {
        pubkey,
        key_handle: kh.to_vec(),
        cert: cert.to_vec(),
    })
}

/// Read an `AUTHENTICATE` answer's data (§5.4: the user-presence flags, a
/// 4-byte counter, the signature) and check the signature under the
/// credential's key. Returns the flags and the counter.
pub fn read_assertion(
    data: &[u8],
    app: &[u8; 32],
    challenge: &[u8; 32],
    pubkey: &[u8],
) -> Result<(u8, u32), String> {
    if data.len() < 5 + 8 {
        return Err("too short for an assertion".into());
    }
    let flags = data[0];
    let counter = u32::from_be_bytes([data[1], data[2], data[3], data[4]]);
    let mut signed = app.to_vec();
    signed.extend_from_slice(&data[..5]);
    signed.extend_from_slice(challenge);
    verify(pubkey, &signed, &data[5..])?;
    Ok((flags, counter))
}

#[cfg(test)]
mod tests {
    use super::*;
    use purecrypto::ec::ecdsa::EcdsaPrivateKey;

    /// A certificate-shaped DER blob carrying `key`'s point where an X.509
    /// SubjectPublicKeyInfo does.
    fn cert(key: &[u8; 65]) -> Vec<u8> {
        let mut body = alloc::vec![
            0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01
        ];
        body.extend_from_slice(&[0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07]);
        body.extend_from_slice(&[0x03, 0x42, 0x00]);
        body.extend_from_slice(key);
        let mut c = alloc::vec![0x30, 0x81, body.len() as u8];
        c.extend_from_slice(&body);
        c
    }

    #[test]
    fn a_registration_and_an_assertion_check_out() {
        let att = EcdsaPrivateKey::from_bytes(&[7u8; 32]).unwrap();
        let cred = EcdsaPrivateKey::from_bytes(&[9u8; 32]).unwrap();
        let (app, ch) = (app_param("https://example.com"), challenge_param("c"));
        let kh = [0x55u8; 64];
        let pk = cred.public_key().to_sec1();
        let mut signed = alloc::vec![0u8];
        signed.extend_from_slice(&app);
        signed.extend_from_slice(&ch);
        signed.extend_from_slice(&kh);
        signed.extend_from_slice(&pk);
        let sig = der_encode(&att.sign::<Sha256>(&signed).unwrap().to_bytes());
        let mut resp = alloc::vec![0x05];
        resp.extend_from_slice(&pk);
        resp.push(64);
        resp.extend_from_slice(&kh);
        resp.extend_from_slice(&cert(&att.public_key().to_sec1()));
        resp.extend_from_slice(&sig);
        let r = read_registration(&resp, &app, &ch).unwrap();
        assert_eq!(r.key_handle, kh);
        assert_eq!(r.pubkey, pk);
        // Another challenge: the attestation no longer verifies.
        assert!(read_registration(&resp, &app, &challenge_param("d")).is_err());

        let mut a = alloc::vec![0x01, 0, 0, 0, 5];
        let mut s = app.to_vec();
        s.extend_from_slice(&a);
        s.extend_from_slice(&ch);
        a.extend_from_slice(&der_encode(&cred.sign::<Sha256>(&s).unwrap().to_bytes()));
        assert_eq!(read_assertion(&a, &app, &ch, &pk).unwrap(), (1, 5));
        assert!(read_assertion(&a, &app, &ch, &att.public_key().to_sec1()).is_err());
    }

    #[test]
    fn apdus_are_extended_length() {
        let a = register(&[1; 32], &[2; 32]);
        assert_eq!(&a[..7], &[0, 1, 0, 0, 0, 0, 64]);
        assert_eq!(a[7], 2, "the challenge first");
        assert_eq!(a.len(), 7 + 64 + 2);
        let b = authenticate(&[1; 32], &[2; 32], &[3; 64]);
        assert_eq!(&b[..7], &[0, 2, 3, 0, 0, 0, 129]);
        assert_eq!(b[7 + 64], 64);
        assert_eq!(status(&[0x69, 0x85]), Some((&[][..], SW_WAIT)));
    }
}
