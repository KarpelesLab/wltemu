# Krux on the M5StickV: sign a PSBT through the camera, airgapped. The
# unsigned PSBT goes in as Krux's pMofN parts in front of the lens, the
# device shows what it spends and pays, and the signed PSBT comes back as
# QR codes on its screen, read off the frames.
#
# The PSBT is scenarios/coldcard-mk3/unsigned.psbt (its Base64 text, split
# in three; `wltemu::drive::btc::psbt::unsigned` makes it): it spends
# 100 000 sat from the first BIP-84 address of "abandon x11 about", pays
# 60 000 to bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 and 39 000 back to
# the wallet's first change address, 1 000 fee. A single code of its 488
# characters is too dense for the camera's frame; three parts of about 160
# are what Krux itself shows for a PSBT this size.
#
# Checks: the amounts on the review screens; the signed PSBT, read off the
# screen (`capture SIGNED qr parts`), finalizes to a transaction whose input
# verifies against the output it spends, and that pays what it should.
#
#   wltemu script scenarios/krux/sign-psbt.wlt [--prefix-state DIR]

model   krux-m5stickv
image   fw:26.11.0
font    krux-m5stickv.glyphs

include load-abandon.inc

env P1 p1of3 cHNidP8BAHECAAAAAT7lkRHJCb3ITrYM+ARjkBicJf2ZlFvwAz9ESeRQRPcvAAAAAAD9////AmDqAAAAAAAAFgAUdR526BmRltRUlBxF0bOjI/FDO9ZYmAAAAAAAABYAFD40mF3Kb93J+zaZQOTH2OKHP1KcAAAAAAA
env P2 p2of3 BAFICAAAAAaZW4WZ0x8FycXbF2oglvbjJbtrnggK01BhuSrgqCyGhAAAAAAD/////AaCGAQAAAAAAFgAUwM681sPTyox13F7GLr5VMw75EOIAAAAAAQEfoIYBAAAAAAAWABTAzrzWw9PKjHXcXsYuvlUzDvkQ4iIGAz
env P3 p3of3 DVT9DdQgpuX402JPXzSCyuNQ951fB1O/W+75wtka88GHPF2gpUAACAAAAAgAAAAIAAAAAAAAAAAAAAIgIDAlMkiI5Cmrjj268feAJki5zQHptBhIXF+kwbm1cA4aYYc8XaClQAAIAAAACAAAAAgAEAAAAAAAAAAA==

# Sign -> PSBT -> Load from camera.
press   b
press   b
press   b
press   b
press   a
wait    screen ~ "PSBT"                   within 10s
settle  700ms                             within 10s
press   a
wait    screen ~ "Load from camera"       within 10s
settle  700ms                             within 10s

# The parts in turn, as a phone wallet animates them, until Krux has all
# three and shows the summary.
camera  qr $P1
press   a
repeat  10
camera  qr $P1
run     700ms
camera  qr $P2
run     700ms
camera  qr $P3
run     700ms
break if screen ~ "Fee:"
end
camera  none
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

# The signed PSBT, as many codes as Krux shows, read off the screen.
capture SIGNED qr parts                   within 60s
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
png     krux-signed.png
