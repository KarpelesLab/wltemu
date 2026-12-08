# OneKey Touch: sign a message.
#
# With "abandon x11 about" restored on the device (`recover-abandon.inc`),
# `SignMessage` with the first BIP-44 address (the Trezor wire protocol).
# "Sign Bitcoin Message" shows the address and the message, read off the
# touch screen (before 4.6.0 in grey boxes, "Address:", "Message:"); Sign. The signature is checked by public-key recovery
# (SEC 1) against the address.

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
wait    screen ~ "Message" within 30s
settle  500ms within 30s
expect  screen ~ "Address"
expect  screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
expect  screen ~ "$MSG"
png     sign-message.png
touch   356 744                       # Sign
trezor  expect MessageSignature address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
capture SIG trezor signature:base64
btc     message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG"
