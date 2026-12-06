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

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
# What the device shows is what the plan says: the external output with its
# amount and address, then the total and the fee.
wait    screen ~ "0.0009 BTC to" within 60s
settle  800ms within 30s
expect  screen ~ "$TO"
png     sign-btc-output.png
hold    confirm
run     1200ms
release confirm
wait    screen ~ "0.00091 BTC" within 60s
settle  800ms within 30s
expect  screen ~ "fee of 0.00001 BTC"
png     sign-btc-fee.png
hold    confirm
run     1200ms
release confirm
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
