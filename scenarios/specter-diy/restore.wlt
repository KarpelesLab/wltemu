# Specter DIY: restore "abandon x11 about" on the touch keyboard, then check
# what the device derives and sign a PSBT through its QR scanner.
#
# From an empty board: the first boot (boot.wlt), then a PIN on the
# scrambled keypad, read off the screen digit by digit (tap-match with a
# learned digit font: docs/wallets/specter.md, "Driving the UI"), confirmed
# on a keypad scrambled again. The first boot's flash phase is the slow
# part, so the scenario takes it once and forks from a snapshot: first a
# confirmation that does not match, then the real one. Then USB is switched
# on (Device settings, Communication; the setting is kept on the QSPI NOR's
# file system and takes effect after the reboot the device offers), the PIN
# entered again, "Enter recovery phrase", the twelve words typed key by key.
#
# Checked independently (outscript's BIP-32 and script interpreter): the
# master fingerprint and the m/84h/0h/0h xpub the device answers on its USB
# text protocol, the first receive address it shows and answers, and the
# PSBT it signs from a code shown to its scanner, read back off its screen
# (a QR code) and finalized under Bitcoin Core's script rules.
#
# Slow: about 195 s of virtual time, nine to ten minutes on the
# interpreter. `checkpoint`s after the reboot (`usb-on`) and the key
# (`keyed`) let a prefix cache resume there.

include setup.inc
include abandon.inc

# -- what the key is, over USB (Specter docs/communication.md: a text line
# in, "ACK" and the answer back) -----------------------------------------------
env     WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about
usb line fingerprint
capture FP usb
btc     fingerprint "$WORDS" $FP
usb line xpub m/84h/0h/0h
capture XPUB usb
btc     xpub "$WORDS" m/84h/0h/0h $XPUB
# The default wallet's first receive address: the device shows it (with
# its QR code) and answers once the screen is closed.
usb line showaddr wpkh m/84h/0h/0h/0/0
wait    screen changed within 10s
settle  1s within 30s
png     address.png
touch   240 734                                   # Close
capture ADDR usb within 5s
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR
settle  1s within 20s

# -- sign a PSBT through the QR scanner, read the signed one off the screen ----
# unsigned.psbt (beside this file; tests/specter.rs keeps it the generated
# one): one P2WPKH input of 100,000 sat at m/84'/0'/0'/0/0, 60,000 sat to
# the BIP-173 example address, 39,000 sat of change to m/84'/0'/0'/1/0,
# 1,000 sat of fee; the previous transaction is made up.
env     PSBT cHNidP8BAHECAAAAAT7lkRHJCb3ITrYM+ARjkBicJf2ZlFvwAz9ESeRQRPcvAAAAAAD9////AmDqAAAAAAAAFgAUdR526BmRltRUlBxF0bOjI/FDO9ZYmAAAAAAAABYAFD40mF3Kb93J+zaZQOTH2OKHP1KcAAAAAAABAFICAAAAAaZW4WZ0x8FycXbF2oglvbjJbtrnggK01BhuSrgqCyGhAAAAAAD/////AaCGAQAAAAAAFgAUwM681sPTyox13F7GLr5VMw75EOIAAAAAAQEfoIYBAAAAAAAWABTAzrzWw9PKjHXcXsYuvlUzDvkQ4iIGAzDVT9DdQgpuX402JPXzSCyuNQ951fB1O/W+75wtka88GHPF2gpUAACAAAAAgAAAAIAAAAAAAAAAAAAAIgIDAlMkiI5Cmrjj268feAJki5zQHptBhIXF+kwbm1cA4aYYc8XaClQAAIAAAACAAAAAgAEAAAAAAAAAAA==
touch   240 439                                   # Scan QR code
run     2s
png     scan.png
qr      $PSBT
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s   # "Parsing..."
wait    region 45 205 390 20 != 48a9f13a9ede839c within 120s
run     2s
png     sign-review.png                           # 0.0006 BTC to bc1qw508..., fee 1000 sat
touch   355 734                                   # Confirm
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s   # "Signing..."
wait    region 45 205 390 20 != 48a9f13a9ede839c within 120s
settle  2s within 60s
png     signed.png                                # "Transaction is signed!" and its QR code
capture SIGNED qr
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
