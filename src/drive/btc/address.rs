//! Output scripts and addresses for single-key wallets: P2PKH, P2SH-P2WPKH,
//! P2WPKH and P2TR (key path, BIP-86), on mainnet, testnet (and signet,
//! which shares its prefixes) and regtest; and the other direction, an
//! address back to the script it pays.
//!
//! - P2PKH and P2SH: Base58Check with a one-byte version (BIP-13, BIP-16).
//! - P2SH-P2WPKH: BIP-141 §"P2WPKH nested in BIP16 P2SH", as BIP-49 uses it.
//! - P2WPKH and every segwit output: BIP-173 (Bech32) and BIP-350 (Bech32m
//!   for witness versions ≥ 1).
//! - P2TR: BIP-341's output key `Q = P + int(hash_TapTweak(P ‖ root))·G`
//!   from the internal x-only key `P`; BIP-86 commits to no script, so
//!   `root` is empty.

use alloc::string::String;
use alloc::vec::Vec;

use super::bip32::{DerivationPath, ExtendedKey};
use super::encoding::{base58check, segwit_decode, segwit_encode, unbase58check};
use super::{Error, Network, hash160, tagged_hash};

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

    /// The script type a path's purpose stands for; P2PKH when it names
    /// none of the four.
    pub fn for_path(path: &DerivationPath) -> ScriptType {
        path.purpose()
            .and_then(ScriptType::for_purpose)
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
}

/// The parts of an output script that matter for single-key spending.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Script {
    /// `<pubkey> OP_CHECKSIG` (bare pay-to-pubkey, 33 or 65 bytes).
    P2pk(Vec<u8>),
    /// `OP_DUP OP_HASH160 <20> OP_EQUALVERIFY OP_CHECKSIG`.
    P2pkh([u8; 20]),
    /// `OP_HASH160 <20> OP_EQUAL`.
    P2sh([u8; 20]),
    /// `OP_0 <20>`.
    P2wpkh([u8; 20]),
    /// `OP_0 <32>`.
    P2wsh([u8; 32]),
    /// `OP_1 <32>`: the taproot output key.
    P2tr([u8; 32]),
    /// Another witness version or program length (`OP_n <2..40>`).
    Witness(u8, Vec<u8>),
    /// Anything else.
    Other,
}

impl Script {
    /// Recognise a script.
    pub fn classify(spk: &[u8]) -> Script {
        let arr20 = |b: &[u8]| <[u8; 20]>::try_from(b).ok();
        let arr32 = |b: &[u8]| <[u8; 32]>::try_from(b).ok();
        match spk {
            [0x76, 0xa9, 0x14, h @ .., 0x88, 0xac] if h.len() == 20 => {
                Script::P2pkh(arr20(h).unwrap_or_default())
            }
            [0xa9, 0x14, h @ .., 0x87] if h.len() == 20 => {
                Script::P2sh(arr20(h).unwrap_or_default())
            }
            [0x21, k @ .., 0xac] if k.len() == 33 => Script::P2pk(k.to_vec()),
            [0x41, k @ .., 0xac] if k.len() == 65 => Script::P2pk(k.to_vec()),
            [0x00, 0x14, h @ ..] if h.len() == 20 => Script::P2wpkh(arr20(h).unwrap_or_default()),
            [0x00, 0x20, h @ ..] if h.len() == 32 => Script::P2wsh(arr32(h).unwrap_or_default()),
            [0x51, 0x20, k @ ..] if k.len() == 32 => Script::P2tr(arr32(k).unwrap_or_default()),
            [op @ 0x51..=0x60, n, p @ ..] if (2..=40).contains(n) && p.len() == usize::from(*n) => {
                Script::Witness(op - 0x50, p.to_vec())
            }
            _ => Script::Other,
        }
    }
}

/// `OP_DUP OP_HASH160 <hash> OP_EQUALVERIFY OP_CHECKSIG`.
pub fn p2pkh_script(hash: &[u8; 20]) -> Vec<u8> {
    let mut s = alloc::vec![0x76, 0xa9, 0x14];
    s.extend_from_slice(hash);
    s.extend_from_slice(&[0x88, 0xac]);
    s
}

/// `OP_HASH160 <hash> OP_EQUAL`.
pub fn p2sh_script(hash: &[u8; 20]) -> Vec<u8> {
    let mut s = alloc::vec![0xa9, 0x14];
    s.extend_from_slice(hash);
    s.push(0x87);
    s
}

/// `OP_n <program>`: a segwit output (version 0 to 16).
pub fn witness_script(version: u8, program: &[u8]) -> Vec<u8> {
    let mut s = alloc::vec![
        if version == 0 { 0 } else { 0x50 + version },
        program.len() as u8
    ];
    s.extend_from_slice(program);
    s
}

