# Foundation Passport Founder's Edition, v2.4.0: sign a PSBT over QR codes
# with the restored "abandon x11 about" (`abandon.inc`): Sign with QR Code
# scans the PSBT as an animated `crypto-psbt` UR held up to its camera, the
# transaction is reviewed on the device's screen, and the signed PSBT is
# read off the screen, as the device animates it, and checked independently
# (wltemu's btc steps, outscript).
#
# The PSBT is unsigned.psbt (as sign-psbt.wlt; scenarios/coldcard-mk3):
# it spends 100 000 sat from the words' first BIP-84 address, pays 60 000
# to bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 and 39 000 back to the
# wallet's first change address, 1 000 fee. `qrparts` cuts it as a phone
# wallet would (outscript's UR encoder): fragments of at most 30 bytes,
# thirteen parts, each held up for 400 ms, round and round, until the
# review comes up.
#
# The device's UR decoder works from configuration words in DTCM that the
# firmware never writes; the board gives the SRAMs a power-on pattern
# instead of zeros (rsemu#243; docs/wallets/passport.md, *Signing over QR*).
#
#   wltemu script scenarios/passport/sign-qr.wlt --out DIR [--prefix-state DIR]

include abandon.inc

env     PSBT cHNidP8BAHECAAAAAT7lkRHJCb3ITrYM+ARjkBicJf2ZlFvwAz9ESeRQRPcvAAAAAAD9////AmDqAAAAAAAAFgAUdR526BmRltRUlBxF0bOjI/FDO9ZYmAAAAAAAABYAFD40mF3Kb93J+zaZQOTH2OKHP1KcAAAAAAABAFICAAAAAaZW4WZ0x8FycXbF2oglvbjJbtrnggK01BhuSrgqCyGhAAAAAAD/////AaCGAQAAAAAAFgAUwM681sPTyox13F7GLr5VMw75EOIAAAAAAQEfoIYBAAAAAAAWABTAzrzWw9PKjHXcXsYuvlUzDvkQ4iIGAzDVT9DdQgpuX402JPXzSCyuNQ951fB1O/W+75wtka88GHPF2gpUAACAAAAAgAAAAIAAAAAAAAAAAAAAIgIDAlMkiI5Cmrjj268feAJki5zQHptBhIXF+kwbm1cA4aYYc8XaClQAAIAAAACAAAAAgAEAAAAAAAAAAA==
qrparts PARTS ur 30 $PSBT

# Account -> Sign with QR Code: the camera's viewfinder.
press   select
wait    region 14 46 202 210 ~ "Scanning"              within 10s
repeat  4
repeat  $PARTS_COUNT
nth     PART "$PARTS" $N
camera  qr $PART
run     400ms
break if region 14 80 190 180 ~ "Destination"
end
break if region 14 80 190 180 ~ "Destination"
end
camera  none

# The output.
wait    region 14 80 190 180 ~ "Destination"           within 30s
settle  500ms                                          within 10s
expect  region 14 80 190 180 ~ "0.00060000 BTC"
capture D1 region 30 186 165 70 line 0 nospace
capture D2 region 30 186 165 70 line 1 nospace
capture D3 region 30 186 165 70 line 2 nospace
capture D4 region 30 186 165 70 line 3 nospace
env     DEST $D1$D2$D3$D4
png     passport-qr-output.png
press   down
press   down
press   down
press   select
# The change: its amount, then its address.
wait    region 14 80 190 60 ~ "Change Amount"          within 10s
expect  region 14 80 190 60 ~ "0.00039000 BTC"
press   select
wait    region 14 80 190 180 ~ "Destination"           within 10s
expect  region 14 80 190 180 ~ "0.00039000 BTC"
press   down
press   down
press   down
press   select
# The fee.
wait    region 14 80 190 60 ~ "Network Fee"            within 10s
expect  region 14 80 190 60 ~ "0.00001000 BTC"
press   select
wait    region 14 46 202 210 ~ "Sign transaction"      within 10s
press   select

# The signed PSBT, as the device animates it.
capture SIGNED qr parts                                within 120s
png     passport-qr-signed.png
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays $DEST 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
