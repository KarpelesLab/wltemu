# OneKey Touch: sign a Bitcoin transaction.
#
# With "abandon x11 about" restored on the device (`recover-abandon.inc`),
# it signs a P2WPKH transaction: one input, 100000 sat on its first BIP-84
# address (paid by a made-up previous transaction it is given to learn the
# amount; never broadcast), 90000 sat to another address, 9000 back to its
# own change address, a 1000 sat fee. The session answers every TxRequest
# from that plan (the Trezor wire protocol). The device's review is read
# off the touch screen and confirmed there: "View Transaction" (SEND
# 0.0009 BTC TO and the address; Continue), "Sign Bitcoin Transaction"
# (Amount, Fee, Total Amount; Continue), then "Confirm Transaction" and its
# "Slide to Sign" slider, swiped. The change output is not shown. The signed
# transaction is then verified against the spent output under Bitcoin
# Core's script rules (`btc tx`: BIP-143 sighash, ECDSA), and its outputs
# compared.

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
wait    screen ~ "View Transaction" within 60s
settle  500ms within 30s
expect  screen ~ "SEND 0.0009 BTC TO"
expect  screen ~ "$TO"
png     sign-btc-output.png
touch   356 744                       # Continue
wait    screen ~ "0.00091 BTC" within 60s
settle  500ms within 30s
expect  region 0 230 480 70 ~ "Amount"
expect  region 0 230 480 70 ~ "0.0009 BTC"
expect  region 0 320 480 70 ~ "Fee"
expect  region 0 320 480 70 ~ "0.00001 BTC"
expect  region 0 410 480 80 ~ "0.00091 BTC"
png     sign-btc-total.png
touch   356 744                       # Continue
wait    screen ~ "Confirm Transaction" within 60s
settle  500ms within 30s
png     sign-btc-slide.png
swipe   60 630 440 630 600ms          # Slide to Sign
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
