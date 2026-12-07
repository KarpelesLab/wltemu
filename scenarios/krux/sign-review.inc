# Krux on the M5StickV, signing: what the Krux signing scenarios share
# (`include sign-review.inc` after the PSBT has gone in through the camera).
# The summary of scenarios/coldcard-mk3/unsigned.psbt is on the screen: its
# amounts, the spend, the change, then Sign to QR code. The signed PSBT is
# on the screen when this ends, in the format it came in.

wait    screen ~ "Fee:"                   within 10s
settle  700ms                             within 10s
png     krux-psbt-summary.png
expect  region 0 23 135 13 ~ "Inputs (1):"
expect  region 0 36 135 14 ~ "0.00 100 000"
expect  region 0 78 135 14 ~ "0.00 060 000"
expect  region 0 134 135 14 ~ "0.00 039 000"
expect  screen ~ "0.00 001 000"

# The spend, then the change, then the menu: Sign to QR code.
press   a
wait    screen ~ "1. Spend:"              within 10s
settle  700ms                             within 10s
expect  screen ~ "w508 d6qe"
press   a
wait    screen ~ "1. Change: 1/0"         within 10s
settle  700ms                             within 10s
press   a
wait    screen ~ "Sign to QR code"        within 10s
settle  700ms                             within 10s
press   b
settle  500ms                             within 10s
press   a
