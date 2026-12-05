# Trezor Model One: sign a Bitcoin transaction.
#
# With "abandon x11 about" restored, the device signs a P2WPKH transaction:
# one input, 100000 sat on its first BIP-84 address (paid by a made-up
# previous transaction it is given to learn the amount; never broadcast),
# 90000 sat to another address, 9000 back to its own change address, a
# 1000 sat fee. The session answers every TxRequest from that plan; the
# output, the amount and the fee are confirmed screen by screen on the
# device. The signed transaction is then checked by wltemu's own BIP-143
# sighash and ECDSA verification against the spent output, its outputs
# compared, and decoded by Bitcoin Core (`decoderawtransaction`).

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
# What the device shows is what the plan says: the external output with its
# amount and address, then the total and the fee.
wait    screen ~ "0.0009 BTC to" within 60s
expect  screen ~ "$TO"
png     sign-btc-output.png
press   right
# ("Confirm sending: 0.00091 BTC including fee: 0.00001 BTC" since 1.12;
# "Really send 0.00091 BTC from your wallet? Fee included: 0.00001 BTC"
# before.)
wait    screen ~ "0.00091 BTC" within 60s
expect  screen ~ "0.00001 BTC"
png     sign-btc-fee.png
press   right
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
rpc     decoderawtransaction $TX
capture DECODED rpc
