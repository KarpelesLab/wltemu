# Specter DIY: "abandon x11 about" with the BIP-39 passphrase TREZOR.
#
# From setup.inc and abandon.inc (the phrase typed, the key loaded with an
# empty passphrase): Settings, "Enter passphrase", TREZOR typed on the
# passphrase keyboard (its shift key turns the letters to capitals and
# stays), Done; the keys are derived again.
#
# Checked independently (outscript): the master fingerprint, the
# m/84h/0h/0h xpub and the first receive address the device answers over
# USB are those of BIP-39's seed for that passphrase, and the fingerprint
# differs from the empty passphrase's (73c5da0a).

include setup.inc
include abandon.inc

keytime 200ms 800ms
env     WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about
run     2s                                        # a tap as the menu settles is missed
touch   240 739                                   # Settings
settle  1s within 30s
touch   240 372                                   # Enter passphrase
run     1500ms                                    # (its cursor blinks: no settle)
png     passphrase.png
touch   28 702                                    # shift: capitals from here on
run     1s
multitap TREZOR T=214,576 R=167,576 E=119,576 Z=79,702 O=404,576
run     1s
png     passphrase-typed.png                      # "TREZOR" above the keyboard
touch   397 765                                   # Done
# The keys derived again with the passphrase.
run     2s
settle  2s within 300s
png     passphrase-menu.png
run     2s

# -- what the key is now, over USB ---------------------------------------------
env     PASS TREZOR
usb line fingerprint
capture FP usb
btc     fingerprint "$WORDS" $FP passphrase $PASS
usb line xpub m/84h/0h/0h
capture XPUB usb
btc     xpub "$WORDS" m/84h/0h/0h $XPUB passphrase $PASS
usb line showaddr wpkh m/84h/0h/0h/0/0
wait    screen changed within 10s
run     3s
settle  1s within 300s
png     address.png
touch   240 734                                   # Close
capture ADDR usb within 5s
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR passphrase $PASS
