//! PSBTs (BIP-174): the unsigned one a scenario hands a device that signs
//! from a file (a Coldcard reading its microSD card), and the check of what
//! comes back. outscript's [`Psbt`](outscript::psbt::Psbt) does the
//! encoding, the finalizer (BIP-174 "Input Finalizer") and the extractor;
//! this adds the shape a scenario wants: a single-key wallet spending
//! made-up coins ([`super::tx::funding_tx`]) that are never broadcast.

use alloc::string::String;
use alloc::vec::Vec;

use outscript::bip32::{DerivationPath, ExtendedPrivKey};
use outscript::psbt::Psbt;

use super::tx::{self, Transaction, TxIn, TxOut};
use super::{Error, Network, ScriptType};

/// One input or change output of [`unsigned`]: the key's path from the
/// master key, and the amount in satoshis. The script type is the one the
/// path's purpose names (44, 49, 84, 86).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owned {
    /// `m/84h/0h/0h/0/0` and the like.
    pub path: String,
    /// Satoshis.
    pub amount: u64,
}

/// An unsigned PSBT and the outputs its inputs spend (one per input, in
/// order), for [`signed_tx`].
#[derive(Debug, Clone)]
pub struct Unsigned {
    /// The PSBT, binary (BIP-174 serialisation, magic `psbt\xff`).
    pub psbt: Vec<u8>,
    /// What each input spends.
    pub spent: Vec<TxOut>,
}

fn key_at(master: &ExtendedPrivKey, path: &str) -> Result<([u8; 33], Vec<u32>), Error> {
    let p = DerivationPath::parse(path)?;
    let indexes: Vec<u32> = p.iter().collect();
    let key = master.derive_path(p)?;
    Ok((key.public_key().serialize_compressed(), indexes))
}

/// The script type of `path`: P2PKH or P2WPKH (the other two need records
/// this does not write: a redeem script, taproot derivations).
fn kind_of(path: &str) -> Result<ScriptType, Error> {
    match ScriptType::for_path(&DerivationPath::parse(path)?) {
        k @ (ScriptType::P2pkh | ScriptType::P2wpkh) => Ok(k),
        k => Err(Error::Unsupported(alloc::format!(
            "a {} input or change output in a PSBT",
            k.format()
        ))),
    }
}

/// The BIP-174 value of a `BIP32_DERIVATION` record: the master key's
/// fingerprint, then each index, little-endian.
fn derivation(fingerprint: [u8; 4], indexes: &[u32]) -> Vec<u8> {
    let mut v = fingerprint.to_vec();
    for i in indexes {
        v.extend_from_slice(&i.to_le_bytes());
    }
    v
}

