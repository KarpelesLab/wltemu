//! Transactions: the serialisation, the three signature hashes, and the
//! check of each input's signature against the output it spends.
//!
//! - Serialisation: the P2P `tx` message, with BIP-144's segwit form
//!   (`marker 00, flag 01`, a witness stack per input after the outputs).
//! - Legacy signature hash: Bitcoin Core's `SignatureHash` before segwit (the
//!   transaction copied with every scriptSig emptied but the signed input's,
//!   which gets the script code; `SIGHASH_NONE`, `SIGHASH_SINGLE` (with its
//!   "1" for an input past the last output) and `ANYONECANPAY` applied; the
//!   hash type appended; double SHA-256). `OP_CODESEPARATOR` and
//!   `FindAndDelete` are not modelled: no single-key output uses them.
//! - Segwit v0: BIP-143.
//! - Taproot key path: BIP-341 §"Common signature message" with
//!   `ext_flag = 0`, hashed with the tag `TapSighash`; all seven hash types
//!   and the annex.
//!
//! [`Transaction::verify_input`] checks P2PK, P2PKH, P2SH-P2WPKH, P2WPKH
//! (ECDSA, strict DER per BIP-66, low S per BIP-146, compressed keys in
//! segwit per BIP-143's policy) and P2TR key-path spends (BIP-340 Schnorr).
//! Script-path spends, P2WSH and bare multisig are reported as unsupported,
//! not passed.

use alloc::string::String;
use alloc::vec::Vec;

use purecrypto::ec::Secp256k1EcdsaSignature;
use purecrypto::ec::secp256k1_ecdsa::Secp256k1EcdsaPublicKey;

use super::address::{Script, ScriptType, p2pkh_script};
use super::encoding::{Reader, hex, put_bytes, put_compact, unhex};
use super::{Error, hash160, sha256, sha256d, tagged_hash};

/// `SIGHASH_ALL`.
pub const SIGHASH_ALL: u32 = 1;
/// `SIGHASH_NONE`.
pub const SIGHASH_NONE: u32 = 2;
/// `SIGHASH_SINGLE`.
pub const SIGHASH_SINGLE: u32 = 3;
/// `SIGHASH_ANYONECANPAY`, or-ed with one of the three.
pub const SIGHASH_ANYONECANPAY: u32 = 0x80;
/// BIP-341's `SIGHASH_DEFAULT`: `ALL`, written as a 64-byte signature.
pub const SIGHASH_DEFAULT: u32 = 0;

/// A reference to a previous output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutPoint {
    /// The transaction id, in internal (serialised) byte order: reversed
    /// from how it is shown.
    pub txid: [u8; 32],
    /// The output index.
    pub vout: u32,
}

/// An input.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TxIn {
    /// The output it spends.
    pub prevout: OutPoint,
    /// The unlocking script.
    pub script_sig: Vec<u8>,
    /// `nSequence`.
    pub sequence: u32,
    /// The witness stack (empty for a legacy input).
    pub witness: Vec<Vec<u8>>,
}

/// An output; also what an input spends.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TxOut {
    /// The amount, in satoshis.
    pub value: u64,
    /// The locking script.
    pub script_pubkey: Vec<u8>,
}

/// A transaction.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Transaction {
    /// `nVersion` (signed in Bitcoin Core; kept as its bits).
    pub version: u32,
    /// The inputs.
    pub inputs: Vec<TxIn>,
    /// The outputs.
    pub outputs: Vec<TxOut>,
    /// `nLockTime`.
    pub lock_time: u32,
}

/// Show a txid: hex of the bytes reversed.
pub fn txid_to_hex(txid: &[u8; 32]) -> String {
    let mut r = *txid;
    r.reverse();
    hex(&r)
}

/// A txid as shown (reversed hex) to internal byte order.
pub fn txid_from_hex(s: &str) -> Result<[u8; 32], Error> {
    let mut t = super::encoding::unhex32(s)?;
    t.reverse();
    Ok(t)
}

fn put_out(v: &mut Vec<u8>, o: &TxOut) {
    v.extend_from_slice(&o.value.to_le_bytes());
    put_bytes(v, &o.script_pubkey);
}

fn put_outpoint(v: &mut Vec<u8>, p: &OutPoint) {
    v.extend_from_slice(&p.txid);
    v.extend_from_slice(&p.vout.to_le_bytes());
}

/// The data pushes of a push-only script (`OP_0`, direct pushes,
/// `OP_PUSHDATA1/2/4`); anything else is an error.
pub fn script_pushes(script: &[u8]) -> Result<Vec<&[u8]>, Error> {
    let mut r = Reader::new(script);
    let mut out = Vec::new();
    while r.remaining() > 0 {
        let op = r.u8()?;
        let n = match op {
            0x00 => 0,
            0x01..=0x4b => usize::from(op),
            0x4c => usize::from(r.u8()?),
            0x4d => usize::from(u16::from_le_bytes(r.array()?)),
            0x4e => r.u32()? as usize,
            _ => {
                return Err(Error::Unsupported(alloc::format!(
                    "scriptSig opcode {op:#04x} (only pushes are understood)"
                )));
            }
        };
        out.push(r.take(n)?);
    }
    Ok(out)
}

