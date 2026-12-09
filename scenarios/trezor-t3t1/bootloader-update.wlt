# Trezor Safe 5: update the firmware through the bootloader.
#
# 2.13.0 on its stock bootloader (2.1.16), powered on with a finger on the
# screen: the bootloader stays, on its menu ("BOOTLOADER 2.1.16.0 /
# Firmware version 2.13.0.0 / INSTALL FIRMWARE") with its USB off until
# INSTALL FIRMWARE is tapped, as the Model T's does (docs/wallets/trezor.md,
# *Bootloader mode*). Then `trezor upload` sends the published 2.13.1 image
# as is, piece by piece as the bootloader asks (`FirmwareRequest`); it asks
# on its screen ("UPDATE FIRMWARE", CANCEL / INSTALL), writes it once
# INSTALL is tapped, answers `Success` and restarts into it. The check: the
# device reports 2.13.1 where its bootloader reported 2.13.0.
#
# No font: the bootloader's screens are tapped by position, the result
# checked over USB.

model      trezor-t3t1
image      fw:2.13.0
bootloader auto
seed       1

touch   120 120 down                # held through power-on
run     3s
touch   120 120 up
run     2s
png     bootloader-menu.png
touch   120 210                     # INSTALL FIRMWARE
run     2s
trezor  start
trezor  send   Initialize
trezor  expect Features bootloader_mode=true major_version=2 minor_version=1 fw_major=2 fw_minor=13 fw_patch=0 within 30s
trezor  upload fw:2.13.1
settle  500ms within 60s
png     bootloader-update.png
# A tap as soon as the screen has settled can be lost: with the
# boardloader stand-in leaving the clock at 160 MHz (since 2026-12-10)
# the screen settles about 0.5 s earlier, and a tap 200 ms after that was
# ignored. Wait a second first.
run     1s
touch   180 220                     # INSTALL
trezor  expect Success within 300s
run     15s
png     updated.png
trezor  send   Initialize
trezor  expect Features major_version=2 minor_version=13 patch_version=1 within 60s
