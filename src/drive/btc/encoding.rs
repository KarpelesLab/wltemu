//! The text and wire encodings Bitcoin uses: hex, Base58Check, Bech32 and
//! Bech32m, Base64, and the `CompactSize` integer of the P2P serialisation.

use alloc::string::String;
use alloc::vec::Vec;

use super::{Error, sha256d};

// -- hex ----------------------------------------------------------------------

/// Lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        s.push(char::from(D[usize::from(b >> 4)]));
        s.push(char::from(D[usize::from(b & 15)]));
    }
    s
}

/// Bytes from hex (either case; surrounding whitespace ignored).
pub fn unhex(s: &str) -> Result<Vec<u8>, Error> {
    let s = s.trim().as_bytes();
    if !s.len().is_multiple_of(2) {
        return Err(Error::Malformed("hex of odd length".into()));
    }
    let nib = |c: u8| match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(Error::Malformed(alloc::format!(
            "{:?} is not a hex digit",
            char::from(c)
        ))),
    };
    s.chunks(2)
        .map(|p| Ok(nib(p[0])? << 4 | nib(p[1])?))
        .collect()
}

/// A 32-byte value from hex.
pub fn unhex32(s: &str) -> Result<[u8; 32], Error> {
    unhex(s)?
        .try_into()
        .map_err(|_| Error::Malformed("expected 32 bytes of hex".into()))
}

// -- Base58Check (the Bitcoin alphabet; BIP-13, BIP-32 serialisation) ---------

const B58: &[u8; 58] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";

/// Base58 of `data`, each leading zero byte a leading `1`.
pub fn base58(data: &[u8]) -> String {
    let zeros = data.iter().take_while(|&&b| b == 0).count();
    // Base-58 digits, least significant first.
    let mut digits: Vec<u8> = Vec::with_capacity(data.len() * 138 / 100 + 1);
    for &b in &data[zeros..] {
        let mut carry = u32::from(b);
        for d in digits.iter_mut() {
            carry += u32::from(*d) << 8;
            *d = (carry % 58) as u8;
            carry /= 58;
        }
        while carry > 0 {
            digits.push((carry % 58) as u8);
            carry /= 58;
        }
    }
    let mut s = String::with_capacity(zeros + digits.len());
    s.extend(core::iter::repeat_n('1', zeros));
    s.extend(
        digits
            .iter()
            .rev()
            .map(|&d| char::from(B58[usize::from(d)])),
    );
    s
}

/// Bytes from Base58.
pub fn unbase58(s: &str) -> Result<Vec<u8>, Error> {
    let s = s.trim();
    let ones = s.bytes().take_while(|&c| c == b'1').count();
    let mut bytes: Vec<u8> = Vec::new(); // least significant first
    for c in s.bytes().skip(ones) {
        let v = B58
            .iter()
            .position(|&d| d == c)
            .ok_or_else(|| Error::Malformed(alloc::format!("{:?} is not Base58", char::from(c))))?;
        let mut carry = v as u32;
        for b in bytes.iter_mut() {
            carry += u32::from(*b) * 58;
            *b = carry as u8;
            carry >>= 8;
        }
        while carry > 0 {
            bytes.push(carry as u8);
            carry >>= 8;
        }
    }
    let mut out = alloc::vec![0u8; ones];
    out.extend(bytes.iter().rev());
    Ok(out)
}

/// Base58Check: `data` followed by the first four bytes of its double
/// SHA-256.
pub fn base58check(data: &[u8]) -> String {
    let mut v = data.to_vec();
    v.extend_from_slice(&sha256d(data)[..4]);
    base58(&v)
}

/// The payload of a Base58Check string, its checksum verified.
pub fn unbase58check(s: &str) -> Result<Vec<u8>, Error> {
    let mut v = unbase58(s)?;
    if v.len() < 4 {
        return Err(Error::Malformed("Base58Check string too short".into()));
    }
    let sum = v.split_off(v.len() - 4);
    if sha256d(&v)[..4] != sum[..] {
        return Err(Error::Invalid("Base58Check checksum mismatch".into()));
    }
    Ok(v)
}

// -- Bech32 / Bech32m (BIP-173, BIP-350) ----------------------------------------

const CHARSET: &[u8; 32] = b"qpzry9x8gf2tvdw0s3jn54khce6mua7l";

/// Which checksum constant a Bech32 string uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bech32Variant {
    /// BIP-173: constant 1, for witness version 0.
    Bech32,
    /// BIP-350: constant `0x2bc830a3`, for witness versions 1 to 16.
    Bech32m,
}

impl Bech32Variant {
    fn constant(self) -> u32 {
        match self {
            Bech32Variant::Bech32 => 1,
            Bech32Variant::Bech32m => 0x2bc8_30a3,
        }
    }
}

