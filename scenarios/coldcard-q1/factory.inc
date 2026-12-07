# A Coldcard Q from the reflow oven to a shipped unit, as for the Mk3 and
# Mk4 (scenarios/coldcard-mk4/factory.inc), with the Q's own self-test.
#
# The first boot provisions SE2 and SE1 and powers off where the Mk4 asks
# for a replug; wltemu's replug stands for the press of POWER. The unit then
# runs in factory mode and starts its self-test, answered as the bench
# operator does:
#
#  * "Battery Test: Connect 3.3v reference cells. Remove USB plug.": the
#    board's cells are at 3.3 V on VIN_SENSE; `power usb off` pulls the
#    plug (NOT_BATTERY low), and the test reads VIN_SENSE and goes on.
#  * "All pixels are RED?", GREEN?, BLUE?: ENTER to each.
#  * the GPU co-processor: a part fresh from ST is blank (its ROM I2C
#    bootloader answers at 0x64, nothing at 0x65), so the test fails,
#    "Test failed: selftest.py:60". The firmware installs the GPU's own
#    firmware only when asked (Advanced/Tools -> I Am Developer. -> Reflash
#    GPU, gpu.wlt); whether Coinkite's line programs the C011 before the
#    self-test is not in the clean-room material (docs/wallets/coldcard.md,
#    open questions).
#
# A unit that failed cannot be bagged ("Cannot Bag / Not tested yet"), so it
# leaves the factory by "Ship W/O Bag": "Are you SURE ?!?", ENTER, "No Bag.
# DONE", and the unplug and POWER press (`power usb on`, `power cycle`).
# The next boot is a shipped unit's: the terms of sale.
#
# The Q's screens are read with `coldcard-q1.glyphs` in 22-pixel bands below
# the status bar: `region 0 Y 310 22` with Y = 16 + 22 k (the scroll bar is
# right of x = 310).

card    insert blank
wait    region 0 16 310 224 ~ "Battery Test"         within 60s
png     factory-battery.png
power   usb off
# The three colours, one screen each (a whole panel of the colour, the
# question in black boxes, which the font does not read).
wait    region 0 16 310 224 !~ "Battery Test"        within 20s
settle  1s within 10s
png     factory-red.png
press   enter
wait    screen changed                               within 10s
settle  1s within 10s
png     factory-green.png
press   enter
wait    screen changed                               within 10s
settle  1s within 10s
png     factory-blue.png
press   enter
wait    region 0 16 310 224 ~ "Test failed"          within 30s
settle  1s within 10s
expect  region 0 16 310 224 ~ "selftest.py:60"
png     factory-selftest.png
power   usb on
press   enter
wait    region 0 16 310 224 ~ "Ship W/O Bag"         within 30s
run     500ms
press   down
press   down
press   down
run     500ms
press   enter
wait    region 0 16 310 22 ~ "Are you SURE"          within 20s
run     500ms
press   enter
wait    region 0 16 310 224 ~ "No Bag. DONE"         within 20s
run     1s
power   cycle
wait    region 0 16 310 22 ~ "By using this"         within 60s