/// A PSBT spending `inputs` of the wallet `mnemonic` (with `passphrase`)
/// derives, paying `outputs` (address, satoshis) and returning `change` to
/// the same wallet.
///
/// Each input spends output 0 of its own made-up previous transaction
/// ([`tx::funding_tx`], nonce = the input's index), given in full
/// (`NON_WITNESS_UTXO`) and, for segwit, also as `WITNESS_UTXO`; each input
/// and change output carries its `BIP32_DERIVATION` (fingerprint and path),
/// which is how a signer finds its own keys. Version 2, lock time 0,
/// sequence `0xfffffffd`: deterministic, so the same arguments give the same
/// bytes.
pub fn unsigned(
    mnemonic: &str,
    passphrase: &str,
    inputs: &[Owned],
    outputs: &[(String, u64)],
    change: &[Owned],
    network: Network,
) -> Result<Unsigned, Error> {
    let master = ExtendedPrivKey::from_seed(&super::seed(mnemonic, passphrase)?)?;
    let fingerprint = master.fingerprint();
    let mut prevs = Vec::new();
    let mut spent = Vec::new();
    let mut tx_inputs = Vec::new();
    let mut in_keys = Vec::new();
    for (n, i) in inputs.iter().enumerate() {
        let (pubkey, indexes) = key_at(&master, &i.path)?;
        let spk = super::script_pubkey(&pubkey, kind_of(&i.path)?)?;
        let out = tx::txout(i.amount, spk);
        let prev = tx::funding_tx(alloc::vec![out.clone()], n as u32);
        tx_inputs.push(TxIn {
            txid: prev.hash(),
            vout: 0,
            script: Vec::new(),
            sequence: 0xffff_fffd,
            witnesses: Vec::new(),
        });
        prevs.push(prev);
        spent.push(out);
        in_keys.push((pubkey, indexes));
    }
    let mut tx_outputs = Vec::new();
    for (addr, amount) in outputs {
        tx_outputs.push(tx::txout(*amount, super::address_to_script(addr, network)?));
    }
    let mut out_keys = Vec::new();
    for c in change {
        let (pubkey, indexes) = key_at(&master, &c.path)?;
        let spk = super::script_pubkey(&pubkey, kind_of(&c.path)?)?;
        out_keys.push((tx_outputs.len(), pubkey, indexes));
        tx_outputs.push(tx::txout(c.amount, spk));
    }
    let t = Transaction {
        version: 2,
        inputs: tx_inputs,
        outputs: tx_outputs
            .into_iter()
            .enumerate()
            .map(|(n, o)| TxOut { n, ..o })
            .collect(),
        locktime: 0,
    };
    let mut bytes = t.to_psbt()?;
    for (n, ((pubkey, indexes), prev)) in in_keys.iter().zip(&prevs).enumerate() {
        let p = Psbt::parse(&bytes)?;
        bytes = p.set_input_record_to_vec(n, &[0x00], &prev.bytes())?;
        if !matches!(kind_of(&inputs[n].path)?, ScriptType::P2pkh) {
            let p = Psbt::parse(&bytes)?;
            bytes = p.set_witness_utxo_to_vec(n, spent[n].amount.0, &spent[n].script)?;
        }
        let p = Psbt::parse(&bytes)?;
        bytes = p.add_input_bip32_derivation_to_vec(n, pubkey, fingerprint, indexes)?;
    }
    for (n, pubkey, indexes) in &out_keys {
        let mut key = alloc::vec![0x02];
        key.extend_from_slice(pubkey);
        let p = Psbt::parse(&bytes)?;
        bytes = p.set_output_record_to_vec(*n, &key, &derivation(fingerprint, indexes))?;
    }
    Ok(Unsigned { psbt: bytes, spent })
}

/// A PSBT file's bytes as a signer writes them: binary, or the same in
/// Base64 or hex text (BIP-174 names Base64 for text; Coldcard reads and
/// writes all three).
pub fn decode_file(data: &[u8]) -> Result<Vec<u8>, Error> {
    if data.starts_with(b"psbt\xff") {
        return Ok(data.to_vec());
    }
    let text = core::str::from_utf8(data)
        .map_err(|_| Error::Malformed("a PSBT file that is neither binary nor text".into()))?
        .trim();
    if text.len() % 2 == 0 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return super::unhex(text);
    }
    let mut buf = alloc::vec![0u8; text.len()];
    let p = Psbt::from_base64(text, &mut buf)?;
    Ok(p.as_bytes().to_vec())
}

/// The network transaction a signed PSBT makes: finalized here (BIP-174's
/// Input Finalizer, for inputs the signer left unfinalized), then
/// extracted. The caller checks it with [`super::check_transaction`]-style
/// verification against what the inputs spend.
pub fn signed_tx(psbt: &[u8]) -> Result<Transaction, Error> {
    let p = Psbt::parse(psbt)?;
    let finalized = if p.is_finalized() {
        psbt.to_vec()
    } else {
        p.finalize_to_vec()?.0
    };
    let p = Psbt::parse(&finalized)?;
    if !p.is_finalized() {
        return Err(Error::Invalid(
            "the PSBT does not finalize: an input is missing a signature".into(),
        ));
    }
    Ok(Transaction::from_bytes(&p.extract_tx_to_vec()?)?)
}

