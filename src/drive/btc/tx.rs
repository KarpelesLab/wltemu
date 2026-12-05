//! Transactions: outscript's [`BtcTx`](outscript::BtcTx), the check of
//! each input against the output it spends, and the made-up previous
//! transactions a scenario hands a device.
//!
//! Verification runs outscript's port of Bitcoin Core's script interpreter
//! (`VerifyScript`) with Core's relay policy,
//! [`STANDARD_SCRIPT_VERIFY_FLAGS`]: P2SH, segwit v0 and taproot (key and
//! script path), strict DER and low S (BIP-66, BIP-146), compressed keys in
//! segwit, `NULLFAIL`, clean stack. A device's signature that a node would
//! not relay does not pass. The sighashes are outscript's
//! ([`outscript::btcraw`]: legacy, BIP-143, BIP-341).

use alloc::string::String;
use alloc::vec::Vec;

use outscript::btcraw::{PrevOut, RawTx, RawTxIn, RawTxOut};
use outscript::btcscript::{PrecomputedTx, STANDARD_SCRIPT_VERIFY_FLAGS};

pub use outscript::BtcAmount;
pub use outscript::btctx::{BtcTx as Transaction, BtcTxInput as TxIn, BtcTxOutput as TxOut};

use super::{Error, Network, hex, unhex};

/// An output of `value` satoshis paying `script_pubkey`: what an input
/// spends.
pub fn txout(value: u64, script_pubkey: Vec<u8>) -> TxOut {
    TxOut {
        amount: BtcAmount(value),
        n: 0,
        script: script_pubkey,
    }
}

/// Parse a serialised transaction (legacy or BIP-144 segwit) from hex. The
/// whole input must be one transaction.
pub fn from_hex(s: &str) -> Result<Transaction, Error> {
    Ok(Transaction::from_bytes(&unhex(s)?)?)
}

/// The txid as shown (big-endian hex).
pub fn txid_hex(t: &Transaction) -> String {
    hex(&t.hash())
}

/// `f` with outscript's borrowed view of `t` and of `spent`, as the script
/// interpreter takes them. (outscript has the same as a crate-private
/// `BtcTx::with_raw`.)
fn with_raw<R>(
    t: &Transaction,
    spent: &[TxOut],
    f: impl FnOnce(&RawTx<'_>, &[PrevOut<'_>]) -> R,
) -> R {
    let witnesses: Vec<Vec<&[u8]>> = t
        .inputs
        .iter()
        .map(|i| i.witnesses.iter().map(Vec::as_slice).collect())
        .collect();
    let inputs: Vec<RawTxIn<'_>> = t
        .inputs
        .iter()
        .zip(&witnesses)
        .map(|(i, w)| RawTxIn {
            txid: i.txid,
            vout: i.vout,
            script_sig: &i.script,
            sequence: i.sequence,
            witness: w,
        })
        .collect();
    fn view(o: &TxOut) -> RawTxOut<'_> {
        RawTxOut {
            amount: o.amount.0,
            script: &o.script,
        }
    }
    let outputs: Vec<RawTxOut<'_>> = t.outputs.iter().map(view).collect();
    let prevouts: Vec<PrevOut<'_>> = spent.iter().map(view).collect();
    f(
        &RawTx {
            version: t.version,
            inputs: &inputs,
            outputs: &outputs,
            locktime: t.locktime,
        },
        &prevouts,
    )
}

fn check_spent(t: &Transaction, spent: &[TxOut]) -> Result<(), Error> {
    if spent.len() != t.inputs.len() {
        return Err(Error::Invalid(alloc::format!(
            "{} spent outputs for {} inputs",
            spent.len(),
            t.inputs.len()
        )));
    }
    Ok(())
}

/// Every input of `t` verifies against the output it spends (`spent`, one
/// per input, in order: taproot signatures commit to all of them), under
/// Bitcoin Core's standard script rules. The first failure names its input.
pub fn verify(t: &Transaction, spent: &[TxOut]) -> Result<(), Error> {
    check_spent(t, spent)?;
    with_raw(t, spent, |raw, prevouts| {
        PrecomputedTx::new(raw, prevouts)?
            .verify_all(STANDARD_SCRIPT_VERIFY_FLAGS)
            .map_err(|(i, e)| Error::Invalid(alloc::format!("input {i}: {e}")))
    })
}

