//! Signing a Bitcoin transaction on a BitBox02: the host side of
//! `BTCSignInit` and the `BTCSignNext` loop, as BitBox's Python library
//! does it (`py/bitbox02/bitbox02/bitbox02/bitbox02.py`, `btc_sign`;
//! `messages/btc.proto`; Apache-2.0).
//!
//! The device leads: after `btc_sign_init` every answer is a
//! `BTCSignNextResponse` naming what it wants next (an input, an output, or
//! for an input the transaction it spends: its header, inputs and outputs),
//! and the host answers with that and nothing else. Inputs are asked for
//! twice; the second time the answer carries the input's signature (64
//! bytes, `r ‖ s`). `DONE` ends it, and the host puts the transaction
//! together: P2WPKH only here, the witness the DER signature with
//! `SIGHASH_ALL` and the input's public key, which the host derives from
//! the account's xpub (the device returns signatures, not a transaction).

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec;
use alloc::vec::Vec;

use outscript::bip32::ExtendedKey;

use crate::drive::btc::tx::{self, Transaction, TxIn, TxOut};
use crate::drive::proto::{Fields, Value};

/// One input: a P2WPKH output of a made-up transaction.
#[derive(Debug, Clone)]
pub struct Input {
    /// The key's full path.
    pub path: Vec<u32>,
    /// Its compressed public key.
    pub pubkey: [u8; 33],
    /// The transaction it spends (output 0).
    pub prev: Transaction,
}

impl PartialEq for Input {
    fn eq(&self, o: &Input) -> bool {
        self.path == o.path && self.pubkey == o.pubkey && self.prev.bytes() == o.prev.bytes()
    }
}

/// One output.
#[derive(Debug, Clone, PartialEq)]
pub struct Output {
    /// The wallet's own (change), at this path.
    pub path: Option<Vec<u32>>,
    pub value: u64,
    /// Its script (an external output's is sent as its type and payload).
    pub script: Vec<u8>,
}

/// A transaction being signed.
#[derive(Debug, Clone, PartialEq)]
pub struct Signer {
    /// The account's path (`m/84'/0'/0'`), the one script config.
    pub account: Vec<u32>,
    pub inputs: Vec<Input>,
    pub outputs: Vec<Output>,
    sigs: Vec<Option<Vec<u8>>>,
}

/// What the host does next.
#[derive(Debug)]
pub enum Step {
    /// Send this `Request`.
    Send(Fields),
    /// Signed: the transaction, hex.
    Done(String),
}

fn int(name: &str, v: u64) -> (String, Value) {
    (name.to_string(), Value::Int(v as i64))
}

fn bytes(name: &str, b: &[u8]) -> (String, Value) {
    (name.to_string(), Value::Bytes(b.to_vec()))
}

fn path(name: &str, p: &[u32]) -> impl Iterator<Item = (String, Value)> {
    p.iter().map(move |&n| int(name, u64::from(n)))
}

fn msg(name: &str, f: Fields) -> (String, Value) {
    (name.to_string(), Value::Msg(f))
}

/// The P2WPKH script of a compressed public key.
pub fn p2wpkh(pubkey: &[u8; 33]) -> Vec<u8> {
    let mut s = vec![0x00, 0x14];
    s.extend_from_slice(&outscript::hash::hash160(pubkey));
    s
}

/// The key at `path` under the account's extended public key `xpub` at
/// `account` (the path's non-hardened tail derived on the host).
pub fn pubkey_at(xpub: &str, account: &[u32], path: &[u32]) -> Result<[u8; 33], String> {
    let tail = path
        .strip_prefix(account)
        .ok_or("the input's path is not under the account")?;
    let (_, k) = ExtendedKey::decode(xpub.trim()).map_err(|e| format!("{xpub}: {e:?}"))?;
    let ExtendedKey::Public(k) = k else {
        return Err("want an xpub, not a private key".into());
    };
    Ok(k.derive_path(tail.iter().copied())
        .map_err(|e| format!("{e:?}"))?
        .public_key()
        .serialize_compressed())
}