/// A PSBT spending outputs of the multisig wallet `ms` (one per input, at
/// the subpath given with its amount: `[0, 0]` is the first receive
/// address), paying `outputs` (address, satoshis) and returning `change` to
/// the same wallet at the subpaths given.
///
/// As [`unsigned`]: each input spends output 0 of its own made-up previous
/// transaction (`NON_WITNESS_UTXO`, and `WITNESS_UTXO` for P2WSH), and
/// carries the script (`WITNESS_SCRIPT` for P2WSH, `REDEEM_SCRIPT` for
/// P2SH, both for P2SH-P2WSH) and one `BIP32_DERIVATION` per cosigner, its
/// fingerprint and full path (the setup file's derivation, then the
/// subpath): what a cosigner needs to find its key and to see the change
/// is the wallet's own (BIP-174; the records Coldcard's multisig signing
/// reads, hw-reference wallet-export-formats.md).
pub fn multisig_unsigned(
    ms: &super::multisig::Multisig,
    inputs: &[(Vec<u32>, u64)],
    outputs: &[(String, u64)],
    change: &[(Vec<u32>, u64)],
    network: Network,
) -> Result<Unsigned, Error> {
    use super::multisig::Format;
    let mut prevs = Vec::new();
    let mut spent = Vec::new();
    let mut tx_inputs = Vec::new();
    for (n, (sub, amount)) in inputs.iter().enumerate() {
        let out = tx::txout(*amount, ms.script_pubkey(sub)?);
        let prev = tx::funding_tx(alloc::vec![out.clone()], n as u32);
        tx_inputs.push(TxIn {
            txid: prev.hash(),
            vout: 0,
            script: Vec::new(),
            sequence: 0xffff_fffd,
            witnesses: Vec::new(),
        });
        prevs.push(prev);
        spent.push(out);
    }
    let mut tx_outputs = Vec::new();
    for (addr, amount) in outputs {
        tx_outputs.push(tx::txout(*amount, super::address_to_script(addr, network)?));
    }
    let first_change = tx_outputs.len();
    for (sub, amount) in change {
        tx_outputs.push(tx::txout(*amount, ms.script_pubkey(sub)?));
    }
    let t = Transaction {
        version: 2,
        inputs: tx_inputs,
        outputs: tx_outputs
            .into_iter()
            .enumerate()
            .map(|(n, o)| TxOut { n, ..o })
            .collect(),
        locktime: 0,
    };
    // The scripts (input/output record types: REDEEM_SCRIPT 04/00,
    // WITNESS_SCRIPT 05/01) and the derivations (06/02) of the address at
    // `sub`.
    let records = |sub: &[u32], redeem: u8, witness: u8, deriv: u8| {
        let (script, _) = ms.script(sub)?;
        let mut v: Vec<(Vec<u8>, Vec<u8>)> = Vec::new();
        match ms.format {
            Format::P2sh => v.push((alloc::vec![redeem], script)),
            Format::P2wsh => v.push((alloc::vec![witness], script)),
            Format::P2shP2wsh => {
                let mut p2wsh = alloc::vec![0x00, 32];
                p2wsh.extend_from_slice(&outscript::hash::sha256_once(&script));
                v.push((alloc::vec![redeem], p2wsh));
                v.push((alloc::vec![witness], script));
            }
        }
        for k in &ms.keys {
            let pk = k
                .xpub
                .derive_path(sub.iter().copied())?
                .public_key()
                .serialize_compressed();
            let mut key = alloc::vec![deriv];
            key.extend_from_slice(&pk);
            let mut path = k.path.clone();
            path.extend_from_slice(sub);
            v.push((key, derivation(k.xfp, &path)));
        }
        Ok::<_, Error>(v)
    };
    let mut bytes = t.to_psbt()?;
    for (n, ((sub, _), prev)) in inputs.iter().zip(&prevs).enumerate() {
        let p = Psbt::parse(&bytes)?;
        bytes = p.set_input_record_to_vec(n, &[0x00], &prev.bytes())?;
        if ms.format != Format::P2sh {
            let p = Psbt::parse(&bytes)?;
            bytes = p.set_witness_utxo_to_vec(n, spent[n].amount.0, &spent[n].script)?;
        }
        for (key, value) in records(sub, 0x04, 0x05, 0x06)? {
            let p = Psbt::parse(&bytes)?;
            bytes = p.set_input_record_to_vec(n, &key, &value)?;
        }
    }
    for (k, (sub, _)) in change.iter().enumerate() {
        for (key, value) in records(sub, 0x00, 0x01, 0x02)? {
            let p = Psbt::parse(&bytes)?;
            bytes = p.set_output_record_to_vec(first_change + k, &key, &value)?;
        }
    }
    Ok(Unsigned { psbt: bytes, spent })
}

