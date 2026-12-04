//! Just enough OpenPGP (RFC 4880) to check a clearsigned text against one
//! pinned RSA key: the Rust port of `web/src/firmware/pgp.ts` (itself
//! catcard-mgr's, MIT, © Karpelès Lab Inc.), same checks, same refusals.
//!
//! What it accepts is deliberately narrow: a v4 public key packet using RSA,
//! and a single v4 signature of type 0x01 (canonical text) made with RSA over
//! SHA-256, SHA-384 or SHA-512. Anything else is refused. The cryptography is
//! purecrypto's RSASSA-PKCS1-v1_5 (RFC 8017 §8.2.2); this file only locates
//! the bytes to hand it.

use purecrypto::bignum::BoxedUint;
use purecrypto::hash::{Sha256, Sha384, Sha512, sha1};
use purecrypto::rsa::BoxedRsaPublicKey;

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// RFC 4648 base64, whitespace ignored.
fn base64(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            c if c.is_ascii_whitespace() => continue,
            _ => return Err("bad base64".into()),
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

/// The body of an ASCII-armored block of the given kind, without the CRC line.
fn dearmor(text: &str, kind: &str) -> Result<Vec<u8>, String> {
    let lines: Vec<&str> = text.lines().collect();
    let begin = format!("-----BEGIN {kind}-----");
    let end = format!("-----END {kind}-----");
    let start = lines
        .iter()
        .position(|l| l.trim() == begin)
        .ok_or_else(|| format!("no {} block", kind.to_lowercase()))?;
    let stop = lines[start..]
        .iter()
        .position(|l| l.trim() == end)
        .map(|i| i + start)
        .ok_or_else(|| format!("no {} block", kind.to_lowercase()))?;
    // Armor headers ("Comment: ...") run to the first blank line.
    let mut i = start + 1;
    while i < stop && !lines[i].trim().is_empty() {
        i += 1;
    }
    let crc = |l: &str| {
        let l = l.trim();
        l.len() == 5 && l.starts_with('=')
    };
    let body: String = lines[(i + 1).min(stop)..stop]
        .iter()
        .filter(|l| !crc(l))
        .map(|l| l.trim())
        .collect();
    base64(&body)
}

struct Packet<'a> {
    tag: u8,
    body: &'a [u8],
}

fn be32(b: &[u8]) -> usize {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize
}

fn packets(data: &[u8]) -> Result<Vec<Packet<'_>>, String> {
    let mut out = Vec::new();
    let mut at = 0;
    let need = |at: usize, n: usize| {
        if at + n > data.len() {
            Err("truncated packet header".to_string())
        } else {
            Ok(())
        }
    };
    while at < data.len() {
        let h = data[at];
        at += 1;
        if h & 0x80 == 0 {
            return Err("bad packet header".into());
        }
        let (tag, len);
        if h & 0x40 != 0 {
            tag = h & 0x3f;
            need(at, 1)?;
            let o = data[at];
            at += 1;
            len = if o < 192 {
                usize::from(o)
            } else if o < 224 {
                need(at, 1)?;
                at += 1;
                ((usize::from(o) - 192) << 8) + usize::from(data[at - 1]) + 192
            } else if o == 255 {
                need(at, 4)?;
                at += 4;
                be32(&data[at - 4..])
            } else {
                return Err("partial-length packets are not supported".into());
            };
        } else {
            tag = (h >> 2) & 0x0f;
            len = match h & 3 {
                0 => {
                    need(at, 1)?;
                    at += 1;
                    usize::from(data[at - 1])
                }
                1 => {
                    need(at, 2)?;
                    at += 2;
                    usize::from(u16::from_be_bytes([data[at - 2], data[at - 1]]))
                }
                2 => {
                    need(at, 4)?;
                    at += 4;
                    be32(&data[at - 4..])
                }
                _ => return Err("indeterminate-length packets are not supported".into()),
            };
        }
        let body = data.get(at..at + len).ok_or("packet runs past the end")?;
        out.push(Packet { tag, body });
        at += len;
    }
    Ok(out)
}

