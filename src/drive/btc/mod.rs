//! Independent Bitcoin checks for scenarios: what a wallet showed or signed,
//! verified with nothing from the wallet's vendor.
//!
//! A scenario has a wallet display an address, an xpub, a signed message or
//! a signed transaction; this module says whether it is right, from the
//! public specifications alone (the BIPs, SEC 1, RFC 6979, Bitcoin Core's
//! documented formats). It replaces the Python helpers the first scenarios
//! used (`scenarios/trezor-t1b1/tools/verify.py` and the offline half of
//! `regtest.py`), so scenarios run natively and, later, in the browser.
//! `no_std + alloc`, no I/O; the `btc` feature. Elliptic-curve and hash
//! primitives are purecrypto's (secp256k1 ECDSA with key recovery, BIP-340
//! Schnorr, SHA-2, RIPEMD-160, HMAC, PBKDF2).
//!
//! # What to call
//!
//! The scenario-level checks, each `Ok` when the wallet is right and an
//! [`Error`] saying what differs when not:
//!
//! | check | verifies | spec |
//! |---|---|---|
//! | [`check_mnemonic`] | the words are BIP-39 English with a valid checksum | BIP-39 |
//! | [`check_address`] | the mnemonic (+ passphrase) derives this address at this path | BIP-39, BIP-32, BIP-44/49/84/86, BIP-173/350 |
//! | [`check_xpub`] | … derives this extended public key (any of `xpub`/`ypub`/`zpub`/`tpub`/`upub`/`vpub`; the key data is compared, the version only reported) | BIP-32, BIP-49, BIP-84 |
//! | [`check_message`] | a Base64 signed message is by this address (P2PKH, P2SH-P2WPKH, P2WPKH) | Bitcoin Core `signmessage`, BIP-137, SEC 1 §4.1.6 |
//! | [`check_transaction`] | every input of a signed transaction verifies against the outputs it spends | BIP-143, BIP-341, BIP-340, BIP-66, BIP-146 |
//!
//! And the parts they are made of, for steps that need more:
//!
//! - [`bip39`][]: [`mnemonic_to_seed`](bip39::mnemonic_to_seed),
//!   [`mnemonic_to_entropy`](bip39::mnemonic_to_entropy) (checksum),
//!   [`entropy_to_mnemonic`](bip39::entropy_to_mnemonic), the word list.
//! - [`bip32`]: [`ExtendedKey`](bip32::ExtendedKey) (`master`, `child`,
//!   `derive_str("m/84h/0h/0h")`, `public`, `fingerprint`, `to_base58`,
//!   `from_base58`), [`DerivationPath`](bip32::DerivationPath),
//!   [`Version`](bip32::Version).
//! - [`address`]: [`address`](address::address) and
//!   [`script_pubkey`](address::script_pubkey) of a key under a
//!   [`ScriptType`](address::ScriptType),
//!   [`derive_address`](address::derive_address) from a mnemonic,
//!   [`address_to_script`](address::address_to_script) and back,
//!   [`taproot_output_key`](address::taproot_output_key),
//!   [`wif_decode`](address::wif_decode).
//! - [`message`][]: [`message_digest`](message::message_digest),
//!   [`recover`](message::recover),
//!   [`verify_message`](message::verify_message),
//!   [`sign_message`](message::sign_message) (reference signatures).
//! - [`tx`]: [`Transaction`](tx::Transaction) (`parse`, `from_hex`,
//!   `serialize`, `txid_hex`, `fee`, `sighash_legacy`, `sighash_segwit_v0`,
//!   `sighash_taproot`, `verify_input`, `verify`), and
//!   [`funding_tx_to`](tx::funding_tx_to): a made-up previous transaction
//!   paying an address, for a device to spend from offline.
//! - [`rpc`]: JSON-RPC requests and replies for Bitcoin Core-compatible
//!   nodes (`getblockchaininfo`, `validateaddress`, `verifymessage`,
//!   `decoderawtransaction`, `getrawtransaction`, `testmempoolaccept`), with
//!   a pluggable [`Transport`](rpc::Transport); `rpc::Https` in the CLI build.
//! - [`encoding`]: hex, Base58Check, Bech32/Bech32m, Base64, CompactSize.
//!
//! ```
//! use wltemu::drive::btc::{self, Network};
//! let words = "abandon abandon abandon abandon abandon abandon \
//!              abandon abandon abandon abandon abandon about";
//! // BIP-84's test vector.
//! btc::check_address(words, "", "m/84h/0h/0h/0/0",
//!     "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu", Network::Main).unwrap();
//! ```

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPrivateKey;

pub mod address;
pub mod bip32;
pub mod bip39;
pub mod encoding;
pub mod message;
pub mod rpc;
pub mod tx;

use address::ScriptType;
use bip32::{DerivationPath, ExtendedKey, Version};