/// What [`Transaction::verify_input`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputCheck {
    /// The kind of output spent.
    pub kind: SpendKind,
    /// The key that signed (SEC 1 for ECDSA, x-only for taproot).
    pub pubkey: Vec<u8>,
    /// The signature's hash type.
    pub hash_type: u32,
    /// The signature hash it signed.
    pub sighash: [u8; 32],
}

/// The kinds of spend [`Transaction::verify_input`] understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpendKind {
    /// Bare pay-to-pubkey (legacy sighash).
    P2pk,
    /// One of the single-key script types.
    Single(ScriptType),
}

fn ecdsa_check(
    sig: &[u8],
    pubkey: &[u8],
    digest_for: impl FnOnce(u32) -> [u8; 32],
) -> Result<(u32, [u8; 32]), Error> {
    let (&ht, der) = sig
        .split_last()
        .ok_or_else(|| Error::Invalid("empty signature".into()))?;
    let ht = u32::from(ht);
    if !matches!(ht & !SIGHASH_ANYONECANPAY, 1..=3) {
        return Err(Error::Invalid(alloc::format!(
            "undefined hash type {ht:#x}"
        )));
    }
    let s = Secp256k1EcdsaSignature::from_der(der)
        .map_err(|_| Error::Invalid("signature is not strict DER (BIP-66)".into()))?;
    if !s.is_low_s() {
        return Err(Error::Invalid("signature has a high S (BIP-146)".into()));
    }
    let k = Secp256k1EcdsaPublicKey::from_sec1(pubkey)
        .map_err(|_| Error::Invalid("public key is not a valid point".into()))?;
    let digest = digest_for(ht);
    k.verify_prehash(&digest, &s)
        .map_err(|_| Error::Invalid("ECDSA signature does not verify".into()))?;
    Ok((ht, digest))
}

impl Transaction {
    /// Parse a serialised transaction (legacy or BIP-144 segwit). The whole
    /// input must be consumed.
    pub fn parse(bytes: &[u8]) -> Result<Transaction, Error> {
        let mut r = Reader::new(bytes);
        let version = r.u32()?;
        let mut segwit = false;
        if r.peek() == Some(0) {
            r.u8()?;
            if r.u8()? != 1 {
                return Err(Error::Malformed("segwit flag is not 1".into()));
            }
            segwit = true;
        }
        let n_in = r.compact()?;
        let mut inputs = Vec::new();
        for _ in 0..n_in {
            let txid = r.array()?;
            let vout = r.u32()?;
            let script_sig = r.bytes()?.to_vec();
            let sequence = r.u32()?;
            inputs.push(TxIn {
                prevout: OutPoint { txid, vout },
                script_sig,
                sequence,
                witness: Vec::new(),
            });
        }
        let n_out = r.compact()?;
        let mut outputs = Vec::new();
        for _ in 0..n_out {
            let value = r.u64()?;
            let script_pubkey = r.bytes()?.to_vec();
            outputs.push(TxOut {
                value,
                script_pubkey,
            });
        }
        if segwit {
            for i in &mut inputs {
                let n = r.compact()?;
                for _ in 0..n {
                    i.witness.push(r.bytes()?.to_vec());
                }
            }
            if inputs.iter().all(|i| i.witness.is_empty()) {
                return Err(Error::Malformed(
                    "segwit serialisation with no witness (BIP-144)".into(),
                ));
            }
        }
        let lock_time = r.u32()?;
        if r.remaining() != 0 {
            return Err(Error::Malformed(alloc::format!(
                "{} bytes after the transaction",
                r.remaining()
            )));
        }
        if inputs.is_empty() {
            return Err(Error::Malformed("no inputs".into()));
        }
        Ok(Transaction {
            version,
            inputs,
            outputs,
            lock_time,
        })
    }

    /// [`Transaction::parse`] from hex.
    pub fn from_hex(s: &str) -> Result<Transaction, Error> {
        Transaction::parse(&unhex(s)?)
    }

    /// Whether any input has a witness.
    pub fn has_witness(&self) -> bool {
        self.inputs.iter().any(|i| !i.witness.is_empty())
    }

    fn put(&self, v: &mut Vec<u8>, witness: bool) {
        let witness = witness && self.has_witness();
        v.extend_from_slice(&self.version.to_le_bytes());
        if witness {
            v.extend_from_slice(&[0, 1]);
        }
        put_compact(v, self.inputs.len() as u64);
        for i in &self.inputs {
            put_outpoint(v, &i.prevout);
            put_bytes(v, &i.script_sig);
            v.extend_from_slice(&i.sequence.to_le_bytes());
        }
        put_compact(v, self.outputs.len() as u64);
        for o in &self.outputs {
            put_out(v, o);
        }
        if witness {
            for i in &self.inputs {
                put_compact(v, i.witness.len() as u64);
                for w in &i.witness {
                    put_bytes(v, w);
                }
            }
        }
        v.extend_from_slice(&self.lock_time.to_le_bytes());
    }

    /// The serialisation, with witnesses when there are any.
    pub fn serialize(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.put(&mut v, true);
        v
    }

