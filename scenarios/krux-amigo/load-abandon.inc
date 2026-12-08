# Krux on the Maix Amigo, from a freshly flashed NOR to the wallet of
# BIP-39's test mnemonic "abandon x11 about" loaded through the camera:
# shared by the Amigo's Krux scenarios (`include load-abandon.inc`), ending
# at `checkpoint krux-amigo-abandon`, the home menu. Sets $WORDS.
#
# `words-abandon.inc` reads the words in and stops at the wallet card.

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include words-abandon.inc

# Load Wallet (the first band under the card): the home menu.
touch   160 171
wait    screen ~ "Backup Mnemonic"        within 30s
settle  700ms                             within 10s
checkpoint krux-amigo-abandon
