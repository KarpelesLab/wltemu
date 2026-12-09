# Krux on the Maix Amigo, from a freshly flashed NOR to BIP-39's test
# mnemonic "abandon x11 about" loaded through the camera, up to the wallet
# card: shared by the Amigo's Krux scenarios (`include words-abandon.inc`;
# `load-abandon.inc` goes on to load the wallet), ending at `checkpoint
# krux-amigo-abandon-card`. Sets $WORDS.
#
# The boot to the login menu is `boot.inc` (the real boot chain, Krux
# v26.11.0, and how the screen is tapped). The fingerprint (73c5da0a) is
# read off the words screen and checked against the words.

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include boot.inc

env WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

# The words are what the device must show; check them offline first.
btc     mnemonic $WORDS count 12

# Load Mnemonic (the login menu's first band), then QR Code (the first of
# its sources).
touch   160 65
wait    screen ~ "QR Code"                within 10s
settle  700ms                             within 10s

# The scanner: hold the mnemonic as a plain-text QR code in front of the
# lens; Krux decodes it and lists the words with the fingerprint.
camera  qr $WORDS
touch   160 73
wait    screen ~ "BIP39 Mnemonic"         within 30s
settle  700ms                             within 10s
camera  none
png     krux-amigo-words.png
expect  screen ~ "11. abandon"
expect  screen ~ "12. about"
# "@ 73c5da0a" under the title, the '@' (the fingerprint icon) left out.
capture FP region 120 30 120 22 nospace
btc     fingerprint $WORDS $FP

# Go (bottom right): the wallet card.
touch   240 447
wait    screen ~ "Load Wallet"            within 30s
settle  700ms                             within 10s
png     krux-amigo-card.png
checkpoint krux-amigo-abandon-card
