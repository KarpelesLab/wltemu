#!/usr/bin/env python3
"""Independent checks of what a hardware wallet reported.

Nothing here comes from the wallet vendor: BIP-39, BIP-32 and addresses use
embit (MIT, https://github.com/diybitcoinhardware/embit), and the message
signature check is a small secp256k1 implementation written here from the
public specifications (SEC 1 v2 section 4.1.6 public key recovery; the
"Bitcoin Signed Message" format of Bitcoin Core's `signmessage`, with the
BIP-137 header byte for segwit addresses).

    verify.py mnemonic-address "<words>" <path> <address> [--passphrase P] [--network main|test|regtest]
    verify.py mnemonic-xpub    "<words>" <path> <xpub>    [--passphrase P]
    verify.py mnemonic-valid   "<words>"
    verify.py message <address> <base64 signature> <message> [--network ...]
    verify.py address "<words>" <path> [--passphrase P] [--network ...]   print it

Exit status 0 when the check holds; 1 (with the reason on stderr) when not.
"""

import argparse
import base64
import hashlib
import sys

try:
    from embit import bip32, bip39, script
    from embit.networks import NETWORKS
except ImportError:  # pragma: no cover
    sys.exit("verify.py needs embit: pip install embit")

# -- secp256k1 (SEC 2 v2 section 2.4.1) -----------------------------------------
P = 2**256 - 2**32 - 977
N = 0xFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141
G = (
    0x79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798,
    0x483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8,
)


def _add(a, b):
    if a is None:
        return b
    if b is None:
        return a
    if a[0] == b[0] and (a[1] + b[1]) % P == 0:
        return None
    if a == b:
        lam = 3 * a[0] * a[0] * pow(2 * a[1], -1, P) % P
    else:
        lam = (b[1] - a[1]) * pow(b[0] - a[0], -1, P) % P
    x = (lam * lam - a[0] - b[0]) % P
    return (x, (lam * (a[0] - x) - a[1]) % P)


def _mul(k, pt):
    r = None
    while k:
        if k & 1:
            r = _add(r, pt)
        pt = _add(pt, pt)
        k >>= 1
    return r


def _compressed(pt):
    return bytes([2 + (pt[1] & 1)]) + pt[0].to_bytes(32, "big")


def _varint(n):
    if n < 0xFD:
        return bytes([n])
    if n <= 0xFFFF:
        return b"\xfd" + n.to_bytes(2, "little")
    return b"\xfe" + n.to_bytes(4, "little")


def message_hash(msg: bytes) -> bytes:
    """Bitcoin Core's signed-message digest: double SHA-256 of the magic
    prefix and the message, each with its length."""
    magic = b"Bitcoin Signed Message:\n"
    data = _varint(len(magic)) + magic + _varint(len(msg)) + msg
    return hashlib.sha256(hashlib.sha256(data).digest()).digest()