    /// The serialisation without witnesses (what the txid hashes).
    pub fn serialize_legacy(&self) -> Vec<u8> {
        let mut v = Vec::new();
        self.put(&mut v, false);
        v
    }

    /// The txid (internal byte order).
    pub fn txid(&self) -> [u8; 32] {
        sha256d(&self.serialize_legacy())
    }

    /// The txid as shown (reversed hex), as `getrawtransaction` takes it.
    pub fn txid_hex(&self) -> String {
        txid_to_hex(&self.txid())
    }

    /// The wtxid (BIP-141), internal byte order.
    pub fn wtxid(&self) -> [u8; 32] {
        sha256d(&self.serialize())
    }

    /// The virtual size (BIP-141: weight / 4, rounded up).
    pub fn vsize(&self) -> usize {
        let base = self.serialize_legacy().len();
        let total = self.serialize().len();
        (base * 3 + total).div_ceil(4)
    }

    /// The fee: what `spent` (one per input, in order) holds less what the
    /// outputs pay.
    pub fn fee(&self, spent: &[TxOut]) -> Result<u64, Error> {
        self.check_spent(spent)?;
        let inp: u64 = spent.iter().map(|o| o.value).sum();
        let out: u64 = self.outputs.iter().map(|o| o.value).sum();
        inp.checked_sub(out)
            .ok_or_else(|| Error::Invalid(alloc::format!("outputs pay {out}, inputs hold {inp}")))
    }

    fn check_spent(&self, spent: &[TxOut]) -> Result<(), Error> {
        if spent.len() != self.inputs.len() {
            return Err(Error::Invalid(alloc::format!(
                "{} spent outputs for {} inputs",
                spent.len(),
                self.inputs.len()
            )));
        }
        Ok(())
    }

    fn index(&self, input: usize) -> Result<&TxIn, Error> {
        self.inputs
            .get(input)
            .ok_or_else(|| Error::Invalid(alloc::format!("no input {input}")))
    }

    /// The legacy signature hash of `input` with `script_code` (the spent
    /// output's script for P2PKH and P2PK).
    pub fn sighash_legacy(
        &self,
        input: usize,
        script_code: &[u8],
        hash_type: u32,
    ) -> Result<[u8; 32], Error> {
        self.index(input)?;
        let base = hash_type & 0x1f;
        if base == SIGHASH_SINGLE && input >= self.outputs.len() {
            // Bitcoin Core's historical answer: the number one.
            let mut one = [0u8; 32];
            one[0] = 1;
            return Ok(one);
        }
        let mut tx = self.clone();
        for (i, inp) in tx.inputs.iter_mut().enumerate() {
            inp.witness.clear();
            inp.script_sig = if i == input {
                script_code.to_vec()
            } else {
                Vec::new()
            };
            if i != input && (base == SIGHASH_NONE || base == SIGHASH_SINGLE) {
                inp.sequence = 0;
            }
        }
        if base == SIGHASH_NONE {
            tx.outputs.clear();
        } else if base == SIGHASH_SINGLE {
            tx.outputs.truncate(input + 1);
            for o in &mut tx.outputs[..input] {
                o.value = u64::MAX;
                o.script_pubkey.clear();
            }
        }
        if hash_type & SIGHASH_ANYONECANPAY != 0 {
            tx.inputs = alloc::vec![tx.inputs.swap_remove(input)];
        }
        let mut v = tx.serialize_legacy();
        v.extend_from_slice(&hash_type.to_le_bytes());
        Ok(sha256d(&v))
    }

    /// The BIP-143 signature hash of `input`, which spends `amount` under
    /// `script_code` (`OP_DUP OP_HASH160 <h> OP_EQUALVERIFY OP_CHECKSIG` for
    /// P2WPKH).
    pub fn sighash_segwit_v0(
        &self,
        input: usize,
        script_code: &[u8],
        amount: u64,
        hash_type: u32,
    ) -> Result<[u8; 32], Error> {
        let this = self.index(input)?;
        let base = hash_type & 0x1f;
        let acp = hash_type & SIGHASH_ANYONECANPAY != 0;
        let mut prevouts = Vec::new();
        let mut sequences = Vec::new();
        for i in &self.inputs {
            put_outpoint(&mut prevouts, &i.prevout);
            sequences.extend_from_slice(&i.sequence.to_le_bytes());
        }
        let hash_prevouts = if acp { [0; 32] } else { sha256d(&prevouts) };
        let hash_sequence = if acp || base == SIGHASH_SINGLE || base == SIGHASH_NONE {
            [0; 32]
        } else {
            sha256d(&sequences)
        };
        let hash_outputs = if base != SIGHASH_SINGLE && base != SIGHASH_NONE {
            let mut v = Vec::new();
            for o in &self.outputs {
                put_out(&mut v, o);
            }
            sha256d(&v)
        } else if base == SIGHASH_SINGLE && input < self.outputs.len() {
            let mut v = Vec::new();
            put_out(&mut v, &self.outputs[input]);
            sha256d(&v)
        } else {
            [0; 32]
        };
        let mut m = Vec::with_capacity(160 + script_code.len());
        m.extend_from_slice(&self.version.to_le_bytes());
        m.extend_from_slice(&hash_prevouts);
        m.extend_from_slice(&hash_sequence);
        put_outpoint(&mut m, &this.prevout);
        put_bytes(&mut m, script_code);
        m.extend_from_slice(&amount.to_le_bytes());
        m.extend_from_slice(&this.sequence.to_le_bytes());
        m.extend_from_slice(&hash_outputs);
        m.extend_from_slice(&self.lock_time.to_le_bytes());
        m.extend_from_slice(&hash_type.to_le_bytes());
        Ok(sha256d(&m))
    }

