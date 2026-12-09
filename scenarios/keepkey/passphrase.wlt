# KeepKey: a passphrase.
#
# With "abandon x11 about" restored, passphrase protection is turned on
# (confirmed on the device), then the BIP-44 address is asked for (legacy:
# releases up to 5.7.0 have no native segwit): the device asks the host for
# the passphrase (`PassphraseRequest`; a KeepKey has no on-device entry)
# and the session answers `TREZOR`. The address must be the one BIP-39's
# seed for that passphrase derives (wltemu's own BIP-39/32), which differs
# from the empty passphrase's.

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "passphrase" within 30s
settle  800ms within 30s
png     passphrase-on.png
include confirm.inc
trezor  expect Success within 30s

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
# From 6.5 the device shows the passphrase it was sent and asks to confirm
# it; 6.3 and 6.4 answer without.
repeat  300
  break if screen ~ "TREZOR"
  break if trezor received Address
  run     100ms
end
repeat  1
  break if trezor received Address
  settle  800ms within 30s
  png     passphrase-confirm.png
  include confirm.inc
end
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 $ADDR passphrase TREZOR
