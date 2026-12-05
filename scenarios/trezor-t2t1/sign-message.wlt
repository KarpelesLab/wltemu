# Trezor Model T: sign a message.
#
# With "abandon x11 about" restored, `SignMessage` with the first BIP-44
# key. 2.6 and later show "SIGNING ADDRESS" with the address (CONTINUE),
# then "CONFIRM MESSAGE" with the message (HOLD TO CONFIRM; 2.8.10 has a
# plain button there). Before 2.6 the title is "Sign BTC message" (2.1:
# "Sign message"); 2.4.3 shows "Confirm address:" then "Confirm message:",
# 2.3 and 2.1 only the message, each with its confirm button. The signature
# is checked twice, neither time by Trezor code: wltemu's own secp256k1
# recovery and verification over the signed-message digest (`btc
# message`), and Bitcoin Core's `verifymessage` on the RPC node
# (`$BTC_RPC`, default rpc.modchain.net).

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
env     FROM 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
# The first screen: the address (2.6 and later) or the message.
repeat  40
  settle  300ms within 30s
  break if screen ~ "$FROM"
  break if screen ~ "emulated"
end
# 2.6 and later: the address the device signs with, as it shows it (the
# address font's narrow `1` reads as "1 L": matched with whitespace
# ignored).
repeat  1
  break if not screen ~ "$FROM"
  png     sign-message-address.png
  touch   160 212               # CONTINUE
  wait    screen ~ "emulated" within 30s
end
# The message, wrapped ("wltemu: real firmwa|re, emulated hardwa|re" on
# 2.13.1).
settle  300ms within 10s        # drawn in steps: all of it, then read
expect  screen ~ "$MSG"
png     sign-message-text.png
# HOLD TO CONFIRM; a plain button takes the long touch as a tap.
repeat  3
  touch   160 212 2500ms
  settle  500ms within 30s
  break if trezor received MessageSignature
  png     sign-message-more-$N.png
end
trezor  expect MessageSignature address=$FROM within 30s
capture SIG trezor signature:base64
btc     message $FROM $SIG "$MSG"
rpc     verifymessage $FROM $SIG "$MSG" == true
