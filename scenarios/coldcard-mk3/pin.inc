# A shipped Mk3's first use, after factory.inc: accept the terms, see the
# bag number, choose the PIN 12-3456, and land on the Empty Wallet menu
# (hw-reference menu-map-mk3-v4.2.0.md, A and B1).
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
# The bag number story, titled with the number.
wait    region 0 0 122 16 ~ "C0123456"        within 10s
run     500ms
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 16 ~ "C0123456"
  end
  break if not region 0 0 122 16 ~ "C0123456"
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
press   1
settle  800ms within 5s
press   2
settle  800ms within 5s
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
press   3
settle  800ms within 5s
press   4
settle  800ms within 5s
press   5
settle  800ms within 5s
press   6
settle  800ms within 5s
press   ok
wait    region 0 0 128 17 ~ "Enter PIN Prefix"  within 30s
run     500ms
press   1
settle  800ms within 5s
press   2
settle  800ms within 5s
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
press   3
settle  800ms within 5s
press   4
settle  800ms within 5s
press   5
settle  800ms within 5s
press   6
settle  800ms within 5s
press   ok
# "Saving..." (SE1 work), then the Empty Wallet menu.
wait    region 0 0 122 64 ~ "Import Existing"   within 60s
