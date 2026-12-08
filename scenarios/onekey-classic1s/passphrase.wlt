# OneKey Classic 1S: a passphrase wallet.
#
# With "abandon x11 about" restored, `ApplySettings use_passphrase`
# confirmed on the device; then an address with passphrase `TREZOR`, sent
# from the host on `PassphraseRequest` and shown on the device for
# confirmation. Checked against BIP-39's seed for that passphrase, derived
# by wltemu.

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "Passphrase encryption?" within 30s
png     passphrase-on.png
press   ok
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
wait    screen ~ "Next screen will show the" within 30s
press   ok
wait    region 3 0 122 11 ~ "Confirm Passphrase" within 10s
expect  region 0 12 128 10 ~ "TREZOR"
png     passphrase-confirm.png
press   ok
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
