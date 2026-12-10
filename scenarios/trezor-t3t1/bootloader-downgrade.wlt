# Trezor Safe 5: downgrade the firmware through bootloader 2.1.9.
#
# 2.8.7 on the bootloader it names, 2.1.9 (not published: `bootloader
# auto` makes it, installed by 2.8.7 over 2.1.16), powered on with a
# finger on the screen; INSTALL FIRMWARE tapped (its USB starts only
# then). `trezor upload` sends the published 2.8.3; after the first piece
# (the headers) 2.1.9 asks on "DOWNGRADE FW / Firmware version 2.8.3 by
# Trezor" (CANCEL / INSTALL), writes it once INSTALL is tapped, answers
# `Success` and restarts into it; 2.8.3 then installs its own 2.1.8 over
# 2.1.9, as on a device (docs/wallets/trezor.md, *Bootloader 2.1.9 and an
# uploaded 2.8.3*).
#
# Timing matters twice: "Waiting for host..." holds still for more than
# half a second while 2.1.9 takes the first piece, so the confirmation is
# awaited as a change of screen; and 2.1.9 lets taps on it pass for about
# 2 s once it is up (a tap 2 s after it was ignored, 4 s after it was
# taken). No font: the screens are tapped by position, the result checked
# over USB.

model      trezor-t3t1
image      fw:2.8.7
bootloader auto
seed       1

touch   120 120 down                # held through power-on
run     3s
touch   120 120 up
run     2s
touch   120 210                     # INSTALL FIRMWARE
run     2s
trezor  start
trezor  send   Initialize
trezor  expect Features bootloader_mode=true major_version=2 minor_version=1 patch_version=9 fw_major=2 fw_minor=8 fw_patch=7 within 30s
mark    screen
trezor  upload fw:2.8.3
wait    screen changed within 60s
settle  500ms within 60s
png     downgrade.png
run     4s
touch   180 220                     # INSTALL
trezor  expect Success within 300s
run     15s
png     downgraded.png
trezor  send   Initialize
trezor  expect Features major_version=2 minor_version=8 patch_version=3 within 60s
