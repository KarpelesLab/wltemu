# Coldcard Mk3, stock v4.2.0: a BIP-39 passphrase. On the "abandon ...
# about" wallet (restore-abandon.inc), Passphrase -> Edit Phrase, type
# "TREZOR" in the character editor, APPLY, then Advanced -> View Identity.
#
# "TREZOR" is the passphrase of BIP-39's published test vectors; with this
# mnemonic it gives the seed of the first vector (c55257c3...). The fingerprint the
# unit shows afterwards is checked against the one wltemu::drive::btc
# derives from the words and that passphrase, independently (B4E3F5ED), on
# the story APPLY shows and again under View Identity, and it must no longer
# be 73C5DA0A (the wallet without it).
#
# The editor (hw-reference menu-map-mk3-v4.2.0.md, B3 -> Passphrase): one
# character at a time, 5 and 8 step through the letters (5 forwards, 8
# backwards, wrapping at A/Z), 9 moves to the next character, 1 puts the
# current one back on "A", OK ends the phrase.
#
#   wltemu script scenarios/coldcard-mk3/passphrase.wlt --out /tmp/mk3-passphrase
#
# Needs rsemu 0.0.28 or later (#160, #162, #165): README.md.

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

include factory.inc
include pin.inc
include restore-abandon.inc
checkpoint mk3-abandon

# Passphrase (second item), its story, then the Passphrase Menu.
run     500ms
menu-pick Passphrase               region 0 0 122 52
wait    region 0 1 122 13 ~ "You may add"       within 10s
run     500ms
press   ok
wait    region 0 0 122 17 ~ "Edit Phrase"       within 10s
run     300ms
press   ok
settle  500ms within 10s
# T: A, 8 seven times (Z Y X W V U T).
type    8888888
press   9
# R: A, then 8 nine times.
press   1
type    888888888
press   9
# E: A, then 5 four times.
press   1
type    5555
press   9
# Z: A, then 8 once.
press   1
press   8
press   9
# O: A, then 5 fourteen times.
press   1
type    55555555555555
press   9
# R.
press   1
type    888888888
settle  300ms within 5s
png     passphrase-typed.png
press   ok
settle  500ms within 10s
png     passphrase-menu.png
# APPLY: the fifth item (Edit Phrase, Add Word, Add Numbers, Clear All).
menu-pick APPLY                    region 0 0 122 52
# "Working..." while the firmware derives the new wallet, then a story
# titled with the new wallet's fingerprint in brackets: "Above is the master
# key fingerprint of the current wallet".
wait    region 0 22 122 13 ~ "Above is the"      within 60s
settle  500ms within 10s
png     passphrase-applied.png
capture XFP region 0 0 122 17 nospace
btc     fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" "$XFP" passphrase TREZOR
run     500ms
press   ok
wait    region 0 0 122 64 ~ "To Sign"           within 30s

# Advanced -> View Identity (picked by name: 3.0.6 orders the menu otherwise).
run     500ms
menu-pick Advanced                 region 0 0 122 52
wait    region 0 0 122 17 ~ "View Identity"     within 10s
menu-pick "View Identity"          region 0 0 122 52
wait    region 0 14 122 13 ~ "Fingerprint:"     within 30s
settle  500ms within 10s
expect  region 0 40 122 13 !~ "73C5DA0A"
capture FP region 0 40 122 13 nospace
btc     fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" "$FP" passphrase TREZOR
png     passphrase-identity.png
