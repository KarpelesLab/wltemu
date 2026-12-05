//! BIP-32 hierarchical deterministic keys: the master key from a seed,
//! private and public child derivation, paths, and the 78-byte
//! serialisation in Base58Check (`xpub`, and the `ypub`/`zpub` versions of
//! BIP-49 and BIP-84).
//!
//! <https://github.com/bitcoin/bips/blob/master/bip-0032.mediawiki>

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use purecrypto::ec::secp256k1::{AffinePoint, ProjectivePoint, Scalar};
use purecrypto::hash::{Hmac, Sha512};

use super::encoding::{base58check, unbase58check};
use super::{Error, Network, hash160, pubkey_of};

/// The flag of a hardened child index.
pub const HARDENED: u32 = 0x8000_0000;

/// A derivation path: child indices from the master key down.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct DerivationPath(pub Vec<u32>);

impl DerivationPath {
    /// Parse `m/84h/0h/0h/0/0`: `m` (optional), then indices separated by
    /// `/`, each hardened by a trailing `h`, `H` or `'`.
    pub fn parse(s: &str) -> Result<DerivationPath, Error> {
        let s = s.trim();
        let rest = match s {
            "m" | "M" | "" => return Ok(DerivationPath(Vec::new())),
            _ => s
                .strip_prefix("m/")
                .or_else(|| s.strip_prefix("M/"))
                .unwrap_or(s),
        };
        let mut v = Vec::new();
        for c in rest.split('/') {
            let (num, hard) = match c.strip_suffix(['h', 'H', '\'']) {
                Some(n) => (n, true),
                None => (c, false),
            };
            let n: u32 = num
                .parse()
                .ok()
                .filter(|&n| n < HARDENED)
                .ok_or_else(|| Error::Malformed(alloc::format!("bad path component {c:?}")))?;
            v.push(if hard { n | HARDENED } else { n });
        }
        Ok(DerivationPath(v))
    }

    /// The BIP-43 purpose (the first index, unhardened), if it is hardened as
    /// BIP-43 asks.
    pub fn purpose(&self) -> Option<u32> {
        self.0
            .first()
            .filter(|&&i| i & HARDENED != 0)
            .map(|i| i & !HARDENED)
    }

    /// The BIP-44 coin type (the second index, unhardened), if hardened.
    pub fn coin_type(&self) -> Option<u32> {
        self.0
            .get(1)
            .filter(|&&i| i & HARDENED != 0)
            .map(|i| i & !HARDENED)
    }
}

impl fmt::Display for DerivationPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("m")?;
        for &i in &self.0 {
            if i & HARDENED != 0 {
                write!(f, "/{}h", i & !HARDENED)?;
            } else {
                write!(f, "/{i}")?;
            }
        }
        Ok(())
    }
}

/// The four version bytes of a serialised extended key. BIP-32 defines
/// `xpub`/`xprv` and `tpub`/`tprv`; BIP-49 adds `ypub`/`upub` (P2SH-P2WPKH)
/// and BIP-84 `zpub`/`vpub` (P2WPKH), with their private twins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Version {
    /// `xpub`, mainnet (BIP-32).
    Xpub,
    /// `xprv`, mainnet (BIP-32).
    Xprv,
    /// `tpub`, testnet and regtest (BIP-32).
    Tpub,
    /// `tprv`, testnet and regtest (BIP-32).
    Tprv,
    /// `ypub`, mainnet P2SH-P2WPKH (BIP-49).
    Ypub,
    /// `yprv` (BIP-49).
    Yprv,
    /// `upub`, testnet P2SH-P2WPKH (BIP-49).
    Upub,
    /// `uprv` (BIP-49).
    Uprv,
    /// `zpub`, mainnet P2WPKH (BIP-84).
    Zpub,
    /// `zprv` (BIP-84).
    Zprv,
    /// `vpub`, testnet P2WPKH (BIP-84).
    Vpub,
    /// `vprv` (BIP-84).
    Vprv,
}