/// A multiprecision integer: u16 bit count, then the bytes.
fn mpi(b: &[u8], at: usize) -> Result<(&[u8], usize), String> {
    let hdr = b.get(at..at + 2).ok_or("truncated number")?;
    let n = usize::from(u16::from_be_bytes([hdr[0], hdr[1]])).div_ceil(8);
    let v = b.get(at + 2..at + 2 + n).ok_or("truncated number")?;
    Ok((v, at + 2 + n))
}

/// The primary key of an armored public key block.
pub struct RsaKey {
    /// v4 fingerprint, lowercase hex.
    pub fingerprint: String,
    key: BoxedRsaPublicKey,
    modulus_len: usize,
}

/// Reads the primary key of an armored public key block, and computes its
/// fingerprint.
pub fn read_public_key(armored: &str) -> Result<RsaKey, String> {
    let data = dearmor(armored, "PGP PUBLIC KEY BLOCK")?;
    let p = packets(&data)?;
    let first = p
        .first()
        .filter(|p| p.tag == 6)
        .ok_or("the key block does not start with a public key")?;
    let b = first.body;
    if b.first() != Some(&4) {
        return Err("only v4 keys are supported".into());
    }
    // [0] version, [1..5] creation time, [5] algorithm: 1 RSA, 3 RSA sign-only.
    if !matches!(b.get(5), Some(1 | 3)) {
        return Err("only RSA keys are supported".into());
    }
    let (n, at) = mpi(b, 6)?;
    let (e, _) = mpi(b, at)?;
    // v4 fingerprint: SHA-1 over 0x99, the two-byte body length, and the body.
    let mut framed = vec![0x99, (b.len() >> 8) as u8, b.len() as u8];
    framed.extend_from_slice(b);
    let key = BoxedRsaPublicKey::try_new(BoxedUint::from_be_bytes(n), BoxedUint::from_be_bytes(e))
        .map_err(|e| format!("unusable RSA key: {e:?}"))?;
    Ok(RsaKey {
        fingerprint: hex(&sha1(&framed)),
        key,
        modulus_len: n.len(),
    })
}

