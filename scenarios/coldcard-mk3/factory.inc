# A Mk3 from the reflow oven to a shipped unit: what Coinkite's factory does,
# done the same way (docs/wallets/coldcard.md, "Leaving the factory").
#
# The first boot self-provisions SE1 and asks for a replug, which wltemu
# gives (Coldcard::replug_if_asked). The unit then runs in factory mode
# (bag number blank, RDP < 2) and starts its self-test, which this answers as
# the bench operator does: the display, the microSD slot (card out, card in),
# the twelve keys in the order the test asks for them, and the genuine
# light. The light is SE1's GPIO, not modelled; the operator's "yes" is
# taken on trust here, as it is on the bench.
#
# Then the jig bags the unit over USB: one `bagi` report (ckcc protocol,
# hw-reference usb-ckcc-protocol.md §3.1; flag byte 0x80|len, then "bagi"
# and the number). The firmware has the bootloader write the bag number and
# lock the part to RDP level 2, shows the number, and waits to be unplugged.
# `power cycle` is that unplug; the next boot is a shipped unit's: the
# terms of sale.
#
# The bag number is ours, C0123456: v3.0.6 takes only "C0" and six more
# characters (from the image's code: usb.py handle_bag_number), and every
# later release takes it too.

card    insert blank
# Each question takes its OK only once it is listening: the first OK on
# "All on?" is not taken, and how soon the next one is depends on the key
# timing. So OK is pressed again after 2.5 s if the screen did not move.
wait    screen ~ "All on?"                      within 40s
repeat  4
  press ok
  repeat 25
    run 100ms
    break if not screen ~ "All on?"
  end
  break if not screen ~ "All on?"
end
wait    screen ~ "All off?"                     within 5s
repeat  4
  press ok
  repeat 25
    run 100ms
    break if not screen ~ "All off?"
  end
  break if not screen ~ "All off?"
end
# The card test: it asks for the card out, then in, tests it, and asks for
# it out once more.
wait    screen ~ "Remove"                       within 15s
repeat  4
  card    eject
  settle  1s within 30s
  break if not screen ~ "Insert"
  card    insert blank
  wait    screen ~ "Remove"                     within 30s
end
# The numpad test asks for each key by name: 1-9, x, 0, OK.
wait    screen ~ "Numpad"                       within 30s
type    123456789
press   x
press   0
press   ok
# The light questions, each answered yes: "Red ON?", "Green ON?", and on
# 3.2.1 and later "<-- Green ON?" and "Green off?". An OK that comes before
# the question listens is pressed again.
wait    screen ~ "Red ON?"                      within 30s
repeat  12
  settle  500ms within 10s
  break if region 0 0 122 64 ~ "Selftest complete"
  mark
  press   ok
  repeat  25
    run   100ms
    break if screen changed
  end
end
wait    region 0 0 122 64 ~ "Selftest complete"  within 30s
press   ok
# The Factory Menu. The jig's bag number, over USB.
wait    region 0 0 122 64 ~ "DFU Upgrade"       within 30s
usb     send 8c626167694330313233343536000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000000
usb     expect 8c61736369 within 20s             # "asci", then the number
wait    screen ~ "C0123456"                   within 20s
run     1s
power   cycle
wait    region 0 1 122 13 ~ "By using this"     within 30s
