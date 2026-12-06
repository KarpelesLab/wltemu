# Trezor Safe 5: a passphrase wallet, natively.
#
# The restored "abandon x11 about" seed (recover-abandon.inc); passphrase
# protection turned on with `ApplySettings` and confirmed on the device
# ("Turn on passphrase protection?", then the circle tapped); then an
# address with passphrase TREZOR, sent from the host on
# `PassphraseRequest`: the device says the next screen shows the
# passphrase, shows it ("Confirm passphrase: TREZOR", read off the screen),
# and it is confirmed there (tap the circle).
# Checked against BIP-39's seed for that passphrase, derived again by
# wltemu (`btc address ... passphrase`).

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "passphrase" within 30s
settle  300ms within 10s
png     passphrase-on.png
touch   120 228                 # Tap to continue
settle  300ms within 10s
touch   120 130                 # Tap to confirm: the circle
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
wait    screen ~ "next screen" within 30s
settle  300ms within 10s
png     passphrase-next.png
touch   120 228                 # Tap to continue
wait    screen ~ "TREZOR" within 30s
settle  300ms within 10s
png     passphrase-shown.png
touch   120 228                 # Tap to continue
settle  300ms within 10s
png     passphrase-confirm.png
touch   120 130                 # Tap to confirm: the circle
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