    /// BIP-341's `SigMsg(hash_type, 0)` for a key-path spend of `input`:
    /// `spent` is every input's spent output, in order. `annex` includes its
    /// `0x50` byte.
    pub fn taproot_sigmsg(
        &self,
        input: usize,
        spent: &[TxOut],
        hash_type: u32,
        annex: Option<&[u8]>,
    ) -> Result<Vec<u8>, Error> {
        let this = self.index(input)?;
        self.check_spent(spent)?;
        if !matches!(hash_type, 0x00..=0x03 | 0x81..=0x83) {
            return Err(Error::Invalid(alloc::format!(
                "undefined taproot hash type {hash_type:#x}"
            )));
        }
        let out_type = if hash_type == SIGHASH_DEFAULT {
            SIGHASH_ALL
        } else {
            hash_type & 3
        };
        let acp = hash_type & SIGHASH_ANYONECANPAY != 0;
        let mut m = Vec::with_capacity(256);
        m.push(hash_type as u8);
        m.extend_from_slice(&self.version.to_le_bytes());
        m.extend_from_slice(&self.lock_time.to_le_bytes());
        if !acp {
            let (mut p, mut a, mut s, mut q) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
            for (i, o) in self.inputs.iter().zip(spent) {
                put_outpoint(&mut p, &i.prevout);
                a.extend_from_slice(&o.value.to_le_bytes());
                put_bytes(&mut s, &o.script_pubkey);
                q.extend_from_slice(&i.sequence.to_le_bytes());
            }
            for d in [p, a, s, q] {
                m.extend_from_slice(&sha256(&d));
            }
        }
        if out_type == SIGHASH_ALL {
            let mut v = Vec::new();
            for o in &self.outputs {
                put_out(&mut v, o);
            }
            m.extend_from_slice(&sha256(&v));
        }
        m.push(u8::from(annex.is_some()));
        if acp {
            put_outpoint(&mut m, &this.prevout);
            m.extend_from_slice(&spent[input].value.to_le_bytes());
            put_bytes(&mut m, &spent[input].script_pubkey);
            m.extend_from_slice(&this.sequence.to_le_bytes());
        } else {
            m.extend_from_slice(&(input as u32).to_le_bytes());
        }
        if let Some(a) = annex {
            let mut v = Vec::new();
            put_bytes(&mut v, a);
            m.extend_from_slice(&sha256(&v));
        }
        if out_type == SIGHASH_SINGLE {
            let o = self
                .outputs
                .get(input)
                .ok_or_else(|| Error::Invalid("SIGHASH_SINGLE with no matching output".into()))?;
            let mut v = Vec::new();
            put_out(&mut v, o);
            m.extend_from_slice(&sha256(&v));
        }
        Ok(m)
    }

    /// The BIP-341 key-path signature hash:
    /// `hash_TapSighash(0x00 ‖ SigMsg(hash_type, 0))`.
    pub fn sighash_taproot(
        &self,
        input: usize,
        spent: &[TxOut],
        hash_type: u32,
        annex: Option<&[u8]>,
    ) -> Result<[u8; 32], Error> {
        let m = self.taproot_sigmsg(input, spent, hash_type, annex)?;
        Ok(tagged_hash("TapSighash", &[&[0], &m]))
    }

