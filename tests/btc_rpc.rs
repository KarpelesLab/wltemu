//! `wltemu::drive::btc` against a real Bitcoin Core-compatible node: its
//! reading of our addresses, signatures and transactions must agree with
//! ours. Needs the network, so it runs only when `WLTEMU_BTC_RPC` is set:
//! to a mainnet endpoint URL, or to `1` for `rpc::DEFAULT_ENDPOINT`.
//!
//! ```sh
//! WLTEMU_BTC_RPC=1 cargo test --test btc_rpc
//! ```

#![cfg(feature = "cli")]

use wltemu::drive::btc::address::{ScriptType, address};
use wltemu::drive::btc::encoding::base64;
use wltemu::drive::btc::message::sign_message;
use wltemu::drive::btc::rpc::{Client, DEFAULT_ENDPOINT, Https};
use wltemu::drive::btc::tx::Transaction;
use wltemu::drive::btc::{self, Network, pubkey_of};

fn client() -> Option<Client> {
    let v = std::env::var("WLTEMU_BTC_RPC").ok()?;
    let url = match v.as_str() {
        "" | "0" => return None,
        "1" => DEFAULT_ENDPOINT,
        u => u,
    };
    Some(Client::new(url))
}

#[test]
fn node_agrees() {
    let Some(mut c) = client() else {
        eprintln!("WLTEMU_BTC_RPC not set: skipped");
        return;
    };
    let t = &mut Https;
    assert_eq!(
        c.chain(t).unwrap(),
        "main",
        "a mainnet endpoint is expected"
    );

    // BIP-84's first address: the node's script is ours.
    let words = "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
    let a =
        btc::address::derive_address(words, "", "m/84h/0h/0h/0/0", None, Network::Main).unwrap();
    assert_eq!(
        c.validate_address(t, &a).unwrap(),
        Some(btc::address::address_to_script(&a, Network::Main).unwrap())
    );
    assert_eq!(c.validate_address(t, "bc1qnotanaddress").unwrap(), None);

    // A message we sign verifies on the node (P2PKH: all Core checks).
    let k = [0x11; 32];
    let addr = address(&pubkey_of(&k).unwrap(), ScriptType::P2pkh, Network::Main).unwrap();
    let sig = base64(&sign_message(&k, b"wltemu", ScriptType::P2pkh).unwrap());
    assert!(c.verify_message(t, &addr, &sig, "wltemu").unwrap());
    assert!(!c.verify_message(t, &addr, &sig, "wltemu!").unwrap());

    // BIP-143's signed P2SH-P2WPKH example: same txid, same outputs.
    let hex = "01000000000101db6b1b20aa0fd7b23880be2ecbd4a98130974cf4748fb66092ac4d3ceb1a5477010000001716001479091972186c449eb1ded22b78e40d009bdf0089feffffff02b8b4eb0b000000001976a914a457b684d7f0d539a46a45bbc043f35b59d0d96388ac0008af2f000000001976a914fd270b1ee6abcaea97fea7ad0402e8bd8ad6d77c88ac02473044022047ac8e878352d3ebbde1c94ce3a10d057c24175747116f8288e5d794d12d482f0220217f36a485cae903c713331d877c1f64677e3622ad4010726870540656fe9dcb012103ad1d8e89212f0b92c74d23bb710c00662ad1470198ac48c43f7d6f93a2a2687392040000";
    let ours = Transaction::from_hex(hex).unwrap();
    let node = c.decode_raw_transaction(t, hex).unwrap();
    assert_eq!(node.get("txid").str(), Some(ours.txid_hex().as_str()));
    assert_eq!(node.get("vsize").num(), Some(ours.vsize() as f64));
    let outs: Vec<(String, u64)> = node
        .get("vout")
        .arr()
        .iter()
        .map(|o| {
            (
                o.get("scriptPubKey")
                    .get("address")
                    .str()
                    .unwrap_or("")
                    .to_string(),
                btc::rpc::btc_to_sat(o.get("value")).unwrap(),
            )
        })
        .collect();
    assert_eq!(outs, btc::outputs(&ours, Network::Main));
}
