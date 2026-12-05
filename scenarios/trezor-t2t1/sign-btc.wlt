# Trezor Model T: sign a Bitcoin transaction.
#
# With "abandon x11 about" restored, the device signs a P2WPKH transaction:
# one input, 100000 sat on its first BIP-84 address (paid by a made-up
# previous transaction it is given to learn the amount; never broadcast),
# 90000 sat to another address, 9000 back to its own change address, a
# 1000 sat fee. The session answers every TxRequest from that plan; the
# output's address, its amount, then the total and the fee are read off the
# touch screen and confirmed there (the last one held). The signed
# transaction is then checked by wltemu's own BIP-143 sighash and ECDSA
# verification against the spent output, its outputs compared, and decoded
# by Bitcoin Core (`decoderawtransaction`).

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
# 2.13.1: "RECIPIENT #1" and the address (CONTINUE); "AMOUNT #1: 0.0009
# BTC" (CONFIRM); "SUMMARY: Total amount: 0.00091 BTC, Including fee:
# 0.00001 BTC" (HOLD TO CONFIRM). The change output is not shown.
wait    screen ~ "$TO" within 60s
settle  300ms within 10s
png     sign-btc-recipient.png
touch   160 212                 # CONTINUE
wait    screen ~ "0.0009 BTC" within 60s
settle  300ms within 10s
png     sign-btc-amount.png
touch   160 212                 # CONFIRM
wait    screen ~ "0.00091 BTC" within 60s
expect  screen ~ "0.00001 BTC"
settle  300ms within 10s
png     sign-btc-total.png
touch   160 212 2500ms          # HOLD TO CONFIRM
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
rpc     decoderawtransaction $TX
capture DECODED rpc
