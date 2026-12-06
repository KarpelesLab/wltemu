//! Independent Bitcoin checks for scenarios: what a wallet showed or signed,
//! verified with nothing from the wallet's vendor.
//!
//! A scenario has a wallet display an address, an xpub, a signed message or
//! a signed transaction; this module says whether it is right. The Bitcoin
//! itself is the [`outscript`] crate's (KarpelesLab, MIT, built on
//! purecrypto): BIP-39 mnemonics and seeds, BIP-32 derivation, addresses of
//! every type, BIP-137 signed messages, transaction parsing, and a port of
//! Bitcoin Core's script interpreter with the legacy, BIP-143 and BIP-341
//! signature hashes. This module is the thin layer the script steps call:
//! a mnemonic as read off a screen in, an [`Error`] saying what differs out.
//! `no_std + alloc`, no I/O; the `btc` feature.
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
//! | [`check_message`] | a Base64 signed message is by this address (P2PKH, P2SH-P2WPKH, P2WPKH) | Bitcoin Core `signmessage`, BIP-137 |
//! | [`check_transaction`] | every input of a signed transaction verifies against the output it spends, under Bitcoin Core's standard script rules | BIP-16, BIP-66, BIP-141/143, BIP-146, BIP-341/342 |
//!
//! And the parts they are made of: [`seed`], [`derive_key`],
//! [`script_pubkey`], [`address`], [`derive_address`], [`address_to_script`],
//! [`script_to_address`], [`verify_message`], [`sign_message`] (reference
//! signatures), [`pubkey_of`]; [`tx`] for transactions (parse, verify, fee,
//! and [`funding_tx_to`](tx::funding_tx_to): a made-up previous transaction
//! paying an address, for a device to spend from offline). Anything else
//! is outscript's own API, re-exported as [`outscript`].
//!
//! What the layer adds to outscript: reading a mnemonic as a screen shows it
//! (any case and whitespace), refusing a non-ASCII passphrase (BIP-39 wants
//! NFKD, which neither crate implements), the script type a path's BIP-43
//! purpose names, and BIP-137's header kinds held to the address they name
//! (outscript accepts any header whose key pays to the address, as Electrum
//! does; a P2WPKH header for a P2PKH address is a wallet bug this check
//! wants to see).
//!
//! [`rpc`] is a JSON-RPC client for a Bitcoin Core-compatible node: optional,
//! a second opinion for whoever wants one. No scenario uses it; the checks
//! here need no network.
//!
//! ```
//! use wltemu::drive::btc::{self, Network};
//! let words = "abandon abandon abandon abandon abandon abandon \
//!              abandon abandon abandon abandon abandon about";
//! // BIP-84's test vector.
//! btc::check_address(words, "", "m/84h/0h/0h/0/0",
//!     "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu", Network::Main).unwrap();
//! ```

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;

use outscript::PubKey;
use outscript::bip32::{DerivationPath, ExtendedKey, ExtendedPrivKey, HARDENED};
use outscript::bip39::{self, Language};
use outscript::btcmessage::{self, KeyKind, MessageSignature};
use outscript::crypto::secp256k1::{SecpPrivateKey, SecpPublicKey};

pub use outscript;

pub mod multisig;
pub mod psbt;
pub mod rpc;
pub mod tx;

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
    /// Something this module does not check.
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

impl From<outscript::Error> for Error {
    fn from(e: outscript::Error) -> Error {
        use outscript::Error as E;
        match e {
            E::UnexpectedEof
            | E::TrailingData
            | E::InvalidData
            | E::InvalidLength
            | E::NonCanonical
            | E::TooLarge => Error::Malformed(e.to_string()),
            _ => Error::Invalid(e.to_string()),
        }
    }
}

impl From<bip39::Error> for Error {
    fn from(e: bip39::Error) -> Error {
        Error::Invalid(alloc::format!("mnemonic: {e}"))
    }
}

/// A Bitcoin network, for address prefixes and extended key versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Network {
    /// Mainnet: `1…`, `3…`, `bc1…`.
    Main,
    /// Testnet (3 and 4) and signet: `m…`/`n…`, `2…`, `tb1…`.
    Test,
    /// Regtest: testnet's base58 prefixes, `bcrt1…`.
    Regtest,
}

impl Network {
    /// Parse `main`/`mainnet`/`bitcoin`, `test`/`testnet`/`testnet4`/
    /// `signet`, `regtest` (Bitcoin Core's `chain` names among them).
    pub fn parse(s: &str) -> Option<Network> {
        Some(match s.to_ascii_lowercase().as_str() {
            "main" | "mainnet" | "bitcoin" | "btc" => Network::Main,
            "test" | "testnet" | "testnet3" | "testnet4" | "signet" | "tbtc" => Network::Test,
            "regtest" => Network::Regtest,
            _ => return None,
        })
    }

