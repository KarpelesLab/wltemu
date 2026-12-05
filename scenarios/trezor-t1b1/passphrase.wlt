# Trezor Model One: a passphrase.
#
# With "abandon x11 about" restored, passphrase protection is turned on
# (confirmed on the device), then the BIP-84 address is asked for: the
# device asks the host for the passphrase (`PassphraseRequest`; the Model
# One has no on-device entry) and the session answers `TREZOR`. The address
# must be the one BIP-39's seed for that passphrase derives (wltemu's own
# BIP-39/32), which differs from the empty passphrase's.

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    region 18 9 110 9 ~ "passphrase" within 30s
png     passphrase-on.png
press   right
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
repeat  3
  break if trezor received Address
  settle 300ms within 30s
  png   passphrase-confirm.png
  show
  press right
end
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
