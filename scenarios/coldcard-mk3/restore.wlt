# Coldcard Mk3, stock v4.2.0: restore a wallet from its 12 seed words and
# check the master fingerprint.
#
# DRAFT, NOT RUNNABLE YET: waiting for rsemu#114 (the firmware draws through
# SPI DMA), and for an rsemu release with #76 and #91 (SE1 provisioning).
# See onboarding.wlt for the factory-mode gate and the font.
#
# Menu map (hw-reference/menu-map-mk3-v4.2.0.md): B2 Empty Wallet ->
# Import Existing -> 12 Words -> the Seed Word Nest Menu, which picks each
# word by its first letters, then a checksum-word menu.
#
# The words are BIP-39's test mnemonic "abandon abandon ... about" (BIP-39
# test vectors, all-zero entropy), whose master fingerprint is 73c5da0a.
# Each word is entered as a path through the nest: first-letter group,
# then letters, then the word. "abandon" and "about" both start with "ab".
#
#   wltemu script scenarios/coldcard-mk3/restore.wlt

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

# Up to a PIN-set, empty wallet: the first half of onboarding.wlt (factory
# steps, terms, PIN 12-3456). TODO: share it once scripts can include one
# another; until then, copy those steps here when the firmware draws.
wait    screen ~ "New Wallet"             within 120s

# Import Existing -> 12 Words.
press   8
press   ok
wait    screen ~ "24 Words"               within 10s
press   8
press   8
press   ok

# Eleven times "abandon", then "about" (the nest's menus are dynamic: the
# exact presses depend on how it groups letters, to be recorded when it
# draws). TODO.
wait    screen changed                    within 10s
png     restore-nest.png

# The checksum word menu offers the valid final words; "about" is one.
# TODO.

# Then the main menu, and the fingerprint under Advanced -> View Identity
# (B3 -> Advanced -> View Identity).
wait    screen ~ "Ready To Sign"          within 60s
press   5
press   5
press   ok
wait    screen ~ "View Identity"          within 10s
press   ok
wait    screen ~ "73C5DA0A"               within 10s
png     restore-identity.png