    /// The network's name in outscript's address functions.
    pub fn outscript_name(self) -> &'static str {
        match self {
            Network::Main => "bitcoin",
            Network::Test => "bitcoin-testnet",
            Network::Regtest => "bitcoin-regtest",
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

/// What a single key's output script looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScriptType {
    /// Pay to public key hash (`1…`, `m…`/`n…`): BIP-44.
    P2pkh,
    /// P2WPKH nested in P2SH (`3…`, `2…`): BIP-49.
    P2shP2wpkh,
    /// Native segwit v0 (`bc1q…`): BIP-84.
    P2wpkh,
    /// Taproot, key path only (`bc1p…`): BIP-86.
    P2tr,
}

impl ScriptType {
    /// The script type a BIP-43 purpose stands for: 44, 49, 84, 86.
    pub fn for_purpose(purpose: u32) -> Option<ScriptType> {
        match purpose {
            44 => Some(ScriptType::P2pkh),
            49 => Some(ScriptType::P2shP2wpkh),
            84 => Some(ScriptType::P2wpkh),
            86 => Some(ScriptType::P2tr),
            _ => None,
        }
    }

    /// The script type a path's purpose (its first index, hardened or not)
    /// stands for; P2PKH when it names none of the four.
    pub fn for_path(path: &DerivationPath) -> ScriptType {
        path.iter()
            .next()
            .and_then(|p| ScriptType::for_purpose(p & !HARDENED))
            .unwrap_or(ScriptType::P2pkh)
    }

    /// Parse `p2pkh`, `p2sh-p2wpkh`, `p2wpkh`, `p2tr` (and the aliases
    /// `legacy`, `nested`/`p2sh-segwit`, `segwit`/`bech32`, `taproot`/`bech32m`).
    pub fn parse(s: &str) -> Option<ScriptType> {
        Some(match s.to_ascii_lowercase().as_str() {
            "p2pkh" | "legacy" => ScriptType::P2pkh,
            "p2sh-p2wpkh" | "p2wpkh-p2sh" | "nested" | "p2sh-segwit" => ScriptType::P2shP2wpkh,
            "p2wpkh" | "segwit" | "bech32" => ScriptType::P2wpkh,
            "p2tr" | "taproot" | "bech32m" => ScriptType::P2tr,
            _ => return None,
        })
    }

    /// outscript's format name for it.
    pub fn format(self) -> &'static str {
        match self {
            ScriptType::P2pkh => "p2pkh",
            ScriptType::P2shP2wpkh => "p2sh:p2wpkh",
            ScriptType::P2wpkh => "p2wpkh",
            ScriptType::P2tr => "p2tr",
        }
    }
}

// -- small helpers ---------------------------------------------------------------

/// Lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    crate::drive::proto::hex(bytes)
}

/// Bytes from hex (either case, surrounding whitespace ignored).
pub fn unhex(s: &str) -> Result<Vec<u8>, Error> {
    crate::drive::proto::unhex(&s.trim().to_ascii_lowercase())
        .ok_or_else(|| Error::Malformed(alloc::format!("hex: {:?}", s.trim())))
}

/// The last whitespace-separated word of a line a device or tool printed
/// (`"address: bc1q…"` → `"bc1q…"`), as the scenario helpers took it.
pub fn last_word(line: &str) -> &str {
    line.split_whitespace().last().unwrap_or("")
}

/// The words of a mnemonic, lower-cased, whatever whitespace separated them:
/// BIP-39's spelling, which outscript expects.
pub fn normalize(mnemonic: &str) -> String {
    let words: Vec<String> = mnemonic
        .split_whitespace()
        .map(|w| w.to_lowercase())
        .collect();
    words.join(" ")
}

/// The compressed public key of a private key.
pub fn pubkey_of(private: &[u8; 32]) -> Result<[u8; 33], Error> {
    Ok(SecpPrivateKey::from_bytes(private)
        .map_err(|_| Error::Invalid("private key out of range".into()))?
        .public_key()
        .serialize_compressed())
}

// -- keys and addresses ----------------------------------------------------------

/// The 64-byte BIP-39 seed. The mnemonic's checksum is checked first
/// (BIP-39 allows a seed from any sentence; a wallet check wants to know the
/// words were right). The passphrase must be ASCII: BIP-39 hashes it after
/// NFKD normalisation, which is not built in.
pub fn seed(mnemonic: &str, passphrase: &str) -> Result<[u8; 64], Error> {
    check_mnemonic(mnemonic)?;
    if !passphrase.is_ascii() {
        return Err(Error::Unsupported(
            "a non-ASCII passphrase needs NFKD normalisation (not built in)".into(),
        ));
    }
    Ok(*bip39::mnemonic_to_seed(&normalize(mnemonic), passphrase))
}

