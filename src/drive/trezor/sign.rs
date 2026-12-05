//! The host's half of `SignTx`, answered by the session itself: the device
//! asks for each input and output of the transaction being signed, and for
//! the metadata, inputs and outputs of every previous transaction (to learn
//! the amounts it spends), one `TxRequest` at a time, and streams the signed
//! transaction back in the same requests' `serialized` parts.
//!
//! The protocol is read off the schema learned from the published image
//! (`RequestType`: `TXINPUT`, `TXOUTPUT`, `TXMETA`, `TXFINISHED`; a request
//! naming a `tx_hash` is about that previous transaction) and the device's
//! own requests; no Trezor source. The previous transactions are made up
//! ([`crate::drive::btc::tx::funding_tx_to`]): they pay the device's own
//! addresses and are never broadcast.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

use crate::drive::btc::tx::Transaction;
use crate::drive::proto::{self, Fields, Value};

/// One input: a key of the device, and the made-up transaction paying it.
#[derive(Clone, Debug)]
pub struct PlanInput {
    /// The key's BIP-32 path.
    pub path: Vec<u32>,
    /// `InputScriptType` (from the path's purpose).
    pub script_type: &'static str,
    /// The previous transaction.
    pub prev: Transaction,
    /// Which of its outputs.
    pub prev_index: u32,
}

/// One output: an address, or a change path of the device's.
#[derive(Clone, Debug)]
pub struct PlanOutput {
    /// Pay to this address…
    pub address: Option<String>,
    /// …or to the device's key at this path (change).
    pub path: Option<Vec<u32>>,
    /// Satoshis.
    pub amount: u64,
    /// `OutputScriptType`.
    pub script_type: &'static str,
}

/// A transaction to sign, and what the device has sent back so far.
#[derive(Clone, Debug, Default)]
pub struct SignPlan {
    /// Its inputs.
    pub inputs: Vec<PlanInput>,
    /// Its outputs.
    pub outputs: Vec<PlanOutput>,
    /// The serialized transaction, as streamed back.
    pub serialized: Vec<u8>,
    /// Signatures, by input index.
    pub signatures: Vec<(u32, Vec<u8>)>,
}

/// `InputScriptType` and change `OutputScriptType` for a path's purpose
/// (BIP-44 P2PKH, BIP-49 P2SH-P2WPKH, BIP-84 P2WPKH, BIP-86 P2TR).
pub fn script_types(path: &[u32]) -> Result<(&'static str, &'static str), String> {
    Ok(match path.first().map(|p| p & 0x7fff_ffff) {
        Some(44) => ("SPENDADDRESS", "PAYTOADDRESS"),
        Some(49) => ("SPENDP2SHWITNESS", "PAYTOP2SHWITNESS"),
        Some(84) => ("SPENDWITNESS", "PAYTOWITNESS"),
        Some(86) => ("SPENDTAPROOT", "PAYTOTAPROOT"),
        _ => return Err("a path with purpose 44, 49, 84 or 86".into()),
    })
}

fn path_fields(out: &mut Fields, name: &str, path: &[u32]) {
    for p in path {
        out.push((name.to_string(), Value::Int(i64::from(*p))));
    }
}

fn wrap(outer: &str, inner: &str, f: Fields) -> Fields {
    let _ = outer;
    alloc::vec![(
        "tx".to_string(),
        Value::Msg(alloc::vec![(inner.to_string(), Value::Msg(f))])
    )]
}

/// The txid as the wire carries it: the order it is shown in.
fn wire_hash(t: &Transaction) -> Vec<u8> {
    let mut h = t.txid().to_vec();
    h.reverse();
    h
}

impl SignPlan {
    /// The `SignTx` that starts it.
    pub fn sign_tx(&self) -> Fields {
        alloc::vec![
            (
                "outputs_count".into(),
                Value::Int(self.outputs.len() as i64)
            ),
            ("inputs_count".into(), Value::Int(self.inputs.len() as i64)),
            ("coin_name".into(), Value::Str("Bitcoin".into())),
        ]
    }

    /// The signed transaction, in hex, once the device finished.
    pub fn signed_hex(&self) -> String {
        proto::hex(&self.serialized)
    }

    fn prev(&self, hash: &[u8]) -> Result<&Transaction, String> {
        self.inputs
            .iter()
            .map(|i| &i.prev)
            .find(|t| wire_hash(t) == hash || t.txid()[..] == *hash)
            .ok_or_else(|| {
                format!(
                    "the device asks for an unknown transaction {}",
                    proto::hex(hash)
                )
            })
    }

