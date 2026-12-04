# Coldcard Mk3, stock v4.2.0: apply a BIP-39 passphrase and see the
# fingerprint change.
#
# DRAFT, NOT RUNNABLE YET: waiting for rsemu#114 (SPI DMA drawing), and for
# an rsemu release with #76 and #91. See onboarding.wlt.
#
# Menu map (hw-reference/menu-map-mk3-v4.2.0.md) B3: Passphrase (shown on a
# BIP-39 wallet) -> Passphrase Menu: Edit Phrase, Add Word, Add Numbers,
# Clear All, APPLY, CANCEL. On the Mk3 the phrase is built from words and
# numbers; "Add Numbers" is the digit entry screen.
#
# Starts from the wallet restore.wlt makes (the "abandon ... about" test
# mnemonic, fingerprint 73c5da0a), with the passphrase "1234" added by
# Add Numbers.
#
#   wltemu script scenarios/coldcard-mk3/passphrase.wlt

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

# TODO: the restore steps of restore.wlt, up to the main menu.
wait    screen ~ "Ready To Sign"          within 300s

# Passphrase, the second item of the main menu.
press   8
press   ok
wait    screen ~ "Edit Phrase"            within 10s
# Add Numbers (the third item), type 1234, accept.
press   8
press   8
press   ok
wait    screen changed                    within 10s
type    1234
press   ok
# APPLY (two below Clear All).
press   8
press   8
press   8
press   ok
# The firmware shows the new fingerprint before it switches.
wait    screen changed                    within 30s
png     passphrase-applied.png
press   ok
# Back on the main menu, the fingerprint is no longer 73c5da0a.
wait    screen ~ "Ready To Sign"          within 30s
press   5
press   5
press   ok
press   ok
expect  screen !~ "73C5DA0A"              within 10s
png     passphrase-identity.png
