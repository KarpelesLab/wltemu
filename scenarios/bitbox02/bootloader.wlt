# BitBox02: a real boot. The published bootloader 1.0.1 (Bitcoin-only) at
# 0x0 checks the published firmware-btc 4.1.0 (the release of its day) as a
# device does on every power-up: the signing keys against its root keys,
# the firmware's hash against the signing keys' signatures, and only then
# starts it. No direct boot: the signed header is where the bootloader's
# own USB upgrade would have put it, its boot data (docs/wallets/bitbox02.md,
# "Boot").
#
# The two files are not in the catalog's listing (GitHub lists the newest
# 100 releases, and gives no digest for 2019 assets): fetch them into the
# gitignored fw/ and check their SHA-256 (scenarios/bitbox02/README.md).
# About 3 s of virtual time.

model      bitbox02
image      ../../fw/bitbox02/firmware-btc.v4.1.0.signed.bin
bootloader ../../fw/bitbox02/bootloader_1.0.1_btconly.bin
keytime    200ms 800ms

# The bootloader verifies (two P-256 signatures each, on the PUKCC) and
# jumps; the firmware's first screen follows. 4.1.0 predates the info op
# (`i`, 7.0), so the screens are what is checked.
wait    screen == d95157fd96014135 within 5s        # the firmware's "Tap this side"
png     orientation.png
touch   64 60                                       # the lower one: upright
wait    screen == 5e6ca779543e0635 within 3s        # "See the BitBox App"
png     see-the-app.png
