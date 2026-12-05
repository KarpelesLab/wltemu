# Trezor Model One: sign a message.
#
# With "abandon x11 about" restored, `SignMessage` with the first BIP-44
# key; the device shows the message and asks to confirm, then shows the
# address. The signature is checked twice, neither time by Trezor code:
# wltemu's own secp256k1 recovery and verification over the signed-message
# digest (`btc message`), and Bitcoin Core's `verifymessage` on the RPC node
# (`$BTC_RPC`, default rpc.modchain.net).

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
trezor  send SignMessage address_n=m/44h/0h/0h/0/0 "message=$MSG" script_type=SPENDADDRESS
repeat  6
  settle 300ms within 30s
  break if trezor received MessageSignature
  png   sign-message-$N.png
  show
  press right
end
trezor  expect MessageSignature address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
capture SIG trezor signature:base64
btc     message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG"
rpc     verifymessage 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA $SIG "$MSG" == true
