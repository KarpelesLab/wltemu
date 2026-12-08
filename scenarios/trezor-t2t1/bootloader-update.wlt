# Trezor Model T: update the firmware through the bootloader, as a host
# does it.
#
# 2.13.0 on its stock bootloader (2.1.16) is asked to `RebootToBootloader`,
# which is confirmed on its screen (RESTART). The bootloader comes up on
# its menu ("BOOTLOADER 2.1.16.0 / Firmware version 2.13.0.0 / INSTALL
# FIRMWARE") with its USB off: it starts USB only once INSTALL FIRMWARE is
# tapped (from the image's code, docs/wallets/trezor.md, *Bootloader
# mode*), as on the device. Then `trezor upload` sends 2.13.1, the
# published image as is: `FirmwareErase` with its length, and every
# `FirmwareRequest` the bootloader makes answered with those bytes. The
# bootloader checks the image and asks on its screen ("UPDATE FIRMWARE",
# CANCEL / INSTALL); once INSTALL is tapped it writes it, answers `Success`
# and restarts into it. The check: the device now reports 2.13.1, and its
# bootloader reported 2.13.0 before.
#
# No font: the bootloader's screens are drawn in faces the Model T font was
# not learned from, so this scenario taps by position and checks over USB.

model      trezor-t2t1
image      fw:2.13.0
bootloader auto
seed       1

wait    screen lit  within 20s
run     5s
trezor  start
trezor  send   Initialize
trezor  expect Features major_version=2 minor_version=13 patch_version=0 within 30s
trezor  send   RebootToBootloader
settle  500ms within 30s        # its ButtonRequest is answered by the session
png     reboot-confirm.png
touch   172 212                 # RESTART
trezor  expect Success within 30s
# The bootloader's menu, then INSTALL FIRMWARE ("Waiting for host...").
run     4s
png     bootloader-menu.png
touch   120 210                 # INSTALL FIRMWARE
run     2s
png     bootloader-waiting.png
trezor  send   Initialize
trezor  expect Features bootloader_mode=true major_version=2 minor_version=1 fw_major=2 fw_minor=13 fw_patch=0 within 30s
trezor  upload fw:2.13.1
# The bootloader asks before it writes a new firmware.
settle  500ms within 60s
png     bootloader-update.png
touch   172 210                 # INSTALL
trezor  expect Success within 300s
# It restarts into the new firmware.
run     20s
png     updated.png
trezor  send   Initialize
trezor  expect Features major_version=2 minor_version=13 patch_version=1 within 60s
