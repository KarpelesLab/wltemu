# Trezor Model T: a passphrase.
#
# With "abandon x11 about" restored, passphrase protection is turned on
# ("Turn on passphrase protection?", TURN ON on the touch screen), then the
# BIP-84 address is asked for. The device asks the host for the passphrase
# (`PassphraseRequest`; the session answers `TREZOR` in `PassphraseAck`, so
# it is not typed on the device) and then shows it before using it: on
# 2.13.1 "PASSPHRASE WALLET: The next screen shows your passphrase."
# (CONTINUE), then "CONFIRM PASSPHRASE: TREZOR" (CONFIRM). The address must
# be the one BIP-39's seed for that passphrase derives (wltemu's own
# BIP-39/32), which differs from the empty passphrase's.

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "passphrase" within 30s
settle  300ms within 10s
png     passphrase-on.png
touch   160 212                 # TURN ON
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
# Until the device shows the passphrase it was sent: CONTINUE on whatever
# comes before it.
repeat  4
  settle 500ms within 30s
  break if screen ~ "TREZOR"
  png   passphrase-before-$N.png
  touch 160 212
end
expect  screen ~ "TREZOR"
png     passphrase-shown.png
touch   160 212                 # CONFIRM
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
