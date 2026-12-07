# Coldcard Mk4, stock v5.6.3 (factory image): on the restored "abandon ...
# about" wallet, type the BIP-39 test passphrase TREZOR in the passphrase
# editor and apply it. The fingerprint the unit then shows must be the one
# wltemu derives for it (B4E3F5ED), not 73C5DA0A.
#
# The editor steps are the Mk3's (scenarios/coldcard-mk3/passphrase.wlt):
# letters picked with 8/5, 9 moves on. Runs on rsemu 0.0.28 (README.md).
#
#   wltemu script scenarios/coldcard-mk4/passphrase.wlt --out /tmp/mk4-passphrase

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc
include pin.inc
checkpoint mk4-blank
include restore-abandon.inc

# Passphrase, the second item of the main menu.
run     500ms
press   8
settle  300ms within 5s
press   ok
wait    region 0 1 122 13 ~ "You may add"       within 10s
run     500ms
press   ok
wait    region 0 0 122 17 ~ "Edit Phrase"       within 10s
run     300ms
press   ok
settle  500ms within 10s
type    8888888
press   9
press   1
type    888888888
press   9
press   1
type    5555
press   9
press   1
press   8
press   9
press   1
type    55555555555555
press   9
press   1
type    888888888
settle  300ms within 5s
png     passphrase-typed.png
press   ok
settle  500ms within 10s
repeat  8
  break if region 0 0 122 64 ~ ">APPLY"
  press   8
  settle  300ms within 5s
end
press   ok
wait    region 0 22 122 13 ~ "Above is the"      within 60s
settle  500ms within 10s
png     passphrase-applied.png
capture XFP region 0 0 122 17 nospace
btc     fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" "$XFP" passphrase TREZOR
run     500ms
press   ok
wait    region 0 0 122 64 ~ "To Sign"           within 30s

include identity.inc
# With a passphrase in effect the story opens with "BIP-39 passphrase is in
# effect." and the fingerprint is further down: scroll it up to where it is
# without one.
repeat  6
  break if region 0 14 122 13 ~ "Fingerprint"
  press   8
  settle  300ms within 5s
end
png     passphrase-identity.png
expect  region 0 40 122 13 !~ "73C5DA0A"
capture FP region 0 40 122 13 nospace
btc     fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" "$FP" passphrase TREZOR
