# OneKey Pro: a passphrase, entered on the device.
#
# With "abandon x11 about" restored on the device (`recover-abandon.inc`),
# passphrase protection is turned on over USB (`ApplySettings`) and
# confirmed on the touch screen ("Enable Passphrase": Confirm). Then the
# BIP-84 address is asked for; the device asks the host for the
# passphrase (`PassphraseRequest`), and the host answers that it is
# entered on the device (`PassphraseAck on_device=true`, as a wallet app
# does): "Enter Passphrase" on the device's keyboard, `TREZOR` typed there
# (ABC: capitals; the keys stay capitals), the tick; "Use This
# Passphrase?" shows it back, Confirm. The address must be the one
# BIP-39's seed for that passphrase derives (wltemu's own BIP-39/32),
# which differs from the empty passphrase's.

include recover-abandon.inc

trezor  send   ApplySettings use_passphrase=true
wait    region 0 195 480 70 ~ "Enable Passphrase" within 30s
settle  500ms within 30s
png     passphrase-on.png
touch   356 744                       # Confirm
trezor  expect Success within 30s
settle  500ms within 30s

trezor  send   Initialize
trezor  expect Features passphrase_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect PassphraseRequest within 30s
trezor  send   PassphraseAck on_device=true
# The keyboard: a text cursor blinks, so the page never settles; wait for
# its label (read without its space), then give the page a moment.
wait    region 0 120 480 50 ~ "Passphrase" within 30s
run     1s
touch   54 690                        # ABC: capitals
run     500ms
multitap "TREZOR" Q=22,542 W=70,542 E=118,542 R=166,542 T=214,542 Y=262,542 U=311,542 I=359,542 O=407,542 P=455,542 A=44,616 S=93,616 D=142,616 F=190,616 G=239,616 H=288,616 J=337,616 K=385,616 L=434,616 Z=114,690 X=163,690 C=213,690 V=263,690 B=313,690 N=363,690 M=413,690 gap 300ms
# The text cursor may touch the last letter while it is lit: read the
# field when it is not.
repeat  20
  break if region 20 190 440 50 ~ "TREZOR"
  run   100ms
end
expect  region 20 190 440 50 ~ "TREZOR"
png     passphrase-typed.png
touch   432 764                       # the tick
# "Use This Passphrase?": the passphrase shown back; Confirm.
wait    region 0 60 480 100 ~ "Passphrase?" within 30s
settle  500ms within 30s
expect  region 20 350 440 50 ~ "TREZOR"
png     passphrase-confirm.png
touch   356 744                       # Confirm
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR passphrase TREZOR
