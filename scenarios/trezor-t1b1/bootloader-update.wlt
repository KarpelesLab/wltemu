# Trezor Model One: update the firmware through the bootloader.
#
# 1.14.2, which carries bootloader 1.12.1, powered on with both buttons
# held: the bootloader stays, with its USB up at once (`1209:53c0`). Then
# `trezor upload` sends the published 1.14.3 image as is: `FirmwareErase`
# with its length, which the bootloader asks about on its screen ("Install
# new firmware? Never do this without your recovery card!", Abort /
# Continue); once Continue is pressed it erases, answers `Success`, and
# takes the whole image in one `FirmwareUpload` (where the Model T asks for
# it piece by piece). It answers `Success` again once it is written, and
# starts it. The check: the device reports 1.14.3 where its bootloader
# reported 1.14.2.

model   trezor-t1b1
image   fw:1.14.2
seed    1

hold    left                        # both held through power-on
hold    right
run     3s
release left
release right
run     2s
png     bootloader.png
trezor  start
trezor  send   Initialize
trezor  expect Features bootloader_mode=true major_version=1 fw_major=1 fw_minor=14 fw_patch=2 within 30s
trezor  upload fw:1.14.3
run     2s
png     bootloader-install.png
press   right                       # Continue
trezor  expect Success within 120s
run     15s
png     updated.png
trezor  send   Initialize
trezor  expect Features major_version=1 minor_version=14 patch_version=3 within 60s