/// What went wrong in a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The input could not be read (bad hex, a truncated transaction).
    Malformed(String),
    /// The input was read but is not valid (a checksum, a signature).
    Invalid(String),
    /// A value differs from what was expected.
    Mismatch {
        /// What was compared.
        what: String,
        /// What it should be.
        expected: String,
        /// What it is.
        got: String,
    },
    /// Something this module does not check (a script-path spend).
    Unsupported(String),
    /// A JSON-RPC call returned an error.
    Rpc {
        /// The error code.
        code: i64,
        /// The error message.
        message: String,
    },
    /// The JSON-RPC transport failed, or the reply was not JSON-RPC.
    Transport(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Malformed(w) => write!(f, "malformed: {w}"),
            Error::Invalid(w) => write!(f, "invalid: {w}"),
            Error::Mismatch {
                what,
                expected,
                got,
            } => write!(f, "{what}: expected {expected}, got {got}"),
            Error::Unsupported(w) => write!(f, "not supported: {w}"),
            Error::Rpc { code, message } => write!(f, "RPC error {code}: {message}"),
            Error::Transport(w) => write!(f, "RPC transport: {w}"),
        }
    }
}

impl core::error::Error for Error {}

/// A Bitcoin network, for address prefixes and extended key versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Network {
    /// Mainnet: `1…`, `3…`, `bc1…`.
    Main,
    /// Testnet (3 and 4) and signet: `m…`/`n…`, `2…`, `tb1…`.
    Test,
    /// Regtest: as testnet but `bcrt1…`.
    Regtest,
}

impl Network {
    /// Parse `main`/`mainnet`/`bitcoin`, `test`/`testnet`/`testnet4`/
    /// `signet`, `regtest` (Bitcoin Core's `chain` names among them).
    pub fn parse(s: &str) -> Option<Network> {
        Some(match s.to_ascii_lowercase().as_str() {
            "main" | "mainnet" | "bitcoin" | "btc" => Network::Main,
            "test" | "testnet" | "testnet3" | "testnet4" | "signet" | "tbtc" => Network::Test,
            "regtest" | "regression" => Network::Regtest,
            _ => return None,
        })
    }

    /// The P2PKH version byte.
    pub fn p2pkh_version(self) -> u8 {
        match self {
            Network::Main => 0x00,
            _ => 0x6f,
        }
    }

    /// The P2SH version byte.
    pub fn p2sh_version(self) -> u8 {
        match self {
            Network::Main => 0x05,
            _ => 0xc4,
        }
    }

    /// The segwit human-readable part.
    pub fn hrp(self) -> &'static str {
        match self {
            Network::Main => "bc",
            Network::Test => "tb",
            Network::Regtest => "bcrt",
        }
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Network::Main => "main",
            Network::Test => "test",
            Network::Regtest => "regtest",
        })
    }
}

// -- hashes --------------------------------------------------------------------

/// SHA-256.
pub fn sha256(data: &[u8]) -> [u8; 32] {
    purecrypto::hash::sha256(data)
}

/// SHA-256 of SHA-256.
pub fn sha256d(data: &[u8]) -> [u8; 32] {
    sha256(&sha256(data))
}

/// RIPEMD-160 of SHA-256 (`OP_HASH160`).
pub fn hash160(data: &[u8]) -> [u8; 20] {
    purecrypto::hash::ripemd160(&sha256(data))
}

/// BIP-340's tagged hash: `SHA-256(SHA-256(tag) ‖ SHA-256(tag) ‖ parts…)`.
pub fn tagged_hash(tag: &str, parts: &[&[u8]]) -> [u8; 32] {
    use purecrypto::hash::Digest;
    let t = sha256(tag.as_bytes());
    let mut h = purecrypto::hash::Sha256::new();
    h.update(&t);
    h.update(&t);
    for p in parts {
        h.update(p);
    }
    h.finalize()
}

/// The compressed public key of a private key.
pub fn pubkey_of(private: &[u8; 32]) -> Result<[u8; 33], Error> {
    Secp256k1EcdsaPrivateKey::from_bytes(private)
        .map(|k| k.public_key().to_sec1_compressed())
        .map_err(|_| Error::Invalid("private key out of range".into()))
}

// -- scenario-level checks -------------------------------------------------------

/// The last whitespace-separated word of a line a device or tool printed
/// (`"address: bc1q…"` → `"bc1q…"`), as the scenario helpers took it.
pub fn last_word(line: &str) -> &str {
    line.split_whitespace().last().unwrap_or("")
}

/// The mnemonic is BIP-39 English with a valid checksum; its word count.
pub fn check_mnemonic(mnemonic: &str) -> Result<usize, Error> {
    let e = bip39::mnemonic_to_entropy(mnemonic)?;
    Ok(e.len() * 3 / 4)
}

/// The key a mnemonic and passphrase derive at `path`.
pub fn derive_key(mnemonic: &str, passphrase: &str, path: &str) -> Result<ExtendedKey, Error> {
    let seed = bip39::mnemonic_to_seed(mnemonic, passphrase)?;
    ExtendedKey::master(&seed)?.derive_str(path)
}

