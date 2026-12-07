# Trezor Model T: a passphrase.
#
# With "abandon x11 about" restored, passphrase protection is turned on
# ("Turn on passphrase protection?", or before 2.6 "Do you really want to
# enable passphrase encryption?", confirmed on the touch screen), then the
# BIP-84 address is asked for. The device asks the host for the passphrase
# (`PassphraseRequest`; the session answers `TREZOR` in `PassphraseAck`, so
# it is not typed on the device) and shows it before using it: 2.13.1 says
# "PASSPHRASE WALLET: The next screen shows your passphrase." (CONTINUE),
# then "CONFIRM PASSPHRASE: TREZOR" (CONFIRM); 2.3 to 2.5 "Hidden wallet:
# Access hidden wallet?", then "Use this passphrase? TREZOR". The address
# must be the one BIP-39's seed for that passphrase derives (wltemu's own
# BIP-39/32), which differs from the empty passphrase's.
#
# Releases before 2.3 first ask where the passphrase is entered ("Where do
# you want to enter your passphrase?": Device or Host); after the
# passphrase they send a message the schema (learned from 2.13.1) does not
# have, wire id 77, carrying 64 bytes of state, and wait until the host
# answers wire id 78 (sent empty here; the pairing follows PassphraseRequest
# 41 / PassphraseAck 42 and ButtonRequest 26 / ButtonAck 27).

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    screen ~ "passphrase" within 30s
settle  300ms within 10s
png     passphrase-on.png
touch   160 212                 # TURN ON / confirm
trezor  expect Success within 30s
# 2.0.10 keeps the setting's screen up for a while after Success: until it
# is gone, so the passphrase screens below are not taken for it.
repeat  40
  settle  300ms within 30s
  break if not screen ~ "passphrase"
end

trezor  passphrase TREZOR
trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
repeat  40
  settle  300ms within 30s
  break if screen ~ "passphrase"
  break if screen ~ "wallet"
end
repeat  1                       # before 2.3: on the host
  break if not screen ~ "Where do you want"   # 2.6-2.8 show "Please enter your passphrase." while they wait for the host
  png     passphrase-where.png
  touch   120 200               # Host
  trezor  expect "#77" within 30s
  trezor  send   "#78"
end
repeat  1                       # 2.1.5 and before ask it in other words
  break if not screen ~ "Where to enter"
  png     passphrase-where.png
  touch   120 200               # Host
  trezor  expect "#77" within 30s
  trezor  send   "#78"
end
# Until the device shows the passphrase it was sent: CONTINUE on whatever
# comes before it.
repeat  4
  settle 500ms within 30s
  break if screen ~ "TREZOR"
  break if trezor received Address
  png   passphrase-before-$N.png
  touch 160 212
end
repeat  1
  break if trezor received Address
  expect  screen ~ "TREZOR"
  png     passphrase-shown.png
  touch   160 212               # CONFIRM
end
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
