# BitBox02: the bootloader refuses what it cannot verify. Bootloader 1.0.1
# (2019) with today's firmware 9.29.0, its signed header in the boot data
# as for bootloader.wlt: the signatures do not verify under 1.0.1 (later
# bootloaders hash a sighash version and the product id with the firmware,
# BitBox02 firmware `src/bootloader/bootloader.c` `_firmware_hash`; 1.0.1
# hashes the version and the firmware alone), so it stays in its own USB
# upgrade mode: "BitBox02 / Bitcoin only edition / BOOTLOADER", enumerated
# as 03eb:2403, and the application never runs.
#
# Bootloader 1.0.1 as for bootloader.wlt (fw/, README). About 4 s.

model      bitbox02
image      fw:9.29.0
bootloader ../../fw/bitbox02/bootloader_1.0.1_btconly.bin
keytime    200ms 800ms

run     4s
expect  screen == df2d9349cea919b5                  # the bootloader's own screen
png     bootloader.png
