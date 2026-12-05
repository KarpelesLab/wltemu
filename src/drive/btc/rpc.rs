//! A JSON-RPC client for Bitcoin Core-compatible endpoints.
//!
//! Optional: a node's second opinion for whoever wants one (the `rpc` step,
//! `tests/btc_rpc.rs`). No shipped scenario uses it; they stay offline and
//! deterministic, and the checks of [`super`] need no node.
//!
//! The protocol part is I/O-free: [`Client::request`] makes the HTTP body of
//! a call (JSON-RPC 1.0 as Bitcoin Core speaks it: `{"jsonrpc":"1.0","id":…,
//! "method":…,"params":[…]}`), [`parse_reply`] reads the reply (the `result`,
//! or the `error` object as [`Error::Rpc`]; Bitcoin Core sends errors with
//! HTTP 500, so the status is not looked at). Moving the bytes is a
//! [`Transport`]'s job: [`Https`] in the CLI build (`wltemu::http`, TLS
//! checked against the embedded roots), and whatever the browser front end
//! provides later.
//!
//! The typed calls follow Bitcoin Core's RPC documentation
//! (<https://developer.bitcoin.org/reference/rpc/>):
//! `getblockchaininfo`, `validateaddress`, `verifymessage`,
//! `decoderawtransaction`, `getrawtransaction`, `testmempoolaccept`.
//!
//! [`DEFAULT_ENDPOINT`] is a public mainnet node without authentication; it
//! serves read-only calls. A private regtest node takes `rpcuser` /
//! `rpcpassword` ([`Client::auth`], HTTP Basic).

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write;

use super::Error;
use crate::json::{self, Value};

/// A public Bitcoin mainnet endpoint (no authentication).
pub const DEFAULT_ENDPOINT: &str = "https://rpc.modchain.net/chain/bitcoin/rpc";

/// A call's parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    /// A JSON string.
    Str(String),
    /// A JSON integer.
    Int(i64),
    /// A JSON boolean.
    Bool(bool),
    /// JSON text put in as is (an array, an object, a fractional amount).
    Raw(String),
}

impl From<&str> for Param {
    fn from(s: &str) -> Param {
        Param::Str(s.into())
    }
}

impl From<String> for Param {
    fn from(s: String) -> Param {
        Param::Str(s)
    }
}

impl From<i64> for Param {
    fn from(n: i64) -> Param {
        Param::Int(n)
    }
}

impl From<bool> for Param {
    fn from(b: bool) -> Param {
        Param::Bool(b)
    }
}

/// Moves one request body to the endpoint and brings the reply body back.
pub trait Transport {
    /// `POST` `body` (`application/json`) to `url` with the extra header
    /// fields; the reply's body, whatever its HTTP status.
    fn post(&mut self, url: &str, body: &[u8], headers: &[(&str, &str)])
    -> Result<Vec<u8>, String>;
}

/// The client: where calls go, and how to sign in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Client {
    /// The endpoint URL.
    pub url: String,
    /// `Authorization: Basic …` value, if any.
    authorization: Option<String>,
    next_id: u64,
}

impl Default for Client {
    fn default() -> Client {
        Client::new(DEFAULT_ENDPOINT)
    }
}

/// Read a JSON-RPC reply: the `result`, or the `error` as [`Error::Rpc`].
pub fn parse_reply(body: &[u8]) -> Result<Value, Error> {
    let v = json::parse(body).map_err(|e| {
        let head = String::from_utf8_lossy(&body[..body.len().min(120)]).into_owned();
        Error::Transport(alloc::format!("{e} in reply {head:?}"))
    })?;
    match v.get("error") {
        Value::Null => Ok(v.get("result").clone()),
        e => Err(Error::Rpc {
            code: e.get("code").num().unwrap_or(0.0) as i64,
            message: e.get("message").str().unwrap_or("").into(),
        }),
    }
}

impl Client {
    /// A client for `url`, without authentication.
    pub fn new(url: &str) -> Client {
        Client {
            url: url.into(),
            authorization: None,
            next_id: 1,
        }
    }

