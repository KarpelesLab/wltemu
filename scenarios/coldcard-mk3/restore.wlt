# Coldcard Mk3, stock v4.2.0: restore a wallet from its 12 seed words.
# From the factory (factory.inc) through the PIN (pin.inc), Import Existing
# -> 12 Words, BIP-39's test mnemonic "abandon abandon ... about" entered
# word by word in the Seed Word Nest Menu (restore-abandon.inc), then
# Advanced -> View Identity.
#
# Checked against published vectors: the fingerprint the unit shows is
# 73C5DA0A, the master key fingerprint of that mnemonic (BIP-84's test
# vectors are built on it), and wltemu::drive::btc derives the same from the
# words independently.
#
#   wltemu script scenarios/coldcard-mk3/restore.wlt --out /tmp/mk3-restore
#
# Needs rsemu 0.0.28 or later (#160, #162, #165): README.md.

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

include factory.inc
include pin.inc
include restore-abandon.inc
checkpoint mk3-abandon
png     restore-main-menu.png

# Advanced -> View Identity (picked by name: 3.0.6 orders the menu otherwise).
run     500ms
menu-pick Advanced                 region 0 0 122 52
wait    region 0 0 122 17 ~ "View Identity"     within 10s
menu-pick "View Identity"          region 0 0 122 52
wait    region 0 14 122 13 ~ "Fingerprint:"     within 30s
settle  500ms within 10s
expect  region 0 40 122 13 ~ "73C5DA0A"
capture FP region 0 40 122 13 nospace
btc     fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" "$FP"
png     restore-identity.png
