# Krux on the M5StickV, from a freshly flashed NOR to the wallet of
# BIP-39's test mnemonic "abandon x11 about" loaded through the camera:
# shared by the Krux scenarios (`include load-abandon.inc`), ending at
# `checkpoint krux-abandon`, the home menu. Sets $WORDS.
#
# `words-abandon.inc` reads the words in and stops at the wallet card.

model   krux-m5stickv
image   fw:26.11.0
font    krux-m5stickv.glyphs

include words-abandon.inc

# Load Wallet: the home menu.
press   a
wait    screen ~ "Backup Mnemonic"        within 30s
settle  700ms                             within 10s
checkpoint krux-abandon
