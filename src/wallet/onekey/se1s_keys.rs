//! BIP-39 and BIP-32 (secp256k1) for the Classic 1S SE model
//! ([`super::se1s_app`]): the seed from a mnemonic, and private derivation.
//! Standard algorithms (BIP-39 §"From mnemonic to seed", BIP-32 §"Key
//! derivation"), on purecrypto's primitives.

use purecrypto::ec::secp256k1::{ProjectivePoint, Scalar};
use purecrypto::hash::{HmacSha512, Sha512};

/// An extended private key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub depth: u32,
    /// The index this node was derived with (0 for the master).
    pub child: u32,
    /// The parent's fingerprint (0 for the master).
    pub parent_fp: u32,
    pub chain: [u8; 32],
    pub key: [u8; 32],
}

/// BIP-39: PBKDF2-HMAC-SHA512 of the mnemonic, salted "mnemonic" and the
/// passphrase, 2048 rounds. Both are taken as given (the MCU sends ASCII
/// words; NFKD of ASCII is itself).
pub fn bip39_seed(mnemonic: &[u8], passphrase: &[u8]) -> [u8; 64] {
    let mut salt = b"mnemonic".to_vec();
    salt.extend_from_slice(passphrase);
    let mut out = [0u8; 64];
    purecrypto::kdf::pbkdf2::<Sha512>(mnemonic, &salt, 2048, &mut out);
    out
}

/// The compressed public key of a private key.
/// SLIP-21's master node of a seed: HMAC-SHA512(`Symmetric key seed`,
/// seed), all 64 bytes (the chain code, then the key).
pub fn slip21_master(seed: &[u8]) -> [u8; 64] {
    let i = HmacSha512::mac(b"Symmetric key seed", seed);
    let mut o = [0u8; 64];
    o.copy_from_slice(i.as_ref());
    o
}

pub fn public_key(key: &[u8; 32]) -> [u8; 33] {
    let s = Scalar::from_bytes_be(key).expect("a valid private key");
    ProjectivePoint::mul_generator(&s)
        .to_affine()
        .expect("a nonzero key")
        .to_sec1_compressed()
}

/// HASH160 of the compressed public key's first four bytes.
pub fn fingerprint(key: &[u8; 32]) -> u32 {
    let h = purecrypto::hash::sha256(&public_key(key));
    let r = purecrypto::hash::ripemd160(&h);
    u32::from_be_bytes([r[0], r[1], r[2], r[3]])
}

fn split(i: &[u8]) -> ([u8; 32], [u8; 32]) {
    let mut l = [0u8; 32];
    let mut r = [0u8; 32];
    l.copy_from_slice(&i[..32]);
    r.copy_from_slice(&i[32..64]);
    (l, r)
}

impl Node {
    /// The master node of a BIP-39 seed (`Bitcoin seed`).
    pub fn master(seed: &[u8]) -> Option<Node> {
        let i = HmacSha512::mac(b"Bitcoin seed", seed);
        let (key, chain) = split(i.as_ref());
        Scalar::from_bytes_be(&key).ok()?;
        (key != [0; 32]).then_some(Node {
            depth: 0,
            child: 0,
            parent_fp: 0,
            chain,
            key,
        })
    }

    /// CKDpriv: one step down (`i` ≥ 2^31 hardened).
    pub fn child(&self, i: u32) -> Option<Node> {
        let mut h = HmacSha512::new(&self.chain);
        if i & 0x8000_0000 != 0 {
            h.update(&[0]);
            h.update(&self.key);
        } else {
            h.update(&public_key(&self.key));
        }
        h.update(&i.to_be_bytes());
        let (il, chain) = split(h.finalize().as_ref());
        let t = Scalar::from_bytes_be(&il).ok()?;
        let k = t.add(&Scalar::from_bytes_be(&self.key).ok()?).to_bytes_be();
        (k != [0; 32]).then_some(Node {
            depth: self.depth + 1,
            child: i,
            parent_fp: fingerprint(&self.key),
            chain,
            key: k,
        })
    }

    /// Down a path.
    pub fn derive(&self, path: &[u32]) -> Option<Node> {
        path.iter().try_fold(self.clone(), |n, &i| n.child(i))
    }

    pub fn public_key(&self) -> [u8; 33] {
        public_key(&self.key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> alloc::vec::Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn bip32_test_vector_1() {
        // BIP-32, test vector 1: m/0H/1.
        let m = Node::master(&hex("000102030405060708090a0b0c0d0e0f")).unwrap();
        let n = m.derive(&[0x8000_0000, 1]).unwrap();
        assert_eq!(
            n.public_key().to_vec(),
            hex("03501e454bf00751f24b1b489aa925215d66af2234e3891c3b21a52bedb3cd711c")
        );
        assert_eq!(
            n.key.to_vec(),
            hex("3c6cb8d0f6a264c91ea8b5030fadaa8e538b020f0a387421a12de9319dc93368")
        );
    }

    /// SLIP-21's test vector: the seed of "all all all ... all" (12
    /// words, no passphrase), whose master node's key is `dbf12b44...`.
    #[test]
    fn slip21_test_vector() {
        let seed = hex(
            "c76c4ac4f4e4a00d6b274d5c39c700bb4a7ddc04fbc6f78e85ca75007b5b495f74a9043eeb77bdd53aa6fc3a0e31462270316fa04b8c19114c8798706cd02ac8",
        );
        let n = slip21_master(&seed);
        assert_eq!(
            n[32..].to_vec(),
            hex("dbf12b44133eaab506a740f6565cc117228cbf1dd70635cfa8ddfdc9af734756")
        );
    }

    #[test]
    fn bip39_test_vector() {
        // BIP-39's first vector (passphrase "TREZOR").
        let s = bip39_seed(
            b"abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
            b"TREZOR",
        );
        assert_eq!(
            s.to_vec(),
            hex(
                "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e53495531f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04"
            )
        );
    }
}