/// BIP-341 key tweak: the output key and its parity for internal key
/// `internal` (x-only) committing to `merkle_root` (none for BIP-86).
pub fn taproot_output_key(
    internal: &[u8; 32],
    merkle_root: Option<&[u8; 32]>,
) -> Result<([u8; 32], bool), Error> {
    let t = match merkle_root {
        Some(r) => tagged_hash("TapTweak", &[internal, r]),
        None => tagged_hash("TapTweak", &[internal]),
    };
    purecrypto::ec::secp256k1::xonly_tweak_add(internal, &t)
        .map_err(|_| Error::Invalid("taproot tweak failed (internal key not on the curve)".into()))
}

/// The output script a compressed public key gets under `kind`.
pub fn script_pubkey(pubkey: &[u8; 33], kind: ScriptType) -> Result<Vec<u8>, Error> {
    let h = hash160(pubkey);
    Ok(match kind {
        ScriptType::P2pkh => p2pkh_script(&h),
        ScriptType::P2wpkh => witness_script(0, &h),
        ScriptType::P2shP2wpkh => p2sh_script(&hash160(&witness_script(0, &h))),
        ScriptType::P2tr => {
            let mut x = [0u8; 32];
            x.copy_from_slice(&pubkey[1..]);
            witness_script(1, &taproot_output_key(&x, None)?.0)
        }
    })
}

/// The address a compressed public key gets under `kind` on `network`.
pub fn address(pubkey: &[u8; 33], kind: ScriptType, network: Network) -> Result<String, Error> {
    script_to_address(&script_pubkey(pubkey, kind)?, network)
        .ok_or_else(|| Error::Invalid("no address for this script".into()))
}

/// The address of an output script (P2PKH, P2SH or any segwit output), if
/// it has one.
pub fn script_to_address(spk: &[u8], network: Network) -> Option<String> {
    let b58 = |v: u8, h: &[u8; 20]| {
        let mut d = alloc::vec![v];
        d.extend_from_slice(h);
        base58check(&d)
    };
    match Script::classify(spk) {
        Script::P2pkh(h) => Some(b58(network.p2pkh_version(), &h)),
        Script::P2sh(h) => Some(b58(network.p2sh_version(), &h)),
        Script::P2wpkh(h) => segwit_encode(network.hrp(), 0, &h).ok(),
        Script::P2wsh(h) => segwit_encode(network.hrp(), 0, &h).ok(),
        Script::P2tr(k) => segwit_encode(network.hrp(), 1, &k).ok(),
        Script::Witness(v, p) => segwit_encode(network.hrp(), v, &p).ok(),
        Script::P2pk(_) | Script::Other => None,
    }
}

/// The output script an address pays, the address checked against
/// `network` (its version byte or human-readable part).
pub fn address_to_script(addr: &str, network: Network) -> Result<Vec<u8>, Error> {
    let addr = addr.trim();
    let lower = addr.to_ascii_lowercase();
    if lower.starts_with(&alloc::format!("{}1", network.hrp())) {
        let (hrp, v, p) = segwit_decode(addr)?;
        if hrp != network.hrp() {
            return Err(Error::Invalid(alloc::format!(
                "{addr}: not a {network} address"
            )));
        }
        return Ok(witness_script(v, &p));
    }
    let d = unbase58check(addr).map_err(|e| match e {
        Error::Malformed(_) if segwit_decode(addr).is_ok() => {
            Error::Invalid(alloc::format!("{addr}: not a {network} address"))
        }
        e => e,
    })?;
    let hash: [u8; 20] = d
        .get(1..)
        .and_then(|h| h.try_into().ok())
        .ok_or_else(|| Error::Malformed(alloc::format!("{addr}: not 21 bytes")))?;
    match d[0] {
        v if v == network.p2pkh_version() => Ok(p2pkh_script(&hash)),
        v if v == network.p2sh_version() => Ok(p2sh_script(&hash)),
        _ => Err(Error::Invalid(alloc::format!(
            "{addr}: not a {network} address"
        ))),
    }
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
    let path = DerivationPath::parse(path)?;
    let seed = super::bip39::mnemonic_to_seed(mnemonic, passphrase)?;
    let key = ExtendedKey::master(&seed)?.derive(&path)?;
    address(
        &key.public_key(),
        kind.unwrap_or_else(|| ScriptType::for_path(&path)),
        network,
    )
}

