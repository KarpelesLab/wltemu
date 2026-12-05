# Trezor Model T: sign a message.
#
# With "abandon x11 about" restored, `SignMessage` with the first BIP-44
# key. On 2.13.1 the device shows "SIGNING ADDRESS" with the address
# (CONTINUE), then "CONFIRM MESSAGE" with the message (HOLD TO CONFIRM).
# The signature is checked twice, neither time by Trezor code: wltemu's own
# secp256k1 recovery and verification over the signed-message digest
# (`btc message`), and Bitcoin Core's `verifymessage` on the RPC node
# (`$BTC_RPC`, default rpc.modchain.net).

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
env     FROM 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
# The address the device signs with, as it shows it (the address font's
# narrow `1` reads as "1 L": matched with whitespace ignored).
wait    screen ~ "$FROM" within 30s
settle  300ms within 10s
png     sign-message-address.png
touch   160 212                 # CONTINUE
# The message, wrapped ("wltemu: real firmwa|re, emulated hardwa|re").
wait    screen ~ "emulated" within 30s
expect  screen ~ "$MSG"
settle  300ms within 10s
png     sign-message-text.png
touch   160 212 2500ms          # HOLD TO CONFIRM
trezor  expect MessageSignature address=$FROM within 30s
capture SIG trezor signature:base64
btc     message $FROM $SIG "$MSG"
rpc     verifymessage $FROM $SIG "$MSG" == true
