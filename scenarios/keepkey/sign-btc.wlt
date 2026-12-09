# KeepKey: sign a Bitcoin transaction.
#
# With "abandon x11 about" restored, the device signs a P2WPKH transaction:
# one input, 100000 sat on its first BIP-84 address (paid by a made-up
# previous transaction it is given to learn the amount; never broadcast),
# 90000 sat to another address, 9000 back to its own change address, a
# 1000 sat fee. The session answers every TxRequest from that plan (the
# legacy `TxAck`, which the KeepKey schema carries Trezor's split names
# for); the output and the total are confirmed screen by screen on the
# device, by holding the button. The signed transaction is then verified
# against the spent output under Bitcoin Core's script rules (`btc tx`:
# BIP-143 sighash, ECDSA), and its outputs compared.
#
# Releases up to 5.7.0 have no native segwit (asked for a BIP-84 address they
# answer the path's P2PKH one) and cannot take a bech32 address in a
# transaction (`TxAck` with one is refused, "Could not parse protocol
# buffer message"): on them the same plan spends a legacy P2PKH output
# instead, the first BIP-44 address, with BIP-44 change (legacy sighash),
# and pays a legacy address. Which one is decided by what the device shows
# for the BIP-84 path, as restore.wlt does.

include recover-abandon.inc

env     PURPOSE 44h
env     SCRIPT SPENDADDRESS
env     TO 1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2
mark    screen
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS show_display=true
wait    screen changed within 30s
# Until the address is drawn: 5.11.0 fades the home screen out and
# leaves the panel dark for about a second first, longer than a settle
# (four 16 KiB flash sector erases: docs/wallets/keepkey.md).
repeat  300
  break if screen ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
  break if screen ~ "dhfNsVncGkXed"
  run     100ms
end
settle  800ms within 30s
png     sign-btc-kind.png
repeat  1
  break if not screen ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
  env     PURPOSE 84h
  env     SCRIPT SPENDWITNESS
  env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
end
include confirm.inc
trezor  expect Address within 30s

trezor  send   GetAddress address_n=m/$PURPOSE/0h/0h/0/0 script_type=$SCRIPT
trezor  expect Address within 30s
capture IN trezor address

trezor  sign-tx in m/$PURPOSE/0h/0h/0/0 $IN 100000 out $TO 90000 change m/$PURPOSE/0h/0h/1/0 9000
# What the device shows is what the plan says: the external output with its
# amount and address, then the total and the fee.
wait    screen ~ "0.0009 BTC to" within 60s
settle  800ms within 30s
expect  screen ~ "$TO"
png     sign-btc-output.png
include confirm.inc
wait    screen ~ "0.00091 BTC" within 60s
settle  800ms within 30s
expect  screen ~ "fee of 0.00001 BTC"
png     sign-btc-fee.png
include confirm.inc
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