/// Input `index` of `t` verifies against the output it spends; see
/// [`verify`].
pub fn verify_input(t: &Transaction, index: usize, spent: &[TxOut]) -> Result<(), Error> {
    check_spent(t, spent)?;
    with_raw(t, spent, |raw, prevouts| {
        PrecomputedTx::new(raw, prevouts)?
            .verify_input(index, STANDARD_SCRIPT_VERIFY_FLAGS)
            .map_err(|e| Error::Invalid(alloc::format!("input {index}: {e}")))
    })
}

/// The fee: what `spent` (one per input, in order) holds less what the
/// outputs pay.
pub fn fee(t: &Transaction, spent: &[TxOut]) -> Result<u64, Error> {
    check_spent(t, spent)?;
    let inp: u64 = spent.iter().map(|o| o.amount.0).sum();
    let out: u64 = t.outputs.iter().map(|o| o.amount.0).sum();
    inp.checked_sub(out)
        .ok_or_else(|| Error::Invalid(alloc::format!("outputs pay {out}, inputs hold {inp}")))
}

/// A made-up transaction that pays `outputs`: one input from an outpoint
/// that exists nowhere (its txid, in serialised byte order, is
/// `SHA-256("wltemu funding" ‖ nonce)`), so a scenario can hand a device a
/// previous transaction to spend that will never be broadcast. Version 2,
/// lock time 0, deterministic.
pub fn funding_tx(outputs: Vec<TxOut>, nonce: u32) -> Transaction {
    let mut seed = b"wltemu funding".to_vec();
    seed.extend_from_slice(&nonce.to_le_bytes());
    // outscript keeps txids in display order: the hash reversed.
    let mut txid = outscript::hash::sha256_once(&seed);
    txid.reverse();
    let outputs = outputs
        .into_iter()
        .enumerate()
        .map(|(n, o)| TxOut { n, ..o })
        .collect();
    Transaction {
        version: 2,
        inputs: alloc::vec![TxIn {
            txid,
            vout: 0,
            script: Vec::new(),
            sequence: 0xffff_ffff,
            witnesses: Vec::new(),
        }],
        outputs,
        locktime: 0,
    }
}

/// [`funding_tx`] paying `amount` satoshis to `address` on `network`.
pub fn funding_tx_to(
    address: &str,
    amount: u64,
    network: Network,
    nonce: u32,
) -> Result<Transaction, Error> {
    let script = super::address_to_script(address, network)?;
    Ok(funding_tx(alloc::vec![txout(amount, script)], nonce))
}

#[cfg(test)]
mod tests {
    use super::*;
    use outscript::btcraw::TapSighash;

    /// The transaction with every scriptSig and witness emptied: what it
    /// was before signing.
    fn stripped(t: &Transaction) -> Transaction {
        let mut t = t.clone();
        t.clear_inputs();
        t
    }

    fn out(value: u64, spk: &str) -> TxOut {
        txout(value, unhex(spk).unwrap())
    }

