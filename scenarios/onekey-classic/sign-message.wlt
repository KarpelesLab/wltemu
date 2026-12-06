# OneKey Classic: sign a message.
#
# With "abandon x11 about" restored, `SignMessage` with the first BIP-44
# address; the address and the message shown on the device and the signing
# confirmed there. The signature is checked by public-key recovery (SEC 1)
# against the address.

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
wait    region 3 0 122 11 ~ "Bitcoin Message" within 30s
wait    screen ~ "Signed by:" within 10s
expect  screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
png     sign-message-address.png
press   ok
wait    screen ~ "Message:" within 10s
expect  screen ~ "$MSG"
png     sign-message-text.png
press   ok
wait    screen ~ "Bitcoin message?" within 10s
press   ok
trezor  expect MessageSignature address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
capture SIG trezor signature:base64
btc     message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG"