    /// Sign in with HTTP Basic (Bitcoin Core's `rpcuser` / `rpcpassword`).
    pub fn auth(mut self, user: &str, password: &str) -> Client {
        let raw = alloc::format!("{user}:{password}");
        self.authorization = Some(alloc::format!(
            "Basic {}",
            outscript::base64::encode(raw.as_bytes())
        ));
        self
    }

    /// The header fields every request carries.
    pub fn headers(&self) -> Vec<(&str, &str)> {
        self.authorization
            .as_deref()
            .map(|a| ("Authorization", a))
            .into_iter()
            .collect()
    }

    /// The HTTP body of a call (each call gets the next id).
    pub fn request(&mut self, method: &str, params: &[Param]) -> String {
        let id = self.next_id;
        self.next_id += 1;
        let mut s = alloc::format!("{{\"jsonrpc\":\"1.0\",\"id\":{id},\"method\":");
        json::string(&mut s, method);
        s.push_str(",\"params\":[");
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                s.push(',');
            }
            match p {
                Param::Str(v) => json::string(&mut s, v),
                Param::Int(n) => {
                    let _ = write!(s, "{n}");
                }
                Param::Bool(b) => {
                    let _ = write!(s, "{b}");
                }
                Param::Raw(r) => s.push_str(r),
            }
        }
        s.push_str("]}");
        s
    }

    /// Make a call through `t`.
    pub fn call(
        &mut self,
        t: &mut dyn Transport,
        method: &str,
        params: &[Param],
    ) -> Result<Value, Error> {
        let body = self.request(method, params);
        let url = self.url.clone();
        let reply = t
            .post(&url, body.as_bytes(), &self.headers())
            .map_err(Error::Transport)?;
        parse_reply(&reply)
    }

    /// `getblockchaininfo`'s `chain`: `main`, `test`, `testnet4`, `signet`
    /// or `regtest`.
    pub fn chain(&mut self, t: &mut dyn Transport) -> Result<String, Error> {
        let v = self.call(t, "getblockchaininfo", &[])?;
        v.get("chain")
            .str()
            .map(String::from)
            .ok_or_else(|| Error::Transport("getblockchaininfo without a chain".into()))
    }

    /// `validateaddress`: the script the node says the address pays, or
    /// `None` when it calls the address invalid.
    pub fn validate_address(
        &mut self,
        t: &mut dyn Transport,
        address: &str,
    ) -> Result<Option<Vec<u8>>, Error> {
        let v = self.call(t, "validateaddress", &[address.into()])?;
        if !v.get("isvalid").truthy() {
            return Ok(None);
        }
        let spk = v.get("scriptPubKey").str().unwrap_or("");
        Ok(Some(super::unhex(spk)?))
    }

    /// `verifymessage` (P2PKH addresses only: Bitcoin Core does not verify
    /// BIP-137 segwit signatures).
    pub fn verify_message(
        &mut self,
        t: &mut dyn Transport,
        address: &str,
        signature: &str,
        message: &str,
    ) -> Result<bool, Error> {
        let v = self.call(
            t,
            "verifymessage",
            &[address.into(), signature.into(), message.into()],
        )?;
        match v {
            Value::Bool(b) => Ok(b),
            _ => Err(Error::Transport(
                "verifymessage did not answer a boolean".into(),
            )),
        }
    }

    /// `decoderawtransaction`: the node's reading of a transaction.
    pub fn decode_raw_transaction(
        &mut self,
        t: &mut dyn Transport,
        tx_hex: &str,
    ) -> Result<Value, Error> {
        self.call(t, "decoderawtransaction", &[tx_hex.into()])
    }

    /// `getrawtransaction <txid>` (hex). Needs a node with the transaction
    /// (`txindex`, or in its mempool / wallet).
    pub fn get_raw_transaction(
        &mut self,
        t: &mut dyn Transport,
        txid: &str,
    ) -> Result<Vec<u8>, Error> {
        let v = self.call(t, "getrawtransaction", &[txid.into()])?;
        super::unhex(v.str().unwrap_or(""))
    }

    /// `testmempoolaccept ["<hex>"]`: whether the node would take it, and
    /// its reject reason when not.
    pub fn test_mempool_accept(
        &mut self,
        t: &mut dyn Transport,
        tx_hex: &str,
    ) -> Result<(bool, String), Error> {
        let mut arr = String::from("[");
        json::string(&mut arr, tx_hex);
        arr.push(']');
        let v = self.call(t, "testmempoolaccept", &[Param::Raw(arr)])?;
        let r = v.arr().first().cloned().unwrap_or(Value::Null);
        Ok((
            r.get("allowed").truthy(),
            r.get("reject-reason").str().unwrap_or("").into(),
        ))
    }
}

