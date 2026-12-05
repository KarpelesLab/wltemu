//! Signed messages: Bitcoin Core's `signmessage` / `verifymessage` format
//! and its BIP-137 extension to segwit addresses.
//!
//! - The digest: double SHA-256 of `CompactSize(24) ‖ "Bitcoin Signed
//!   Message:\n" ‖ CompactSize(len) ‖ message` (Bitcoin Core's
//!   `MessageHash`; the 24 is the length byte `\x18`).
//! - The signature: 65 bytes, `header ‖ r ‖ s`, usually in Base64. BIP-137
//!   headers: 27–30 P2PKH with an uncompressed key, 31–34 P2PKH compressed,
//!   35–38 P2SH-P2WPKH, 39–42 P2WPKH; `(header − 27) & 3` is the recovery id.
//! - Verification recovers the public key (SEC 1 v2 §4.1.6, purecrypto's
//!   `recover_prehash`), checks the ECDSA signature with it (SEC 1 §4.1.4),
//!   and compares the address it gives with the claimed one. As Electrum and
//!   Bitcoin Core's own segwit-unaware verifier allow, a 31–34 header also
//!   verifies against the key's P2SH-P2WPKH and P2WPKH addresses; a 35–42
//!   header only against the kind it names.
//!
//! Taproot addresses have no BIP-137 form (BIP-322 replaces it); they are
//! refused.

use alloc::vec::Vec;

use purecrypto::ec::Secp256k1EcdsaSignature;
use purecrypto::ec::secp256k1_ecdsa::{Secp256k1EcdsaPrivateKey, Secp256k1EcdsaPublicKey};
use purecrypto::hash::Sha256;

use super::address::{
    ScriptType, address_to_script, p2pkh_script, script_pubkey, script_to_address,
};
use super::encoding::{put_bytes, unbase64};
use super::{Error, Network, hash160, sha256d};

const MAGIC: &[u8] = b"Bitcoin Signed Message:\n";

/// The digest a message signature signs.
pub fn message_digest(message: &[u8]) -> [u8; 32] {
    let mut d = Vec::with_capacity(MAGIC.len() + message.len() + 10);
    put_bytes(&mut d, MAGIC);
    put_bytes(&mut d, message);
    sha256d(&d)
}

/// What a 65-byte compact signature says, and the key that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovered {
    /// The header byte (27 to 42).
    pub header: u8,
    /// The recovery id (0 to 3).
    pub recid: u8,
    /// The address kind the header names (BIP-137).
    pub kind: ScriptType,
    /// Whether the header says the key is used compressed.
    pub compressed: bool,
    /// The public key, serialised as the header says (33 or 65 bytes).
    pub pubkey: Vec<u8>,
}

/// Recover the signer of `message` from a 65-byte compact signature, and
/// check the ECDSA signature with that key.
pub fn recover(sig: &[u8], message: &[u8]) -> Result<Recovered, Error> {
    let sig: &[u8; 65] = sig.try_into().map_err(|_| {
        Error::Malformed(alloc::format!("signature is {} bytes, not 65", sig.len()))
    })?;
    let header = sig[0];
    if !(27..=42).contains(&header) {
        return Err(Error::Invalid(alloc::format!(
            "bad signature header {header}"
        )));
    }
    let recid = (header - 27) & 3;
    let (kind, compressed) = match (header - 27) / 4 {
        0 => (ScriptType::P2pkh, false),
        1 => (ScriptType::P2pkh, true),
        2 => (ScriptType::P2shP2wpkh, true),
        _ => (ScriptType::P2wpkh, true),
    };
    let mut rs = [0u8; 64];
    rs.copy_from_slice(&sig[1..]);
    let s = Secp256k1EcdsaSignature::from_bytes(&rs);
    let digest = message_digest(message);
    let q = s
        .recover_prehash(&digest, recid)
        .map_err(|_| Error::Invalid("no public key recovers from this signature".into()))?;
    q.verify_prehash(&digest, &s)
        .map_err(|_| Error::Invalid("signature does not verify".into()))?;
    let pubkey = if compressed {
        q.to_sec1_compressed().to_vec()
    } else {
        q.to_sec1().to_vec()
    };
    Ok(Recovered {
        header,
        recid,
        kind,
        compressed,
        pubkey,
    })
}

/// Verify a signed message against an address on `network`. `signature` is
/// Base64 (as `signmessage` prints it). Returns the kind of address it
/// verified as.
pub fn verify_message(
    address: &str,
    signature: &str,
    message: &[u8],
    network: Network,
) -> Result<ScriptType, Error> {
    verify_message_bytes(address, &unbase64(signature)?, message, network)
}

/// [`verify_message`] with the 65 signature bytes.
pub fn verify_message_bytes(
    address: &str,
    signature: &[u8],
    message: &[u8],
    network: Network,
) -> Result<ScriptType, Error> {
    let want = address_to_script(address, network)?;
    let r = recover(signature, message)?;
    let script = |k: ScriptType| match <[u8; 33]>::try_from(&r.pubkey[..]) {
        Ok(pk) => script_pubkey(&pk, k),
        Err(_) => Ok(p2pkh_script(&hash160(&r.pubkey))),
    };
    let candidates: &[ScriptType] = match (r.kind, r.compressed) {
        (ScriptType::P2pkh, true) => &[
            ScriptType::P2pkh,
            ScriptType::P2shP2wpkh,
            ScriptType::P2wpkh,
        ],
        (ScriptType::P2shP2wpkh, _) => &[ScriptType::P2shP2wpkh],
        (ScriptType::P2wpkh, _) => &[ScriptType::P2wpkh],
        _ => &[ScriptType::P2pkh],
    };
    for &k in candidates {
        if script(k)? == want {
            return Ok(k);
        }
    }
    let got = script_to_address(&script(r.kind)?, network).unwrap_or_default();
    Err(Error::Mismatch {
        what: "message signer".into(),
        expected: address.into(),
        got: alloc::format!("{got} (header {}, {:?})", r.header, r.kind),
    })
}

