# Krux on the Maix Amigo, signing: from the loaded wallet's home menu
# (`load-abandon.inc`) to Sign -> PSBT, with "Load from camera" on the
# screen; the caller holds the PSBT in front of the lens and taps it (the
# first band, y 102). Sets $PSBT.
#
# $PSBT is scenarios/coldcard-mk3/unsigned.psbt in Base64
# (`wltemu::drive::btc::psbt::unsigned` makes it): it spends 100 000 sat
# from the first BIP-84 address of "abandon x11 about", pays 60 000 to
# bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 and 39 000 back to the
# wallet's first change address, 1 000 fee.

env PSBT cHNidP8BAHECAAAAAT7lkRHJCb3ITrYM+ARjkBicJf2ZlFvwAz9ESeRQRPcvAAAAAAD9////AmDqAAAAAAAAFgAUdR526BmRltRUlBxF0bOjI/FDO9ZYmAAAAAAAABYAFD40mF3Kb93J+zaZQOTH2OKHP1KcAAAAAAABAFICAAAAAaZW4WZ0x8FycXbF2oglvbjJbtrnggK01BhuSrgqCyGhAAAAAAD/////AaCGAQAAAAAAFgAUwM681sPTyox13F7GLr5VMw75EOIAAAAAAQEfoIYBAAAAAAAWABTAzrzWw9PKjHXcXsYuvlUzDvkQ4iIGAzDVT9DdQgpuX402JPXzSCyuNQ951fB1O/W+75wtka88GHPF2gpUAACAAAAAgAAAAIAAAAAAAAAAAAAAIgIDAlMkiI5Cmrjj268feAJki5zQHptBhIXF+kwbm1cA4aYYc8XaClQAAIAAAACAAAAAgAEAAAAAAAAAAA==

# Sign (the fifth band of the home menu) -> PSBT (the first).
touch   160 358
wait    screen ~ "PSBT"                   within 10s
settle  700ms                             within 10s
touch   160 100
wait    screen ~ "Load from camera"       within 10s
settle  700ms                             within 10s
