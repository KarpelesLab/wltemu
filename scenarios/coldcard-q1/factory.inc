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
#    bootloader answers at 0x64). The firmware programs it at boot through
#    that bootloader and starts it (docs/wallets/coldcard.md, "The Q's
#    GPU"); the test then asks it for its version and has it draw its test
#    pattern: "GPU Test okay?", ENTER.
#  * "NFC light green?" (not modelled; the operator's word), ENTER; then
#    "Tap phone to reader", a phone's read of the tag (`nfc tap`).
#  * "Keyboard Test. Press:" and a key, several in turn, in an order that
#    changes from run to run. A key other than the one asked is ignored, so
#    the operator's side is a sweep over every key until the test is done
#    (`press` takes no variable, so the asked key cannot be read and typed),
#    each key followed by 300 ms (pressed back to back, the QR key was not
#    taken). CANCEL is left out of the sweep.
#  * the lights ("^^-- Red?", "<-- SD A is ON?" ...; the operator's word),
#    ENTER to each; the USB light.
#  * "MicroSD Card A: Remove", in, out, as on the Mk4; then "MicroSD Card
#    B: Insert", and slot B the same way (`card slot 1 ...`: the second
#    socket, which the SD mux puts on SDMMC1). "PASS / Selftest complete".
#
# So the unit is bagged as at the factory: "Bag Me Now" on the Factory
# Menu, the bag's barcode held up to the scanner (`qr 1234567890`), "Put
# into bag and seal now.", and the unplug and POWER press (`power cycle`).
# The next boot is a shipped unit's: the terms of sale, then the bag number
# (pin.inc).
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
wait    region 0 16 310 224 ~ "GPU Test okay"        within 30s
settle  1s within 10s
png     factory-gpu.png
press   enter
wait    region 0 16 310 224 ~ "NFC light green"      within 30s
run     1s
press   enter
run     3s
nfc     tap "NFC is working"
wait    region 0 16 310 224 ~ "Keyboard Test"        within 30s
repeat  6
  press   1
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   2
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   3
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   4
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   5
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   6
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   7
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   8
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   9
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   0
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   q
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   w
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   e
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   r
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   t
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   y
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   u
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   i
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   o
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   p
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   a
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   s
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   d
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   f
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   g
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   h
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   j
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   k
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   l
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   '
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   z
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   x
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   c
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   v
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   b
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   n
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   m
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   ,
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   .
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   /
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   space
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   nfc
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   tab
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   qr
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   left
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   up
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   down
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   right
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   enter
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   lamp
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   shift
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   symbol
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
  press   delete
  run     300ms
  break if region 0 16 310 224 !~ "Keyboard Test"
end
wait    region 0 16 310 224 !~ "Keyboard Test"       within 5s
# The lights ("^^-- Red?", "<-- SD A is ON?" and the rest, the operator's
# word), ENTER to each, up to the microSD test. (Not `settle` on this
# stretch: on the Factory Menu the GPU blinks the cursor, so the screen
# never stays still.)
power   usb on
repeat  12
  run     1500ms
  break if region 0 16 310 224 ~ "Remove"
  png     factory-light-$N.png
  press   enter
  wait    screen changed                             within 30s
end
# The microSD test, slot A: the card out, in (tested), out, as on the Mk4.
wait    region 0 16 310 224 ~ "Remove"               within 15s
repeat  4
  card    eject
  run     1500ms
  break if region 0 16 310 224 !~ "Insert"
  card    insert blank
  repeat  60
    run   500ms
    break if region 0 16 310 224 ~ "Remove"
    break if region 0 16 310 224 ~ "Test failed"
  end
  break if region 0 16 310 224 ~ "Test failed"
end
# Slot B, behind the SD mux: "MicroSD Card B: Insert", the card in
# (tested), out, in, out, as slot A.
wait    region 0 16 310 224 ~ "Card B"               within 15s
repeat  4
  card    slot 1 insert blank
  repeat  60
    run   500ms
    break if region 0 16 310 224 ~ "Remove"
    break if region 0 16 310 224 ~ "Test failed"
  end
  break if region 0 16 310 224 ~ "Test failed"
  card    slot 1 eject
  run     1500ms
  break if region 0 16 310 224 !~ "Insert"
end
# "PASS / Selftest complete", ENTER, and the Factory Menu with "Bag Me
# Now" first: the Q scans the number off a new bag with its QR scanner
# ("Scan barcode on new bag."), shows it ("Put into bag and seal now."),
# and the unit is bagged.
# (Its large type is not in the font: read as "not slot B any more".)
wait    region 0 16 310 224 !~ "Card B"              within 30s
run     1s
png     factory-selftest.png
press   enter
wait    region 0 16 310 224 ~ "Bag Me Now"           within 30s
run     500ms
press   enter
wait    region 0 16 310 224 ~ "Scan barcode"         within 20s
qr      1234567890
wait    region 0 16 310 224 ~ "seal now"             within 20s
png     factory-bagged.png
run     1s
power   cycle
wait    region 0 16 310 22 ~ "By using this"         within 60s
