# Trezor Safe 3: sign a Bitcoin transaction, natively.
#
# The restored "abandon x11 about" seed (recover-abandon.inc); `SignTx` for
# a P2WPKH spend of a made-up previous output paying the device's first
# BIP-84 address: 0.0009 BTC to an external address, 0.00009 back as change
# (m/84h/0h/0h/1/0), 0.00001 fee. The session answers every `TxRequest`;
# the device shows the recipient ("RECIPIENT #1", CONTINUE), the amount
# (CONFIRM), the total and the fee (HOLD TO CONFIRM), each read off the
# OLED. Checked: the signed transaction's input verifies against the output
# it spends under Bitcoin Core's script rules, and it pays what was asked
# (`btc tx`).

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
wait    screen ~ "$TO" within 60s
settle  300ms within 10s
png     sign-btc-recipient.png
press   right                   # CONTINUE
wait    screen ~ "0.0009 BTC" within 30s
settle  300ms within 10s
png     sign-btc-amount.png
press   right                   # CONFIRM
wait    screen ~ "0.00091 BTC" within 60s
settle  300ms within 10s
expect  screen ~ "0.00001 BTC"
png     sign-btc-total.png
hold    right                   # HOLD TO CONFIRM
run     3s
release right
settle  300ms within 10s
# 2.12 confirms with both buttons (CONFIRM in the middle) and has the fee
# rate on the right ("FEE INFO ... sat/vB"): back, then both.
repeat  1
  break if trezor received TxRequest
  break if not screen ~ "sat/vB"
  png     sign-btc-fee-info.png
  press   left
  settle  300ms within 10s
  hold    left
  hold    right
  run     200ms
  release left
  release right
end
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
