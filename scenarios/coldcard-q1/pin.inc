# A shipped Q's first use, after factory.inc: the terms, the bag number, the
# PIN 12-3456 and the Empty Wallet menu (hw-reference
# menu-map-mk4-mk5-q1-v5.6.2.md, A and B2). The Q asks for both halves of
# the PIN on one screen, "Enter first part of PIN" then "Enter second part
# of PIN" with the anti-phishing words between, and again under "Confirm
# PIN value".
#
# A story is answered as a person does: ENTER, and again if it did not move.

repeat  3
  press enter
  repeat 25
    run 100ms
    break if not region 0 16 310 22 ~ "By using this"
  end
  break if not region 0 16 310 22 ~ "By using this"
end
# The bag number story (factory.inc bagged the unit): its title is the
# number, in type the font does not read, over "... moment to confirm the
# number and look for any signs of tampering."
wait    region 0 16 310 224 ~ "confirm the number"   within 10s
run     500ms
png     pin-bag.png
run     500ms
repeat  3
  press enter
  repeat 25
    run 100ms
    break if not region 0 16 310 224 ~ "confirm the number"
  end
  break if not region 0 16 310 224 ~ "confirm the number"
end
# Virgin System: Choose PIN Code (first), its story, then the warning,
# which takes 6 once it has been read to the end.
wait    region 0 16 310 224 ~ "Choose PIN Code"      within 20s
run     500ms
press   enter
wait    region 0 16 310 22 ~ "Choose PIN"            within 10s
run     500ms
press   enter
wait    region 0 16 310 22 ~ "WARNING"               within 10s
run     500ms
press   down
press   down
press   down
press   down
press   down
press   down
run     500ms
press   6
wait    region 0 16 310 224 ~ "Enter first part"     within 10s
run     500ms
type    12
press   enter
wait    region 0 16 310 224 ~ "Enter second part"    within 30s
settle  500ms within 10s
capture WORDS region 0 170 310 22
png     pin-words.png
type    3456
press   enter
wait    region 0 16 310 224 ~ "Confirm PIN value"    within 30s
run     500ms
type    12
press   enter
wait    region 0 16 310 224 ~ "Enter second part"    within 30s
settle  500ms within 10s
expect  region 0 170 310 22 ~ "$WORDS"
type    3456
press   enter
# "Saving...", then the Empty Wallet menu.
wait    region 0 16 310 224 ~ "Import Existing"      within 60s
