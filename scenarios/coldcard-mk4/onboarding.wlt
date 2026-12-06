# Coldcard Mk4, stock v5.6.3: first use. A factory-fresh unit through its
# factory self-test, choose a PIN, make a new 12-word wallet, answer the
# quiz, and land on the main menu.
#
# DRAFT, NOT RUN PAST THE SELF-TEST (factory.inc says how far it has run,
# and on what). Written against hw-reference menu-map-mk4-mk5-q1-v5.6.2.md
# (A, B1, B2, the NEW-SEED flow); the screens' wording is the menu map's and
# has not been read off this unit.
#
# Text checks need a glyph font learned from the stock screens, kept out of
# the repository (docs/automation.md, "Reading text"):
#   wltemu glyphs learn coldcard-mk4.glyphs <screen>.png --text "..."
#
# Keys: `ok` is the check key, `x` cancel; in menus 8 moves down, 5 up
# (hw-reference input.md: the Mk4 numpad is the Mk3's on new pins).
#
#   wltemu script scenarios/coldcard-mk4/onboarding.wlt
#
# The Mk5 runs the same image; `model coldcard-mk5` is the only change.

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc

# Virgin System (B1): Choose PIN Code. The intro story, then the prefix, its
# two anti-phishing words, the rest, and the whole PIN again.
press   ok
wait    screen changed                     within 10s
press   ok
wait    screen ~ "PIN"                     within 10s
type    12
press   ok
wait    screen changed                     within 30s      # the words (SE1 work)
png     onboarding-words.png
press   ok
type    3456
press   ok
wait    screen changed                     within 30s
type    12
press   ok
wait    screen changed                     within 30s
press   ok
type    3456
press   ok

# Empty Wallet (B2): New Seed Words -> 12 Words -> View TRNG Words. The
# words come from the emulator's seeded TRNG, so they are the same on every
# run of this image: record them once from onboarding-seed.png, then fill
# in the quiz answers below.
wait    screen ~ "New Seed Words"          within 60s
press   ok
wait    screen ~ "12 Words"                within 10s
press   ok
wait    screen ~ "View TRNG Words"         within 10s
press   8
press   8
press   8
press   ok
wait    screen changed                     within 30s
png     onboarding-seed.png
# TODO when it draws: page through the words (8, ok), answer the quiz.

# The main menu of a unit with a seed (B3).
wait    screen ~ "Ready To Sign"           within 60s
png     onboarding-main-menu.png
show
