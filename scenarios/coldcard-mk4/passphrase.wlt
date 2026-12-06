# Coldcard Mk4, stock v5.6.3: apply a BIP-39 passphrase and see the
# fingerprint change.
#
# DRAFT, NOT RUN PAST THE SELF-TEST. See factory.inc and onboarding.wlt.
#
# Menu map (hw-reference menu-map-mk4-mk5-q1-v5.6.2.md) S2: Passphrase
# (main menu, second item) -> its explanation story -> Edit Phrase, Add
# Word, Add Numbers, Clear All, APPLY, CANCEL (the Mk4/Mk5 menu; the Q goes
# straight to text entry). The phrase here is "1234", made with Add
# Numbers.
#
# Starts from the wallet restore.wlt makes (the "abandon ... about" test
# mnemonic, fingerprint 73c5da0a).
#
#   wltemu script scenarios/coldcard-mk4/passphrase.wlt

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

# TODO: the restore steps of restore.wlt, up to the main menu (a shared
# restore-abandon.inc once restore.wlt runs).
include factory.inc
wait    screen ~ "Ready To Sign"           within 300s

# Passphrase, the second item of the main menu; past its story.
press   8
press   ok
wait    screen changed                     within 10s
press   ok
wait    screen ~ "Edit Phrase"             within 10s
# Add Numbers (the third item), type 1234, accept.
press   8
press   8
press   ok
wait    screen changed                     within 10s
type    1234
press   ok
# APPLY (two below Clear All).
press   8
press   8
press   8
press   ok
# The firmware shows the new fingerprint before it switches.
wait    screen changed                     within 30s
png     passphrase-applied.png
press   ok
# Back on the main menu, the fingerprint is no longer 73c5da0a.
wait    screen ~ "Ready To Sign"           within 30s
expect  screen !~ "73C5DA0A"               within 10s
png     passphrase-identity.png
# TODO: read the first receive address off Address Explorer (B3) and check
# it host-side: btc address "abandon ... about" m/84h/0h/0h/0/0 $ADDR
# passphrase 1234.
