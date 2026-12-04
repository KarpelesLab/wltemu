#!/usr/bin/env python3
"""A private Bitcoin Core regtest node for the signing scenario, and the two
ends of the transaction around the device.

    regtest.py node                  run bitcoind (foreground) in $WLT_OUT/regtest
    regtest.py fund <address> <path> write tx.json: spend a fresh coinbase paid
                                     to <address> (the device's key at <path>)
    regtest.py check <signed-tx-hex | file>
                                     testmempoolaccept, then mine it; and an
                                     independent check of the signature (embit)

The node gets free ports and its own datadir under $WLT_OUT, so runs in
parallel (`wltemu matrix --jobs N`) do not meet. The scenario starts `node`
as a background host command, so wltemu stops it when the run ends.

tx.json is what `trezorctl btc sign-tx` reads: the coin, the inputs and
outputs with the field names of the Trezor protocol's public message
definitions (as trezorctl prints messages with `-v`), and the previous
transactions by txid. No trezorlib source was read; trezorctl took it as
written, and the device's screens and Bitcoin Core agree on what it means.

The payment goes to a fixed address, the first BIP-84 regtest address of the
BIP-39 vector "zoo x11 wrong" (PAY_MNEMONIC), so the screen that shows it is
the same on every run (and its glyphs, once learned, always read).
"""

import json
import os
import socket
import subprocess
import sys
import time

OUT = os.environ.get("WLT_OUT", ".")
DIR = os.path.join(OUT, "regtest")
PAY = 100_000_000  # 1 BTC
PAY_MNEMONIC = "zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo zoo wrong"
FEE = 12_345
HARDENED = 0x8000_0000


def free_port():
    s = socket.socket()
    s.bind(("127.0.0.1", 0))
    p = s.getsockname()[1]
    s.close()
    return p


def cli(*args, wallet=None):
    conf = os.path.join(DIR, "bitcoin.conf")
    cmd = ["bitcoin-cli", f"-conf={conf}", f"-datadir={DIR}"]
    if wallet:
        cmd.append(f"-rpcwallet={wallet}")
    r = subprocess.run(cmd + [str(a) for a in args], capture_output=True, text=True)
    if r.returncode:
        raise RuntimeError(f"bitcoin-cli {' '.join(map(str, args))}: {r.stderr.strip()}")
    out = r.stdout.strip()
    try:
        return json.loads(out)
    except ValueError:
        return out


def wait_ready():
    for _ in range(300):
        try:
            cli("getblockchaininfo")
            return
        except (RuntimeError, FileNotFoundError):
            time.sleep(0.1)
    sys.exit("bitcoind did not come up")


def node():
    os.makedirs(DIR, exist_ok=True)
    with open(os.path.join(DIR, "bitcoin.conf"), "w") as f:
        f.write(
            "regtest=1\nserver=1\ntxindex=1\nfallbackfee=0.0001\nlisten=0\n"
            "rpcuser=wltemu\nrpcpassword=wltemu\n"
            f"[regtest]\nrpcport={free_port()}\nport={free_port()}\nrpcbind=127.0.0.1\nrpcallowip=127.0.0.1\n"
        )
    os.execvp("bitcoind", ["bitcoind", f"-conf={DIR}/bitcoin.conf", f"-datadir={DIR}", "-printtoconsole=0"])


def parse_path(p):
    out = []
    for c in p.split("/")[1:]:
        h = c.endswith(("h", "'"))
        out.append(int(c.rstrip("h'")) + (HARDENED if h else 0))
    return out


