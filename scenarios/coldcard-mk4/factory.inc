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
# Then the unit leaves factory mode: the jig bags it over USB, one `bagi`
# report, as on the Mk3 (hw-reference usb-ckcc-protocol.md §3.1). (The
# firmware refuses to bag a unit that has not passed: its answer is
# "err_Assertion usb.py:...". Until rsemu 0.0.28 fixed the L4+ SDMMC's SCR
# read, rsemu#177, the microSD step failed and the unit left by "Ship W/O
# Bag".) `power cycle` is the unplug, and the next boot is a shipped unit's:
# the terms of sale.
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
# The rest comes in a different order by release (5.1.x and 5.2.x test
# the microSD slot before the keys), so each step is answered as it comes:
# - "Numpad Test": the twelve keys in the order the test asks for them;
# - the light questions, each answered yes: on the Mk4 "Red ON? -->",
#   "Green ON? -->", "<-- Green ON?", "<-- Green off?", "USB light is on?";
#   the Mk5 words them by where its lights are ("^^-- Red?", ...). Only
#   these get an OK: a key pressed while the microSD step waits for the
#   card aborts it ("MicroSD test aborted", ux_poll_key in the image's
#   code);
# - the microSD slot: card out ("Remove"), in ("Insert"), tested, out again.
repeat  40
  settle  500ms within 15s
  break if region 0 0 122 64 ~ "Selftest complete"
  break if region 0 0 122 64 ~ "Test failed"
  break if screen ~ "Yikes"
  repeat  1
    break if not screen ~ "Numpad"
    type    123456789
    press   x
    press   0
    press   ok
    wait    screen !~ "Numpad"                  within 30s
  end
  repeat  1
    break if not screen ~ "Remove"
    card    eject
    settle  1s within 30s
  end
  repeat  1
    break if not screen ~ "Insert"
    card    insert blank
    repeat  60
      run   500ms
      break if screen ~ "Remove"
      break if region 0 0 122 64 ~ "Test failed"
      break if screen ~ "Yikes"
    end
  end
  repeat  1
    break if not screen ~ "Red"
    mark
    press   ok
    repeat  25
      run   100ms
      break if screen changed
    end
  end
  repeat  1
    break if not screen ~ "Green"
    mark
    press   ok
    repeat  25
      run   100ms
      break if screen changed
    end
  end
  repeat  1
    break if not screen ~ "light"
    mark
    press   ok
    repeat  25
      run   100ms
      break if screen changed
    end
  end
end
# The self-test passed: the Factory Menu ("Bag Me Now", the version, "DFU
# Upgrade", "Ship W/O Bag", ...; read as bands, the lines touch), and the
# jig's bag number over USB.
wait    region 0 0 122 64 ~ "Selftest complete"  within 30s
png     factory-selftest.png
press   ok
wait    screen ~ "DFU Up"                       within 30s
usb     send 8e626167693132333435363738393000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
usb     expect 8e61736369 within 20s             # "asci", then the number
wait    screen ~ "1234567890"                   within 20s
run     1s
power   cycle
wait    region 0 1 122 13 ~ "By using this"     within 60s