/// An external output's `BTCOutputType` and payload, from its script.
fn output_type(spk: &[u8]) -> Result<(&'static str, &[u8]), String> {
    Ok(match spk {
        [0x76, 0xa9, 0x14, h @ .., 0x88, 0xac] if h.len() == 20 => ("P2PKH", h),
        [0xa9, 0x14, h @ .., 0x87] if h.len() == 20 => ("P2SH", h),
        [0x00, 0x14, h @ ..] if h.len() == 20 => ("P2WPKH", h),
        [0x00, 0x20, h @ ..] if h.len() == 32 => ("P2WSH", h),
        [0x51, 0x20, h @ ..] if h.len() == 32 => ("P2TR", h),
        _ => {
            return Err(format!(
                "an output script BitBox has no type for: {spk:02x?}"
            ));
        }
    })
}

/// A txid in the byte order of a serialised transaction (outscript keeps
/// the display order).
fn wire(txid: &[u8]) -> Vec<u8> {
    txid.iter().rev().copied().collect()
}

/// DER of a 64-byte `r ‖ s` (BIP-66), then `SIGHASH_ALL`.
fn der(sig: &[u8]) -> Vec<u8> {
    fn int(x: &[u8]) -> Vec<u8> {
        let mut v: Vec<u8> = x.iter().copied().skip_while(|&b| b == 0).collect();
        if v.first().is_none_or(|&b| b & 0x80 != 0) {
            v.insert(0, 0);
        }
        let mut out = vec![0x02, v.len() as u8];
        out.extend(v);
        out
    }
    let (r, s) = (int(&sig[..32]), int(&sig[32..64]));
    let mut out = vec![0x30, (r.len() + s.len()) as u8];
    out.extend(r);
    out.extend(s);
    out.push(0x01);
    out
}

impl Signer {
    pub fn new(account: Vec<u32>, inputs: Vec<Input>, outputs: Vec<Output>) -> Signer {
        let n = inputs.len();
        Signer {
            account,
            inputs,
            outputs,
            sigs: vec![None; n],
        }
    }

    fn script_config(&self) -> Fields {
        let mut f = vec![msg(
            "script_config",
            vec![("simple_type".to_string(), Value::Str("P2WPKH".to_string()))],
        )];
        f.extend(path("keypath", &self.account));
        f
    }

    /// `btc_sign_init`: Bitcoin, one P2WPKH account, version 2, lock time 0.
    pub fn init(&self) -> Fields {
        vec![msg(
            "btc_sign_init",
            vec![
                ("coin".to_string(), Value::Str("BTC".to_string())),
                msg("script_configs", self.script_config()),
                int("version", 2),
                int("num_inputs", self.inputs.len() as u64),
                int("num_outputs", self.outputs.len() as u64),
            ],
        )]
    }