def fund(address, path):
    wait_ready()
    if "w" not in cli("listwallets"):
        cli("createwallet", "w")
    mine_to = cli("getnewaddress", "", "bech32", wallet="w")
    # A coinbase to the device, buried under 100 blocks so it can be spent.
    block = cli("generatetoaddress", 1, address)[0]
    cli("generatetoaddress", 100, mine_to)
    cb = cli("getblock", block, 2)["tx"][0]
    vout = next(o for o in cb["vout"] if o["scriptPubKey"].get("address") == address)
    amount = round(vout["value"] * 100_000_000)
    from embit import bip32, bip39, script as escript
    from embit.networks import NETWORKS

    key = bip32.HDKey.from_seed(bip39.mnemonic_to_seed(PAY_MNEMONIC)).derive("m/84h/1h/0h/0/0")
    pay_to = escript.p2wpkh(key.get_public_key()).address(NETWORKS["regtest"])
    change_path = path.rsplit("/", 2)[0] + "/1/0"
    prev = {
        "version": cb["version"],
        "lock_time": cb["locktime"],
        "inputs": [
            {
                "prev_hash": "00" * 32,
                "prev_index": 0xFFFFFFFF,
                "script_sig": cb["vin"][0]["coinbase"],
                "sequence": cb["vin"][0]["sequence"],
            }
        ],
        "bin_outputs": [
            {"amount": round(o["value"] * 100_000_000), "script_pubkey": o["scriptPubKey"]["hex"]}
            for o in cb["vout"]
        ],
    }
    tx = {
        "coin_name": "Regtest",
        "inputs": [
            {
                "address_n": parse_path(path),
                "prev_hash": cb["txid"],
                "prev_index": vout["n"],
                "amount": amount,
                "script_type": "SPENDWITNESS",
                "sequence": 0xFFFFFFFD,
            }
        ],
        "outputs": [
            {"address": pay_to, "amount": PAY, "script_type": "PAYTOADDRESS"},
            {
                "address_n": parse_path(change_path),
                "amount": amount - PAY - FEE,
                "script_type": "PAYTOWITNESS",
            },
        ],
        "details": {"version": 2, "lock_time": 0},
        "prev_txes": {cb["txid"]: prev},
    }
    with open(os.path.join(OUT, "tx.json"), "w") as f:
        json.dump(tx, f, indent=1)
    with open(os.path.join(OUT, "tx-expect.json"), "w") as f:
        json.dump({"pay_to": pay_to, "pay": PAY, "fee": FEE, "input": amount,
                   "prevout_script": vout["scriptPubKey"]["hex"]}, f)
    # What the device must show; the address last, for `capture`.
    print(os.path.join(OUT, "tx.json"))
    print(f"pay {PAY} sat, fee {FEE} sat, from {amount} sat; to:")
    print(pay_to)


def check(arg):
    wait_ready()
    hexed = open(arg).read() if os.path.exists(arg) else arg
    hexed = hexed.strip().split()[-1]
    exp = json.load(open(os.path.join(OUT, "tx-expect.json")))
    independent(hexed, exp)
    res = cli("testmempoolaccept", json.dumps([hexed]))[0]
    if not res.get("allowed"):
        sys.exit(f"FAIL: testmempoolaccept refused it: {res}")
    print(f"OK: testmempoolaccept allowed {res['txid']}, fee {res['fees']['base']} BTC")
    txid = cli("sendrawtransaction", hexed)
    cli("generatetoaddress", 1, cli("getnewaddress", "", "bech32", wallet="w"))
    got = cli("getrawtransaction", txid, "true")
    if got.get("confirmations", 0) < 1:
        sys.exit(f"FAIL: {txid} did not confirm")
    print(f"OK: {txid} mined in block {got['blockhash']}")


def independent(hexed, exp):
    """Without the node: the outputs are what was asked, and the witness
    signature verifies (BIP-143 digest, secp256k1) with the key whose hash
    the spent output commits to."""
    from embit import script as escript
    from embit.ec import PublicKey, Signature
    from embit.networks import NETWORKS
    from embit.transaction import Transaction

    tx = Transaction.parse(bytes.fromhex(hexed))
    net = NETWORKS["regtest"]
    outs = [(o.script_pubkey.address(net), o.value) for o in tx.vout]
    if (exp["pay_to"], exp["pay"]) not in outs:
        sys.exit(f"FAIL: no output of {exp['pay']} sat to {exp['pay_to']}: {outs}")
    fee = exp["input"] - sum(v for _, v in outs)
    if fee != exp["fee"]:
        sys.exit(f"FAIL: fee is {fee} sat, not {exp['fee']}")
    w = tx.vin[0].witness.items
    sig, pub = w[0], PublicKey.parse(w[1])
    spk = escript.Script(bytes.fromhex(exp["prevout_script"]))
    if escript.p2wpkh(pub).data != spk.data:
        sys.exit("FAIL: the witness key is not the one the spent output pays")
    h = tx.sighash_segwit(0, escript.p2pkh(pub), exp["input"], sighash=sig[-1])
    if not pub.verify(Signature.parse(sig[:-1]), h):
        sys.exit("FAIL: the input's signature does not verify")
    print(f"OK: independent check: outputs, fee {fee} sat, and the signature by {pub.sec().hex()} verify")


if __name__ == "__main__":
    cmd = sys.argv[1] if len(sys.argv) > 1 else ""
    if cmd == "node":
        node()
    elif cmd == "fund" and len(sys.argv) == 4:
        fund(sys.argv[2], sys.argv[3])
    elif cmd == "check" and len(sys.argv) == 3:
        check(sys.argv[2])
    else:
        sys.exit(__doc__)