/// Checks a clearsigned message (RFC 4880 §7) against `key`, and returns the
/// text the signature covers, with `\n` line ends. Only that text may be
/// trusted: anything outside it in the file is not signed.
pub fn verify_clearsigned(message: &str, key: &RsaKey) -> Result<String, String> {
    let lines: Vec<&str> = message
        .split('\n')
        .map(|l| l.strip_suffix('\r').unwrap_or(l))
        .collect();
    let begin = lines
        .iter()
        .position(|l| l.trim() == "-----BEGIN PGP SIGNED MESSAGE-----")
        .ok_or("not a clearsigned message")?;
    let mut i = begin + 1;
    while i < lines.len() && !lines[i].is_empty() {
        if !lines[i].starts_with("Hash: ") {
            return Err(format!("unexpected header line {:?}", lines[i]));
        }
        i += 1;
    }
    let sig_at = lines
        .iter()
        .enumerate()
        .position(|(k, l)| k > i && l.trim() == "-----BEGIN PGP SIGNATURE-----")
        .ok_or("the signature is missing")?;
    // The line break before the signature block belongs to the armor.
    let text_lines: Vec<&str> = lines[i + 1..sig_at]
        .iter()
        .map(|l| l.strip_prefix("- ").unwrap_or(l))
        .collect();
    let canonical = text_lines
        .iter()
        .map(|l| l.trim_end_matches([' ', '\t']))
        .collect::<Vec<_>>()
        .join("\r\n");

    let armor = lines[sig_at..].join("\n");
    let raw = dearmor(&armor, "PGP SIGNATURE")?;
    let sigs: Vec<Packet<'_>> = packets(&raw)?.into_iter().filter(|p| p.tag == 2).collect();
    if sigs.len() != 1 {
        return Err(format!("expected one signature, found {}", sigs.len()));
    }
    let s = sigs[0].body;
    if s.len() < 6 {
        return Err("truncated signature".into());
    }
    if s[0] != 4 {
        return Err("only v4 signatures are supported".into());
    }
    if s[1] != 0x01 {
        return Err("not a text signature".into());
    }
    if s[2] != 1 && s[2] != 3 {
        return Err("not an RSA signature".into());
    }
    let hash = s[3];
    if !matches!(hash, 8..=10) {
        return Err(format!("unsupported hash algorithm {hash}"));
    }
    let hashed_end = 6 + usize::from(u16::from_be_bytes([s[4], s[5]]));
    let ul = s
        .get(hashed_end..hashed_end + 2)
        .ok_or("truncated signature")?;
    let unhashed_end = hashed_end + 2 + usize::from(u16::from_be_bytes([ul[0], ul[1]]));
    if unhashed_end + 2 > s.len() {
        return Err("truncated signature".into());
    }
    let (sig_value, _) = mpi(s, unhashed_end + 2)?;

    // Subpackets: issuer key ID (16), issuer fingerprint (33).
    let mut issuers = Vec::new();
    let mut walk = |from: usize, to: usize| -> Result<(), String> {
        let mut at = from;
        while at < to {
            let mut len = usize::from(s[at]);
            at += 1;
            if (192..255).contains(&len) {
                len = ((len - 192) << 8)
                    + usize::from(*s.get(at).ok_or("truncated subpacket")?)
                    + 192;
                at += 1;
            } else if len == 255 {
                len = be32(s.get(at..at + 4).ok_or("truncated subpacket")?);
                at += 4;
            }
            if len == 0 || at + len > to {
                return Err("bad subpacket".into());
            }
            let ty = s[at] & 0x7f;
            let data = &s[at + 1..at + len];
            if ty == 16 && data.len() == 8 {
                issuers.push(hex(data));
            }
            if ty == 33 && data.len() == 21 && data[0] == 4 {
                issuers.push(hex(&data[1..]));
            }
            at += len;
        }
        Ok(())
    };
    walk(6, hashed_end)?;
    walk(hashed_end + 2, unhashed_end)?;
    if !issuers.is_empty()
        && !issuers
            .iter()
            .all(|id| key.fingerprint.ends_with(id.as_str()))
    {
        return Err("the message was signed by a different key".into());
    }

    // Signed data: the text, the hashed part of the signature packet, then a
    // trailer (RFC 4880 §5.2.4).
    let mut data = canonical.into_bytes();
    data.extend_from_slice(&s[..hashed_end]);
    data.extend_from_slice(&[0x04, 0xff]);
    data.extend_from_slice(&(hashed_end as u32).to_be_bytes());
    // The signature exactly as long as the modulus.
    if sig_value.len() > key.modulus_len {
        return Err("signature longer than the key".into());
    }
    let mut sig = vec![0u8; key.modulus_len - sig_value.len()];
    sig.extend_from_slice(sig_value);
    let ok = match hash {
        8 => key.key.verify_pkcs1v15::<Sha256>(&data, &sig),
        9 => key.key.verify_pkcs1v15::<Sha384>(&data, &sig),
        _ => key.key.verify_pkcs1v15::<Sha512>(&data, &sig),
    };
    ok.map_err(|_| "the signature does not match".to_string())?;
    Ok(text_lines.join("\n"))
}

/// Coinkite's release-signing key (Peter D. Gray), pinned: the same block as
/// `web/src/firmware/coinkite-key.ts`. Cross-check the fingerprint with
/// Coinkite's own publications and a keyserver.
pub const COINKITE_KEY: &str = include_str!("coinkite-key.asc");

#[cfg(test)]
mod tests {
    use super::*;
    use purecrypto::rng::OsRng;
    use purecrypto::rsa::BoxedRsaPrivateKey;

