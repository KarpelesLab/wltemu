# Coldcard Q, stock 1.5.3Q (factory image): from the factory to a new
# 12-word wallet. The unit leaves the factory (factory.inc), gets its PIN
# 12-3456 (pin.inc), and at the Empty Wallet menu a person asks for New
# Seed Words -> 12 Words, mixes in 50 dice rolls (the entropy-source menu:
# Mash Keys, Dice Rolls, Coin Flips, View TRNG Words; hw-reference
# menu-map-mk4-mk5-q1-v5.6.2.md, B2), writes the words down, passes the
# quiz on them, and lands on the main menu.
#
# Checked independently of Coinkite's code: the 12 words read off the LCD
# are a valid BIP-39 mnemonic (wltemu::drive::btc, on outscript), and the
# master key fingerprint the unit then shows under Advanced/Tools -> View
# Identity is the one those words derive.
#
# The seed comes from the emulator's seeded TRNGs and the fixed dice rolls;
# a run resumed from a different state draws other words (seen: A518C8E2
# from the prefix cache, A919B52C from a state saved elsewhere), so nothing
# below depends on which words they are.
#
#   wltemu script scenarios/coldcard-q1/onboarding.wlt --out /tmp/q1-onboarding \
#       [--prefix-state ~/.cache/wltemu/prefix]

model   coldcard-q1
image   fw:1.5.3Q:factory
font    coldcard-q1.glyphs

include factory.inc
include pin.inc
checkpoint q1-blank

# New Seed Words (first on the Empty Wallet menu) -> 12 Words (first), then
# the entropy-source menu: Dice Rolls (second), its story, ENTER.
run     500ms
press   enter
wait    region 0 16 310 22 ~ "12 Words"              within 10s
run     500ms
press   enter
wait    region 0 16 310 224 ~ "Dice Rolls"           within 30s
run     500ms
press   down
run     500ms
press   enter
wait    region 0 16 310 22 ~ "Dice Rolls"            within 10s
settle  500ms within 10s
press   enter
# "0 / 50 rolls", "Enter each roll: 1-6". Typed back to back a key now and
# then is not counted, so rolls go on one at a time until the count is
# reached ("Keep rolling or ENTER when done").
wait    region 0 126 310 22 ~ "0 / 50 rolls"         within 10s
type    12345612345612345612345612345612345612345612345612
repeat  10
  run     1s
  break if region 0 126 310 22 ~ "50 / 50 rolls"
  press   1
end
expect  region 0 126 310 22 ~ "50 / 50 rolls"
png     onboarding-dice.png
press   enter

# "Record these 12 secret words!": all twelve on one screen, 1-6 in the
# left column and 7-12 in the right, each after its number.
wait    region 0 16 285 22 ~ "Record these 12"       within 60s
settle  500ms within 10s
png     onboarding-words.png
env     WORDS ""
append  WORDS region 40 60 100 22 words
append  WORDS region 40 82 100 22 words
append  WORDS region 40 104 100 22 words
append  WORDS region 40 126 100 22 words
append  WORDS region 40 148 100 22 words
append  WORDS region 40 170 100 22 words
append  WORDS region 176 60 134 22 words
append  WORDS region 176 82 134 22 words
append  WORDS region 176 104 134 22 words
append  WORDS region 176 126 134 22 words
append  WORDS region 176 148 134 22 words
append  WORDS region 176 170 134 22 words
btc     mnemonic "$WORDS" count 12
# Down scrolls to the story's end ("... your notes. There will be a
# test!"); ENTER starts the quiz.
press   down
wait    region 0 16 310 224 ~ "be a test"            within 10s
settle  500ms within 10s
press   enter

# The quiz: "Word N is?" over three numbered choices, answered with the
# key of the right one, until it is over.
wait    region 0 16 310 22 ~ "is?"                   within 30s
repeat  20
  settle  500ms within 10s
  capture Q region 10 18 78 16
  nth     W "$WORDS" "$Q"
  press-match "$W" 1 region 40 82 200 22 2 region 40 104 200 22 3 region 40 126 200 22
  wait    screen changed within 10s
  run     1s
  break if not region 0 16 310 22 ~ "is?"
end

# The first-seed story (USB, NFC and VirtDisk disabled), ENTER, the main
# menu.
wait    region 0 16 310 22 ~ "Welcome"               within 120s
settle  1s within 30s
press   enter
wait    region 0 16 310 224 ~ "Advanced/Tools"       within 30s
settle  500ms within 10s
png     onboarding-main-menu.png

include identity.inc
btc     fingerprint "$WORDS" "$FP"