const VERSIONS: [(Version, u32); 12] = [
    (Version::Xpub, 0x0488_b21e),
    (Version::Xprv, 0x0488_ade4),
    (Version::Tpub, 0x0435_87cf),
    (Version::Tprv, 0x0435_8394),
    (Version::Ypub, 0x049d_7cb2),
    (Version::Yprv, 0x049d_7878),
    (Version::Upub, 0x044a_5262),
    (Version::Uprv, 0x044a_4e28),
    (Version::Zpub, 0x04b2_4746),
    (Version::Zprv, 0x04b2_430c),
    (Version::Vpub, 0x045f_1cf6),
    (Version::Vprv, 0x045f_18bc),
];

impl Version {
    /// The four bytes, as a big-endian number.
    pub fn bytes(self) -> u32 {
        VERSIONS.iter().find(|(v, _)| *v == self).map_or(0, |e| e.1)
    }

    /// The version these bytes name.
    pub fn from_bytes(b: u32) -> Option<Version> {
        VERSIONS.iter().find(|(_, n)| *n == b).map(|e| e.0)
    }

    /// Whether it is a private key's version.
    pub fn is_private(self) -> bool {
        matches!(
            self,
            Version::Xprv
                | Version::Tprv
                | Version::Yprv
                | Version::Uprv
                | Version::Zprv
                | Version::Vprv
        )
    }

    /// Whether it is a mainnet version.
    pub fn is_mainnet(self) -> bool {
        matches!(
            self,
            Version::Xpub
                | Version::Xprv
                | Version::Ypub
                | Version::Yprv
                | Version::Zpub
                | Version::Zprv
        )
    }

    /// The public version for this network and BIP-43 purpose: 49 gives
    /// `ypub`/`upub`, 84 `zpub`/`vpub`, anything else `xpub`/`tpub` (BIP-86
    /// and BIP-44 keep the BIP-32 versions).
    pub fn public_for(network: Network, purpose: Option<u32>) -> Version {
        let main = network == Network::Main;
        match (purpose, main) {
            (Some(49), true) => Version::Ypub,
            (Some(49), false) => Version::Upub,
            (Some(84), true) => Version::Zpub,
            (Some(84), false) => Version::Vpub,
            (_, true) => Version::Xpub,
            (_, false) => Version::Tpub,
        }
    }

    /// The private twin of a public version, and the other way round.
    pub fn twin(self) -> Version {
        let i = VERSIONS.iter().position(|(v, _)| *v == self).unwrap_or(0);
        VERSIONS[i ^ 1].0
    }
}

/// The key inside an extended key.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Key {
    /// A private key (a scalar in `[1, n)`).
    Private([u8; 32]),
    /// A compressed public key.
    Public([u8; 33]),
}

impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Key::Private(_) => f.write_str("Private(..)"),
            Key::Public(p) => write!(f, "Public({})", super::encoding::hex(p)),
        }
    }
}

/// An extended key (BIP-32 §"Extended keys").
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ExtendedKey {
    /// Depth below the master key (0 for the master).
    pub depth: u8,
    /// The first four bytes of the parent's [identifier](Self::identifier).
    pub parent_fingerprint: [u8; 4],
    /// The index this key is its parent's child at.
    pub child_number: u32,
    /// The chain code.
    pub chain_code: [u8; 32],
    /// The key.
    pub key: Key,
}

fn hmac512(key: &[u8], parts: &[&[u8]]) -> [u8; 64] {
    let mut h = Hmac::<Sha512>::new(key);
    for p in parts {
        h.update(p);
    }
    h.finalize()
}

fn split(i: &[u8; 64]) -> ([u8; 32], [u8; 32]) {
    let mut l = [0u8; 32];
    let mut r = [0u8; 32];
    l.copy_from_slice(&i[..32]);
    r.copy_from_slice(&i[32..]);
    (l, r)
}

