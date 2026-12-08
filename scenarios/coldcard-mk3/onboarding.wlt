# Coldcard Mk3, stock v4.2.0: from the factory to a new wallet. The unit
# runs its factory self-test and is bagged over USB (factory.inc), then a
# person accepts the terms and chooses the PIN 12-3456 (pin.inc), asks for a
# new wallet, writes the 24 words down and passes the quiz on them, and the
# unit lands on its main menu.
#
# Checked independently of Coinkite's code: the 24 words read off the
# screen are a valid BIP-39 mnemonic (wltemu::drive::btc, on outscript),
# and the master key fingerprint the unit then shows under Advanced ->
# View Identity is the one those words derive.
#
# The seed comes from the emulator's seeded TRNG, so it is the same on every
# run of this image; nothing below depends on which words they are.
#
#   wltemu script scenarios/coldcard-mk3/onboarding.wlt --out /tmp/mk3-onboarding
#
# Needs rsemu 0.0.28 or later (#160, #162, #165): README.md.

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

include factory.inc
include pin.inc

# Empty Wallet -> New Wallet: "Generating...", then the 24 words, three to a
# screen with the entropy artwork beside them, moved a line at a time with
# 8. Each word is read from the fourth line of the list (row 40), the last
# one fully on the panel.
run     500ms
press   ok
wait    region 0 1 92 13 ~ "Record these"      within 60s
settle  500ms within 10s
png     onboarding-words.png
env     WORDS ""
append  WORDS region 0 27 92 13 words
append  WORDS region 0 40 92 13 words
repeat  22
  press   8
  settle  300ms within 10s
  append  WORDS region 0 40 92 13 words
end
btc     mnemonic "$WORDS" count 24
repeat  6
  press   8
  settle  300ms within 10s
  break if region 0 0 122 64 ~ "your notes."
end
press   ok

# The quiz: "Word N is?" over three numbered choices, once for each word,
# answered with the key beside the right one.
wait    region 0 0 122 17 ~ "is?"               within 60s
repeat  30
  settle  300ms within 10s
  capture Q region 0 0 78 17
  nth     W "$WORDS" "$Q"
  press-match "$W" 1 region 20 22 72 13 2 region 20 35 72 13 3 region 20 48 72 13
  wait    screen changed within 10s
  settle  500ms within 10s
  break if not region 0 0 122 17 ~ "is?"
end

# "Applying...", then the main menu of a unit with a seed.
wait    region 0 0 122 64 ~ "To Sign"           within 90s
png     onboarding-main-menu.png

# Advanced -> View Identity (picked by name: 3.0.6 orders the menu otherwise): the master key fingerprint.
run     500ms
menu-pick Advanced                 region 0 0 122 52
wait    region 0 0 122 17 ~ "View Identity"     within 10s
menu-pick "View Identity"          region 0 0 122 52
wait    region 0 14 122 13 ~ "Fingerprint:"     within 30s
settle  500ms within 10s
capture FP region 0 40 122 13 nospace
btc     fingerprint "$WORDS" "$FP"
png     onboarding-identity.png
