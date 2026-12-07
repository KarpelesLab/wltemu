# Trezor Model T: sign a Bitcoin transaction.
#
# With "abandon x11 about" restored, the device signs a P2WPKH transaction:
# one input, 100000 sat on its first BIP-84 address (paid by a made-up
# previous transaction it is given to learn the amount; never broadcast),
# 90000 sat to another address, 9000 back to its own change address, a
# 1000 sat fee. The session answers every TxRequest from that plan; the
# output's address, its amount, then the total and the fee are read off the
# touch screen and confirmed there (the last one held). The signed
# transaction is then verified against the spent output under Bitcoin
# Core's script rules (`btc tx`: BIP-143 sighash, ECDSA), and its outputs
# compared.

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture IN trezor address

env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
trezor  sign-tx in m/84h/0h/0h/0/0 $IN 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
# 2.6 and later: "RECIPIENT #1" and the address (CONTINUE); "AMOUNT #1:
# 0.0009 BTC" (CONFIRM); "SUMMARY: Total amount: 0.00091 BTC, Including
# fee: 0.00001 BTC" (HOLD TO CONFIRM). Before 2.6 the amount is on the
# recipient's screen ("Confirm sending: 0.0009 BTC to" and the address),
# then "Confirm transaction" with the total and the fee (Hold to confirm).
# The change output is not shown.
wait    screen ~ "$TO" within 60s
settle  300ms within 10s
png     sign-btc-recipient.png
repeat  1                       # before 2.6
  break if not screen ~ "0.0009 BTC to"
  touch   160 212               # confirm
  wait    screen ~ "0.00091 BTC" within 60s
end
repeat  1                       # 2.6 and later
  break if screen ~ "0.00091 BTC"
  touch   160 212               # CONTINUE
  wait    screen ~ "0.0009 BTC" within 60s
  settle  300ms within 10s
  png     sign-btc-amount.png
  # 2.9.4 traps (UDF, "UF @ 0x081A9C2C": its arc drawing's angle check)
  # when CONFIRM lands at one instant 300 ms after the amount settles; 50
  # ms later it does not: an emulator fault, not the firmware's (its
  # compares make that trap unreachable on a real FPU; rsemu#206,
  # docs/wallets/trezor.md). Stay clear of it.
  run     100ms
  touch   160 212               # CONFIRM
end
wait    screen ~ "0.00091 BTC" within 60s
settle  300ms within 10s        # drawn in steps: all of it, then read
expect  screen ~ "0.00001 BTC"
png     sign-btc-total.png
touch   160 212 2500ms          # HOLD TO CONFIRM
trezor  expect TxRequest request_type=TXFINISHED within 60s
capture TX trezor signed_tx
btc     tx $TX spends $IN 100000 pays $TO 90000
