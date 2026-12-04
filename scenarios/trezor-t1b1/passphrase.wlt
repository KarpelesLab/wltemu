# Trezor Model One: passphrase protection.
#
# With "abandon x11 about" restored, passphrase protection is turned on
# (confirmed on the device), and the device derives the first BIP-44 address
# for the passphrase "TREZOR", typed on the host (the Model One has no
# on-device entry). It must be the BIP-39 vector's: the seed of the mnemonic
# with that passphrase, derived independently (tools/verify.py, embit), and
# it must differ from the empty passphrase's address.
#
# Prerequisites and how to run: scenarios/trezor-t1b1/README.md.

include recover-abandon.inc

# Without a passphrase first (protection off): the vector's own address.
host run @plain ${TREZORCTL:-trezorctl} -p $BRIDGE btc get-address -n "m/44h/0h/0h/0/0"
expect  host @plain output ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"

host start @on ${TREZORCTL:-trezorctl} -p $BRIDGE set passphrase on
wait    screen ~ "Confirm ✓"  within 60s
settle  300ms
png     enable-passphrase.png
expect  screen ~ "protection?"           # "Do you really want to enable passphrase protection?"
press   right
host wait @on
expect  host @on exit

# trezorctl asks for the passphrase ("Passphrase required:") and its
# confirmation ("Confirm your passphrase:") on a terminal; then the device
# asks whether to access the hidden wallet and shows the passphrase it got.
host start @pp script -qfec "${TREZORCTL:-trezorctl} -p $BRIDGE btc get-address -n m/44h/0h/0h/0/0" /dev/null
repeat  40
  break if host @pp output ~ "Passphrase required:"
  run   500ms
end
host send @pp TREZOR
repeat  40
  break if host @pp output ~ "Confirm your passphrase:"
  run   500ms
end
host send @pp TREZOR
# The device asks before it shows the passphrase, then shows it.
wait    screen ~ "Access hidden wallet?"  within 60s
settle  300ms
png     passphrase-access.png
press   right
wait    screen ~ "TREZOR"  within 30s   # "TREZOR / Use this passphrase?"
settle  300ms
png     passphrase-shown.png
press   right
host wait @pp
expect  host @pp exit
capture ADDR host @pp output
host run ${PYTHON:-python3} tools/verify.py mnemonic-address "$MNEMONIC" "m/44h/0h/0h/0/0" "$ADDR" --passphrase TREZOR
expect  host @pp output ~ "1PEha8dk5Me5J1rZWpgqSt5F4BroTBLS5y"
expect  host @pp output !~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
