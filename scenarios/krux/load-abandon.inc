# Krux on the M5StickV, from a freshly flashed NOR to the wallet of
# BIP-39's test mnemonic "abandon x11 about" loaded through the camera:
# shared by the Krux scenarios (`include load-abandon.inc`), ending at
# `checkpoint krux-abandon`, the home menu. Sets $WORDS.
#
# The real boot chain (boot ROM, Kboot, MaixPy); Krux v26.11.0. Buttons:
# A (front) = enter, B (side) = next, power = previous. Krux takes a press
# only once a page has settled, so each press waits for its page's text and
# then 700 ms of a still screen. The fingerprint (73c5da0a) is read off the
# words screen and checked against the words.

model   krux-m5stickv
image   fw:26.11.0
font    krux-m5stickv.glyphs

env WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

# The words are what the device must show; check them offline first.
btc     mnemonic $WORDS count 12

# Kboot, MaixPy, Krux's splash, then its disclaimer.
wait    screen ~ "research and"           within 30s
settle  700ms                             within 10s
png     krux-disclaimer.png
press   a
wait    screen ~ "I understand"           within 10s
settle  700ms                             within 10s
press   a

# The login menu: "Load Mnemonic" is the first entry, "QR Code" the first
# of its sources.
wait    screen ~ "Load Mnemonic"          within 10s
settle  700ms                             within 10s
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

# Go: the wallet loads (its card: fingerprint, network, policy, path).
press   a
wait    screen ~ "Load Wallet"            within 30s
settle  700ms                             within 10s
expect  region 6 38 123 13 ~ "Single-sig"
press   a
wait    screen ~ "Backup Mnemonic"        within 30s
settle  700ms                             within 10s
checkpoint krux-abandon
