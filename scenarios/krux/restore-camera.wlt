# Krux on the M5StickV: load the BIP-39 test mnemonic through the camera,
# as a QR code of its words, and check the fingerprint and the first
# native-segwit receive address it shows against the words.
#
# The real boot chain (boot ROM, Kboot, MaixPy) from a freshly flashed NOR;
# Krux v26.11.0. Buttons: A (front) = enter, B (side) = next, power =
# previous. The font is learned from this board's screens
# (`krux-m5stickv.glyphs`, kept out of the repository: docs/automation.md,
# "Reading text"); docs/wallets/krux.md has how.
#
# The words are BIP-39's test mnemonic "abandon x11 about" (BIP-39 test
# vectors, all-zero entropy): master fingerprint 73c5da0a, first BIP-84
# address bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu. Both are read off the
# screen and checked by `btc` steps, not compared with constants.
#
#   wltemu script scenarios/krux/restore-camera.wlt
#
# About 25 s of virtual time, 10 minutes on the interpreter.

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
png     krux-loaded.png
capture FP2 region 38 0 68 15 nospace
btc     fingerprint $WORDS $FP2

# Address -> List Addresses -> Receive -> the first address.
press   b
press   b
press   b
press   a
wait    screen ~ "List Addresses"         within 10s
settle  700ms                             within 10s
press   b
press   a
wait    screen ~ "Receive"                within 10s
settle  700ms                             within 10s
press   a
wait    screen ~ "0. bc1q"                within 30s
settle  700ms                             within 10s
mark    screen
press   a
wait    screen changed                    within 30s
settle  700ms                             within 10s
png     krux-address.png
# The address under its QR code, in groups of four over four lines ("0."
# left out).
capture A1 region 40 152 95 13 nospace
capture A2 region 0 166 135 13 nospace
capture A3 region 0 180 135 13 nospace
capture A4 region 0 194 135 13 nospace
btc     address $WORDS m/84h/0h/0h/0/0 $A1$A2$A3$A4
# And the QR code above it, read off the screen (`drive::qr`'s reader).
capture QA qr
btc     address $WORDS m/84h/0h/0h/0/0 $QA