/// BIP-173's `bech32_polymod`.
fn polymod(values: impl Iterator<Item = u8>) -> u32 {
    const GEN: [u32; 5] = [
        0x3b6a_57b2,
        0x2650_8e6d,
        0x1ea1_19fa,
        0x3d42_33dd,
        0x2a14_62b3,
    ];
    let mut chk = 1u32;
    for v in values {
        let top = chk >> 25;
        chk = (chk & 0x01ff_ffff) << 5 ^ u32::from(v);
        for (i, g) in GEN.iter().enumerate() {
            if (top >> i) & 1 == 1 {
                chk ^= g;
            }
        }
    }
    chk
}

fn hrp_expand(hrp: &str) -> impl Iterator<Item = u8> + '_ {
    hrp.bytes()
        .map(|c| c >> 5)
        .chain(core::iter::once(0))
        .chain(hrp.bytes().map(|c| c & 31))
}

/// Encode 5-bit `data` under `hrp` (lower case) with a checksum.
pub fn bech32_encode(hrp: &str, data: &[u8], variant: Bech32Variant) -> String {
    let pm =
        polymod(hrp_expand(hrp).chain(data.iter().copied()).chain([0u8; 6])) ^ variant.constant();
    let mut s = String::with_capacity(hrp.len() + 1 + data.len() + 6);
    s.push_str(hrp);
    s.push('1');
    for &d in data {
        s.push(char::from(CHARSET[usize::from(d)]));
    }
    for i in 0..6 {
        s.push(char::from(CHARSET[((pm >> (5 * (5 - i))) & 31) as usize]));
    }
    s
}

/// Decode a Bech32 or Bech32m string: its human-readable part (lower case),
/// its 5-bit data without the checksum, and which checksum it carried.
pub fn bech32_decode(s: &str) -> Result<(String, Vec<u8>, Bech32Variant), Error> {
    let bad = |w: &str| Err(Error::Malformed(alloc::format!("bech32: {w}")));
    if s.len() > 90 {
        return bad("longer than 90 characters");
    }
    if s.bytes().any(|c| c.is_ascii_lowercase()) && s.bytes().any(|c| c.is_ascii_uppercase()) {
        return bad("mixed case");
    }
    let s = s.to_ascii_lowercase();
    let Some(sep) = s.rfind('1') else {
        return bad("no separator");
    };
    let (hrp, rest) = (&s[..sep], &s[sep + 1..]);
    if hrp.is_empty() || rest.len() < 6 || hrp.bytes().any(|c| !(33..=126).contains(&c)) {
        return bad("bad human-readable part or too short");
    }
    let mut data = Vec::with_capacity(rest.len());
    for c in rest.bytes() {
        match CHARSET.iter().position(|&d| d == c) {
            Some(v) => data.push(v as u8),
            None => return bad("character outside the charset"),
        }
    }
    let pm = polymod(hrp_expand(hrp).chain(data.iter().copied()));
    let variant = if pm == Bech32Variant::Bech32.constant() {
        Bech32Variant::Bech32
    } else if pm == Bech32Variant::Bech32m.constant() {
        Bech32Variant::Bech32m
    } else {
        return Err(Error::Invalid("bech32 checksum mismatch".into()));
    };
    data.truncate(data.len() - 6);
    Ok((hrp.into(), data, variant))
}

/// BIP-173's `convertbits`: regroup bits `from` wide into groups `to` wide.
pub fn convert_bits(data: &[u8], from: u32, to: u32, pad: bool) -> Result<Vec<u8>, Error> {
    let (mut acc, mut bits) = (0u32, 0u32);
    let maxv = (1u32 << to) - 1;
    let mut out = Vec::with_capacity(data.len() * from as usize / to as usize + 1);
    for &v in data {
        if u32::from(v) >> from != 0 {
            return Err(Error::Malformed("convertbits: value too wide".into()));
        }
        acc = acc << from | u32::from(v);
        bits += from;
        while bits >= to {
            bits -= to;
            out.push(((acc >> bits) & maxv) as u8);
        }
    }
    if pad {
        if bits > 0 {
            out.push(((acc << (to - bits)) & maxv) as u8);
        }
    } else if bits >= from || (acc << (to - bits)) & maxv != 0 {
        return Err(Error::Malformed("convertbits: bad padding".into()));
    }
    Ok(out)
}

/// A segwit address (BIP-173, BIP-350): witness version `version` (0 to 16)
/// and `program`, under `hrp`.
pub fn segwit_encode(hrp: &str, version: u8, program: &[u8]) -> Result<String, Error> {
    if version > 16 || program.len() < 2 || program.len() > 40 {
        return Err(Error::Malformed("bad witness version or program".into()));
    }
    if version == 0 && program.len() != 20 && program.len() != 32 {
        return Err(Error::Malformed("v0 program is 20 or 32 bytes".into()));
    }
    let mut data = alloc::vec![version];
    data.extend(convert_bits(program, 8, 5, true)?);
    let variant = if version == 0 {
        Bech32Variant::Bech32
    } else {
        Bech32Variant::Bech32m
    };
    Ok(bech32_encode(hrp, &data, variant))
}