    /// The answer to a `TxRequest` (its fields), or `None` when it says
    /// `TXFINISHED`. Keeps what its `serialized` part carries.
    pub fn answer(&mut self, req: &Fields) -> Result<Option<(&'static str, Fields)>, String> {
        if let Some(Value::Bytes(b)) = proto::get(req, "serialized.serialized_tx") {
            self.serialized.extend_from_slice(b);
        }
        if let (Some(i), Some(Value::Bytes(s))) = (
            proto::get(req, "serialized.signature_index").and_then(Value::as_int),
            proto::get(req, "serialized.signature"),
        ) {
            self.signatures.push((i as u32, s.clone()));
        }
        let kind = match proto::get(req, "request_type") {
            Some(Value::Enum(Some(k), _)) => *k,
            None => "TXINPUT",
            Some(v) => return Err(format!("request type {}", v.text())),
        };
        let index = proto::get(req, "details.request_index")
            .and_then(Value::as_int)
            .unwrap_or(0) as usize;
        let hash = match proto::get(req, "details.tx_hash") {
            Some(Value::Bytes(h)) => Some(h.clone()),
            _ => None,
        };
        let missing = || format!("{kind} {index}: no such item");
        Ok(Some(match (kind, hash) {
            ("TXFINISHED", _) => return Ok(None),
            ("TXMETA", Some(h)) => {
                let t = self.prev(&h)?;
                let f = alloc::vec![
                    ("version".into(), Value::Int(i64::from(t.version))),
                    ("lock_time".into(), Value::Int(i64::from(t.lock_time))),
                    ("inputs_count".into(), Value::Int(t.inputs.len() as i64)),
                    ("outputs_count".into(), Value::Int(t.outputs.len() as i64)),
                ];
                ("TxAckPrevMeta", alloc::vec![("tx".into(), Value::Msg(f))])
            }
            ("TXINPUT", Some(h)) => {
                let t = self.prev(&h)?;
                let i = t.inputs.get(index).ok_or_else(missing)?;
                let mut ph = i.prevout.txid.to_vec();
                ph.reverse();
                let f = alloc::vec![
                    ("prev_hash".into(), Value::Bytes(ph)),
                    ("prev_index".into(), Value::Int(i64::from(i.prevout.vout))),
                    ("script_sig".into(), Value::Bytes(i.script_sig.clone())),
                    ("sequence".into(), Value::Int(i64::from(i.sequence))),
                ];
                ("TxAckPrevInput", wrap("TxAckPrevInputWrapper", "input", f))
            }
            ("TXOUTPUT", Some(h)) => {
                let t = self.prev(&h)?;
                let o = t.outputs.get(index).ok_or_else(missing)?;
                let f = alloc::vec![
                    ("amount".into(), Value::Int(o.value as i64)),
                    (
                        "script_pubkey".into(),
                        Value::Bytes(o.script_pubkey.clone())
                    ),
                ];
                (
                    "TxAckPrevOutput",
                    wrap("TxAckPrevOutputWrapper", "output", f),
                )
            }
            ("TXINPUT", None) => {
                let i = self.inputs.get(index).ok_or_else(missing)?;
                let amount = i
                    .prev
                    .outputs
                    .get(i.prev_index as usize)
                    .ok_or_else(missing)?
                    .value;
                let mut f = Vec::new();
                path_fields(&mut f, "address_n", &i.path);
                f.push(("prev_hash".into(), Value::Bytes(wire_hash(&i.prev))));
                f.push(("prev_index".into(), Value::Int(i64::from(i.prev_index))));
                f.push(("amount".into(), Value::Int(amount as i64)));
                f.push(("script_type".into(), Value::Str(i.script_type.into())));
                f.push(("sequence".into(), Value::Int(0xffff_fffd)));
                ("TxAckInput", wrap("TxAckInputWrapper", "input", f))
            }
            ("TXOUTPUT", None) => {
                let o = self.outputs.get(index).ok_or_else(missing)?;
                let mut f = Vec::new();
                if let Some(a) = &o.address {
                    f.push(("address".into(), Value::Str(a.clone())));
                }
                if let Some(p) = &o.path {
                    path_fields(&mut f, "address_n", p);
                }
                f.push(("amount".into(), Value::Int(o.amount as i64)));
                f.push(("script_type".into(), Value::Str(o.script_type.into())));
                ("TxAckOutput", wrap("TxAckOutputWrapper", "output", f))
            }
            (k, _) => return Err(format!("unsupported request {k}")),
        }))
    }
}