/// The key a mnemonic and passphrase derive at `path`.
pub fn derive_key(mnemonic: &str, passphrase: &str, path: &str) -> Result<ExtendedPrivKey, Error> {
    let path = DerivationPath::parse(path)?;
    Ok(ExtendedPrivKey::from_seed(&seed(mnemonic, passphrase)?)?.derive_path(path)?)
}

/// The output script a compressed public key gets under `kind`.
pub fn script_pubkey(pubkey: &[u8; 33], kind: ScriptType) -> Result<Vec<u8>, Error> {
    let k = PubKey::Secp256k1(SecpPublicKey::from_sec1(pubkey).map_err(outscript::Error::from)?);
    Ok(outscript::generate_script(&k, kind.format())?.to_vec())
}

/// The address of an output script (P2PKH, P2SH, P2WPKH, P2WSH, P2TR), if
/// it has one.
pub fn script_to_address(spk: &[u8], network: Network) -> Option<String> {
    outscript::guess_out(spk, None)
        .address(&[network.outscript_name()])
        .ok()
}

/// The address a compressed public key gets under `kind` on `network`.
pub fn address(pubkey: &[u8; 33], kind: ScriptType, network: Network) -> Result<String, Error> {
    script_to_address(&script_pubkey(pubkey, kind)?, network)
        .ok_or_else(|| Error::Invalid("no address for this script".into()))
}

/// The output script an address pays, the address checked against
/// `network`.
pub fn address_to_script(addr: &str, network: Network) -> Result<Vec<u8>, Error> {
    let addr = addr.trim();
    outscript::decode_bitcoin_based_address(network.outscript_name(), addr)
        .map(|d| d.script.to_vec())
        .map_err(|e| Error::Invalid(alloc::format!("{addr}: {e} (on {network})")))
}

/// What a mnemonic derives at `path`: the address of the key there, under
/// `kind` or, when `None`, the type the path's purpose names (44, 49, 84,
/// 86; P2PKH for anything else).
pub fn derive_address(
    mnemonic: &str,
    passphrase: &str,
    path: &str,
    kind: Option<ScriptType>,
    network: Network,
) -> Result<String, Error> {
    let p = DerivationPath::parse(path)?;
    let key = derive_key(mnemonic, passphrase, path)?;
    address(
        &key.public_key().serialize_compressed(),
        kind.unwrap_or_else(|| ScriptType::for_path(&p)),
        network,
    )
}

// -- signed messages -------------------------------------------------------------

/// A reference signature: `message` signed by `key` with the BIP-137 header
/// of `kind` (RFC 6979, so deterministic), in Base64. Taproot has no
/// BIP-137 form.
pub fn sign_message(key: &[u8; 32], message: &[u8], kind: ScriptType) -> Result<String, Error> {
    let k = match kind {
        ScriptType::P2pkh => KeyKind::P2pkhCompressed,
        ScriptType::P2shP2wpkh => KeyKind::P2shP2wpkh,
        ScriptType::P2wpkh => KeyKind::P2wpkh,
        ScriptType::P2tr => {
            return Err(Error::Unsupported(
                "taproot message signatures (BIP-322)".into(),
            ));
        }
    };
    let key = SecpPrivateKey::from_bytes(key)
        .map_err(|_| Error::Invalid("private key out of range".into()))?;
    Ok(btcmessage::sign_message(&key, message, k).to_base64())
}

/// Verify a Base64 signed message against an address on `network`; returns
/// the kind of address it verified as. The key recovered from the signature
/// must pay to the address (outscript), and a segwit header (BIP-137's
/// 35–42) must name the address's own kind; the compressed-P2PKH header is
/// accepted for every kind, as Electrum and Trezor sign.
pub fn verify_message(
    address: &str,
    signature: &str,
    message: &[u8],
    network: Network,
) -> Result<ScriptType, Error> {
    let address = address.trim();
    let decoded = outscript::decode_bitcoin_based_address(network.outscript_name(), address)
        .map_err(|e| Error::Invalid(alloc::format!("{address}: {e} (on {network})")))?;
    let kind = match decoded.format {
        "p2pkh" => ScriptType::P2pkh,
        "p2sh" => ScriptType::P2shP2wpkh,
        "p2wpkh" => ScriptType::P2wpkh,
        f => {
            return Err(Error::Unsupported(alloc::format!(
                "message signatures for {f} addresses (BIP-322)"
            )));
        }
    };
    let sig = MessageSignature::from_base64(signature.trim())?;
    let named = match sig.kind() {
        KeyKind::P2shP2wpkh => Some(ScriptType::P2shP2wpkh),
        KeyKind::P2wpkh => Some(ScriptType::P2wpkh),
        _ => None,
    };
    if let Some(n) = named
        && n != kind
    {
        return Err(Error::Mismatch {
            what: "signature header".into(),
            expected: alloc::format!("{kind:?} or P2PKH"),
            got: alloc::format!("{n:?}"),
        });
    }
    let ok = btcmessage::verify_script(
        &decoded.script,
        &sig,
        btcmessage::BITCOIN_MAGIC.as_bytes(),
        message,
    )?;
    if !ok {
        let got = sig
            .recover(message)
            .ok()
            .and_then(|r| {
                let pk = r.sec1();
                <[u8; 33]>::try_from(pk.as_ref())
                    .ok()
                    .and_then(|pk| self::address(&pk, kind, network).ok())
            })
            .unwrap_or_else(|| "another key".into());
        return Err(Error::Mismatch {
            what: "message signer".into(),
            expected: address.into(),
            got,
        });
    }
    Ok(kind)
}