/// A WIF private key (Base58Check of the network's secret-key version, the
/// key, and `01` when its public key is used compressed): the key, whether
/// compressed, and the network.
pub fn wif_decode(wif: &str) -> Result<([u8; 32], bool, Network), Error> {
    let d = unbase58check(wif)?;
    let network = match d.first() {
        Some(0x80) => Network::Main,
        Some(0xef) => Network::Test,
        _ => return Err(Error::Invalid("not a WIF key version".into())),
    };
    let compressed = match d.len() {
        33 => false,
        34 if d[33] == 1 => true,
        _ => return Err(Error::Malformed("bad WIF length".into())),
    };
    let mut k = [0u8; 32];
    k.copy_from_slice(&d[1..33]);
    Ok((k, compressed, network))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::btc::encoding::{hex, unhex};
    use crate::drive::btc::pubkey_of;

    const ABANDON: &str = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn bip84_vectors() {
        for (path, addr) in [
            (
                "m/84'/0'/0'/0/0",
                "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
            ),
            (
                "m/84'/0'/0'/0/1",
                "bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g",
            ),
            (
                "m/84'/0'/0'/1/0",
                "bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el",
            ),
        ] {
            assert_eq!(
                derive_address(ABANDON, "", path, None, Network::Main).unwrap(),
                addr
            );
            assert_eq!(
                address_to_script(addr, Network::Main).unwrap(),
                script_pubkey(
                    &ExtendedKey::master(
                        &crate::drive::btc::bip39::mnemonic_to_seed(ABANDON, "").unwrap()
                    )
                    .unwrap()
                    .derive_str(path)
                    .unwrap()
                    .public_key(),
                    ScriptType::P2wpkh
                )
                .unwrap()
            );
        }
        // The WIF of the first key in the same vector.
        let (k, c, n) = wif_decode("KyZpNDKnfs94vbrwhJneDi77V6jF64PWPF8x5cdJb8ifgg2DUc9d").unwrap();
        assert!(c && n == Network::Main);
        assert_eq!(
            hex(&pubkey_of(&k).unwrap()),
            "0330d54fd0dd420a6e5f8d3624f5f3482cae350f79d5f0753bf5beef9c2d91af3c"
        );
    }

    #[test]
    fn bip49_vector() {
        // Testnet, so the regtest prefixes are the same for P2SH.
        for net in [Network::Test, Network::Regtest] {
            assert_eq!(
                derive_address(ABANDON, "", "m/49h/1h/0h/0/0", None, net).unwrap(),
                "2Mww8dCYPUpKHofjgcXcBCEGmniw9CoaiD2"
            );
        }
    }

    #[test]
    fn bip86_vectors() {
        for (path, internal, output, addr) in [
            (
                "m/86'/0'/0'/0/0",
                "cc8a4bc64d897bddc5fbc2f670f7a8ba0b386779106cf1223c6fc5d7cd6fc115",
                "a60869f0dbcf1dc659c9cecbaf8050135ea9e8cdc487053f1dc6880949dc684c",
                "bc1p5cyxnuxmeuwuvkwfem96lqzszd02n6xdcjrs20cac6yqjjwudpxqkedrcr",
            ),
            (
                "m/86'/0'/0'/0/1",
                "83dfe85a3151d2517290da461fe2815591ef69f2b18a2ce63f01697a8b313145",
                "a82f29944d65b86ae6b5e5cc75e294ead6c59391a1edc5e016e3498c67fc7bbb",
                "bc1p4qhjn9zdvkux4e44uhx8tc55attvtyu358kutcqkudyccelu0was9fqzwh",
            ),
            (
                "m/86'/0'/0'/1/0",
                "399f1b2f4393f29a18c937859c5dd8a77350103157eb880f02e8c08214277cef",
                "882d74e5d0572d5a816cef0041a96b6c1de832f6f9676d9605c44d5e9a97d3dc",
                "bc1p3qkhfews2uk44qtvauqyr2ttdsw7svhkl9nkm9s9c3x4ax5h60wqwruhk7",
            ),
        ] {
            let p: [u8; 32] = unhex(internal).unwrap().try_into().unwrap();
            assert_eq!(hex(&taproot_output_key(&p, None).unwrap().0), output);
            assert_eq!(
                derive_address(ABANDON, "", path, None, Network::Main).unwrap(),
                addr
            );
            assert_eq!(
                hex(&address_to_script(addr, Network::Main).unwrap()),
                alloc::format!("5120{output}")
            );
        }
    }

    #[test]
    fn bip44_and_networks() {
        // The widely published first BIP-44 address of the "abandon … about"
        // mnemonic (same key derivation as the vectors above; checks the
        // P2PKH encoding).
        assert_eq!(
            derive_address(ABANDON, "", "m/44h/0h/0h/0/0", None, Network::Main).unwrap(),
            "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
        );
        let a = derive_address(ABANDON, "", "m/84h/1h/0h/0/0", None, Network::Regtest).unwrap();
        assert!(a.starts_with("bcrt1q"), "{a}");
        assert!(address_to_script(&a, Network::Regtest).is_ok());
        assert!(address_to_script(&a, Network::Test).is_err());
        assert!(address_to_script(&a, Network::Main).is_err());
        let t = derive_address(ABANDON, "", "m/86h/1h/0h/0/0", None, Network::Test).unwrap();
        assert!(t.starts_with("tb1p"), "{t}");
        let l = derive_address(ABANDON, "", "m/44h/1h/0h/0/0", None, Network::Regtest).unwrap();
        assert!(l.starts_with('m') || l.starts_with('n'), "{l}");
        assert!(address_to_script("1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA", Network::Test).is_err());
        assert_eq!(ScriptType::parse("Taproot"), Some(ScriptType::P2tr));
    }
}
