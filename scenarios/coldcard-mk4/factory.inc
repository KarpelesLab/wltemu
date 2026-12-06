# A Mk4/Mk5 from the reflow oven to a shipped unit: what Coinkite's factory
# does, done the same way (docs/wallets/coldcard.md), as for the Mk3
# (scenarios/coldcard-mk3/factory.inc).
#
# The first boot provisions SE2 and SE1 and asks for a replug, which wltemu
# gives. The unit then runs in factory mode (bag number blank, RDP < 2) and
# starts its self-test, answered as the bench operator does: the display,
# the PSRAM test (by itself), an NFC phone tap (`nfc tap`: the test waits
# for a reader to find "NFC is working: <uid>" on the tag, and nothing else
# dismisses it), the twelve keys in the order the test asks for them, the
# genuine light and the USB light (SE1's GPIO and USB_ACTIVE, not modelled:
# the operator's "yes" is taken on trust, as on the bench), then the
# microSD slot (card out, card in, tested, out again).
#
# Then the unit leaves factory mode. A unit that passed is bagged over USB
# by the jig, one `bagi` report, as on the Mk3 (hw-reference
# usb-ckcc-protocol.md §3.1). The firmware refuses to bag a unit that has
# not passed (its answer is "err_Assertion usb.py:..."), and today the
# microSD test does not pass: rsemu's L4+ SDMMC hands the SCR over before
# the HAL reads it, so the card never goes to 4 bits and the test fails
# (rsemu#177). Such a unit takes the Factory Menu's "Ship W/O Bag" instead,
# which a factory operator can choose too: a blank bag number, the part
# locked all the same. Either way `power cycle` is the unplug, and the next
# boot is a shipped unit's: the terms of sale.
#
# Text is read with the font's `pitch 13` (docs/automation.md): story lines
# touch.

card    insert blank
wait    screen ~ "All on?"                      within 60s
press   ok
wait    screen ~ "All off?"                     within 5s
press   ok
# The PSRAM test runs by itself, then the NFC share animation (a phone and
# the NFC logo) waits for a reader.
wait    screen !~ "All off?"                    within 10s
run     5s
nfc     tap "NFC is working"
wait    screen ~ "Numpad"                       within 30s
type    123456789
press   x
press   0
press   ok
# The light questions, each answered yes: on the Mk4 "Red ON? -->",
# "Green ON? -->", "<-- Green ON?", "<-- Green off?", "USB light is on?";
# the Mk5 words them by where its lights are ("^^-- Red?", ...). Answered
# until the microSD step asks for the card.
wait    screen ~ "Red"                          within 30s
repeat  10
  settle  500ms within 10s
  break if screen ~ "Remove"
  press   ok
  wait    screen changed                        within 30s
end
# The card test: it asks for the card out, then in, tests it, and asks for
# it out once more (or fails).
wait    screen ~ "Remove"                       within 15s
repeat  4
  card    eject
  settle  1s within 30s
  break if not screen ~ "Insert"
  card    insert blank
  repeat  60
    run   500ms
    break if screen ~ "Remove"
    break if region 0 0 122 64 ~ "Test failed"
  end
  break if region 0 0 122 64 ~ "Test failed"
end
# Passed: the Factory Menu, and the jig's bag number over USB.
repeat  1
  break if not region 0 0 122 64 ~ "Selftest complete"
  press   ok
  wait    region 0 0 122 64 ~ "DFU Upgrade"     within 30s
  usb     send 8e626167693132333435363738393000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
  usb     expect 8e61736369 within 20s           # "asci", then the number
  wait    screen ~ "1234567890"                 within 20s
  run     1s
end
# Failed (the microSD step, rsemu#177): the Factory Menu's Ship W/O Bag,
# the fourth item, and its "Are you SURE" story.
repeat  1
  break if not region 0 0 122 64 ~ "Test failed"
  settle  500ms within 10s
  png     factory-selftest.png
  press   ok
  wait    region 0 0 122 64 ~ "Ship W"          within 20s
  settle  500ms within 10s
  press   8
  press   8
  press   8
  press   ok
  wait    region 0 0 122 64 ~ "Not recommended" within 20s
  settle  500ms within 10s
  press   ok
  wait    screen ~ "No Bag. DONE"               within 20s
end
power   cycle
wait    region 0 1 122 13 ~ "By using this"     within 60s
