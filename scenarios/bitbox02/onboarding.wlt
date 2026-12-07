# BitBox02 (the ATECC608A, model bitbox02): create a wallet as the BitBoxApp's
# set-up does (`SetPassword` with host entropy, the device password typed
# twice on the device, then `CreateBackup` onto a microSD card), and check
# the backup independently: the card's backup read back by the host
# (checksum, the directory's id, the canonical encoding), its seed turned
# into BIP-39 words, and those words' master key fingerprint the one the
# device reports (wltemu's `btc` steps, outscript).

model   bitbox02
image   fw:9.29.0
keytime 200ms 800ms

run     2s
touch   64 60                                       # orientation: upright
run     1s
bitbox start
bitbox info
bitbox expect info version=v9.29.0 initialized=false within 2s
bitbox reset
bitbox expect reset within 2s
bitbox pair
run     2s
touch   122 4                                       # confirm the pairing code
bitbox expect paired confirmed=true within 10s
card insert blank

# -- a seed from the device's and the host's entropy, under a password -----------
bitbox send set_password entropy=hex:000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f
run     2s
png     set-password.png
bitbox type wltemu
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     1s
run     500ms                                       # a pause before the second entry (rsemu#207)
bitbox type wltemu
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
bitbox expect success within 120s

# -- the backup onto the card ----------------------------------------------------
bitbox send create_backup timestamp=1700000000 timezone_offset=0
run     2s
png     is-today.png                                # "Is today? / Tue 2023-11-14"
touch   122 4
run     2s
png     create-backup.png                           # "Create backup?", by the gesture
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     2s
png     backup-done.png
bitbox expect success within 60s
card save card.img
bitbox backup-read
bitbox send fingerprint
bitbox expect fingerprint within 10s
btc     fingerprint "$BITBOX_BACKUP_WORDS" $BITBOX_FINGERPRINT
bitbox send device_info
bitbox expect device_info initialized=true within 5s
