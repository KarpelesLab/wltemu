# Coldcard Mk3, stock v4.2.0: first use. Choose a PIN on a blank unit,
# make a new wallet, write the 24 words down (the quiz), and land on the
# main menu.
#
# DRAFT, NOT RUNNABLE YET. Waiting for rsemu#114 (SPI DMA): v4.2.0 draws
# through DMA1 channel 3 -> SPI1 and nothing reaches the panel until then
# (docs/wallets/coldcard.md). It also needs an rsemu release with #76 and
# #91 for the bootloader to provision SE1 at all.
#
# Written against the stock menus as hw-reference/menu-map-mk3-v4.2.0.md
# lists them (sections A, B1, B2). Text checks need a glyph font learned
# from the stock screens once they draw (docs/automation.md, "Reading
# text"):
#   wltemu glyphs learn coldcard-mk3.glyphs <screen>.png --text "..."
#
# Keys: `ok` is the check key, `x` cancel; in menus 8 moves down, 5 up
# (hw-reference input.md).
#
# Expected gate before the PIN screen (docs/wallets/coldcard.md, "After
# #114"): a unit whose bag number is blank is in factory mode, runs its
# self-test and shows the Factory Menu (menu map B0) instead of the Virgin
# System menu. The steps marked FACTORY take it out of that mode the way a
# unit leaves the factory ("Ship W/O Bag"); drop them if the emulated unit
# comes up bagged.
#
#   wltemu script scenarios/coldcard-mk3/onboarding.wlt

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

# The factory flow: SE1 provisioning, the replug wltemu does, the verify
# (~8 s), then the firmware's start-up.
wait    screen ~ "Factory Menu"           within 60s     # FACTORY
press   8                                                 # FACTORY: Ship W/O Bag
press   8                                                 # FACTORY
press   8                                                 # FACTORY
press   ok                                                # FACTORY
wait    screen changed                    within 20s      # FACTORY

# Terms of Sale/Use, then the bag number story (menu map A).
wait    screen ~ "Terms"                  within 60s
press   ok
wait    screen ~ "UNBAGGED"               within 10s
press   ok

# Virgin System: Choose PIN Code (B1).
wait    screen ~ "Choose PIN Code"        within 10s
press   ok
# The intro story, then the prefix, its two anti-phishing words, the rest,
# and the whole PIN again.
press   ok
wait    screen ~ "Enter PIN Prefix"       within 10s
type    12
press   ok
wait    screen changed                    within 30s      # the words (SE1 work)
png     onboarding-words.png
press   ok
wait    screen ~ "Enter rest of PIN"      within 10s
type    3456
press   ok
wait    screen ~ "Enter PIN Prefix"       within 30s
type    12
press   ok
wait    screen changed                    within 30s
press   ok
type    3456
press   ok

# Empty Wallet: New Wallet (B2). 24 words are shown a few at a time; the
# quiz asks for some of them back. The words come from the emulator's
# seeded TRNG, so they are the same on every run of this image: record
# them once from onboarding-seed.png and fill in the quiz answers below.
wait    screen ~ "New Wallet"             within 60s
press   ok
wait    screen changed                    within 30s
png     onboarding-seed.png
# TODO when it draws: page through the words (8, ok), answer the quiz.

# The main menu of a unit with a seed (B3).
wait    screen ~ "Ready To Sign"          within 60s
png     onboarding-main-menu.png
show