    /// Check `input`'s signature against the output it spends; `spent` is
    /// every input's spent output, in order (taproot hashes them all).
    pub fn verify_input(&self, input: usize, spent: &[TxOut]) -> Result<InputCheck, Error> {
        let this = self.index(input)?;
        self.check_spent(spent)?;
        let prev = &spent[input];
        let w = &this.witness;
        let need_empty_sig = |what: &str| {
            if this.script_sig.is_empty() {
                Ok(())
            } else {
                Err(Error::Invalid(alloc::format!(
                    "{what} input with a scriptSig"
                )))
            }
        };
        let segwit_v0 = |h: &[u8; 20], kind: ScriptType| -> Result<InputCheck, Error> {
            let [sig, pk] = &w[..] else {
                return Err(Error::Invalid(alloc::format!(
                    "P2WPKH witness has {} items, not 2",
                    w.len()
                )));
            };
            if pk.len() != 33 {
                return Err(Error::Invalid("uncompressed key in a segwit input".into()));
            }
            if hash160(pk) != *h {
                return Err(Error::Invalid(
                    "the witness key is not the one the output pays".into(),
                ));
            }
            let code = p2pkh_script(h);
            let (hash_type, sighash) = ecdsa_check(sig, pk, |ht| {
                self.sighash_segwit_v0(input, &code, prev.value, ht)
                    .unwrap_or([0; 32])
            })?;
            Ok(InputCheck {
                kind: SpendKind::Single(kind),
                pubkey: pk.clone(),
                hash_type,
                sighash,
            })
        };
        match Script::classify(&prev.script_pubkey) {
            Script::P2pk(pk) => {
                let pushes = script_pushes(&this.script_sig)?;
                let [sig] = &pushes[..] else {
                    return Err(Error::Invalid("P2PK scriptSig is not one push".into()));
                };
                let (hash_type, sighash) = ecdsa_check(sig, &pk, |ht| {
                    self.sighash_legacy(input, &prev.script_pubkey, ht)
                        .unwrap_or([0; 32])
                })?;
                Ok(InputCheck {
                    kind: SpendKind::P2pk,
                    pubkey: pk,
                    hash_type,
                    sighash,
                })
            }
            Script::P2pkh(h) => {
                let pushes = script_pushes(&this.script_sig)?;
                let [sig, pk] = &pushes[..] else {
                    return Err(Error::Invalid("P2PKH scriptSig is not two pushes".into()));
                };
                if hash160(pk) != h {
                    return Err(Error::Invalid(
                        "the scriptSig key is not the one the output pays".into(),
                    ));
                }
                let (hash_type, sighash) = ecdsa_check(sig, pk, |ht| {
                    self.sighash_legacy(input, &prev.script_pubkey, ht)
                        .unwrap_or([0; 32])
                })?;
                Ok(InputCheck {
                    kind: SpendKind::Single(ScriptType::P2pkh),
                    pubkey: pk.to_vec(),
                    hash_type,
                    sighash,
                })
            }
            Script::P2sh(h) => {
                let pushes = script_pushes(&this.script_sig)?;
                let [redeem] = &pushes[..] else {
                    return Err(Error::Invalid("P2SH scriptSig is not one push".into()));
                };
                if hash160(redeem) != h {
                    return Err(Error::Invalid(
                        "the redeem script is not the one the output pays".into(),
                    ));
                }
                match Script::classify(redeem) {
                    Script::P2wpkh(h2) => segwit_v0(&h2, ScriptType::P2shP2wpkh),
                    _ => Err(Error::Unsupported("P2SH other than P2SH-P2WPKH".into())),
                }
            }
            Script::P2wpkh(h) => {
                need_empty_sig("P2WPKH")?;
                segwit_v0(&h, ScriptType::P2wpkh)
            }
            Script::P2tr(q) => {
                need_empty_sig("P2TR")?;
                let (stack, annex) = match &w[..] {
                    [rest @ .., a] if !rest.is_empty() && a.first() == Some(&0x50) => {
                        (rest, Some(&a[..]))
                    }
                    s => (s, None),
                };
                let [sig] = stack else {
                    return Err(Error::Unsupported(
                        "taproot script-path spend (only the key path is checked)".into(),
                    ));
                };
                let (rs, hash_type) = match sig.len() {
                    64 => (&sig[..], SIGHASH_DEFAULT),
                    65 if sig[64] != 0 => (&sig[..64], u32::from(sig[64])),
                    _ => {
                        return Err(Error::Invalid(alloc::format!(
                            "taproot signature of {} bytes",
                            sig.len()
                        )));
                    }
                };
                let sighash = self.sighash_taproot(input, spent, hash_type, annex)?;
                let rs: &[u8; 64] = rs.try_into().unwrap_or(&[0; 64]);
                purecrypto::ec::secp256k1::schnorr::verify(&q, &sighash, rs)
                    .map_err(|_| Error::Invalid("Schnorr signature does not verify".into()))?;
                Ok(InputCheck {
                    kind: SpendKind::Single(ScriptType::P2tr),
                    pubkey: q.to_vec(),
                    hash_type,
                    sighash,
                })
            }
            Script::P2wsh(_) => Err(Error::Unsupported("P2WSH spends".into())),
            Script::Witness(v, _) => Err(Error::Unsupported(alloc::format!(
                "witness version {v} spends"
            ))),
            Script::Other => Err(Error::Unsupported(alloc::format!(
                "spending script {}",
                hex(&prev.script_pubkey)
            ))),
        }
    }

    /// [`Transaction::verify_input`] for every input; the first failure is
    /// returned with its input's index.
    pub fn verify(&self, spent: &[TxOut]) -> Result<Vec<InputCheck>, Error> {
        self.check_spent(spent)?;
        (0..self.inputs.len())
            .map(|i| {
                self.verify_input(i, spent).map_err(|e| match e {
                    Error::Invalid(m) => Error::Invalid(alloc::format!("input {i}: {m}")),
                    Error::Unsupported(m) => Error::Unsupported(alloc::format!("input {i}: {m}")),
                    e => e,
                })
            })
            .collect()
    }
}