    fn b64(data: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in data.chunks(3) {
            let n = (u32::from(c[0]) << 16)
                | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
                | u32::from(*c.get(2).unwrap_or(&0));
            for k in 0..4 {
                if k <= c.len() {
                    s.push(A[((n >> (18 - 6 * k)) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    fn mpi_of(v: &[u8]) -> Vec<u8> {
        let v = &v[v.iter().position(|&b| b != 0).unwrap_or(v.len())..];
        let bits = v.len() * 8 - v.first().map_or(8, |b| b.leading_zeros() as usize);
        let mut o = (bits as u16).to_be_bytes().to_vec();
        o.extend_from_slice(v);
        o
    }

    fn packet(tag: u8, body: &[u8]) -> Vec<u8> {
        // New format, two-octet length when needed.
        let mut o = vec![0xc0 | tag];
        if body.len() < 192 {
            o.push(body.len() as u8);
        } else {
            let l = body.len() - 192;
            o.push((l >> 8) as u8 + 192);
            o.push(l as u8);
        }
        o.extend_from_slice(body);
        o
    }

    /// A fresh key and a message clearsigned with it, built here by the
    /// RFC 4880 rules, so the verifier is checked end to end.
    fn signed(text: &str) -> (String, String) {
        let sk = BoxedRsaPrivateKey::generate(
            1024,
            BoxedUint::from_be_bytes(&[1, 0, 1]),
            &mut OsRng,
            20,
        );
        let pk = sk.public_key();
        let k = pk.modulus().bit_len().div_ceil(8);
        let mut kb = vec![4, 0, 0, 0, 0, 1];
        kb.extend(mpi_of(&pk.modulus().to_be_bytes(k)));
        kb.extend(mpi_of(&pk.exponent().to_be_bytes(3)));
        let mut framed = vec![0x99, (kb.len() >> 8) as u8, kb.len() as u8];
        framed.extend_from_slice(&kb);
        let fp = sha1(&framed);
        let key = format!(
            "-----BEGIN PGP PUBLIC KEY BLOCK-----\n\n{}\n-----END PGP PUBLIC KEY BLOCK-----\n",
            b64(&packet(6, &kb))
        );
        // Hashed subpackets: issuer fingerprint.
        let mut sub = vec![22, 33, 4];
        sub.extend_from_slice(&fp);
        let mut s = vec![4, 1, 1, 8];
        s.extend_from_slice(&(sub.len() as u16).to_be_bytes());
        s.extend_from_slice(&sub);
        let hashed_end = s.len();
        let canonical = text
            .split('\n')
            .map(|l| l.trim_end())
            .collect::<Vec<_>>()
            .join("\r\n");
        let mut data = canonical.into_bytes();
        data.extend_from_slice(&s);
        data.extend_from_slice(&[4, 0xff]);
        data.extend_from_slice(&(hashed_end as u32).to_be_bytes());
        let sig = sk.sign_pkcs1v15::<Sha256>(&data).unwrap();
        s.extend_from_slice(&[0, 0]); // no unhashed subpackets
        s.extend_from_slice(&[0, 0]); // hash prefix (not checked)
        s.extend(mpi_of(&sig));
        let body: String = text
            .split('\n')
            .map(|l| {
                if l.starts_with('-') {
                    format!("- {l}")
                } else {
                    l.into()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let msg = format!(
            "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n\n{body}\n-----BEGIN PGP SIGNATURE-----\n\n{}\n=abcd\n-----END PGP SIGNATURE-----\n",
            b64(&packet(2, &s))
        );
        (key, msg)
    }

    #[test]
    fn verifies_and_refuses_a_change() {
        let text = "abc123  file.dfu\n-- dashed line\nlast";
        let (key, msg) = signed(text);
        let k = read_public_key(&key).unwrap();
        assert_eq!(verify_clearsigned(&msg, &k).unwrap(), text);
        let bad = msg.replace("abc123", "abc124");
        assert_eq!(
            verify_clearsigned(&bad, &k).unwrap_err(),
            "the signature does not match"
        );
        // Another key is refused by its fingerprint before any RSA.
        let (other, _) = signed("x");
        let o = read_public_key(&other).unwrap();
        assert!(
            verify_clearsigned(&msg, &o)
                .unwrap_err()
                .contains("different key")
        );
    }

    #[test]
    fn the_pinned_key_has_its_fingerprint() {
        let k = read_public_key(COINKITE_KEY).unwrap();
        assert_eq!(
            k.fingerprint,
            wltemu::firmware::sources::COINKITE_KEY_FINGERPRINT
        );
    }
}
