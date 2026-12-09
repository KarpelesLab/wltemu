# Krux on the Maix Amigo, from the home menu of a loaded wallet to its
# first native-segwit receive address shown as a QR code: Address -> List
# Addresses -> Receive -> "0. bc1q...". Shared by the Amigo's Krux
# scenarios (`include address.inc`). The address under the code, in groups
# of four in alternating colours on three lines, is captured as $A1, $A2,
# $A3 (the "0. " left out); the caller checks $A1$A2$A3 and `capture ...
# qr`.

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

# Address (the fourth band of the home menu).
touch   160 286
wait    screen ~ "List Addresses"         within 10s
settle  700ms                             within 10s
touch   160 194
wait    screen ~ "Receive"                within 10s
settle  700ms                             within 10s
touch   160 100
wait    screen ~ "0. bc1q"                within 30s
settle  700ms                             within 10s
mark    screen
touch   160 58
wait    screen changed                    within 30s
settle  700ms                             within 10s
capture A1 region 56 336 264 25 nospace
capture A2 region 0 361 320 24 nospace
capture A3 region 0 385 320 24 nospace
