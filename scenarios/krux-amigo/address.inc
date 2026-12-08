# Krux on the Maix Amigo, from the home menu of a loaded wallet to its
# first native-segwit receive address shown as a QR code: Address -> List
# Addresses -> Receive -> "0. bc1q...". Shared by the Amigo's Krux
# scenarios (`include address.inc`); the caller checks `capture ... qr`.
#
# The address under the code is not read as text: Krux draws its groups of
# four in alternating colours over the centred line, and on rsemu's Amigo
# panel those overlays land mirrored (docs/wallets/krux.md, "The panel's
# mirror"), so the text is scrambled. The QR code itself is whole.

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