    /// The answer to a `BTCSignNextResponse` (its fields).
    pub fn next(&mut self, r: &Fields) -> Result<Step, String> {
        let get = |k: &str| {
            r.iter()
                .find(|(n, _)| n == k)
                .and_then(|(_, v)| v.as_int())
                .unwrap_or(0)
        };
        let kind = get("type");
        let index = get("index") as usize;
        let prev_index = get("prev_index") as usize;
        if get("has_signature") == 1 || r.iter().any(|(n, _)| n == "has_signature") {
            let sig = r.iter().find_map(|(n, v)| match (n.as_str(), v) {
                ("signature", Value::Bytes(b)) if b.len() == 64 => Some(b.clone()),
                _ => None,
            });
            // The signature answers the input sent last: the one before
            // the input asked for now, or the last input.
            let at = self.sigs.iter().position(Option::is_none);
            match (sig, at) {
                (Some(s), Some(i)) => self.sigs[i] = Some(s),
                _ => return Err("a signature the host cannot place".into()),
            }
        }
        let input = |i: usize| -> Result<&Input, String> {
            self.inputs
                .get(i)
                .ok_or_else(|| format!("the device asks for input {i}"))
        };
        Ok(Step::Send(match kind {
            // INPUT
            0 => {
                let inp = input(index)?;
                let mut f = vec![
                    bytes("prevOutHash", &wire(&inp.prev.hash())),
                    int("prevOutIndex", 0),
                    int("prevOutValue", inp.prev.outputs[0].amount.0),
                    int("sequence", 0xffff_ffff),
                ];
                f.extend(path("keypath", &inp.path));
                vec![msg("btc_sign_input", f)]
            }
            // OUTPUT
            1 => {
                let o = self
                    .outputs
                    .get(index)
                    .ok_or_else(|| format!("the device asks for output {index}"))?;
                let mut f = vec![int("value", o.value)];
                match &o.path {
                    Some(p) => {
                        f.push(("ours".to_string(), Value::Bool(true)));
                        f.extend(path("keypath", p));
                    }
                    None => {
                        let (ty, payload) = output_type(&o.script)?;
                        f.push(("type".to_string(), Value::Str(ty.to_string())));
                        f.push(bytes("payload", payload));
                    }
                }
                vec![msg("btc_sign_output", f)]
            }
            // DONE
            2 => return self.finish().map(Step::Done),
            // PREVTX_INIT
            3 => {
                let p = &input(index)?.prev;
                vec![msg(
                    "btc",
                    vec![msg(
                        "prevtx_init",
                        vec![
                            int("version", u64::from(p.version)),
                            int("num_inputs", p.inputs.len() as u64),
                            int("num_outputs", p.outputs.len() as u64),
                            int("locktime", u64::from(p.locktime)),
                        ],
                    )],
                )]
            }
            // PREVTX_INPUT
            4 => {
                let i = input(index)?
                    .prev
                    .inputs
                    .get(prev_index)
                    .ok_or("no such previous input")?;
                vec![msg(
                    "btc",
                    vec![msg(
                        "prevtx_input",
                        vec![
                            bytes("prev_out_hash", &wire(&i.txid)),
                            int("prev_out_index", u64::from(i.vout)),
                            bytes("signature_script", &i.script),
                            int("sequence", u64::from(i.sequence)),
                        ],
                    )],
                )]
            }
            // PREVTX_OUTPUT
            5 => {
                let o = input(index)?
                    .prev
                    .outputs
                    .get(prev_index)
                    .ok_or("no such previous output")?;
                vec![msg(
                    "btc",
                    vec![msg(
                        "prevtx_output",
                        vec![int("value", o.amount.0), bytes("pubkey_script", &o.script)],
                    )],
                )]
            }
            k => return Err(format!("BTCSignNextResponse type {k} not handled")),
        }))
    }

    /// The signed transaction, hex.
    fn finish(&self) -> Result<String, String> {
        let mut inputs = Vec::new();
        for (inp, sig) in self.inputs.iter().zip(&self.sigs) {
            let sig = sig.as_ref().ok_or("an input was not signed")?;
            inputs.push(TxIn {
                txid: inp.prev.hash(),
                vout: 0,
                script: Vec::new(),
                sequence: 0xffff_ffff,
                witnesses: vec![der(sig), inp.pubkey.to_vec()],
            });
        }
        let outputs = self
            .outputs
            .iter()
            .enumerate()
            .map(|(n, o)| TxOut {
                n,
                ..tx::txout(o.value, o.script.clone())
            })
            .collect();
        let t = Transaction {
            version: 2,
            inputs,
            outputs,
            locktime: 0,
        };
        Ok(crate::drive::proto::hex(&t.bytes()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn der_is_minimal_and_positive() {
        let mut sig = [0u8; 64];
        sig[0] = 0x80; // r needs a leading zero
        sig[63] = 1; // s is 1
        let d = der(&sig);
        assert_eq!(&d[..4], &[0x30, 33 + 2 + 1 + 2, 0x02, 33]);
        assert_eq!(&d[d.len() - 4..], &[0x02, 0x01, 0x01, 0x01]);
    }

    #[test]
    fn external_outputs_have_a_type() {
        let s = p2wpkh(&[2u8; 33]);
        assert_eq!(output_type(&s).unwrap().0, "P2WPKH");
        assert!(output_type(&[0x6a]).is_err());
    }
}
