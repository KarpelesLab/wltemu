# Trezor Safe 5: sign a message, natively.
#
# The restored "abandon x11 about" seed (recover-abandon.inc), then
# `SignMessage` with the BIP-44 first address: the device shows the signing
# address (read off the screen, "Tap to continue"), the message (read, "Tap
# to continue"), then "Hold to confirm" (held on the circle). Checked: the
# signature recovers to that address over the message (`btc message`,
# BIP-137).

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
env     FROM 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
wait    screen ~ "$FROM" within 60s
settle  300ms within 10s
png     sign-message-address.png
include next.inc                # Tap to continue
wait    screen ~ "emulated" within 30s
settle  300ms within 10s
expect  screen ~ "$MSG"
png     sign-message-text.png
include next.inc                # Tap to continue
settle  300ms within 10s
png     sign-message-hold.png
touch   120 130 3000ms          # Hold to confirm
trezor  expect MessageSignature address=$FROM within 30s
capture SIG trezor signature:base64
btc     message $FROM $SIG "$MSG"