/// Amount in BTC as JSON reports it (a number) to satoshis.
pub fn btc_to_sat(v: &Value) -> Option<u64> {
    let n = v.num()?;
    (n >= 0.0).then_some((n * 100_000_000.0 + 0.5) as u64)
}

/// The native transport: HTTPS through [`crate::http::post`].
#[cfg(feature = "cli")]
#[derive(Debug, Clone, Copy, Default)]
pub struct Https;

#[cfg(feature = "cli")]
impl Transport for Https {
    fn post(
        &mut self,
        url: &str,
        body: &[u8],
        headers: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        let r = crate::http::post(url, "application/json", body, headers)?;
        if r.body.is_empty() {
            return Err(alloc::format!("{url}: HTTP {} with no body", r.status));
        }
        Ok(r.body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers each call from a canned list and keeps the requests.
    struct Canned(Vec<&'static str>, Vec<String>);

    impl Transport for Canned {
        fn post(&mut self, _: &str, body: &[u8], h: &[(&str, &str)]) -> Result<Vec<u8>, String> {
            self.1.push(alloc::format!(
                "{} {}",
                String::from_utf8_lossy(body),
                h.iter()
                    .map(|(k, v)| alloc::format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(",")
            ));
            Ok(self.0.remove(0).as_bytes().to_vec())
        }
    }

    #[test]
    fn requests_and_replies() {
        let mut c = Client::new("https://node/").auth("u", "p");
        let mut t = Canned(
            alloc::vec![
                r#"{"result":{"chain":"regtest","blocks":0},"error":null,"id":1}"#,
                r#"{"result":true,"error":null,"id":2}"#,
                r#"{"result":null,"error":{"code":-3,"message":"Malformed base64 encoding"},"id":3}"#,
                r#"{"result":{"isvalid":true,"scriptPubKey":"0014aa"},"error":null,"id":4}"#,
                r#"{"result":[{"txid":"x","allowed":false,"reject-reason":"missing-inputs"}],"error":null,"id":5}"#,
            ],
            Vec::new(),
        );
        assert_eq!(c.chain(&mut t).unwrap(), "regtest");
        assert!(
            c.verify_message(&mut t, "1A", "sig", "a \"quoted\"\nline")
                .unwrap()
        );
        assert_eq!(
            c.verify_message(&mut t, "1A", "x", "m"),
            Err(Error::Rpc {
                code: -3,
                message: "Malformed base64 encoding".into()
            })
        );
        assert_eq!(
            c.validate_address(&mut t, "bc1").unwrap(),
            Some(alloc::vec![0, 0x14, 0xaa])
        );
        assert_eq!(
            c.test_mempool_accept(&mut t, "00").unwrap(),
            (false, "missing-inputs".into())
        );
        assert_eq!(
            t.1[0],
            r#"{"jsonrpc":"1.0","id":1,"method":"getblockchaininfo","params":[]} Authorization=Basic dTpw"#
        );
        assert!(
            t.1[1].contains(r#""params":["1A","sig","a \"quoted\"\nline"]"#),
            "{}",
            t.1[1]
        );
        assert!(t.1[4].contains(r#""params":[["00"]]"#), "{}", t.1[4]);
        assert!(parse_reply(b"<html>").is_err());
        assert_eq!(btc_to_sat(&Value::Num(0.1234_5678)), Some(12_345_678));
    }
}