/// A segwit address's human-readable part, witness version and program,
/// with every rule of BIP-173 and BIP-350 checked (the checksum constant
/// matches the version).
pub fn segwit_decode(addr: &str) -> Result<(String, u8, Vec<u8>), Error> {
    let (hrp, data, variant) = bech32_decode(addr)?;
    let (&version, rest) = data
        .split_first()
        .ok_or_else(|| Error::Malformed("segwit: no witness version".into()))?;
    let program = convert_bits(rest, 5, 8, false)?;
    if version > 16 || program.len() < 2 || program.len() > 40 {
        return Err(Error::Malformed("segwit: bad version or program".into()));
    }
    if version == 0 && program.len() != 20 && program.len() != 32 {
        return Err(Error::Malformed(
            "segwit: v0 program is 20 or 32 bytes".into(),
        ));
    }
    let want = if version == 0 {
        Bech32Variant::Bech32
    } else {
        Bech32Variant::Bech32m
    };
    if variant != want {
        return Err(Error::Invalid(alloc::format!(
            "segwit v{version} address with a {variant:?} checksum (BIP-350)"
        )));
    }
    Ok((hrp, version, program))
}

// -- Base64 (RFC 4648 §4) -----------------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 with padding.
pub fn base64(data: &[u8]) -> String {
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = u32::from(c[0]) << 16
            | u32::from(*c.get(1).unwrap_or(&0)) << 8
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                s.push(char::from(B64[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                s.push('=');
            }
        }
    }
    s
}

/// Bytes from Base64 (padding optional; whitespace ignored).
pub fn unbase64(s: &str) -> Result<Vec<u8>, Error> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    let mut pad = 0;
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace()) {
        if c == b'=' {
            pad += 1;
            continue;
        }
        if pad > 0 {
            return Err(Error::Malformed("base64: data after padding".into()));
        }
        let v = B64
            .iter()
            .position(|&d| d == c)
            .ok_or_else(|| Error::Malformed(alloc::format!("{:?} is not Base64", char::from(c))))?;
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    if bits >= 6 || pad > 2 {
        return Err(Error::Malformed("base64: bad length".into()));
    }
    Ok(out)
}

// -- CompactSize (the P2P protocol's variable-length integer) ------------------

/// Append `n` as a `CompactSize`.
pub fn put_compact(out: &mut Vec<u8>, n: u64) {
    match n {
        0..=0xfc => out.push(n as u8),
        0xfd..=0xffff => {
            out.push(0xfd);
            out.extend_from_slice(&(n as u16).to_le_bytes());
        }
        0x1_0000..=0xffff_ffff => {
            out.push(0xfe);
            out.extend_from_slice(&(n as u32).to_le_bytes());
        }
        _ => {
            out.push(0xff);
            out.extend_from_slice(&n.to_le_bytes());
        }
    }
}

/// Append `data` with its length as a `CompactSize` in front.
pub fn put_bytes(out: &mut Vec<u8>, data: &[u8]) {
    put_compact(out, data.len() as u64);
    out.extend_from_slice(data);
}