/// Sign `message` with `key` for an address of `kind` (RFC 6979 nonce,
/// low-S): the 65 bytes, header first. P2PKH is signed for the compressed
/// key. For tests and for scenarios that need a reference signature.
pub fn sign_message(key: &[u8; 32], message: &[u8], kind: ScriptType) -> Result<[u8; 65], Error> {
    let base = match kind {
        ScriptType::P2pkh => 31,
        ScriptType::P2shP2wpkh => 35,
        ScriptType::P2wpkh => 39,
        ScriptType::P2tr => {
            return Err(Error::Unsupported(
                "taproot message signatures are BIP-322, not BIP-137".into(),
            ));
        }
    };
    let k = Secp256k1EcdsaPrivateKey::from_bytes(key)
        .map_err(|_| Error::Invalid("private key out of range".into()))?;
    let (s, recid) = k
        .sign_prehash_recoverable::<Sha256>(&message_digest(message))
        .map_err(|_| Error::Invalid("signing failed".into()))?;
    let mut out = [0u8; 65];
    out[0] = base + recid;
    out[1..].copy_from_slice(&s.to_bytes());
    Ok(out)
}

/// Whether `pubkey` (SEC 1, 33 or 65 bytes) is a valid secp256k1 point.
pub fn is_valid_pubkey(pubkey: &[u8]) -> bool {
    Secp256k1EcdsaPublicKey::from_sec1(pubkey).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::btc::address::{address, wif_decode};
    use crate::drive::btc::encoding::base64;
    use crate::drive::btc::pubkey_of;

    /// Bitcoin Core's functional test `rpc_signmessagewithprivkey.py`: this
    /// key, message and signature (RFC 6979, so deterministic).
    const WIF: &str = "cUeKHd5orzT3mz8P9pxyREHfsWtVfgsfDjiZZBcjUBAaGk1BTj7N";
    const MSG: &[u8] = b"This is just a test message";
    const SIG: &str =
        "INbVnW4e6PeRmsv2Qgu8NuopvrVjkcxob+sX8OcZG0SALhWybUjzMLPdAsXI46YZGb0KQTRii+wWIQzRpG/U+S0=";

    #[test]
    fn bitcoin_core_vector() {
        let (k, compressed, net) = wif_decode(WIF).unwrap();
        assert!(compressed);
        let pk = pubkey_of(&k).unwrap();
        let addr = address(&pk, ScriptType::P2pkh, net).unwrap();
        assert_eq!(addr, "mpLQjfK79b7CCV4VMJWEWAj5Mpx8Up5zxB");
        assert_eq!(
            verify_message(&addr, SIG, MSG, Network::Test).unwrap(),
            ScriptType::P2pkh
        );
        assert_eq!(
            base64(&sign_message(&k, MSG, ScriptType::P2pkh).unwrap()),
            SIG
        );
        // The same key's segwit addresses under the compressed-P2PKH header
        // (Electrum's convention).
        for kind in [ScriptType::P2wpkh, ScriptType::P2shP2wpkh] {
            let a = address(&pk, kind, Network::Test).unwrap();
            assert_eq!(verify_message(&a, SIG, MSG, Network::Test).unwrap(), kind);
        }
        // Another message, another address, another network: refused.
        assert!(verify_message(&addr, SIG, b"This is just a test messagf", Network::Test).is_err());
        assert!(
            verify_message(
                "mpLQjfK79b7CCV4VMJWEWAj5Mpx8Up5zxB",
                SIG,
                MSG,
                Network::Main
            )
            .is_err()
        );
        let other = address(&pubkey_of(&[7; 32]).unwrap(), ScriptType::P2pkh, net).unwrap();
        assert!(matches!(
            verify_message(&other, SIG, MSG, Network::Test),
            Err(Error::Mismatch { .. })
        ));
    }

    #[test]
    fn bip137_headers_round_trip() {
        let k = [0x42; 32];
        let pk = pubkey_of(&k).unwrap();
        for kind in [
            ScriptType::P2pkh,
            ScriptType::P2shP2wpkh,
            ScriptType::P2wpkh,
        ] {
            let sig = sign_message(&k, b"hello", kind).unwrap();
            let a = address(&pk, kind, Network::Regtest).unwrap();
            assert_eq!(
                verify_message_bytes(&a, &sig, b"hello", Network::Regtest).unwrap(),
                kind
            );
            let r = recover(&sig, b"hello").unwrap();
            assert_eq!((r.kind, r.pubkey), (kind, pk.to_vec()));
        }
        // A P2WPKH header does not verify for the P2PKH address.
        let sig = sign_message(&k, b"hello", ScriptType::P2wpkh).unwrap();
        let a = address(&pk, ScriptType::P2pkh, Network::Main).unwrap();
        assert!(verify_message_bytes(&a, &sig, b"hello", Network::Main).is_err());
        assert!(sign_message(&k, b"x", ScriptType::P2tr).is_err());
        assert!(recover(&sig[..64], b"hello").is_err());
    }
}