/// For each input of `psbt`, the path its `BIP32_DERIVATION` records give
/// for the master key `master` (by fingerprint), with the public key there.
/// A public key and its path from the master key.
type KeyPath = ([u8; 33], Vec<u32>);

fn own_keys(psbt: &Psbt<'_>, master: &ExtendedPrivKey) -> Result<Vec<KeyPath>, Error> {
    let fp = master.fingerprint();
    let mut keys = Vec::new();
    for (n, input) in psbt.inputs().enumerate() {
        let found = input
            .map()
            .records_of(0x06)
            .find(|r| r.value.len() >= 4 && r.value[..4] == fp)
            .ok_or_else(|| {
                Error::Invalid(alloc::format!(
                    "input {n} has no key of fingerprint {}",
                    super::hex(&fp)
                ))
            })?;
        let path: Vec<u32> = found.value[4..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();
        let key = master.derive_path(path.iter().copied())?;
        let pk = key.public_key().serialize_compressed();
        if found.key_data() != pk {
            return Err(Error::Invalid(alloc::format!(
                "input {n}: the key recorded for {} is not the one its path derives",
                super::hex(&fp)
            )));
        }
        keys.push((pk, path));
    }
    Ok(keys)
}

/// That every input of `psbt` holds exactly one partial signature, made by
/// the key the wallet `mnemonic` derives at the path the input records for
/// it: a cosigner's partially signed result. Returns the number of inputs.
/// Whether the signature is *valid* is shown by [`cosign`] and
/// [`signed_tx`]: the script interpreter checks it when the transaction
/// that needs it is verified.
pub fn signed_by(psbt: &[u8], mnemonic: &str, passphrase: &str) -> Result<usize, Error> {
    let p = Psbt::parse(psbt)?;
    let master = ExtendedPrivKey::from_seed(&super::seed(mnemonic, passphrase)?)?;
    let keys = own_keys(&p, &master)?;
    for (n, (input, (pk, _))) in p.inputs().zip(&keys).enumerate() {
        let sigs: Vec<_> = input.partial_sigs().collect();
        if sigs.len() != 1 || sigs[0].0 != pk {
            return Err(Error::Invalid(alloc::format!(
                "input {n} has {} partial signature(s){}",
                sigs.len(),
                if input.partial_sig(pk).is_some() {
                    ""
                } else {
                    ", none by the expected key"
                }
            )));
        }
    }
    Ok(keys.len())
}

/// `psbt` with every input also signed by the wallet `mnemonic` (a second
/// cosigner), at the paths its `BIP32_DERIVATION` records give for it
/// (outscript's BIP-174 Signer).
pub fn cosign(psbt: &[u8], mnemonic: &str, passphrase: &str) -> Result<Vec<u8>, Error> {
    let master = ExtendedPrivKey::from_seed(&super::seed(mnemonic, passphrase)?)?;
    let mut bytes = psbt.to_vec();
    let keys = own_keys(&Psbt::parse(&bytes)?, &master)?;
    for (n, (_, path)) in keys.iter().enumerate() {
        let key = master.derive_path(path.iter().copied())?;
        let p = Psbt::parse(&bytes)?;
        bytes = p.sign_input_to_vec(n, key.private_key())?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// BIP-39's all-zero-entropy mnemonic; its BIP-84 addresses are the
    /// BIP-84 test vectors.
    const ABANDON: &str = "abandon abandon abandon abandon abandon abandon \
                           abandon abandon abandon abandon abandon about";

    fn owned(path: &str, amount: u64) -> Owned {
        Owned {
            path: path.into(),
            amount,
        }
    }

    #[test]
    fn an_unsigned_psbt_signs_finalizes_and_verifies() {
        let u = unsigned(
            ABANDON,
            "",
            &[owned("m/84h/0h/0h/0/0", 100_000)],
            &[("bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g".into(), 60_000)],
            &[owned("m/84h/0h/0h/1/0", 39_000)],
            Network::Main,
        )
        .unwrap();
        // The input spends the BIP-84 vector's first receive address.
        assert_eq!(
            super::super::script_to_address(&u.spent[0].script, Network::Main).unwrap(),
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
        );
        let p = Psbt::parse(&u.psbt).unwrap();
        assert!(!p.is_finalized());
        // Unsigned, it does not finalize.
        assert!(signed_tx(&u.psbt).is_err());
        let key = super::super::derive_key(ABANDON, "", "m/84h/0h/0h/0/0").unwrap();
        let (signed, n) = p.sign_to_vec(key.private_key()).unwrap();
        assert_eq!(n, 1);
        let t = signed_tx(&signed).unwrap();
        tx::verify(&t, &u.spent).unwrap();
        assert_eq!(tx::fee(&t, &u.spent).unwrap(), 1_000);
        // The same file as text reads the same.
        let hex = super::super::hex(&signed);
        assert_eq!(decode_file(hex.as_bytes()).unwrap(), signed);
        assert_eq!(decode_file(&signed).unwrap(), signed);
    }

    /// The 2-of-3 P2WSH wallet of `scenarios/coldcard-mk3/multisig.txt`.
    const MULTISIG: &str = include_str!("../../../scenarios/coldcard-mk3/multisig.txt");
    const LEGAL: &str =
        "legal winner thank year wave sausage worth useful legal winner thank yellow";
    const LETTER: &str =
        "letter advice cage absurd amount doctor acoustic avoid letter advice cage above";

    #[test]
    fn a_multisig_psbt_takes_two_cosigners_and_verifies() {
        let ms = super::super::multisig::Multisig::parse(MULTISIG).unwrap();
        let u = multisig_unsigned(
            &ms,
            &[(alloc::vec![0, 0], 100_000)],
            &[("bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4".into(), 60_000)],
            &[(alloc::vec![1, 0], 39_000)],
            Network::Main,
        )
        .unwrap();
        assert_eq!(
            super::super::script_to_address(&u.spent[0].script, Network::Main).unwrap(),
            ms.address(&[0, 0], Network::Main).unwrap()
        );
        // No signature yet: nobody's partial result, and no transaction.
        assert!(signed_by(&u.psbt, ABANDON, "").is_err());
        assert!(signed_tx(&u.psbt).is_err());
        // One cosigner: its signature, and still short of the threshold.
        let one = cosign(&u.psbt, ABANDON, "").unwrap();
        assert_eq!(signed_by(&one, ABANDON, "").unwrap(), 1);
        assert!(signed_by(&one, LEGAL, "").is_err());
        assert!(signed_tx(&one).is_err());
        // A second: the transaction finalizes and its input verifies.
        let two = cosign(&one, LETTER, "").unwrap();
        let t = signed_tx(&two).unwrap();
        tx::verify(&t, &u.spent).unwrap();
        assert_eq!(tx::fee(&t, &u.spent).unwrap(), 1_000);
        // A key that is not a cosigner's has nothing to sign with.
        assert!(
            cosign(
                &u.psbt,
                "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
                ""
            )
            .is_err()
        );
    }
}
