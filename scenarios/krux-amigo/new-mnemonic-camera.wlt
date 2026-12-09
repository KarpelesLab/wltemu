# Krux on the Maix Amigo: a new mnemonic from the camera's entropy. New
# Mnemonic -> Via Camera -> 12 words, a picture of noise in front of the
# lens (`camera noise`), Krux's preview, its Shannon-entropy screen and
# the SHA-256 of the snapshot, then the words. Every step is a tap.
#
# Checked by code that is not Krux's: the twelve words read off the screen
# are a valid BIP-39 mnemonic, the fingerprint Krux shows under them is
# theirs, and the first receive address (text and QR code) is their BIP-84
# address. The words themselves depend on the scene, which is seeded, so a
# run is reproducible; they are not compared with constants.
#
#   wltemu script scenarios/krux-amigo/new-mnemonic-camera.wlt [--prefix-state DIR]

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include boot.inc

# New Mnemonic (the second band) -> Via Camera (the first) -> 12 words.
touch   160 138
wait    screen ~ "Via Camera"             within 10s
settle  700ms                             within 10s
touch   160 73
wait    screen ~ "12 words"               within 10s
settle  700ms                             within 10s
touch   160 84
wait    screen ~ "Proceed?"               within 10s
settle  700ms                             within 10s
expect  screen ~ "entropy to"

# Yes (the right of the two): the camera preview, noise in front of the
# lens. The preview moves, so it is given two seconds, then a tap takes
# the snapshot.
camera  noise
touch   240 443
run     2s
png     krux-amigo-entropy-preview.png
touch   160 240
wait    screen ~ "bits/px"                within 30s
settle  700ms                             within 10s
png     krux-amigo-entropy-shannon.png
touch   160 240
wait    screen ~ "snapshot:"              within 10s
settle  700ms                             within 10s
camera  none
touch   160 240

# The new words, with the fingerprint.
wait    screen ~ "BIP39 Mnemonic"         within 30s
settle  700ms                             within 10s
png     krux-amigo-new-words.png
capture NEW region 0 60 320 355 words
btc     mnemonic "$NEW" count 12
capture FP region 120 30 120 22 nospace
btc     fingerprint "$NEW" $FP

# Go: the wallet card, then Continue (the first band under it).
touch   240 447
wait    screen ~ "Continue"               within 30s
settle  700ms                             within 10s
expect  region 20 10 280 120 ~ "No Passphrase"
touch   160 186
wait    screen ~ "Backup Mnemonic"        within 60s
settle  700ms                             within 10s
png     krux-amigo-new-loaded.png

# The first receive address, as text and from its QR code.
include address.inc
png     krux-amigo-new-address.png
btc     address "$NEW" m/84h/0h/0h/0/0 $A1$A2$A3
capture QA qr
btc     address "$NEW" m/84h/0h/0h/0/0 $QA
