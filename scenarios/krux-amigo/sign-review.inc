# Krux on the Maix Amigo, signing: the review of `unsigned.psbt` once Krux
# has it (`sign-start.inc`, then the PSBT through the camera in some
# format): the summary's amounts, the spend and the change, then Sign to
# QR code. Each review page goes on with a tap.
#
# Krux draws a heading's highlighted prefix and an address's alternate
# groups as overlays on the centred line; on rsemu's Amigo panel those land
# mirrored (docs/wallets/krux.md, "The panel's mirror"), so the summary's
# spend and fee amounts and the addresses are partly overwritten. The
# lines that are whole are checked here; the signed PSBT, checked by
# `btc psbt`, carries every amount and address.

wait    screen ~ "Fee:"                   within 10s
settle  700ms                             within 10s
png     krux-amigo-psbt-summary.png
expect  screen ~ "Inputs (1):"
expect  screen ~ "₿ 0.00 100 000"
expect  screen ~ "Self-transfer or Change"
expect  screen ~ "~7.1 sat/vB"
touch   160 240
wait    screen ~ "Spend:"                 within 10s
settle  700ms                             within 10s
expect  screen ~ "₿ 0.00 060 000"
expect  screen ~ "w508 d6qe"
touch   160 240
wait    screen ~ "Change:"                within 10s
settle  700ms                             within 10s
expect  screen ~ "₿ 0.00 039 000"
touch   160 240
wait    screen ~ "Sign to QR code"        within 10s
settle  700ms                             within 10s
touch   160 194
