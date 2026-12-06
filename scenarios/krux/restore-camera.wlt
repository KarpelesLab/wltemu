# Krux on the M5StickV: load the BIP-39 test mnemonic through the camera,
# as a QR code of its words, and check the fingerprint and the first
# native-segwit address it shows.
#
# DRAFT, NOT RUN YET: MaixPy stops at its first boot (SPIFFS format) on a
# DMA read of the NOR (rsemu#166), before Krux draws. The screen texts
# below are Krux's documented menus (selfcustody.github.io/krux, "Getting
# started" / "Load a mnemonic"); the presses follow the M5StickV's buttons:
# A (front) = enter, B (side) = next, power = previous. Record the real
# screens and learn the font when the board draws.
#
# The words are BIP-39's test mnemonic "abandon x11 about" (BIP-39 test
# vectors, all-zero entropy): master fingerprint 73c5da0a, first BIP-84
# address bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu.
#
#   wltemu script scenarios/krux/restore-camera.wlt --image krux-v26.11.0.zip

model   krux-m5stickv
image   fw:26.11.0

env WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

# The words are what the device must show; check them offline first.
btc     mnemonic $WORDS count 12

# Login menu: "Load Mnemonic" is the first entry.
wait    screen ~ "Load Mnemonic"          within 120s
press   a
# "Via Camera" is the first entry; then "QR Code".
wait    screen ~ "Via Camera"             within 10s
press   a
wait    screen ~ "QR Code"                within 10s
press   a

# The scanner: hold the mnemonic as a plain-text QR code in front of the
# lens until the device has read it.
camera  qr $WORDS
wait    screen ~ "about"                  within 30s
camera  none
png     krux-words.png

# Confirm the words; the wallet loads and shows its fingerprint.
press   a
wait    screen ~ "73c5da0a"               within 60s
png     krux-loaded.png

# Address -> Receive -> the first address, checked against the words.
btc     address $WORDS m/84'/0'/0'/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
