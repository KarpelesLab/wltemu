# Krux on the M5StickV: "abandon x11 about" with the BIP-39 passphrase
# TREZOR, typed on Krux's on-screen keypad with the two buttons and the
# power key. The passphrase seed's fingerprint is read off the screen where
# Krux shows it (after the passphrase, on the wallet card, in the status
# bar) and its first receive address read off the address screen, each
# checked against the words and the passphrase (BIP-39's TREZOR test
# vectors use this passphrase; the values are computed by the `btc` steps,
# not compared with constants).
#
# The keypad (Krux's `Keypad`: 30 cells, five a row) holds a keyset and
# then "ABC" (the next keyset), "<", "Esc" and "Go"; B moves to the next
# cell, power to the previous one (wrapping), A presses the cell. The
# cursor starts on the first key of a keyset and stays where a key was
# pressed. Lower case first: four back from "a" is "ABC", which turns to
# upper case; then T (19), R (17), E (4), Z (25), O (14), R (17), Go (29).
#
#   wltemu script scenarios/krux/passphrase.wlt [--prefix-state DIR]

model   krux-m5stickv
image   fw:26.11.0
font    krux-m5stickv.glyphs

include words-abandon.inc

# The wallet card: Passphrase -> Type BIP39 Passphrase.
press   b
settle  700ms                             within 10s
press   a
wait    screen ~ "Type BIP39"             within 10s
settle  700ms                             within 10s
press   a
wait    screen ~ "Passphrase"             within 10s
settle  700ms                             within 10s
png     krux-keypad.png

# "ABC": four back from "a".
repeat  4
press   power
settle  300ms                             within 5s
end
press   a
settle  500ms                             within 5s
png     krux-keypad-upper.png
# T: eleven back from "A".
repeat  11
press   power
settle  300ms                             within 5s
end
press   a
wait    screen ~ "T"                      within 5s
settle  500ms                             within 5s
# R: two back.
repeat  2
press   power
settle  300ms                             within 5s
end
press   a
settle  500ms                             within 5s
# E: thirteen back.
repeat  13
press   power
settle  300ms                             within 5s
end
press   a
settle  500ms                             within 5s
# Z: nine back (past "A", round through Go, Esc, "<", "ABC").
repeat  9
press   power
settle  300ms                             within 5s
end
press   a
settle  500ms                             within 5s
# O: eleven back.
repeat  11
press   power
settle  300ms                             within 5s
end
press   a
settle  500ms                             within 5s
# R: three on.
repeat  3
press   b
settle  300ms                             within 5s
end
press   a
settle  500ms                             within 5s
png     krux-keypad-trezor.png
expect  screen ~ "TREZOR"
# Go: twelve on.
repeat  12
press   b
settle  300ms                             within 5s
end
press   a

# The passphrase seed's fingerprint and the passphrase, then Proceed.
wait    screen ~ "Passphrase (6):"        within 30s
settle  700ms                             within 10s
png     krux-passphrase.png
expect  screen ~ "TREZOR"
capture PFP region 38 6 90 22 nospace
btc     fingerprint $WORDS $PFP passphrase TREZOR
press   a

# Back on the wallet card, with the passphrase: Load Wallet.
wait    screen ~ "Load Wallet"            within 30s
settle  700ms                             within 10s
png     krux-passphrase-card.png
expect  region 6 66 123 13 ~ "Passphrase (6)"
capture CFP region 36 10 84 14 nospace
btc     fingerprint $WORDS $CFP passphrase TREZOR
press   a
wait    screen ~ "Backup Mnemonic"        within 60s
settle  700ms                             within 10s
capture SFP region 38 0 68 15 nospace
btc     fingerprint $WORDS $SFP passphrase TREZOR

# Address -> List Addresses -> Receive -> the first address (as in
# restore-camera.wlt), as text and as its QR code.
press   b
press   b
press   b
press   a
wait    screen ~ "List Addresses"         within 10s
settle  700ms                             within 10s
press   b
press   a
wait    screen ~ "Receive"                within 10s
settle  700ms                             within 10s
press   a
wait    screen ~ "0. bc1q"                within 30s
settle  700ms                             within 10s
mark    screen
press   a
wait    screen changed                    within 30s
settle  700ms                             within 10s
png     krux-passphrase-address.png
capture A1 region 40 152 95 13 nospace
capture A2 region 0 166 135 13 nospace
capture A3 region 0 180 135 13 nospace
capture A4 region 0 194 135 13 nospace
btc     address $WORDS m/84h/0h/0h/0/0 $A1$A2$A3$A4 passphrase TREZOR
capture QA qr
btc     address $WORDS m/84h/0h/0h/0/0 $QA passphrase TREZOR
