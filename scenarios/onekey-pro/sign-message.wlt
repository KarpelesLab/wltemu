# OneKey Pro: sign a message.
#
# With "abandon x11 about" restored on the device (`recover-abandon.inc`),
# `SignMessage` with the first BIP-44 address (the Trezor wire protocol).
# "Sign Bitcoin Message" shows the message (read off the touch screen, in
# its monospaced face) and the address; Sign. The signature is checked by
# public-key recovery (SEC 1) against the address.

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
wait    region 0 165 480 70 ~ "Sign Bitcoin Message" within 30s
settle  500ms within 30s
# The message, two lines in a grey box (the matcher reads a space before
# the colon: its gap is as wide as a word's).
expect  region 40 350 400 70 ~ "real firmware,"
expect  region 40 350 400 70 ~ "emulated hardware"
png     sign-message.png
touch   356 744                       # Sign
trezor  expect MessageSignature address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
capture SIG trezor signature:base64
btc     message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG"
