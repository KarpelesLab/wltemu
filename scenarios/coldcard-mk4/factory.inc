# Coldcard Mk4/Mk5, stock v5.6.3: a factory-fresh unit, from power-on to
# the Virgin System menu ("Choose PIN Code"). Included by the four
# scenarios beside it.
#
# DRAFT. On rsemu 0.0.27 the boot stops at the PSRAM on the second boot
# (rsemu#154). With that and the SysTick reference (rsemu#163) fixed in a
# local copy of rsemu, the steps up to the NFC one were run on 2026-12-06
# (v5.4.5 image, Mk4 board): "Selftest / All on?", "All off?", the PSRAM
# test's progress bar, then the NFC step's tap-a-phone animation, where it
# waits. The rest is written
# from coldcard-emu BOOT-SEQUENCE.md §7 (the self-test's order, measured on
# its emulator) and the menu map (hw-reference
# menu-map-mk4-mk5-q1-v5.6.2.md, B0/B1), and has not been run.
#
# Timing: first boot (SE provisioning) ~4 s, the replug wltemu gives it,
# second boot ~4 s, the firmware's splash, then the self-test. Virtual
# time; the host runs about five times slower.
#
# The unit is in factory mode (blank bag number, RDP 0;
# coldcard-emu FIRMWARE-STARTUP.md §2), so it runs the factory self-test
# before anything else, and lands on the Factory Menu once it passes.

wait    screen ~ "Selftest"                within 30s
# test_oled: every pixel on, then every pixel off.
expect  screen ~ "All on"
press   ok
wait    screen ~ "All off"                 within 5s
press   ok
# test_psram: written and read back at 17 positions; about a minute.
wait    screen ~ "PSRAM"                   within 10s
wait    screen !~ "PSRAM"                  within 180s
png     factory-after-psram.png
# test_nfc: the NFC share screen waits for a phone's tap, and nothing else
# dismisses it. TODO: wltemu has no step for rsemu's ST25DV reader door
# yet (docs/wallets/coldcard.md, NFC_ED); until it does the run stops here.
fail    "the NFC self-test needs an RF tap step"
# test_numpad: the keys in the order the screen asks, x before 0.
type    123456789
press   x
press   0
press   ok
# test_secure_element: the genuine light, green then red.
wait    screen ~ "Green"                   within 30s
press   ok
wait    screen ~ "Red"                     within 10s
press   ok
# test_microsd: a card in the slot, read and written.
card    insert blank
# The Factory Menu (B0): Version, DFU Upgrade, Ship W/O Bag, Debug
# Functions, Perform Selftest (Bag Me Now is not offered on a Mk4/Mk5).
wait    screen ~ "Ship W/O Bag"            within 120s
press   8
press   8
press   ok
wait    screen changed                     within 30s
png     factory-shipped.png
# A blank, unfactoried unit: the terms, then the Virgin System menu (B1).
wait    screen ~ "Terms"                   within 60s
press   ok
wait    screen ~ "Choose PIN Code"         within 60s