/// The mnemonic (with `passphrase`) derives `address` at `path` on
/// `network`, with the script type the path's purpose names (BIP-44 P2PKH,
/// BIP-49 P2SH-P2WPKH, BIP-84 P2WPKH, BIP-86 P2TR). Returns the derived
/// address.
pub fn check_address(
    mnemonic: &str,
    passphrase: &str,
    path: &str,
    address: &str,
    network: Network,
) -> Result<String, Error> {
    check_address_as(mnemonic, passphrase, path, address, network, None)
}

/// [`check_address`] with the script type given (`None`: from the path).
pub fn check_address_as(
    mnemonic: &str,
    passphrase: &str,
    path: &str,
    address: &str,
    network: Network,
    kind: Option<ScriptType>,
) -> Result<String, Error> {
    let got = address::derive_address(mnemonic, passphrase, path, kind, network)?;
    if got != address.trim() {
        return Err(Error::Mismatch {
            what: alloc::format!("address at {path}"),
            expected: address.trim().into(),
            got,
        });
    }
    Ok(got)
}

/// The mnemonic (with `passphrase`) derives the extended public key `xpub`
/// at `path`: depth, parent fingerprint, child number, chain code and key
/// all equal. The version bytes (`xpub`, `ypub`, `zpub`, …) only say which
/// script the key is meant for, so they are returned, not compared.
pub fn check_xpub(
    mnemonic: &str,
    passphrase: &str,
    path: &str,
    xpub: &str,
) -> Result<Version, Error> {
    let (want, version) = ExtendedKey::from_base58(xpub.trim())?;
    let got = derive_key(mnemonic, passphrase, path)?.public();
    if got != want.public() {
        let p = DerivationPath::parse(path)?;
        let v = Version::public_for(
            if version.is_mainnet() {
                Network::Main
            } else {
                Network::Test
            },
            p.purpose(),
        );
        return Err(Error::Mismatch {
            what: alloc::format!("extended public key at {path}"),
            expected: xpub.trim().into(),
            got: got.to_base58(v)?,
        });
    }
    Ok(if version.is_private() {
        version.twin()
    } else {
        version
    })
}

/// A Base64 signed message is by `address` (see [`message`]); returns the
/// kind of address it verified as.
pub fn check_message(
    address: &str,
    signature: &str,
    message: &str,
    network: Network,
) -> Result<ScriptType, Error> {
    message::verify_message(
        address.trim(),
        signature.trim(),
        message.as_bytes(),
        network,
    )
}

/// Every input of the signed transaction `tx_hex` verifies against the
/// output it spends (`spent`, one per input, in order). Returns the parsed
/// transaction and its fee.
pub fn check_transaction(
    tx_hex: &str,
    spent: &[tx::TxOut],
) -> Result<(tx::Transaction, u64), Error> {
    let t = tx::Transaction::from_hex(tx_hex)?;
    t.verify(spent)?;
    let fee = t.fee(spent)?;
    Ok((t, fee))
}

/// The outputs of a transaction as `(address or script hex, satoshis)`.
pub fn outputs(t: &tx::Transaction, network: Network) -> Vec<(String, u64)> {
    t.outputs
        .iter()
        .map(|o| {
            (
                address::script_to_address(&o.script_pubkey, network)
                    .unwrap_or_else(|| encoding::hex(&o.script_pubkey)),
                o.value,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use alloc::string::ToString;

    const ABANDON: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn scenario_checks() {
        assert_eq!(check_mnemonic(ABANDON).unwrap(), 12);
        assert!(check_mnemonic("abandon abandon").is_err());
        check_address(
            ABANDON,
            "",
            "m/84h/0h/0h/0/0",
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
            Network::Main,
        )
        .unwrap();
        let e = check_address(
            ABANDON,
            "x",
            "m/84h/0h/0h/0/0",
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
            Network::Main,
        )
        .unwrap_err();
        assert!(matches!(e, Error::Mismatch { .. }), "{e}");
        // BIP-84's account zpub, and the same key as an xpub.
        let zpub = "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs";
        assert_eq!(
            check_xpub(ABANDON, "", "m/84h/0h/0h", zpub).unwrap(),
            Version::Zpub
        );
        let x = derive_key(ABANDON, "", "m/84h/0h/0h")
            .unwrap()
            .to_base58(Version::Xpub)
            .unwrap();
        assert_eq!(
            check_xpub(ABANDON, "", "m/84h/0h/0h", &x).unwrap(),
            Version::Xpub
        );
        let e = check_xpub(ABANDON, "", "m/84h/0h/1h", zpub).unwrap_err();
        assert!(e.to_string().contains("zpub"), "{e}");
        assert_eq!(last_word("signature: abc"), "abc");
        assert_eq!(Network::parse("signet"), Some(Network::Test));
    }

    #[test]
    fn tagged_hash_matches_bip340() {
        // BIP-340's own construction, via purecrypto's.
        assert_eq!(
            tagged_hash("TapTweak", &[b"ab", b"c"]),
            purecrypto::ec::secp256k1::schnorr::tagged_hash("TapTweak", &[b"abc"])
        );
    }
}
