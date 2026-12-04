# Trezor Model One: sign a message.
#
# With "abandon x11 about" restored, `btc sign-message` with the first
# BIP-44 key; the device shows the message and asks to confirm, then shows
# the address. The signature is checked by tools/verify.py: public-key
# recovery and ECDSA verification on secp256k1, written from SEC 1, over
# Bitcoin Core's signed-message digest, against the address.
#
# Prerequisites and how to run: scenarios/trezor-t1b1/README.md.

include recover-abandon.inc

env     MSG "wltemu: real firmware, emulated hardware"
host start @sign ${TREZORCTL:-trezorctl} -p $BRIDGE btc sign-message -n "m/44h/0h/0h/0/0" "$MSG"
wait    screen ~ "Confirm ✓"  within 60s
settle  300ms
png     sign-message.png
# "Confirm address? / Message signed by: / <address on two lines>"
expect  screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
press   right
repeat  5
  break if host @sign exited
  settle 300ms within 30s
  png   sign-message-next.png
  show
  press right
end
host wait @sign
expect  host @sign exit
expect  host @sign output ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
capture SIG host @sign output
host run ${PYTHON:-python3} tools/verify.py message 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA "$SIG" "$MSG"
