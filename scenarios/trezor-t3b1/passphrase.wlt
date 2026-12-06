# Trezor Safe 3: a passphrase wallet, natively.
#
# The restored "abandon x11 about" seed (recover-abandon.inc); passphrase
# protection turned on with `ApplySettings` and confirmed on the device
# ("TURN ON"); then an address with passphrase TREZOR, sent from the host
# on `PassphraseRequest`: the device says the next screen shows the
# passphrase ("CONTINUE"), shows it ("CONFIRM PASSPHRASE: TREZOR", read off
# the OLED) and it is confirmed there. Checked against BIP-39's seed for
# that passphrase, derived again by wltemu (`btc address ... passphrase`).

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "passphrase" within 30s
settle  300ms within 10s
png     passphrase-on.png
press   right                   # TURN ON
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
wait    screen ~ "passphrase" within 30s
settle  300ms within 10s
png     passphrase-next.png
press   right                   # CONTINUE
wait    screen ~ "TREZOR" within 30s
settle  300ms within 10s
png     passphrase-shown.png
press   right                   # CONFIRM
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
