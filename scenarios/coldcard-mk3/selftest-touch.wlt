# Coldcard Mk3, stock v3.0.6: the factory self-test with the numpad sensed
# by the STM32L496's touch sensing controller (rsemu's `st.tsc`, rsemu#197).
# v3.0.6 is the one Mk3 build that carries a TouchNumpad beside the
# MembraneNumpad and, on this board, takes the touch one: its rows are on
# AF9 and it acquires seven channel I/Os one at a time (G1_IO1..3 and
# G4_IO1, the rows; G2_IO1..3, the columns). wltemu puts a key on its row's
# and its column's electrode (MK3_PARAMS in src/wallet/coldcard.rs).
#
# The bootloader provisions SE1 and wltemu replugs it, as for every Mk3
# release; the self-test then asks for All on/off, the card, the twelve
# keys by name, and the two lights, and shows PASS.
#
# Differences from the 4.x flow factory.inc drives: a touch is held 200 ms
# and the keys of the numpad test are spaced (80 ms presses, or keys one
# straight after another, are not taken), and there is no "<-- Green ON?"
# step. Bagging and what follows are not driven yet (docs/wallets/coldcard.md).
#
#   wltemu script scenarios/coldcard-mk3/selftest-touch.wlt --out /tmp/mk3-touch

model   coldcard-mk3
image   fw:3.0.6
font    coldcard-mk3.glyphs

keytime 200ms 120ms
card    insert blank
wait    screen ~ "All on?"                      within 40s
press   ok
wait    screen ~ "All off?"                     within 5s
press   ok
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
press   1
run     500ms
press   2
run     500ms
press   3
run     500ms
press   4
run     500ms
press   5
run     500ms
press   6
run     500ms
press   7
run     500ms
press   8
run     500ms
press   9
run     500ms
press   x
run     500ms
press   0
run     500ms
press   ok
wait    screen ~ "Red ON?"                      within 30s
press   ok
wait    screen ~ "Green ON?"                    within 30s
press   ok
wait    region 0 0 122 64 ~ "Selftest complete"  within 30s
expect  screen ~ "PASS"
png     selftest-touch-pass.png