impl ExtendedKey {
    /// The master key of a seed (16 to 64 bytes): `HMAC-SHA512("Bitcoin
    /// seed", seed)`, the left half the key, the right the chain code.
    pub fn master(seed: &[u8]) -> Result<ExtendedKey, Error> {
        if !(16..=64).contains(&seed.len()) {
            return Err(Error::Invalid("a BIP-32 seed is 16 to 64 bytes".into()));
        }
        let (il, ir) = split(&hmac512(b"Bitcoin seed", &[seed]));
        let k = Scalar::from_bytes_be(&il)
            .ok()
            .filter(|k| !bool::from(k.is_zero()))
            .ok_or_else(|| Error::Invalid("seed gives an invalid master key".into()))?;
        Ok(ExtendedKey {
            depth: 0,
            parent_fingerprint: [0; 4],
            child_number: 0,
            chain_code: ir,
            key: Key::Private(k.to_bytes_be()),
        })
    }

    /// The compressed public key.
    pub fn public_key(&self) -> [u8; 33] {
        match &self.key {
            Key::Private(k) => pubkey_of(k).unwrap_or([0; 33]),
            Key::Public(p) => *p,
        }
    }

    /// The private key, if this is a private extended key.
    pub fn private_key(&self) -> Option<[u8; 32]> {
        match &self.key {
            Key::Private(k) => Some(*k),
            Key::Public(_) => None,
        }
    }

    /// HASH160 of the public key: the key's identifier.
    pub fn identifier(&self) -> [u8; 20] {
        hash160(&self.public_key())
    }

    /// The first four bytes of the identifier.
    pub fn fingerprint(&self) -> [u8; 4] {
        let id = self.identifier();
        [id[0], id[1], id[2], id[3]]
    }

    /// The public extended key of this one ("neutering", `N()`).
    pub fn public(&self) -> ExtendedKey {
        ExtendedKey {
            key: Key::Public(self.public_key()),
            ..self.clone()
        }
    }

    /// Child `index` (≥ [`HARDENED`] for a hardened child): `CKDpriv` for a
    /// private key, `CKDpub` for a public one (which cannot derive a
    /// hardened child).
    pub fn child(&self, index: u32) -> Result<ExtendedKey, Error> {
        let pubkey = self.public_key();
        let i = match &self.key {
            Key::Private(k) if index & HARDENED != 0 => {
                hmac512(&self.chain_code, &[&[0], k, &index.to_be_bytes()])
            }
            _ if index & HARDENED != 0 => {
                return Err(Error::Invalid(
                    "a public key cannot derive a hardened child".into(),
                ));
            }
            _ => hmac512(&self.chain_code, &[&pubkey, &index.to_be_bytes()]),
        };
        let (il, ir) = split(&i);
        // IL ≥ n or a zero / infinite result: BIP-32 says go on with the next
        // index; the chance is below 2^-127, so it is reported instead.
        let invalid = || Error::Invalid(alloc::format!("child {index} is invalid; use the next"));
        let t = Scalar::from_bytes_be(&il).map_err(|_| invalid())?;
        let key = match &self.key {
            Key::Private(k) => {
                let k = Scalar::from_bytes_be(k).map_err(|_| invalid())?;
                let c = t.add(&k);
                if bool::from(c.is_zero()) {
                    return Err(invalid());
                }
                Key::Private(c.to_bytes_be())
            }
            Key::Public(p) => {
                let p = AffinePoint::from_sec1(p).map_err(|_| invalid())?;
                let c = ProjectivePoint::mul_generator(&t)
                    .add(&p.to_projective())
                    .to_affine()
                    .ok_or_else(invalid)?;
                Key::Public(c.to_sec1_compressed())
            }
        };
        Ok(ExtendedKey {
            depth: self.depth.wrapping_add(1),
            parent_fingerprint: self.fingerprint(),
            child_number: index,
            chain_code: ir,
            key,
        })
    }

    /// The key at `path` below this one.
    pub fn derive(&self, path: &DerivationPath) -> Result<ExtendedKey, Error> {
        let mut k = self.clone();
        for &i in &path.0 {
            k = k.child(i)?;
        }
        Ok(k)
    }

