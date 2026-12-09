# Krux on the Maix Amigo: a new mnemonic from 50 rolls of a six-sided die.
# New Mnemonic -> Via D6 -> 12 words; each roll tapped on Krux's keypad,
# then Go. Krux shows the rolls, their Shannon entropy and the SHA-256 of
# the rolls as text; the words are BIP-39's for the first 16 bytes of that
# hash (Krux's dice_rolls.py, MIT).
#
# Checked by code that is not Krux's: the words read off the screen are a
# valid mnemonic, they and the expected mnemonic (BIP-39 of SHA-256 of the
# roll string, computed outside the emulator: below) have the fingerprint
# the device shows, and the first receive address (text and QR) is
# the expected mnemonic's BIP-84 address. The rolls are the M5StickV
# scenario's (scenarios/krux/new-mnemonic-dice.wlt).
#
# The keypad is a 3 x 3 grid of cells 103 x 129 pixels from row 82: "1 2 3
# / 4 5 6 / < Esc Go", each row left to right as Krux lays it out (docs/
# wallets/krux.md, "The panel's mirror"): 1 at (55, 146), 2 at (160,
# 146), 3 at (265, 146), 4 to 6 at y 275, Go at (265, 404). The script has
# no conditionals, so each of the 50 rolls is its own tap, then a wait for
# Krux's count.
#
#   wltemu script scenarios/krux-amigo/new-mnemonic-dice.wlt [--prefix-state DIR]

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include boot.inc

# 50 rolls: 126 bits of Shannon entropy by Krux's measure (its floor is
# 128 - 2) and no arithmetic pattern, so no "Proceed anyway?" warning.
# SHA-256 of the 50 ASCII digits:
# b9c03e2956586c66e16f0d4096610ed693dc9af219cd07e946e13f6bfb2c1e76, whose
# first 16 bytes are this mnemonic (Python's hashlib and BIP-39's word
# list).
env     ROLLS  13556125554556454215113141646324333465616315533426
env     EXPECT "right acid medal protect man cricket mad ticket dog reason dry property"

# New Mnemonic (the second band) -> Via D6 (the third) -> 12 words.
touch   160 138
wait    screen ~ "Via D6"                 within 10s
settle  700ms                             within 10s
touch   160 249
wait    screen ~ "12 words"               within 10s
settle  700ms                             within 10s
touch   160 84
wait    screen ~ "Proceed?"               within 10s
settle  700ms                             within 10s
expect  screen ~ "at least 50"
touch   240 443
wait    screen ~ "Rolls: 0"               within 10s
settle  700ms                             within 10s
png     krux-amigo-dice-keypad.png

# The rolls, $ROLLS in order.
touch   55 146
wait    screen ~ "Rolls: 1"               within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 2"               within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 3"               within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 4"               within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 5"               within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 6"               within 10s
settle  500ms                             within 10s
touch   160 146
wait    screen ~ "Rolls: 7"               within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 8"               within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 9"               within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 10"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 11"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 12"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 13"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 14"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 15"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 16"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 17"              within 10s
settle  500ms                             within 10s
touch   160 146
wait    screen ~ "Rolls: 18"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 19"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 20"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 21"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 22"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 23"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 24"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 25"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 26"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 27"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 28"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 29"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 30"              within 10s
settle  500ms                             within 10s
touch   160 146
wait    screen ~ "Rolls: 31"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 32"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 33"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 34"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 35"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 36"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 37"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 38"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 39"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 40"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 41"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 42"              within 10s
settle  500ms                             within 10s
touch   55 146
wait    screen ~ "Rolls: 43"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 44"              within 10s
settle  500ms                             within 10s
touch   160 275
wait    screen ~ "Rolls: 45"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 46"              within 10s
settle  500ms                             within 10s
touch   265 146
wait    screen ~ "Rolls: 47"              within 10s
settle  500ms                             within 10s
touch   55 275
wait    screen ~ "Rolls: 48"              within 10s
settle  500ms                             within 10s
touch   160 146
wait    screen ~ "Rolls: 49"              within 10s
settle  500ms                             within 10s
touch   265 275
wait    screen ~ "Rolls: 50"              within 10s
settle  500ms                             within 10s
png     krux-amigo-dice-rolled.png
expect  screen ~ "6315533426"
checkpoint krux-amigo-dice-rolled

# Go: the rolls, as Krux took them, in a grey panel (read a line at a
# time inside it), then its menu.
touch   265 404
wait    screen ~ "Generate Mnemonic"      within 10s
settle  700ms                             within 10s
png     krux-amigo-dice-rolls.png
expect  region 4 58 312 22 ~ "1355612555455645421511314"
expect  region 4 82 312 22 ~ "1646324333465616315533426"

# Stats for Nerds (the first band): the entropy; a tap goes on to
# generating the mnemonic, the hash of the rolls first (as on the StickV).
touch   160 196
wait    screen ~ "entropy"                within 10s
settle  700ms                             within 10s
png     krux-amigo-dice-stats.png
expect  screen ~ "126"
touch   160 240
wait    screen ~ "SHA256 of rolls:"       within 10s
settle  700ms                             within 10s
png     krux-amigo-dice-sha256.png
expect  screen ~ "b9c03e2956586c66e16f0d409"
expect  screen ~ "6610ed693dc9af219cd07e946"
expect  screen ~ "e13f6bfb2c1e76"
touch   160 240

# The new words, with the fingerprint.
wait    screen ~ "BIP39 Mnemonic"         within 30s
settle  700ms                             within 10s
png     krux-amigo-dice-words.png
capture NEW region 0 60 320 355 words
btc     mnemonic "$NEW" count 12
capture FP region 120 30 120 22 nospace
btc     fingerprint "$NEW" $FP
btc     fingerprint "$EXPECT" $FP

# Go, then Continue on the wallet card: the wallet loads.
touch   240 447
wait    screen ~ "Continue"               within 30s
settle  700ms                             within 10s
expect  region 20 10 280 120 ~ "No Passphrase"
touch   160 186
wait    screen ~ "Backup Mnemonic"        within 60s
settle  700ms                             within 10s

# The first receive address, as text and from its QR code.
include address.inc
png     krux-amigo-dice-address.png
btc     address "$EXPECT" m/84h/0h/0h/0/0 $A1$A2$A3
capture QA qr
btc     address "$EXPECT" m/84h/0h/0h/0/0 $QA
