# Coldcard Q, stock 1.5.3Q (factory image): on the "abandon ... about"
# wallet restored by scan (restore-qr.inc), the BIP-39 test passphrase
# TREZOR typed on the keyboard and applied. The fingerprint the unit shows
# for the new wallet (the story's title, then the main menu's first line)
# must be the one wltemu derives for it (B4E3F5ED), and the story names the
# master seed's (73C5DA0A).
#
#   wltemu script scenarios/coldcard-q1/passphrase.wlt --out /tmp/q1-passphrase \
#       [--prefix-state ~/.cache/wltemu/prefix]

model   coldcard-q1
image   fw:1.5.3Q:factory
font    coldcard-q1.glyphs

include factory.inc
include pin.inc
checkpoint q1-blank

env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

include restore-qr.inc
checkpoint q1-abandon

# Passphrase (second on the main menu): its story, ENTER, then "Your
# BIP-39 Passphrase" over an empty text box. The Q's SHIFT is a key of the
# matrix that the firmware reads with the letter (the status bar shows
# "SHIFT SYM CAPS"), so it is held while the letters are typed.
run     500ms
press   down
run     500ms
press   enter
wait    region 0 16 310 22 ~ "You may add a passphrase" within 10s
settle  500ms within 10s
press   enter
wait    region 0 16 310 22 ~ "Your BIP-39 Passphrase"   within 10s
settle  500ms within 10s
hold    shift
type    trezor
release shift
settle  500ms within 10s
expect  region 40 58 230 22 ~ "TREZOR"
png     passphrase-typed.png
press   enter
wait    region 0 16 310 224 ~ "Working"                  within 20s
wait    region 0 16 310 224 !~ "Working"                 within 180s
settle  1s within 30s
png     passphrase-applied.png
# A story titled with the new wallet's fingerprint in brackets: "Above is
# the master key fingerprint of the new wallet created by adding
# passphrase to master seed [73C5DA0A]."
expect  region 0 16 310 224 ~ "Above is the master key"
expect  region 0 126 310 22 ~ "73C5DA0A"
capture XFP region 0 16 310 22 nospace
btc     fingerprint "$WORDS" "$XFP" passphrase TREZOR
# ENTER: the main menu, now headed by the new wallet's fingerprint.
press   enter
wait    region 0 16 310 224 ~ "Advanced/Tools"       within 30s
settle  500ms within 10s
expect  region 0 16 310 22 ~ "B4E3F5ED"
png     passphrase-main-menu.png
