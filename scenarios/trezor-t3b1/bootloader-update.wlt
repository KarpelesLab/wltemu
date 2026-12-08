# Trezor Safe 3 (rev. B): update the firmware through the bootloader.
#
# 2.12.5 on its stock bootloader (2.1.16), powered on with the left button
# held: the bootloader stays, on its menu ("BOOTLOADER 2.1.16.0 / Firmware
# version 2.12.5.0", INSTALL FW on the left button, MENU on the right;
# 2.1.18 has CONNECT on the right instead) with its USB off until INSTALL FW
# is pressed (docs/wallets/trezor.md, *Bootloader mode*). Then `trezor
# upload` sends the published 2.13.1 image as is, piece by piece as the
# bootloader asks (`FirmwareRequest`); it asks on its screen ("UPDATE
# FIRMWARE", X / INSTALL / the fingerprint), writes it once INSTALL, the
# middle choice (both buttons), is taken, answers `Success` and restarts
# into it. 2.13.1 names bootloader 2.1.18 and carries it: on its first
# start it finds 2.1.16 and installs the one it carries before it goes on
# (from the image's code, docs/wallets/trezor.md). The check: the device
# reports 2.13.1 where its bootloader reported 2.12.5.
#
# Seed 2, not 1: that first start can run out of the firmware's 8 KiB
# kernel stack ("INTERNAL ERROR / SO @ 0x0C06AA74") when a SysTick whose
# random-delay handler refills its random pool lands at the deepest point of
# the carried bootloader's signature check. It is the firmware's own code
# and depends on timing alone; with seeds 1 and 7 it hits, with 2 to 6 it
# does not (2026-12-09; docs/wallets/trezor.md, *Firmware that installs its
# own bootloader*).

model      trezor-t3b1
image      fw:2.12.5
bootloader auto
seed       2

hold    left                        # held through power-on
run     3s
release left
run     2s
png     bootloader-menu.png
press   left                        # INSTALL FW
run     2s
trezor  start
trezor  send   Initialize
trezor  expect Features bootloader_mode=true fw_major=2 fw_minor=12 fw_patch=5 within 30s
trezor  upload fw:2.13.1
settle  500ms within 60s
png     bootloader-update.png
hold    left                        # INSTALL, the middle choice: both
hold    right
run     200ms
release left
release right
trezor  expect Success within 300s
run     15s
png     updated.png
trezor  send   Initialize
trezor  expect Features major_version=2 minor_version=13 patch_version=1 within 60s
