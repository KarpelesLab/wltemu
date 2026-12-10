# Foundation Passport Founder's Edition, v2.4.0: sign a PSBT over one QR
# code with the restored "abandon x11 about" (`abandon.inc`): the whole
# PSBT as a single `crypto-psbt` UR (757 characters, a version 18 code,
# 89 x 89 modules), held up to the camera close enough to fill its view,
# as a person holds a dense code; then the review, as `sign-qr.wlt`, and
# the signed PSBT read off the screen as the device animates it and
# checked independently (wltemu's btc steps, outscript).
#
# `camera qr-close` draws the code and its quiet zone across the field's
# height (four pixels a module). Held at `camera qr`'s distance (81 % of
# the height) its modules land on the OVM7690's 396 x 330 frame as 2.75
# pixels, unevenly (rsemu's nearest-neighbour scaling, rsemu#245), and the
# device reads nothing; filling the view, 3.4 pixels, it reads it at once.
# The board crops the scene to the scaler's input window meanwhile
# (STOP-GAP, docs/wallets/passport.md, *Signing over QR*).
#
#   wltemu script scenarios/passport/sign-qr-single.wlt --out DIR [--prefix-state DIR]

include abandon.inc

env     PSBT cHNidP8BAHECAAAAAT7lkRHJCb3ITrYM+ARjkBicJf2ZlFvwAz9ESeRQRPcvAAAAAAD9////AmDqAAAAAAAAFgAUdR526BmRltRUlBxF0bOjI/FDO9ZYmAAAAAAAABYAFD40mF3Kb93J+zaZQOTH2OKHP1KcAAAAAAABAFICAAAAAaZW4WZ0x8FycXbF2oglvbjJbtrnggK01BhuSrgqCyGhAAAAAAD/////AaCGAQAAAAAAFgAUwM681sPTyox13F7GLr5VMw75EOIAAAAAAQEfoIYBAAAAAAAWABTAzrzWw9PKjHXcXsYuvlUzDvkQ4iIGAzDVT9DdQgpuX402JPXzSCyuNQ951fB1O/W+75wtka88GHPF2gpUAACAAAAAgAAAAIAAAAAAAAAAAAAAIgIDAlMkiI5Cmrjj268feAJki5zQHptBhIXF+kwbm1cA4aYYc8XaClQAAIAAAACAAAAAgAEAAAAAAAAAAA==
qrparts PARTS ur 5000 $PSBT

# Account -> Sign with QR Code: the camera's viewfinder.
press   select
wait    region 14 46 202 210 ~ "Scanning"              within 10s
camera  qr-close $PARTS
wait    region 14 80 190 180 ~ "Destination"           within 30s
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
png     passport-qr1-output.png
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
png     passport-qr1-signed.png
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays $DEST 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
