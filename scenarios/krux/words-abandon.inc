# Krux on the M5StickV, from a freshly flashed NOR to BIP-39's test
# mnemonic "abandon x11 about" loaded through the camera, up to the wallet
# card (Load Wallet / Passphrase / Customize): shared by the Krux scenarios
# (`include words-abandon.inc`; `load-abandon.inc` goes on to load the
# wallet), ending at `checkpoint krux-abandon-card`. Sets $WORDS.
#
# The boot to the login menu is `boot.inc` (the real boot chain, Krux
# v26.11.0, and how the buttons are pressed). The fingerprint (73c5da0a)
# is read off the words screen and checked against the words.

model   krux-m5stickv
image   fw:26.11.0
font    krux-m5stickv.glyphs

include boot.inc

env WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

# The words are what the device must show; check them offline first.
btc     mnemonic $WORDS count 12

# Load Mnemonic; "QR Code" is the first of its sources.
press   a
wait    screen ~ "QR Code"                within 10s
settle  700ms                             within 10s

# The scanner: hold the mnemonic as a plain-text QR code in front of the
# lens; Krux decodes it and lists the words with the fingerprint.
camera  qr $WORDS
press   a
wait    screen ~ "BIP39 Mnemonic"         within 30s
settle  700ms                             within 10s
camera  none
png     krux-words.png
expect  screen ~ "11. abandon"
# "@ 73c5da0a", the '@' left out.
capture FP region 40 19 70 15 nospace
btc     fingerprint $WORDS $FP

# Go: the wallet card (fingerprint, network, policy, path), "Load Wallet"
# selected.
press   a
wait    screen ~ "Load Wallet"            within 30s
settle  700ms                             within 10s
expect  region 6 38 123 13 ~ "Single-sig"
checkpoint krux-abandon-card
