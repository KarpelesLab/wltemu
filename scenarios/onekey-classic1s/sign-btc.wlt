# OneKey Classic 1S: sign a Bitcoin transaction.
#
# With "abandon x11 about" restored, the device signs a P2WPKH transaction:
# one input, 100000 sat on its first BIP-84 address (paid by a made-up
# previous transaction it is given to learn the amount; never broadcast),
# 90000 sat to another address, 9000 back to its own change address, a
# 1000 sat fee. The session answers every TxRequest from that plan; the
# output's address and amount, the total and the fee are confirmed on the
# device, as shown. The signed transaction is then verified against the
# spent output under Bitcoin Core's script rules (`btc tx`: BIP-143 sighash,
# ECDSA), and its outputs compared.

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
# The address and the amount, each checked where it shows: 3.10.0 on show
# "Send to:" then "Amount:", 3.0.0-3.9.0 "Amount:" then "Send to:".
repeat 600
  break if screen ~ "Send to:"
  break if screen ~ "Amount:"
  settle 100ms
end
repeat 1
  break if screen ~ "Send to:"
  expect  screen ~ "0.0009 BTC"
  press   ok
  wait    screen ~ "Send to:" within 10s
end
expect  screen ~ "$TO"
png     sign-btc-output.png
press   ok
wait    screen !~ "Send to:" within 10s
settle  300ms
# 3.10.0 on: "Amount:", then "Total Amount:" with the fee on its second
# page; 3.0.0-3.9.0: "Fee:", then "Total Amount:" last.
repeat 1
  break if screen ~ "Fee:"
  expect  screen ~ "Amount:"
  expect  screen ~ "0.0009 BTC"
  press   ok
  wait    screen ~ "Total Amount:" within 10s
  expect  screen ~ "0.00091 BTC"
  png     sign-btc-total.png
  press   down
  settle  300ms
end
png     sign-btc-fee.png
expect  screen ~ "Fee:"
expect  screen ~ "0.00001 BTC"
press   ok
settle  500ms
repeat 1
  break if not screen ~ "Total Amount:"
  expect  screen ~ "0.00091 BTC"
  png     sign-btc-total.png
  press   ok
end
# The 1S asks once more: "Do you want to sign this Bitcoin transaction?"
settle  300ms
repeat 1
  break if not screen ~ "Do you want to sign this"
  png     sign-btc-confirm.png
  press   ok
end
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
