# BitBox02: the microSD card, driven over USB by the scenario's own BitBox
# host (no BitBoxApp): the card detected and mounted, a backup of "abandon
# x11 about" put on the card as the device writes one, listed by the device
# (which checks its checksum and that its directory is the seed's id), and
# restored on the device: the device password typed twice, stretched with
# the ATECC608's KDF (rsemu 0.0.29, rsemu#194), and the restored seed's
# fingerprint checked against the backup's words (outscript).
#
# The released firmware direct-booted on rsemu's `bitbox02` board, the unit
# factory-installed, the microSD socket on SDHC0 with its detect switch on
# PA01 (docs/wallets/bitbox02.md). Taps are 200 ms down and 800 ms apart.
# About 40 s of virtual time.

model   bitbox02
image   fw:9.29.0
keytime 200ms 800ms
env     WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

# -- first start, then the host pairs ------------------------------------------
run     2s
touch   64 60                                       # the side the right way up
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

# -- the socket: empty, then a blank card --------------------------------------
bitbox send check_sdcard
bitbox expect check_sdcard within 10s               # inserted=false (proto3 leaves it out)
card insert blank                                   # FAT32, 32 MiB
run     500ms
bitbox send check_sdcard
bitbox expect check_sdcard inserted=true within 10s
bitbox send list_backups
bitbox expect list_backups within 10s               # mounted, no backups

# -- a backup on the card, as the device writes one ------------------------------
bitbox backup-put "Emu backup" 1700000000 $WORDS     # bitbox02/<id>/backup_Tue_2023-11-14T22-13-20Z_{0,1,2}.bin
card save card.img
bitbox send list_backups
bitbox expect list_backups info.id=$BITBOX_BACKUP_ID info.timestamp=1700000000 "info.name=Emu backup" within 10s

# -- restore it on the device ------------------------------------------------------
bitbox send restore_backup id=$BITBOX_BACKUP_ID timestamp=1700000000 timezone_offset=0
run     2s
png     restore-backup.png                          # "Restore backup?"
touch   122 4
run     2s
png     backup-name.png                             # "Name: Emu backup"
touch   122 4
run     2s
png     set-password.png                            # the password keyboard

# The device password, typed twice; each entry confirmed by holding both
# sliders until the arrows meet (as restore.wlt).
bitbox type wltemu
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     1s
bitbox type wltemu
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
# The password stretched with the ATECC608's KDF (rsemu 0.0.29): restored.
run     500ms
bitbox expect success within 120s
bitbox send device_info
bitbox expect device_info initialized=true within 5s
bitbox send fingerprint
bitbox expect fingerprint within 10s
btc     fingerprint "$WORDS" $BITBOX_FINGERPRINT
