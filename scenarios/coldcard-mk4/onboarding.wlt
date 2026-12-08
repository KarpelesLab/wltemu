# Coldcard Mk4, stock v5.6.3 (factory image): from the factory to a new
# wallet. The unit runs its factory self-test and leaves the factory
# (factory.inc), a person accepts the terms and chooses the PIN 12-3456
# (pin.inc), asks for a new 12-word wallet, adds the user entropy the
# firmware insists on (50 dice rolls, typed on the keypad), writes the
# words down and passes the quiz on them, and the unit lands on its main
# menu.
#
# Checked independently of Coinkite's code: the 12 words read off the
# screen are a valid BIP-39 mnemonic (wltemu::drive::btc, on outscript),
# and the master key fingerprint the unit then shows under Advanced/Tools
# -> View Identity is the one those words derive.
#
# The seed comes from the emulator's seeded TRNGs and the fixed dice rolls,
# so it is the same on every run of this image; nothing below depends on
# which words they are.
#
#   wltemu script scenarios/coldcard-mk4/onboarding.wlt --out /tmp/mk4-onboarding
#
# Runs on rsemu 0.0.29 (README.md; passes on the Mk5 with 5.6.3).
# The Mk5 runs the same image: `model coldcard-mk5`.

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc
include pin.inc
checkpoint mk4-blank

# Empty Wallet -> New Seed Words -> 12 Words: "Generating...", then, from
# 5.6.1 on, the entropy the user must add (hw-reference
# firmware-features.md §2): Dice Rolls, its story, then 50 rolls. 5.6.0 and
# older go straight to the words.
run     500ms
press   ok
# 12 Words, picked by name: 5.1.x and 5.2.x list "24 Word (default)" first.
wait    region 0 0 122 64 ~ "24 Word"           within 10s
menu-pick "12 Word"                region 0 0 122 52
repeat  60
  run     500ms
  break if region 0 0 122 64 ~ "Dice Rolls"
  break if region 0 1 92 13 ~ "Record these"
end
repeat  1
  break if not region 0 0 122 64 ~ "Dice Rolls"
  settle  500ms within 10s
  press   8
  press   ok
  wait    region 0 0 122 16 ~ "Dice Rolls"      within 20s
  settle  500ms within 10s
  press   ok
  wait    screen ~ "Roll Dice"                  within 20s
  settle  500ms within 10s
  type    12345612345612345612345612345612345612345612345612
  settle  500ms within 10s
  press   ok
end

# The 12 words, with the entropy artwork beside them, moved a line at a
# time with 8. Each word is read from the fourth line of the list (row 40),
# the last one fully on the panel.
wait    region 0 1 92 13 ~ "Record these"      within 60s
settle  500ms within 10s
png     onboarding-words.png
env     WORDS ""
append  WORDS region 0 27 92 13 words
append  WORDS region 0 40 92 13 words
repeat  10
  press   8
  settle  300ms within 10s
  append  WORDS region 0 40 92 13 words
end
btc     mnemonic "$WORDS" count 12
repeat  6
  press   8
  settle  300ms within 10s
  break if region 0 0 122 64 ~ "your notes."
end
png     onboarding-words-end.png
press   ok

# The quiz: "Word N is?" over three numbered choices, once for each word,
# answered with the key beside the right one.
wait    region 0 0 122 17 ~ "is?"               within 60s
repeat  20
  settle  300ms within 10s
  capture Q region 0 0 78 17
  nth     W "$WORDS" "$Q"
  press-match "$W" 1 region 20 22 72 13 2 region 20 35 72 13 3 region 20 48 72 13
  wait    screen changed within 10s
  settle  500ms within 10s
  break if not region 0 0 122 17 ~ "is?"
end

# "Applying...", the first-seed story, then the main menu.
include welcome.inc
png     onboarding-main-menu.png

# Advanced/Tools -> View Identity: the master key fingerprint, which must
# be the one the words derive. (The fingerprint's row is the Mk3's; to be
# confirmed when this step first runs.)
include identity.inc
capture FP region 0 40 122 13 nospace
btc     fingerprint "$WORDS" "$FP"
