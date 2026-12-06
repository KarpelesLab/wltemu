# Coldcard Mk4, stock v5.6.3: restore a wallet from 12 seed words and check
# the master fingerprint.
#
# DRAFT, NOT RUN PAST THE SELF-TEST. See factory.inc and onboarding.wlt.
#
# Menu map (hw-reference menu-map-mk4-mk5-q1-v5.6.2.md): B2 Empty Wallet ->
# Import Existing -> 12 Words -> seed word entry, then the main menu (B3)
# and Advanced/Tools -> View Identity for the fingerprint.
#
# The words are BIP-39's test mnemonic "abandon abandon ... about" (BIP-39
# test vectors, all-zero entropy), whose master fingerprint is 73c5da0a
# (`btc xpub` below checks the derivation host-side too).
#
#   wltemu script scenarios/coldcard-mk4/restore.wlt

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc

# PIN 12-3456, as onboarding.wlt chooses it.
press   ok
wait    screen changed                     within 10s
press   ok
type    12
press   ok
wait    screen changed                     within 30s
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

# Empty Wallet: Import Existing (second item) -> 12 Words (first).
wait    screen ~ "Import Existing"         within 60s
press   8
press   ok
wait    screen ~ "12 Words"                within 10s
press   ok

# Eleven times "abandon", then "about". The Mk4's word entry picks letters
# with the numpad; the exact presses are recorded when it draws. TODO.
wait    screen changed                     within 10s
png     restore-entry.png

# The main menu, then Advanced/Tools -> View Identity.
wait    screen ~ "Ready To Sign"           within 120s
press   5
press   5
press   ok
wait    screen ~ "View Identity"           within 10s
press   ok
wait    screen ~ "73C5DA0A"                within 10s
png     restore-identity.png
# The first receive address the unit shows (Address Explorer, B3) is the
# host's derivation of the same words. TODO: read it off the screen.
btc     address "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