/// A made-up transaction that pays `outputs`: one input from an outpoint
/// that exists nowhere (its txid is `SHA-256("wltemu funding" ‖ nonce)`), so
/// a scenario can hand a device a previous transaction to spend that will
/// never be broadcast. Version 2, lock time 0, deterministic.
pub fn funding_tx(outputs: Vec<TxOut>, nonce: u32) -> Transaction {
    let mut seed = b"wltemu funding".to_vec();
    seed.extend_from_slice(&nonce.to_le_bytes());
    Transaction {
        version: 2,
        inputs: alloc::vec![TxIn {
            prevout: OutPoint {
                txid: sha256(&seed),
                vout: 0,
            },
            script_sig: Vec::new(),
            sequence: 0xffff_ffff,
            witness: Vec::new(),
        }],
        outputs,
        lock_time: 0,
    }
}

/// [`funding_tx`] paying `amount` satoshis to `address` on `network`.
pub fn funding_tx_to(
    address: &str,
    amount: u64,
    network: super::Network,
    nonce: u32,
) -> Result<Transaction, Error> {
    let script_pubkey = super::address::address_to_script(address, network)?;
    Ok(funding_tx(
        alloc::vec![TxOut {
            value: amount,
            script_pubkey,
        }],
        nonce,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drive::btc::encoding::unhex;

    /// The transaction with every scriptSig and witness emptied: what it
    /// was before signing.
    fn stripped(t: &Transaction) -> Transaction {
        let mut t = t.clone();
        for i in &mut t.inputs {
            i.script_sig.clear();
            i.witness.clear();
        }
        t
    }

    fn out(value: u64, spk: &str) -> TxOut {
        TxOut {
            value,
            script_pubkey: unhex(spk).unwrap(),
        }
    }

    /// BIP-143, "Native P2WPKH": input 0 spends a P2PK (legacy sighash),
    /// input 1 a P2WPKH.
    #[test]
    fn bip143_native_p2wpkh() {
        let unsigned = Transaction::from_hex("0100000002fff7f7881a8099afa6940d42d1e7f6362bec38171ea3edf433541db4e4ad969f0000000000eeffffffef51e1b804cc89d182d279655c3aa89e815b1b309fe287d9b2b55d57b90ec68a0100000000ffffffff02202cb206000000001976a9148280b37df378db99f66f85c95a783a76ac7a6d5988ac9093510d000000001976a9143bde42dbee7e4dbe6a21b2d50ce2f0167faa815988ac11000000").unwrap();
        let code = unhex("76a9141d0f172a0ecb48aee1be1f2687d2963ae33f71a188ac").unwrap();
        assert_eq!(
            hex(&unsigned
                .sighash_segwit_v0(1, &code, 600_000_000, 1)
                .unwrap()),
            "c37af31116d1b27caf68aae9e3ac82f1477929014d5b917657d0eb49478cb670"
        );
        let signed_hex = "01000000000102fff7f7881a8099afa6940d42d1e7f6362bec38171ea3edf433541db4e4ad969f00000000494830450221008b9d1dc26ba6a9cb62127b02742fa9d754cd3bebf337f7a55d114c8e5cdd30be022040529b194ba3f9281a99f2b1c0a19c0489bc22ede944ccf4ecbab4cc618ef3ed01eeffffffef51e1b804cc89d182d279655c3aa89e815b1b309fe287d9b2b55d57b90ec68a0100000000ffffffff02202cb206000000001976a9148280b37df378db99f66f85c95a783a76ac7a6d5988ac9093510d000000001976a9143bde42dbee7e4dbe6a21b2d50ce2f0167faa815988ac000247304402203609e17b84f6a7d30c80bfa610b5b4542f32a8a0d5447a12fb1366d7f01cc44a0220573a954c4518331561406f90300e8f3358f51928d43c212a8caed02de67eebee0121025476c2e83188368da1ff3e292e7acafcdb3566bb0ad253f62fc70f07aeee635711000000";
        let signed = Transaction::from_hex(signed_hex).unwrap();
        assert_eq!(hex(&signed.serialize()), signed_hex);
        assert_eq!(stripped(&signed), unsigned);
        let spent = [
            out(
                625_000_000,
                "2103c9f4836b9a4f77fc0d81f7bcb01b7f1b35916864b9476c241ce9fc198bd25432ac",
            ),
            out(600_000_000, "00141d0f172a0ecb48aee1be1f2687d2963ae33f71a1"),
        ];
        let checks = signed.verify(&spent).unwrap();
        assert_eq!(checks[0].kind, SpendKind::P2pk);
        assert_eq!(checks[1].kind, SpendKind::Single(ScriptType::P2wpkh));
        assert_eq!(
            hex(&checks[1].sighash),
            "c37af31116d1b27caf68aae9e3ac82f1477929014d5b917657d0eb49478cb670"
        );
        // The wrong amount changes the BIP-143 digest.
        let mut wrong = spent.clone();
        wrong[1].value -= 1;
        assert!(signed.verify_input(1, &wrong).is_err());
        assert_eq!(
            signed.fee(&spent).unwrap(),
            1_225_000_000 - 112_340_000 - 223_450_000
        );
    }

    /// BIP-143, "P2SH-P2WPKH".
    #[test]
    fn bip143_p2sh_p2wpkh() {
        let signed = Transaction::from_hex("01000000000101db6b1b20aa0fd7b23880be2ecbd4a98130974cf4748fb66092ac4d3ceb1a5477010000001716001479091972186c449eb1ded22b78e40d009bdf0089feffffff02b8b4eb0b000000001976a914a457b684d7f0d539a46a45bbc043f35b59d0d96388ac0008af2f000000001976a914fd270b1ee6abcaea97fea7ad0402e8bd8ad6d77c88ac02473044022047ac8e878352d3ebbde1c94ce3a10d057c24175747116f8288e5d794d12d482f0220217f36a485cae903c713331d877c1f64677e3622ad4010726870540656fe9dcb012103ad1d8e89212f0b92c74d23bb710c00662ad1470198ac48c43f7d6f93a2a2687392040000").unwrap();
        let spent = [out(
            1_000_000_000,
            "a9144733f37cf4db86fbc2efed2500b4f4e49f31202387",
        )];
        let c = signed.verify_input(0, &spent).unwrap();
        assert_eq!(c.kind, SpendKind::Single(ScriptType::P2shP2wpkh));
        assert_eq!(
            hex(&c.sighash),
            "64f3b0f4dd2bb3aa1ce8566d220cc74dda9df97d8490cc81d89d735c92e59fb6"
        );
    }

    /// BIP-341 `wallet-test-vectors.json`, `keyPathSpending[0]`: nine inputs
    /// (taproot key paths with every hash type, a P2PKH and a P2WPKH).
    #[test]
    fn bip341_key_path_spending() {
        let spent = [
            out(
                420000000,
                "512053a1f6e454df1aa2776a2814a721372d6258050de330b3c6d10ee8f4e0dda343",
            ),
            out(
                462000000,
                "5120147c9c57132f6e7ecddba9800bb0c4449251c92a1e60371ee77557b6620f3ea3",
            ),
            out(
                294000000,
                "76a914751e76e8199196d454941c45d1b3a323f1433bd688ac",
            ),
            out(
                504000000,
                "5120e4d810fd50586274face62b8a807eb9719cef49c04177cc6b76a9a4251d5450e",
            ),
            out(
                630000000,
                "512091b64d5324723a985170e4dc5a0f84c041804f2cd12660fa5dec09fc21783605",
            ),
            out(378000000, "00147dd65592d0ab2fe0d0257d571abf032cd9db93dc"),
            out(
                672000000,
                "512075169f4001aa68f15bbed28b218df1d0a62cbbcf1188c6665110c293c907b831",
            ),
            out(
                546000000,
                "5120712447206d7a5238acc7ff53fbe94a3b64539ad291c7cdbc490b7577e4b17df5",
            ),
            out(
                588000000,
                "512077e30a5522dd9f894c3f8b8bd4c4b2cf82ca7da8a3ea6a239655c39c050ab220",
            ),
        ];
        let unsigned = Transaction::from_hex("02000000097de20cbff686da83a54981d2b9bab3586f4ca7e48f57f5b55963115f3b334e9c010000000000000000d7b7cab57b1393ace2d064f4d4a2cb8af6def61273e127517d44759b6dafdd990000000000fffffffff8e1f583384333689228c5d28eac13366be082dc57441760d957275419a418420000000000fffffffff0689180aa63b30cb162a73c6d2a38b7eeda2a83ece74310fda0843ad604853b0100000000feffffffaa5202bdf6d8ccd2ee0f0202afbbb7461d9264a25e5bfd3c5a52ee1239e0ba6c0000000000feffffff956149bdc66faa968eb2be2d2faa29718acbfe3941215893a2a3446d32acd050000000000000000000e664b9773b88c09c32cb70a2a3e4da0ced63b7ba3b22f848531bbb1d5d5f4c94010000000000000000e9aa6b8e6c9de67619e6a3924ae25696bb7b694bb677a632a74ef7eadfd4eabf0000000000ffffffffa778eb6a263dc090464cd125c466b5a99667720b1c110468831d058aa1b82af10100000000ffffffff0200ca9a3b000000001976a91406afd46bcdfd22ef94ac122aa11f241244a37ecc88ac807840cb0000000020ac9a87f5594be208f8532db38cff670c450ed2fea8fcdefcc9a663f78bab962b0065cd1d").unwrap();
        // inputSpending[0]: hash type 3, its SigMsg and SigHash.
        assert_eq!(
            hex(&unsigned.taproot_sigmsg(0, &spent, 3, None).unwrap()),
            "0003020000000065cd1de3b33bb4ef3a52ad1fffb555c0d82828eb22737036eaeb02a235d82b909c4c3f58a6964a4f5f8f0b642ded0a8a553be7622a719da71d1f5befcefcdee8e0fde623ad0f61ad2bca5ba6a7693f50fce988e17c3780bf2b1e720cfbb38fbdd52e2118959c7221ab5ce9e26c3cd67b22c24f8baa54bac281d8e6b05e400e6c3a957e0000000000d0418f0e9a36245b9a50ec87f8bf5be5bcae434337b87139c3a5b1f56e33cba0"
                [2..]
        );
        assert_eq!(
            hex(&unsigned.sighash_taproot(0, &spent, 3, None).unwrap()),
            "2514a6272f85cfa0f45eb907fcb0d121b808ed37c6ea160a5a9046ed5526d555"
        );
        let signed = Transaction::from_hex("020000000001097de20cbff686da83a54981d2b9bab3586f4ca7e48f57f5b55963115f3b334e9c010000000000000000d7b7cab57b1393ace2d064f4d4a2cb8af6def61273e127517d44759b6dafdd990000000000fffffffff8e1f583384333689228c5d28eac13366be082dc57441760d957275419a41842000000006b4830450221008f3b8f8f0537c420654d2283673a761b7ee2ea3c130753103e08ce79201cf32a022079e7ab904a1980ef1c5890b648c8783f4d10103dd62f740d13daa79e298d50c201210279be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798fffffffff0689180aa63b30cb162a73c6d2a38b7eeda2a83ece74310fda0843ad604853b0100000000feffffffaa5202bdf6d8ccd2ee0f0202afbbb7461d9264a25e5bfd3c5a52ee1239e0ba6c0000000000feffffff956149bdc66faa968eb2be2d2faa29718acbfe3941215893a2a3446d32acd050000000000000000000e664b9773b88c09c32cb70a2a3e4da0ced63b7ba3b22f848531bbb1d5d5f4c94010000000000000000e9aa6b8e6c9de67619e6a3924ae25696bb7b694bb677a632a74ef7eadfd4eabf0000000000ffffffffa778eb6a263dc090464cd125c466b5a99667720b1c110468831d058aa1b82af10100000000ffffffff0200ca9a3b000000001976a91406afd46bcdfd22ef94ac122aa11f241244a37ecc88ac807840cb0000000020ac9a87f5594be208f8532db38cff670c450ed2fea8fcdefcc9a663f78bab962b0141ed7c1647cb97379e76892be0cacff57ec4a7102aa24296ca39af7541246d8ff14d38958d4cc1e2e478e4d4a764bbfd835b16d4e314b72937b29833060b87276c030141052aedffc554b41f52b521071793a6b88d6dbca9dba94cf34c83696de0c1ec35ca9c5ed4ab28059bd606a4f3a657eec0bb96661d42921b5f50a95ad33675b54f83000141ff45f742a876139946a149ab4d9185574b98dc919d2eb6754f8abaa59d18b025637a3aa043b91817739554f4ed2026cf8022dbd83e351ce1fabc272841d2510a010140b4010dd48a617db09926f729e79c33ae0b4e94b79f04a1ae93ede6315eb3669de185a17d2b0ac9ee09fd4c64b678a0b61a0a86fa888a273c8511be83bfd6810f0247304402202b795e4de72646d76eab3f0ab27dfa30b810e856ff3a46c9a702df53bb0d8cc302203ccc4d822edab5f35caddb10af1be93583526ccfbade4b4ead350781e2f8adcd012102f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f90141a3785919a2ce3c4ce26f298c3d51619bc474ae24014bcdd31328cd8cfbab2eff3395fa0a16fe5f486d12f22a9cedded5ae74feb4bbe5351346508c5405bcfee0020141ea0c6ba90763c2d3a296ad82ba45881abb4f426b3f87af162dd24d5109edc1cdd11915095ba47c3a9963dc1e6c432939872bc49212fe34c632cd3ab9fed429c4820141bbc9584a11074e83bc8c6759ec55401f0ae7b03ef290c3139814f545b58a9f8127258000874f44bc46db7646322107d4d86aec8e73b8719a61fff761d75b5dd9810065cd1d").unwrap();
        assert_eq!(stripped(&signed), unsigned);
        let checks = signed.verify(&spent).unwrap();
        assert_eq!(checks.len(), 9);
        assert_eq!(checks[2].kind, SpendKind::Single(ScriptType::P2pkh));
        assert_eq!(checks[5].kind, SpendKind::Single(ScriptType::P2wpkh));
        assert_eq!(checks[0].hash_type, 3);
        // A tampered output breaks every SIGHASH_ALL signature.
        let mut bad = signed.clone();
        bad.outputs[0].value += 1;
        assert!(bad.verify(&spent).is_err());
    }

    #[test]
    fn funding_and_round_trips() {
        let addr = &crate::drive::btc::address::derive_address(
            "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
            "",
            "m/84h/1h/0h/0/0",
            None,
            super::super::Network::Regtest,
        )
        .unwrap();
        let f = funding_tx_to(addr, 100_000, super::super::Network::Regtest, 7).unwrap();
        assert_eq!(f, Transaction::parse(&f.serialize()).unwrap());
        assert!(!f.has_witness());
        assert_eq!(f.txid_hex().len(), 64);
        assert_eq!(txid_from_hex(&f.txid_hex()).unwrap(), f.txid());
        assert_ne!(
            f.txid(),
            funding_tx_to(addr, 100_000, super::super::Network::Regtest, 8)
                .unwrap()
                .txid()
        );
        assert!(Transaction::from_hex("0100").is_err());
        assert_eq!(
            script_pushes(&[0, 2, 1, 2, 0x4c, 1, 9]).unwrap(),
            [&[][..], &[1, 2], &[9]]
        );
        assert!(script_pushes(&[0x76]).is_err());
    }
}