    /// [`ExtendedKey::derive`] with the path as text (`m/84h/0h/0h/0/0`).
    pub fn derive_str(&self, path: &str) -> Result<ExtendedKey, Error> {
        self.derive(&DerivationPath::parse(path)?)
    }

    /// The 78-byte serialisation under `version`.
    pub fn serialize(&self, version: Version) -> Result<[u8; 78], Error> {
        let private = matches!(self.key, Key::Private(_));
        if version.is_private() && !private {
            return Err(Error::Invalid(
                "a public key under a private version".into(),
            ));
        }
        let mut b = [0u8; 78];
        b[..4].copy_from_slice(&version.bytes().to_be_bytes());
        b[4] = self.depth;
        b[5..9].copy_from_slice(&self.parent_fingerprint);
        b[9..13].copy_from_slice(&self.child_number.to_be_bytes());
        b[13..45].copy_from_slice(&self.chain_code);
        if version.is_private() {
            if let Key::Private(k) = &self.key {
                b[46..].copy_from_slice(k);
            }
        } else {
            b[45..].copy_from_slice(&self.public_key());
        }
        Ok(b)
    }

    /// Base58Check of [`ExtendedKey::serialize`]: `xpub…`, `zprv…`. A private
    /// key under a public version is neutered first.
    pub fn to_base58(&self, version: Version) -> Result<String, Error> {
        Ok(base58check(&self.serialize(version)?))
    }

