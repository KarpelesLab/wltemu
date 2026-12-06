# A shipped Mk4/Mk5's first use, after factory.inc: accept the terms, see
# the bag number (or "NOT BAGGED"), choose the PIN 12-3456, and land on the
# Empty Wallet menu (hw-reference menu-map-mk4-mk5-q1-v5.6.2.md, A and B1).
# The screens are the Mk3's (scenarios/coldcard-mk3/pin.inc), on the same
# 128x64 OLED.
#
# Some screens take a while to listen after they draw (the firmware is
# still busy behind them), and a press then does nothing, as on the device.
# So a story is answered like a person does: press OK, give it 2.5 s to
# move, press again if it did not.

run     500ms
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 1 122 13 ~ "By using this"
  end
  break if not region 0 1 122 13 ~ "By using this"
end
# The bag number story: titled with the number on a bagged unit, "NOT
# BAGGED" on one shipped without (factory.inc says which this is).
wait    region 0 0 122 16 !~ "By using"         within 10s
settle  500ms within 10s
capture BAGTITLE region 0 0 122 16
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 16 ~ "$BAGTITLE"
  end
  break if not region 0 0 122 16 ~ "$BAGTITLE"
end
# Virgin System -> Choose PIN Code, its story, then the warning, which takes
# 6 only once it has been read to the end.
wait    region 0 0 122 16 ~ "Choose PIN"        within 30s
run     500ms
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 16 ~ "Choose PIN"
  end
  break if not region 0 0 122 16 ~ "Choose PIN"
end
wait    region 0 0 122 16 ~ "WARNING"           within 30s
repeat  20
  press 8
  settle 200ms within 10s
  break if region 0 0 122 64 ~ "message."
end
press   6
# The prefix, its two anti-phishing words (from SE1, so the emulator's
# own; they appear a moment after their title), the rest; then all of it
# again to confirm.
wait    region 0 0 128 17 ~ "Enter PIN Prefix"  within 20s
run     500ms
type    12
press   ok
wait    region 0 0 128 17 ~ "Write these down"  within 30s
run     2s
png     pin-words.png
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 128 17 ~ "Write these down"
  end
  break if not region 0 0 128 17 ~ "Write these down"
end
wait    region 0 0 128 17 ~ "Enter rest of PIN" within 20s
run     500ms
type    3456
press   ok
wait    region 0 0 128 17 ~ "Enter PIN Prefix"  within 30s
run     500ms
type    12
press   ok
wait    region 0 0 128 17 ~ "Recognize these"   within 30s
run     2s
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 128 17 ~ "Recognize these"
  end
  break if not region 0 0 128 17 ~ "Recognize these"
end
wait    region 0 0 128 17 ~ "Enter rest of PIN" within 20s
run     500ms
type    3456
press   ok
# "Saving..." (SE1 work), then the Empty Wallet menu.
wait    region 0 0 122 64 ~ "Import Existing"   within 60s
