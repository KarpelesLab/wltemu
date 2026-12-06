# KeepKey: a passphrase.
#
# With "abandon x11 about" restored, passphrase protection is turned on
# (confirmed on the device), then the BIP-84 address is asked for: the
# device asks the host for the passphrase (`PassphraseRequest`; a KeepKey
# has no on-device entry) and the session answers `TREZOR`. The address
# must be the one BIP-39's seed for that passphrase derives (wltemu's own
# BIP-39/32), which differs from the empty passphrase's.

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "passphrase" within 30s
settle  800ms within 30s
png     passphrase-on.png
hold    confirm
run     1200ms
release confirm
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
# The device shows the passphrase it was sent and asks to confirm it.
wait    screen ~ "TREZOR" within 30s
settle  800ms within 30s
png     passphrase-confirm.png
hold    confirm
run     1200ms
release confirm
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