    /// Parse a serialised extended key, with the checks of BIP-32's test
    /// vector 5: a known version, the key matching it, a valid point or
    /// scalar, and a master key's zero fingerprint and index.
    pub fn from_base58(s: &str) -> Result<(ExtendedKey, Version), Error> {
        let b = unbase58check(s)?;
        if b.len() != 78 {
            return Err(Error::Malformed("an extended key is 78 bytes".into()));
        }
        let v = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        let version = Version::from_bytes(v)
            .ok_or_else(|| Error::Invalid(alloc::format!("unknown version {v:08x}")))?;
        let mut chain_code = [0u8; 32];
        chain_code.copy_from_slice(&b[13..45]);
        let key = if version.is_private() {
            if b[45] != 0 {
                return Err(Error::Invalid("private version with a public key".into()));
            }
            let mut k = [0u8; 32];
            k.copy_from_slice(&b[46..]);
            if Scalar::from_bytes_be(&k)
                .map(|s| bool::from(s.is_zero()))
                .unwrap_or(true)
            {
                return Err(Error::Invalid("private key out of range".into()));
            }
            Key::Private(k)
        } else {
            let mut p = [0u8; 33];
            p.copy_from_slice(&b[45..]);
            if !matches!(p[0], 2 | 3) || AffinePoint::from_sec1(&p).is_err() {
                return Err(Error::Invalid("public key is not a valid point".into()));
            }
            Key::Public(p)
        };
        let parent_fingerprint = [b[5], b[6], b[7], b[8]];
        let child_number = u32::from_be_bytes([b[9], b[10], b[11], b[12]]);
        if b[4] == 0 && (parent_fingerprint != [0; 4] || child_number != 0) {
            return Err(Error::Invalid(
                "depth 0 with a parent fingerprint or index".into(),
            ));
        }
        Ok((
            ExtendedKey {
                depth: b[4],
                parent_fingerprint,
                child_number,
                chain_code,
                key,
            },
            version,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::btc::bip39::mnemonic_to_seed;
    use crate::drive::btc::encoding::unhex;

    /// BIP-32 test vectors 1 to 4: seed, then (path, xpub, xprv).
    fn check(seed: &str, chain: &[(&str, &str, &str)]) {
        let m = ExtendedKey::master(&unhex(seed).unwrap()).unwrap();
        for (path, xpub, xprv) in chain {
            let k = m.derive_str(path).unwrap();
            assert_eq!(k.to_base58(Version::Xpub).unwrap(), *xpub, "{path}");
            assert_eq!(k.to_base58(Version::Xprv).unwrap(), *xprv, "{path}");
            let (p, v) = ExtendedKey::from_base58(xpub).unwrap();
            assert_eq!((p.clone(), v), (k.public(), Version::Xpub));
            assert_eq!(ExtendedKey::from_base58(xprv).unwrap().0, k);
            // Public derivation of the last step agrees, when it is not hardened.
            let dp = DerivationPath::parse(path).unwrap();
            if let Some((&last, head)) = dp.0.split_last()
                && last & HARDENED == 0
            {
                let parent = m.derive(&DerivationPath(head.to_vec())).unwrap();
                assert_eq!(parent.public().child(last).unwrap(), k.public());
            }
        }
    }

    #[test]
    fn vector_1() {
        check(
            "000102030405060708090a0b0c0d0e0f",
            &[
                (
                    "m",
                    "xpub661MyMwAqRbcFtXgS5sYJABqqG9YLmC4Q1Rdap9gSE8NqtwybGhePY2gZ29ESFjqJoCu1Rupje8YtGqsefD265TMg7usUDFdp6W1EGMcet8",
                    "xprv9s21ZrQH143K3QTDL4LXw2F7HEK3wJUD2nW2nRk4stbPy6cq3jPPqjiChkVvvNKmPGJxWUtg6LnF5kejMRNNU3TGtRBeJgk33yuGBxrMPHi",
                ),
                (
                    "m/0h",
                    "xpub68Gmy5EdvgibQVfPdqkBBCHxA5htiqg55crXYuXoQRKfDBFA1WEjWgP6LHhwBZeNK1VTsfTFUHCdrfp1bgwQ9xv5ski8PX9rL2dZXvgGDnw",
                    "xprv9uHRZZhk6KAJC1avXpDAp4MDc3sQKNxDiPvvkX8Br5ngLNv1TxvUxt4cV1rGL5hj6KCesnDYUhd7oWgT11eZG7XnxHrnYeSvkzY7d2bhkJ7",
                ),
                (
                    "m/0h/1",
                    "xpub6ASuArnXKPbfEwhqN6e3mwBcDTgzisQN1wXN9BJcM47sSikHjJf3UFHKkNAWbWMiGj7Wf5uMash7SyYq527Hqck2AxYysAA7xmALppuCkwQ",
                    "xprv9wTYmMFdV23N2TdNG573QoEsfRrWKQgWeibmLntzniatZvR9BmLnvSxqu53Kw1UmYPxLgboyZQaXwTCg8MSY3H2EU4pWcQDnRnrVA1xe8fs",
                ),
                (
                    "m/0h/1/2h",
                    "xpub6D4BDPcP2GT577Vvch3R8wDkScZWzQzMMUm3PWbmWvVJrZwQY4VUNgqFJPMM3No2dFDFGTsxxpG5uJh7n7epu4trkrX7x7DogT5Uv6fcLW5",
                    "xprv9z4pot5VBttmtdRTWfWQmoH1taj2axGVzFqSb8C9xaxKymcFzXBDptWmT7FwuEzG3ryjH4ktypQSAewRiNMjANTtpgP4mLTj34bhnZX7UiM",
                ),
                (
                    "m/0h/1/2h/2",
                    "xpub6FHa3pjLCk84BayeJxFW2SP4XRrFd1JYnxeLeU8EqN3vDfZmbqBqaGJAyiLjTAwm6ZLRQUMv1ZACTj37sR62cfN7fe5JnJ7dh8zL4fiyLHV",
                    "xprvA2JDeKCSNNZky6uBCviVfJSKyQ1mDYahRjijr5idH2WwLsEd4Hsb2Tyh8RfQMuPh7f7RtyzTtdrbdqqsunu5Mm3wDvUAKRHSC34sJ7in334",
                ),
                (
                    "m/0h/1/2h/2/1000000000",
                    "xpub6H1LXWLaKsWFhvm6RVpEL9P4KfRZSW7abD2ttkWP3SSQvnyA8FSVqNTEcYFgJS2UaFcxupHiYkro49S8yGasTvXEYBVPamhGW6cFJodrTHy",
                    "xprvA41z7zogVVwxVSgdKUHDy1SKmdb533PjDz7J6N6mV6uS3ze1ai8FHa8kmHScGpWmj4WggLyQjgPie1rFSruoUihUZREPSL39UNdE3BBDu76",
                ),
            ],
        );
    }

    #[test]
    fn vector_2() {
        check(
            "fffcf9f6f3f0edeae7e4e1dedbd8d5d2cfccc9c6c3c0bdbab7b4b1aeaba8a5a29f9c999693908d8a8784817e7b7875726f6c696663605d5a5754514e4b484542",
            &[
                (
                    "m",
                    "xpub661MyMwAqRbcFW31YEwpkMuc5THy2PSt5bDMsktWQcFF8syAmRUapSCGu8ED9W6oDMSgv6Zz8idoc4a6mr8BDzTJY47LJhkJ8UB7WEGuduB",
                    "xprv9s21ZrQH143K31xYSDQpPDxsXRTUcvj2iNHm5NUtrGiGG5e2DtALGdso3pGz6ssrdK4PFmM8NSpSBHNqPqm55Qn3LqFtT2emdEXVYsCzC2U",
                ),
                (
                    "m/0",
                    "xpub69H7F5d8KSRgmmdJg2KhpAK8SR3DjMwAdkxj3ZuxV27CprR9LgpeyGmXUbC6wb7ERfvrnKZjXoUmmDznezpbZb7ap6r1D3tgFxHmwMkQTPH",
                    "xprv9vHkqa6EV4sPZHYqZznhT2NPtPCjKuDKGY38FBWLvgaDx45zo9WQRUT3dKYnjwih2yJD9mkrocEZXo1ex8G81dwSM1fwqWpWkeS3v86pgKt",
                ),
                (
                    "m/0/2147483647h",
                    "xpub6ASAVgeehLbnwdqV6UKMHVzgqAG8Gr6riv3Fxxpj8ksbH9ebxaEyBLZ85ySDhKiLDBrQSARLq1uNRts8RuJiHjaDMBU4Zn9h8LZNnBC5y4a",
                    "xprv9wSp6B7kry3Vj9m1zSnLvN3xH8RdsPP1Mh7fAaR7aRLcQMKTR2vidYEeEg2mUCTAwCd6vnxVrcjfy2kRgVsFawNzmjuHc2YmYRmagcEPdU9",
                ),
                (
                    "m/0/2147483647h/1",
                    "xpub6DF8uhdarytz3FWdA8TvFSvvAh8dP3283MY7p2V4SeE2wyWmG5mg5EwVvmdMVCQcoNJxGoWaU9DCWh89LojfZ537wTfunKau47EL2dhHKon",
                    "xprv9zFnWC6h2cLgpmSA46vutJzBcfJ8yaJGg8cX1e5StJh45BBciYTRXSd25UEPVuesF9yog62tGAQtHjXajPPdbRCHuWS6T8XA2ECKADdw4Ef",
                ),
                (
                    "m/0/2147483647h/1/2147483646h",
                    "xpub6ERApfZwUNrhLCkDtcHTcxd75RbzS1ed54G1LkBUHQVHQKqhMkhgbmJbZRkrgZw4koxb5JaHWkY4ALHY2grBGRjaDMzQLcgJvLJuZZvRcEL",
                    "xprvA1RpRA33e1JQ7ifknakTFpgNXPmW2YvmhqLQYMmrj4xJXXWYpDPS3xz7iAxn8L39njGVyuoseXzU6rcxFLJ8HFsTjSyQbLYnMpCqE2VbFWc",
                ),
                (
                    "m/0/2147483647h/1/2147483646h/2",
                    "xpub6FnCn6nSzZAw5Tw7cgR9bi15UV96gLZhjDstkXXxvCLsUXBGXPdSnLFbdpq8p9HmGsApME5hQTZ3emM2rnY5agb9rXpVGyy3bdW6EEgAtqt",
                    "xprvA2nrNbFZABcdryreWet9Ea4LvTJcGsqrMzxHx98MMrotbir7yrKCEXw7nadnHM8Dq38EGfSh6dqA9QWTyefMLEcBYJUuekgW4BYPJcr9E7j",
                ),
            ],
        );
    }

    #[test]
    fn vectors_3_and_4_keep_leading_zeros() {
        check(
            "4b381541583be4423346c643850da4b320e46a87ae3d2a4e6da11eba819cd4acba45d239319ac14f863b8d5ab5a0d0c64d2e8a1e7d1457df2e5a3c51c73235be",
            &[
                (
                    "m",
                    "xpub661MyMwAqRbcEZVB4dScxMAdx6d4nFc9nvyvH3v4gJL378CSRZiYmhRoP7mBy6gSPSCYk6SzXPTf3ND1cZAceL7SfJ1Z3GC8vBgp2epUt13",
                    "xprv9s21ZrQH143K25QhxbucbDDuQ4naNntJRi4KUfWT7xo4EKsHt2QJDu7KXp1A3u7Bi1j8ph3EGsZ9Xvz9dGuVrtHHs7pXeTzjuxBrCmmhgC6",
                ),
                (
                    "m/0h",
                    "xpub68NZiKmJWnxxS6aaHmn81bvJeTESw724CRDs6HbuccFQN9Ku14VQrADWgqbhhTHBaohPX4CjNLf9fq9MYo6oDaPPLPxSb7gwQN3ih19Zm4Y",
                    "xprv9uPDJpEQgRQfDcW7BkF7eTya6RPxXeJCqCJGHuCJ4GiRVLzkTXBAJMu2qaMWPrS7AANYqdq6vcBcBUdJCVVFceUvJFjaPdGZ2y9WACViL4L",
                ),
            ],
        );
        check(
            "3ddd5602285899a946114506157c7997e5444528f3003f6134712147db19b678",
            &[
                (
                    "m",
                    "xpub661MyMwAqRbcGczjuMoRm6dXaLDEhW1u34gKenbeYqAix21mdUKJyuyu5F1rzYGVxyL6tmgBUAEPrEz92mBXjByMRiJdba9wpnN37RLLAXa",
                    "xprv9s21ZrQH143K48vGoLGRPxgo2JNkJ3J3fqkirQC2zVdk5Dgd5w14S7fRDyHH4dWNHUgkvsvNDCkvAwcSHNAQwhwgNMgZhLtQC63zxwhQmRv",
                ),
                (
                    "m/0h",
                    "xpub69AUMk3qDBi3uW1sXgjCmVjJ2G6WQoYSnNHyzkmdCHEhSZ4tBok37xfFEqHd2AddP56Tqp4o56AePAgCjYdvpW2PU2jbUPFKsav5ut6Ch1m",
                    "xprv9vB7xEWwNp9kh1wQRfCCQMnZUEG21LpbR9NPCNN1dwhiZkjjeGRnaALmPXCX7SgjFTiCTT6bXes17boXtjq3xLpcDjzEuGLQBM5ohqkao9G",
                ),
                (
                    "m/0h/1h",
                    "xpub6BJA1jSqiukeaesWfxe6sNK9CCGaujFFSJLomWHprUL9DePQ4JDkM5d88n49sMGJxrhpjazuXYWdMf17C9T5XnxkopaeS7jGk1GyyVziaMt",
                    "xprv9xJocDuwtYCMNAo3Zw76WENQeAS6WGXQ55RCy7tDJ8oALr4FWkuVoHJeHVAcAqiZLE7Je3vZJHxspZdFHfnBEjHqU5hG1Jaj32dVoS6XLT1",
                ),
            ],
        );
    }

    #[test]
    fn vector_5_is_refused() {
        for s in [
            "xpub661MyMwAqRbcEYS8w7XLSVeEsBXy79zSzH1J8vCdxAZningWLdN3zgtU6LBpB85b3D2yc8sfvZU521AAwdZafEz7mnzBBsz4wKY5fTtTQBm",
            "xprv9s21ZrQH143K24Mfq5zL5MhWK9hUhhGbd45hLXo2Pq2oqzMMo63oStZzFGTQQD3dC4H2D5GBj7vWvSQaaBv5cxi9gafk7NF3pnBju6dwKvH",
            "xpub661MyMwAqRbcEYS8w7XLSVeEsBXy79zSzH1J8vCdxAZningWLdN3zgtU6Txnt3siSujt9RCVYsx4qHZGc62TG4McvMGcAUjeuwZdduYEvFn",
        ] {
            assert!(ExtendedKey::from_base58(s).is_err(), "{s}");
        }
    }

    #[test]
    fn bip39_vector_xprv_and_bip84_account() {
        let words = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        // BIP-39 vectors.json: the master xprv with passphrase "TREZOR".
        let m = ExtendedKey::master(&mnemonic_to_seed(words, "TREZOR").unwrap()).unwrap();
        assert_eq!(
            m.to_base58(Version::Xprv).unwrap(),
            "xprv9s21ZrQH143K3h3fDYiay8mocZ3afhfULfb5GX8kCBdno77K4HiA15Tg23wpbeF1pLfs1c5SPmYHrEpTuuRhxMwvKDwqdKiGJS9XFKzUsAF"
        );
        // BIP-84 test vectors (no passphrase).
        let m = ExtendedKey::master(&mnemonic_to_seed(words, "").unwrap()).unwrap();
        assert_eq!(
            m.to_base58(Version::Zprv).unwrap(),
            "zprvAWgYBBk7JR8Gjrh4UJQ2uJdG1r3WNRRfURiABBE3RvMXYSrRJL62XuezvGdPvG6GFBZduosCc1YP5wixPox7zhZLfiUm8aunE96BBa4Kei5"
        );
        let acct = m.derive_str("m/84'/0'/0'").unwrap();
        assert_eq!(
            acct.to_base58(Version::Zpub).unwrap(),
            "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs"
        );
        // BIP-49 test vectors: testnet account.
        let acct = m.derive_str("m/49h/1h/0h").unwrap();
        assert_eq!(
            acct.to_base58(Version::Upub).unwrap(),
            "upub5EFU65HtV5TeiSHmZZm7FUffBGy8UKeqp7vw43jYbvZPpoVsgU93oac7Wk3u6moKegAEWtGNF8DehrnHtv21XXEMYRUocHqguyjknFHYfgY"
        );
        // BIP-86 test vectors.
        let k = m.derive_str("m/86h/0h/0h").unwrap();
        assert_eq!(
            k.to_base58(Version::Xpub).unwrap(),
            "xpub6BgBgsespWvERF3LHQu6CnqdvfEvtMcQjYrcRzx53QJjSxarj2afYWcLteoGVky7D3UKDP9QyrLprQ3VCECoY49yfdDEHGCtMMj92pReUsQ"
        );
    }

    #[test]
    fn paths() {
        let p = DerivationPath::parse("m/84h/0'/0H/0/1").unwrap();
        assert_eq!(p.0, [84 | HARDENED, HARDENED, HARDENED, 0, 1]);
        assert_eq!(alloc::format!("{p}"), "m/84h/0h/0h/0/1");
        assert_eq!((p.purpose(), p.coin_type()), (Some(84), Some(0)));
        assert_eq!(DerivationPath::parse("m").unwrap().0, []);
        assert!(DerivationPath::parse("m/x").is_err());
        assert!(DerivationPath::parse("m/2147483648").is_err());
        assert_eq!(Version::Zpub.twin(), Version::Zprv);
        assert_eq!(Version::Tprv.twin(), Version::Tpub);
        let m = ExtendedKey::master(&[1; 32]).unwrap().public();
        assert!(m.child(HARDENED).is_err());
        assert!(m.to_base58(Version::Xprv).is_err());
    }
}
