# Foundation Passport Founder's Edition: restore the BIP-39 test mnemonic
# from its words on the keypad, and check the fingerprint it shows.
#
# DRAFT, NOT RUN YET: on rsemu 0.0.29 v2.4.0 boots to its UI as a blank
# unit, but nothing reaches the glass: it addresses the panel's lines from
# 0 and rsemu's sharp.memlcd drops such a frame (docs/wallets/passport.md,
# draft issue). The flow is Foundation's documented setup
# (docs.foundation.xyz: "Restore with seed words"); the screen texts
# and presses are to be recorded when the firmware draws, and the font
# learned (`wltemu glyphs learn`). Key names are the catalog's
# (passport-founders): digits, up/down/left/right, select (the check key),
# back (the X key).
#
# The words are BIP-39's test mnemonic "abandon x11 about": master
# fingerprint 73c5da0a.
#
#   wltemu script scenarios/passport/restore.wlt

model   passport-founders
image   fw:2.4.0

env WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about
btc     mnemonic $WORDS count 12

# Through the welcome screens and the PIN (to be recorded): then
# "Restore Seed" -> "Restore with Seed Words" -> 12 words.
wait    screen changed                    within 60s
png     passport-first.png
wait    screen ~ "Restore"                within 120s

# Each word by its first letters on the T9-style keypad, then select.
# "abandon": 2 (a) 2 (b) 2 (a); "about": 2 2 6 (a b o).
# TODO: the exact sequence once the screen can be read.

wait    screen ~ "73C5DA0A"               within 60s
png     passport-restored.png
