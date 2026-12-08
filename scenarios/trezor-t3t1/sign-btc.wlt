# Trezor Safe 5: sign a Bitcoin transaction, natively.
#
# The restored "abandon x11 about" seed (recover-abandon.inc); `SignTx` for
# a P2WPKH spend of a made-up previous output paying the device's first
# BIP-84 address: 0.0009 BTC to an external address, 0.00009 back as change
# (m/84h/0h/0h/1/0), 0.00001 fee. The session answers every `TxRequest`;
# the device shows the recipient's address, the amount and the summary
# (total, fee), each read off the screen and tapped on, then "Hold to
# sign" (held on the circle). Checked: the signed transaction's input
# verifies against the output it spends under Bitcoin Core's script rules,
# and it pays what was asked (`btc tx`).

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
wait    screen ~ "$TO" within 60s
settle  300ms within 10s
png     sign-btc-recipient.png
include next.inc                # Tap to continue
wait    screen ~ "0.0009 BTC" within 30s
settle  300ms within 10s
png     sign-btc-amount.png
include next.inc                # Tap to continue
wait    screen ~ "0.00091 BTC" within 60s
settle  300ms within 10s
expect  screen ~ "0.00001 BTC"
png     sign-btc-total.png
include next.inc                # Tap to continue
settle  300ms within 10s
png     sign-btc-hold.png
touch   120 120 3000ms          # Hold to sign
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