/// A cursor over serialised bytes.
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    /// Start at the beginning of `data`.
    pub fn new(data: &'a [u8]) -> Reader<'a> {
        Reader { data, pos: 0 }
    }

    /// Bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }

    /// The next byte, without taking it.
    pub fn peek(&self) -> Option<u8> {
        self.data.get(self.pos).copied()
    }

    /// The next `n` bytes.
    pub fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if self.remaining() < n {
            return Err(Error::Malformed(alloc::format!(
                "truncated: wanted {n} bytes at offset {}, {} left",
                self.pos,
                self.remaining()
            )));
        }
        let s = &self.data[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }

    /// A fixed-size array.
    pub fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        let mut a = [0u8; N];
        a.copy_from_slice(self.take(N)?);
        Ok(a)
    }

    /// One byte.
    pub fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    /// A little-endian `u32`.
    pub fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(self.array()?))
    }

    /// A little-endian `u64`.
    pub fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(self.array()?))
    }

    /// A `CompactSize`, in its shortest form (as consensus requires).
    pub fn compact(&mut self) -> Result<u64, Error> {
        let (n, min) = match self.u8()? {
            0xfd => (u64::from(u16::from_le_bytes(self.array()?)), 0xfd),
            0xfe => (u64::from(self.u32()?), 0x1_0000),
            0xff => (self.u64()?, 0x1_0000_0000),
            b => return Ok(u64::from(b)),
        };
        if n < min {
            return Err(Error::Malformed("non-canonical CompactSize".into()));
        }
        Ok(n)
    }

    /// A `CompactSize`-prefixed byte string.
    pub fn bytes(&mut self) -> Result<&'a [u8], Error> {
        let n = self.compact()?;
        let n = usize::try_from(n)
            .ok()
            .filter(|&n| n <= self.remaining())
            .ok_or_else(|| Error::Malformed("length past the end".into()))?;
        self.take(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base58_round_trip() {
        assert_eq!(base58(&[0, 0, 1]), "112");
        assert_eq!(unbase58("112").unwrap(), [0, 0, 1]);
        // BIP-32 test vector 1, chain m: decodes to 78 bytes plus 4.
        let x = "xpub661MyMwAqRbcFtXgS5sYJABqqG9YLmC4Q1Rdap9gSE8NqtwybGhePY2gZ29ESFjqJoCu1Rupje8YtGqsefD265TMg7usUDFdp6W1EGMcet8";
        let v = unbase58check(x).unwrap();
        assert_eq!(v.len(), 78);
        assert_eq!(base58check(&v), x);
        let mut bad = String::from(x);
        bad.replace_range(10..11, "N");
        assert!(unbase58check(&bad).is_err());
    }

    #[test]
    fn bech32_vectors() {
        // BIP-173 / BIP-350 valid test vectors.
        for s in [
            "A12UEL5L",
            "an83characterlonghumanreadablepartthatcontainsthenumber1andtheexcludedcharactersbio1tt5tgs",
            "?1ezyfcl",
        ] {
            assert_eq!(bech32_decode(s).unwrap().2, Bech32Variant::Bech32, "{s}");
        }
        for s in ["A1LQFN3A", "?1v759aa"] {
            assert_eq!(bech32_decode(s).unwrap().2, Bech32Variant::Bech32m, "{s}");
        }
        // BIP-173: P2WPKH of the generator point.
        let (hrp, v, p) = segwit_decode("BC1QW508D6QEJXTDG4Y5R3ZARVARY0C5XW7KV8F3T4").unwrap();
        assert_eq!((hrp.as_str(), v), ("bc", 0));
        assert_eq!(hex(&p), "751e76e8199196d454941c45d1b3a323f1433bd6");
        assert_eq!(
            segwit_encode("bc", 0, &p).unwrap(),
            "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4"
        );
        // BIP-350's invalid segwit addresses (all but the one whose fault is
        // its network prefix, which `address` checks).
        for s in [
            "bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vqh2y7hd",
            "tb1z0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vqglt7rf",
            "BC1S0XLXVLHEMJA6C4DQV22UAPCTQUPFHLXM9H8Z3K2E72Q4K9HCZ7VQ54WELL",
            "bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kemeawh",
            "tb1q0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vq24jc47",
            "bc1p38j9r5y49hruaue7wxjce0updqjuyyx0kh56v8s25huc6995vvpql3jow4",
            "BC130XLXVLHEMJA6C4DQV22UAPCTQUPFHLXM9H8Z3K2E72Q4K9HCZ7VQ7ZWS8R",
            "bc1pw5dgrnzv",
            "bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7v8n0nx0muaewav253zgeav",
            "BC1QR508D6QEJXTDG4Y5R3ZARVARYV98GJ9P",
            "tb1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vq47Zagq",
            "bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7v07qwwzcrf",
            "tb1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vpggkg4j",
            "bc1gmk9yu",
        ] {
            assert!(segwit_decode(s).is_err(), "{s}");
        }
        // BIP-350 valid v1: the generator point's x.
        let (_, v, p) =
            segwit_decode("bc1p0xlxvlhemja6c4dqv22uapctqupfhlxm9h8z3k2e72q4k9hcz7vqzk5jj0")
                .unwrap();
        assert_eq!(v, 1);
        assert_eq!(
            hex(&p),
            "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798"
        );
    }

    #[test]
    fn base64_and_compact() {
        for (raw, enc) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(raw), enc);
            assert_eq!(unbase64(enc).unwrap(), raw);
        }
        assert!(unbase64("Zm9v!").is_err());
        let mut v = Vec::new();
        for n in [0, 0xfc, 0xfd, 0xffff, 0x1_0000, 0x1_0000_0000] {
            put_compact(&mut v, n);
        }
        let mut r = Reader::new(&v);
        for n in [0, 0xfc, 0xfd, 0xffff, 0x1_0000, 0x1_0000_0000] {
            assert_eq!(r.compact().unwrap(), n);
        }
        assert!(Reader::new(&[0xfd, 1, 0]).compact().is_err());
        assert_eq!(unhex("0aFf").unwrap(), [10, 255]);
        assert!(unhex("0").is_err());
    }
}