    /// BIP-143, "Native P2WPKH": input 0 spends a P2PK (legacy sighash),
    /// input 1 a P2WPKH.
    #[test]
    fn bip143_native_p2wpkh() {
        let unsigned_hex = "0100000002fff7f7881a8099afa6940d42d1e7f6362bec38171ea3edf433541db4e4ad969f0000000000eeffffffef51e1b804cc89d182d279655c3aa89e815b1b309fe287d9b2b55d57b90ec68a0100000000ffffffff02202cb206000000001976a9148280b37df378db99f66f85c95a783a76ac7a6d5988ac9093510d000000001976a9143bde42dbee7e4dbe6a21b2d50ce2f0167faa815988ac11000000";
        let unsigned = from_hex(unsigned_hex).unwrap();
        let code = unhex("76a9141d0f172a0ecb48aee1be1f2687d2963ae33f71a188ac").unwrap();
        let sighash = with_raw(&unsigned, &[], |raw, _| {
            raw.segwit_v0_sighash(1, &code, 600_000_000, 1).unwrap()
        });
        assert_eq!(
            hex(&sighash),
            "c37af31116d1b27caf68aae9e3ac82f1477929014d5b917657d0eb49478cb670"
        );
        let signed_hex = "01000000000102fff7f7881a8099afa6940d42d1e7f6362bec38171ea3edf433541db4e4ad969f00000000494830450221008b9d1dc26ba6a9cb62127b02742fa9d754cd3bebf337f7a55d114c8e5cdd30be022040529b194ba3f9281a99f2b1c0a19c0489bc22ede944ccf4ecbab4cc618ef3ed01eeffffffef51e1b804cc89d182d279655c3aa89e815b1b309fe287d9b2b55d57b90ec68a0100000000ffffffff02202cb206000000001976a9148280b37df378db99f66f85c95a783a76ac7a6d5988ac9093510d000000001976a9143bde42dbee7e4dbe6a21b2d50ce2f0167faa815988ac000247304402203609e17b84f6a7d30c80bfa610b5b4542f32a8a0d5447a12fb1366d7f01cc44a0220573a954c4518331561406f90300e8f3358f51928d43c212a8caed02de67eebee0121025476c2e83188368da1ff3e292e7acafcdb3566bb0ad253f62fc70f07aeee635711000000";
        let signed = from_hex(signed_hex).unwrap();
        assert_eq!(hex(&signed.bytes()), signed_hex);
        assert_eq!(hex(&stripped(&signed).bytes()), unsigned_hex);
        let spent = [
            out(
                625_000_000,
                "2103c9f4836b9a4f77fc0d81f7bcb01b7f1b35916864b9476c241ce9fc198bd25432ac",
            ),
            out(600_000_000, "00141d0f172a0ecb48aee1be1f2687d2963ae33f71a1"),
        ];
        verify(&signed, &spent).unwrap();
        // The wrong amount changes the BIP-143 digest.
        let mut wrong = spent.clone();
        wrong[1].amount.0 -= 1;
        let e = verify_input(&signed, 1, &wrong).unwrap_err();
        assert!(e.to_string().contains("input 1"), "{e}");
        // The P2PK input is legacy: the amount is not signed.
        verify_input(&signed, 0, &wrong).unwrap();
        assert_eq!(
            fee(&signed, &spent).unwrap(),
            1_225_000_000 - 112_340_000 - 223_450_000
        );
        assert!(verify(&signed, &spent[..1]).is_err());
    }

