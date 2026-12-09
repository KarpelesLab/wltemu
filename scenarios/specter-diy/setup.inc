# Specter DIY: from an empty board to the main menu with USB switched on,
# shared by the scenarios that need a set-up device (`include setup.inc`).
#
# The first boot (boot.wlt), then a PIN on the scrambled keypad, read off
# the screen digit by digit (tap-match with a learned digit font:
# docs/wallets/specter.md, "Driving the UI"), confirmed on a keypad
# scrambled again. The first boot's flash phase is the slow part, so this
# takes it once and forks from a snapshot: first a confirmation that does
# not match, then the real one. Then USB is switched on (Device settings,
# Communication; the setting is kept on the QSPI NOR's file system and
# takes effect after the reboot the device offers, its software reset)
# and the PIN entered again. Ends at the main menu with no key loaded,
# `checkpoint usb-on` (a prefix cache resumes there).

model   specter-diy
image   fw:1.10.5
font    specter-diy.glyphs

include boot.wlt
snapshot choose-pin

# A tap is held 200 ms and the next comes 800 ms later: the firmware
# redraws the anti-phishing words after each one and misses a finger that
# comes and goes while it does (as a fast typist would on the device).
keytime 200ms 800ms
env     PIN 1234

# -- a confirmation that does not match ---------------------------------------
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
png     pin-chosen.png
touch   240 735                                   # Next
settle  500ms within 20s
png     confirm-pin.png
repeat 4
  char D 4321 $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735
settle  1s within 20s
expect  screen == 86425cf02044bf6e                # "PIN codes are different!"
png     pin-mismatch.png

# -- the real one, from the same first boot -----------------------------------
restore choose-pin
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735
settle  500ms within 20s
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735
# "Processing... Setting up PIN code...": the dialog's top strip, until it
# goes (about 8 s virtual on rsemu 0.0.30: internal flash writes).
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s
wait    region 45 205 390 20 != 48a9f13a9ede839c within 300s
settle  2s within 60s
expect  screen == 35c077c1a7acccc2                # "What do you want to do?"
png     menu.png

# -- USB on: Device settings, Communication, USB communication -----------------
# The firmware leaves USB off until this is switched on, and the setting
# (kept on /qspi) takes effect after the reboot the device then offers.
touch   240 524                                   # Device settings
settle  1s within 30s
touch   240 157                                   # Communication
settle  1s within 30s
touch   240 157                                   # USB communication
settle  1s within 30s
png     usb-setting.png
touch   237 204                                   # OFF -> ON
settle  500ms within 30s
touch   355 734                                   # Confirm
settle  1s within 60s                             # "Settings updated!"
touch   240 734                                   # Close
settle  1s within 60s
png     reboot-required.png
touch   355 734                                   # "Reboot now?" Confirm
# The reboot (NVIC_SystemReset): the bootloader, then the main firmware's
# "Enter your PIN code" on a keypad scrambled anew.
wait    screen != eb5a2957ee189a26 within 120s     # off "Reboot required!"
settle  2s within 120s
png     enter-pin.png
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735                                   # Next
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s   # "Verifying PIN code..."
wait    region 45 205 390 20 != 48a9f13a9ede839c within 300s
settle  2s within 60s
expect  screen == 35c077c1a7acccc2                # the menu again, no key yet
checkpoint usb-on