// -- scenario-level checks -------------------------------------------------------

/// The mnemonic is BIP-39 English with a valid checksum; its word count.
pub fn check_mnemonic(mnemonic: &str) -> Result<usize, Error> {
    let words = normalize(mnemonic);
    bip39::mnemonic_to_entropy(Language::English, &words)?;
    Ok(words.split(' ').count())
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
    let got = derive_address(mnemonic, passphrase, path, kind, network)?;
    if got != address.trim() {
        return Err(Error::Mismatch {
            what: alloc::format!("address at {path}"),
            expected: address.trim().into(),
            got,
        });
    }
    Ok(got)
}

/// The mnemonic (with `passphrase`) derives the extended key `xpub` at
/// `path`: depth, parent fingerprint, child number, chain code and public
/// key all equal. The version bytes (`xpub`, `ypub`, `zpub`, …) only say
/// which script the key is meant for, so they are returned (an
/// [`outscript::bip32`] version constant), not compared.
pub fn check_xpub(mnemonic: &str, passphrase: &str, path: &str, xpub: &str) -> Result<u32, Error> {
    let xpub = xpub.trim();
    let (version, want) = ExtendedKey::decode(xpub)?;
    let got = derive_key(mnemonic, passphrase, path)?.neuter();
    if got != want.to_public() {
        let v = match outscript::bip32::version_is_private(version) {
            Some(false) => version,
            _ => outscript::bip32::XPUB,
        };
        return Err(Error::Mismatch {
            what: alloc::format!("extended public key at {path}"),
            expected: xpub.into(),
            got: got.encode(v),
        });
    }
    Ok(version)
}

/// The master key fingerprint a mnemonic and passphrase derive (BIP-32
/// "key identifier": the first 4 bytes of HASH160 of the master public
/// key) is `fingerprint`, 8 hex digits in either case (Coldcard shows it in
/// capitals, PSBTs and descriptors carry it in lower case), brackets and
/// spaces around or inside it ignored.
pub fn check_fingerprint(mnemonic: &str, passphrase: &str, fingerprint: &str) -> Result<(), Error> {
    // As a screen shows it: "73C5DA0A", "[73C5DA0A]", "73c5 da0a".
    let want: String = fingerprint
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '[' | ']' | '(' | ')'))
        .collect::<String>()
        .to_ascii_lowercase();
    let got = hex(&ExtendedPrivKey::from_seed(&seed(mnemonic, passphrase)?)?.fingerprint());
    if got != want {
        return Err(Error::Mismatch {
            what: "master key fingerprint".into(),
            expected: want,
            got,
        });
    }
    Ok(())
}

/// A Base64 signed message is by `address` (see [`verify_message`]);
/// returns the kind of address it verified as.
pub fn check_message(
    address: &str,
    signature: &str,
    message: &str,
    network: Network,
) -> Result<ScriptType, Error> {
    verify_message(address, signature, message.as_bytes(), network)
}

/// Every input of the signed transaction `tx_hex` verifies against the
/// output it spends (`spent`, one per input, in order); see [`tx::verify`].
/// Returns the parsed transaction and its fee.
pub fn check_transaction(
    tx_hex: &str,
    spent: &[tx::TxOut],
) -> Result<(tx::Transaction, u64), Error> {
    let t = tx::from_hex(tx_hex)?;
    tx::verify(&t, spent)?;
    let fee = tx::fee(&t, spent)?;
    Ok((t, fee))
}

/// The outputs of a transaction as `(address or script hex, satoshis)`.
pub fn outputs(t: &tx::Transaction, network: Network) -> Vec<(String, u64)> {
    t.outputs
        .iter()
        .map(|o| {
            (
                script_to_address(&o.script, network).unwrap_or_else(|| hex(&o.script)),
                o.amount.0,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