    /// BIP-143, "P2SH-P2WPKH".
    #[test]
    fn bip143_p2sh_p2wpkh() {
        let signed = from_hex("01000000000101db6b1b20aa0fd7b23880be2ecbd4a98130974cf4748fb66092ac4d3ceb1a5477010000001716001479091972186c449eb1ded22b78e40d009bdf0089feffffff02b8b4eb0b000000001976a914a457b684d7f0d539a46a45bbc043f35b59d0d96388ac0008af2f000000001976a914fd270b1ee6abcaea97fea7ad0402e8bd8ad6d77c88ac02473044022047ac8e878352d3ebbde1c94ce3a10d057c24175747116f8288e5d794d12d482f0220217f36a485cae903c713331d877c1f64677e3622ad4010726870540656fe9dcb012103ad1d8e89212f0b92c74d23bb710c00662ad1470198ac48c43f7d6f93a2a2687392040000").unwrap();
        let spent = [out(
            1_000_000_000,
            "a9144733f37cf4db86fbc2efed2500b4f4e49f31202387",
        )];
        verify(&signed, &spent).unwrap();
        let code = unhex("76a91479091972186c449eb1ded22b78e40d009bdf008988ac").unwrap();
        let sighash = with_raw(&signed, &spent, |raw, _| {
            raw.segwit_v0_sighash(0, &code, 1_000_000_000, 1).unwrap()
        });
        assert_eq!(
            hex(&sighash),
            "64f3b0f4dd2bb3aa1ce8566d220cc74dda9df97d8490cc81d89d735c92e59fb6"
        );
        assert_eq!(
            txid_hex(&signed),
            "ef48d9d0f595052e0f8cdcf825f7a5e50b6a388a81f206f3f4846e5ecd7a0c23"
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
        let unsigned_hex = "02000000097de20cbff686da83a54981d2b9bab3586f4ca7e48f57f5b55963115f3b334e9c010000000000000000d7b7cab57b1393ace2d064f4d4a2cb8af6def61273e127517d44759b6dafdd990000000000fffffffff8e1f583384333689228c5d28eac13366be082dc57441760d957275419a418420000000000fffffffff0689180aa63b30cb162a73c6d2a38b7eeda2a83ece74310fda0843ad604853b0100000000feffffffaa5202bdf6d8ccd2ee0f0202afbbb7461d9264a25e5bfd3c5a52ee1239e0ba6c0000000000feffffff956149bdc66faa968eb2be2d2faa29718acbfe3941215893a2a3446d32acd050000000000000000000e664b9773b88c09c32cb70a2a3e4da0ced63b7ba3b22f848531bbb1d5d5f4c94010000000000000000e9aa6b8e6c9de67619e6a3924ae25696bb7b694bb677a632a74ef7eadfd4eabf0000000000ffffffffa778eb6a263dc090464cd125c466b5a99667720b1c110468831d058aa1b82af10100000000ffffffff0200ca9a3b000000001976a91406afd46bcdfd22ef94ac122aa11f241244a37ecc88ac807840cb0000000020ac9a87f5594be208f8532db38cff670c450ed2fea8fcdefcc9a663f78bab962b0065cd1d";
        let unsigned = from_hex(unsigned_hex).unwrap();
        // inputSpending: (index, hash type, SigHash).
        for (i, ht, want) in [
            (
                0,
                3,
                "2514a6272f85cfa0f45eb907fcb0d121b808ed37c6ea160a5a9046ed5526d555",
            ),
            (
                1,
                0x83,
                "325a644af47e8a5a2591cda0ab0723978537318f10e6a63d4eed783b96a71a4d",
            ),
            (
                3,
                1,
                "bf013ea93474aa67815b1b6cc441d23b64fa310911d991e713cd34c7f5d46669",
            ),
            (
                4,
                0,
                "4f900a0bae3f1446fd48490c2958b5a023228f01661cda3496a11da502a7f7ef",
            ),
            (
                6,
                2,
                "15f25c298eb5cdc7eb1d638dd2d45c97c4c59dcaec6679cfc16ad84f30876b85",
            ),
            (
                7,
                0x82,
                "cd292de50313804dabe4685e83f923d2969577191a3e1d2882220dca88cbeb10",
            ),
            (
                8,
                0x81,
                "cccb739eca6c13a8a89e6e5cd317ffe55669bbda23f2fd37b0f18755e008edd2",
            ),
        ] {
            let got = with_raw(&unsigned, &spent, |raw, prevouts| {
                let mid = raw.taproot_midstate(prevouts).unwrap();
                raw.taproot_sighash(&mid, prevouts, i, &TapSighash::new(ht))
                    .unwrap()
            });
            assert_eq!(hex(&got), want, "input {i}");
        }
        let signed = from_hex("020000000001097de20cbff686da83a54981d2b9bab3586f4ca7e48f57f5b55963115f3b334e9c010000000000000000d7b7cab57b1393ace2d064f4d4a2cb8af6def61273e127517d44759b6dafdd990000000000fffffffff8e1f583384333689228c5d28eac13366be082dc57441760d957275419a41842000000006b4830450221008f3b8f8f0537c420654d2283673a761b7ee2ea3c130753103e08ce79201cf32a022079e7ab904a1980ef1c5890b648c8783f4d10103dd62f740d13daa79e298d50c201210279be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798fffffffff0689180aa63b30cb162a73c6d2a38b7eeda2a83ece74310fda0843ad604853b0100000000feffffffaa5202bdf6d8ccd2ee0f0202afbbb7461d9264a25e5bfd3c5a52ee1239e0ba6c0000000000feffffff956149bdc66faa968eb2be2d2faa29718acbfe3941215893a2a3446d32acd050000000000000000000e664b9773b88c09c32cb70a2a3e4da0ced63b7ba3b22f848531bbb1d5d5f4c94010000000000000000e9aa6b8e6c9de67619e6a3924ae25696bb7b694bb677a632a74ef7eadfd4eabf0000000000ffffffffa778eb6a263dc090464cd125c466b5a99667720b1c110468831d058aa1b82af10100000000ffffffff0200ca9a3b000000001976a91406afd46bcdfd22ef94ac122aa11f241244a37ecc88ac807840cb0000000020ac9a87f5594be208f8532db38cff670c450ed2fea8fcdefcc9a663f78bab962b0141ed7c1647cb97379e76892be0cacff57ec4a7102aa24296ca39af7541246d8ff14d38958d4cc1e2e478e4d4a764bbfd835b16d4e314b72937b29833060b87276c030141052aedffc554b41f52b521071793a6b88d6dbca9dba94cf34c83696de0c1ec35ca9c5ed4ab28059bd606a4f3a657eec0bb96661d42921b5f50a95ad33675b54f83000141ff45f742a876139946a149ab4d9185574b98dc919d2eb6754f8abaa59d18b025637a3aa043b91817739554f4ed2026cf8022dbd83e351ce1fabc272841d2510a010140b4010dd48a617db09926f729e79c33ae0b4e94b79f04a1ae93ede6315eb3669de185a17d2b0ac9ee09fd4c64b678a0b61a0a86fa888a273c8511be83bfd6810f0247304402202b795e4de72646d76eab3f0ab27dfa30b810e856ff3a46c9a702df53bb0d8cc302203ccc4d822edab5f35caddb10af1be93583526ccfbade4b4ead350781e2f8adcd012102f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f90141a3785919a2ce3c4ce26f298c3d51619bc474ae24014bcdd31328cd8cfbab2eff3395fa0a16fe5f486d12f22a9cedded5ae74feb4bbe5351346508c5405bcfee0020141ea0c6ba90763c2d3a296ad82ba45881abb4f426b3f87af162dd24d5109edc1cdd11915095ba47c3a9963dc1e6c432939872bc49212fe34c632cd3ab9fed429c4820141bbc9584a11074e83bc8c6759ec55401f0ae7b03ef290c3139814f545b58a9f8127258000874f44bc46db7646322107d4d86aec8e73b8719a61fff761d75b5dd9810065cd1d").unwrap();
        assert_eq!(hex(&stripped(&signed).bytes()), unsigned_hex);
        verify(&signed, &spent).unwrap();
        // A tampered output breaks the SIGHASH_ALL signatures.
        let mut bad = signed.clone();
        bad.outputs[0].amount.0 += 1;
        assert!(verify(&bad, &spent).is_err());
        // So does a wrong spent amount, even for an input that does not
        // sign all outputs: BIP-341 commits to every spent amount.
        let mut wrong = spent.clone();
        wrong[2].amount.0 += 1;
        assert!(verify_input(&signed, 0, &wrong).is_err());
    }

    #[test]
    fn funding_and_round_trips() {
        let addr = &super::super::derive_address(
            "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong",
            "",
            "m/84h/1h/0h/0/0",
            None,
            Network::Test,
        )
        .unwrap();
        let f = funding_tx_to(addr, 100_000, Network::Test, 7).unwrap();
        let back = Transaction::from_bytes(&f.bytes()).unwrap();
        assert_eq!(back.bytes(), f.bytes());
        assert!(!f.has_witness());
        assert_eq!(txid_hex(&f).len(), 64);
        assert_ne!(
            f.hash(),
            funding_tx_to(addr, 100_000, Network::Test, 8)
                .unwrap()
                .hash()
        );
        // Pinned: the previous transaction a device is shown must not
        // change between releases (the scenarios' signatures commit to it).
        let f = funding_tx_to(
            "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu",
            100_000,
            Network::Main,
            0,
        )
        .unwrap();
        let mut seed = b"wltemu funding".to_vec();
        seed.extend_from_slice(&0u32.to_le_bytes());
        let mut want = alloc::format!("0200000001{}", hex(&outscript::hash::sha256_once(&seed)));
        want += "0000000000ffffffff01a086010000000000160014c0cebcd6c3d3ca8c75dc5ec62ebe55330ef910e200000000";
        assert_eq!(hex(&f.bytes()), want);
        assert!(from_hex("0100").is_err());
    }
}