def recover(sig65: bytes, digest: bytes):
    """The public key that made a 65-byte compact signature, and the header's
    address kind. Header (BIP-137): 27-30 P2PKH uncompressed, 31-34 P2PKH
    compressed, 35-38 P2SH-P2WPKH, 39-42 P2WPKH; low two bits = recovery id."""
    h = sig65[0]
    if not 27 <= h <= 42:
        raise ValueError(f"bad signature header {h}")
    recid = (h - 27) & 3
    kind = ["p2pkh-uncompressed", "p2pkh", "p2sh-p2wpkh", "p2wpkh"][(h - 27) // 4]
    r = int.from_bytes(sig65[1:33], "big")
    s = int.from_bytes(sig65[33:65], "big")
    if not (0 < r < N and 0 < s < N):
        raise ValueError("r or s out of range")
    x = r + (recid >> 1) * N
    if x >= P:
        raise ValueError("bad recovery id")
    y = pow((x * x * x + 7) % P, (P + 1) // 4, P)
    if (y & 1) != (recid & 1):
        y = P - y
    R = (x, y)
    if _mul(N, R) is not None:
        raise ValueError("R is not on the curve's subgroup")
    e = int.from_bytes(digest, "big")
    rinv = pow(r, -1, N)
    Q = _add(_mul(s * rinv % N, R), _mul((-e * rinv) % N, G))
    if Q is None:
        raise ValueError("no public key")
    # And the plain ECDSA verification with it (SEC 1 section 4.1.4).
    w = pow(s, -1, N)
    pt = _add(_mul(e * w % N, G), _mul(r * w % N, Q))
    if pt is None or pt[0] % N != r:
        raise ValueError("signature does not verify")
    return Q, kind


def _network(name):
    return NETWORKS[{"main": "main", "test": "test", "regtest": "regtest"}[name]]


def address_of(words, path, passphrase, network, kind=None):
    seed = bip39.mnemonic_to_seed(words, password=passphrase)
    root = bip32.HDKey.from_seed(seed)
    key = root.derive(path)
    net = _network(network)
    purpose = path.replace("'", "h").split("/")[1] if "/" in path else ""
    kind = kind or {"44h": "p2pkh", "49h": "p2sh-p2wpkh", "84h": "p2wpkh", "86h": "p2tr"}.get(purpose, "p2pkh")
    pub = key.get_public_key()
    if kind == "p2pkh":
        return script.p2pkh(pub).address(net)
    if kind == "p2sh-p2wpkh":
        return script.p2sh(script.p2wpkh(pub)).address(net)
    if kind == "p2wpkh":
        return script.p2wpkh(pub).address(net)
    if kind == "p2tr":
        return script.p2tr(pub).address(net)
    raise ValueError(kind)


def fail(msg):
    print(f"FAIL: {msg}", file=sys.stderr)
    sys.exit(1)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("cmd")
    ap.add_argument("args", nargs="*")
    ap.add_argument("--passphrase", default="")
    ap.add_argument("--network", default="main", choices=["main", "test", "regtest"])
    a = ap.parse_args()
    if a.cmd in ("mnemonic-address", "mnemonic-xpub", "mnemonic-valid", "address"):
        words = " ".join(a.args[0].split())
        if not bip39.mnemonic_is_valid(words):
            fail(f"{words!r} is not a valid BIP-39 mnemonic (word list or checksum)")
        print(f"mnemonic: {len(words.split())} words, checksum valid")
    if a.cmd == "mnemonic-valid":
        return
    if a.cmd == "address":
        print(address_of(words, a.args[1], a.passphrase, a.network))
        return
    if a.cmd == "mnemonic-address":
        path, want = a.args[1], a.args[2].split()[-1]
        got = address_of(words, path, a.passphrase, a.network)
        if got != want:
            fail(f"{path}: the mnemonic derives {got}, the device said {want}")
        print(f"OK: {path} -> {got}")
    elif a.cmd == "mnemonic-xpub":
        # The device's line may be "xpub: zpub6r...": the last word. Its
        # version bytes (xpub / ypub / zpub) say what script it is for; the
        # key and chain code after them are what is compared.
        path, want = a.args[1], a.args[2].split()[-1]
        seed = bip39.mnemonic_to_seed(words, password=a.passphrase)
        key = bip32.HDKey.from_seed(seed).derive(path).to_public()
        from embit import base58

        got = key.to_base58()
        if base58.decode_check(got)[4:] != base58.decode_check(want)[4:]:
            fail(f"{path}: the mnemonic derives {got}, the device said {want}")
        print(f"OK: {path} -> {want} (same key and chain code as {got})")
    elif a.cmd == "message":
        # The device lines may be "signature: <base64>": the last word.
        addr, sig_b64, msg = a.args[0].split()[-1], a.args[1].split()[-1], a.args[2]
        sig = base64.b64decode(sig_b64)
        if len(sig) != 65:
            fail(f"signature is {len(sig)} bytes, not 65")
        try:
            Q, kind = recover(sig, message_hash(msg.encode()))
        except ValueError as e:
            fail(str(e))
        from embit.ec import PublicKey

        pub = PublicKey.parse(_compressed(Q))
        net = _network(a.network)
        got = {
            "p2pkh": lambda: script.p2pkh(pub).address(net),
            "p2sh-p2wpkh": lambda: script.p2sh(script.p2wpkh(pub)).address(net),
            "p2wpkh": lambda: script.p2wpkh(pub).address(net),
        }.get(kind, lambda: None)()
        if got != addr:
            fail(f"the signature recovers {kind} {got}, not {addr}")
        print(f"OK: signature by {addr} ({kind}) over {msg!r}")
    else:
        fail(f"unknown command {a.cmd}")


if __name__ == "__main__":
    main()
