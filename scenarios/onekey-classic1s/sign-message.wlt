# OneKey Classic 1S: sign a message.
#
# With "abandon x11 about" restored, `SignMessage` with the first BIP-44
# address; the address and the message shown on the device and the signing
# confirmed there. The signature is checked by public-key recovery (SEC 1)
# against the address.

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
wait    region 3 0 122 11 ~ "Bitcoin Message" within 30s
# "Signed by:" in 3.10.0 on, "Signer:" in 3.9.0.
wait    screen ~ "Signe" within 10s
expect  screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
png     sign-message-address.png
press   ok
# 3.10.0 on: under "Message:", whole; up to 3.9.0: with no title, wrapped.
wait    screen ~ "wltemu: real firmware" within 10s
repeat 1
  break if screen ~ "$MSG"
  expect  screen ~ "wltemu: real firmware, emul | ated hardware"
end
png     sign-message-text.png
press   ok
# "Do you want to sign this Bitcoin message?"; 3.7.1 and 3.9.0 ask, under
# a "Sign Message" title, "... this Bitcoin transaction?" (their own wording).
wait    screen ~ "Do you want to sign this" within 10s
press   ok
trezor  expect MessageSignature address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
capture SIG trezor signature:base64
btc     message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG"
