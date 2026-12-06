# KeepKey: sign a message.
#
# With "abandon x11 about" restored, `SignMessage` with the first BIP-44
# key; the device shows the message and asks to confirm (held). The
# signature is checked by no KeepKey code: key recovery and verification
# over the signed-message digest (`btc message`, outscript's secp256k1).

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
# The message is shown with its spaces as `\x20` (7.14.2, observed).
wait    screen ~ "wltemu:" within 30s
expect  screen ~ "firmware,"
settle  800ms within 30s
png     sign-message.png
hold    confirm
run     1200ms
release confirm
trezor  expect MessageSignature address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
capture SIG trezor signature:base64
btc     message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG"
