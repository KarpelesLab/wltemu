# CatCard 7.0.0-beta1 on the Coldcard Q board (the 1.5.3Q factory
# bootloader), from reset to a wallet: "No PIN set" at 60 s, PIN 12-3456
# chosen (the anti-phishing words for 12 are "carry vast", as stock shows
# them: both come from SE1), confirmed, "Setting PIN", the login; New
# wallet -> 12 words -> "Create wallet?" -> the entropy screens -> "Add
# your own?" (device only) -> "Entropy OK" -> the words, read off the LCD
# left of the noise art (x < 250) and checked as BIP-39 -> the quiz,
# answered with `nth` from them -> "Wallet created" -> the menu, whose
# status bar names the wallet: its fingerprint is the words'.
#
# The C011 GPU stays blank: CatCard never programs it, and finds no
# application to ask for its activity bar (docs/wallets/coldcard.md,
# "CatCard on the Q board"). Read with catcard-q1.glyphs (space 8).
#
#   wltemu script scenarios/coldcard-q1-catcard.wlt --out /tmp/catcard-q1 \
#       [--prefix-state ~/.cache/wltemu/prefix]

model      coldcard-q1
font       catcard-q1.glyphs
image      fw:7.0.0-beta1
bootloader fw:1.5.3Q:factory

run     60s
wait    screen ~ "No PIN set"                   within 30s
checkpoint catcard-q1-no-pin

press   enter
wait    screen ~ "New PIN prefix"               within 10s
type    12
press   enter
wait    screen ~ "the ones you know"            within 20s
press   enter
wait    screen ~ "New PIN suffix"               within 10s
type    3456
press   enter
wait    screen ~ "Repeat prefix"                within 20s
type    12
press   enter
run     2s
repeat 1
  break if screen ~ "Repeat suffix"
  press enter
end
wait    screen ~ "Repeat suffix"                within 20s
type    3456
press   enter
wait    screen ~ "PIN prefix"                   within 120s
run     1s
type    12
press   enter
wait    screen ~ "must be yours"                within 20s
type    3456
press   enter
wait    screen ~ "Scan QR"                      within 30s
run     1s
checkpoint catcard-q1-pin
press   enter
wait    screen ~ "how many words?"              within 10s
press   down
run     1s
press   enter
wait    screen ~ "Create wallet?"               within 10s
press   enter
wait    screen ~ "Add your own?"                within 60s
repeat 5
  run   1s
  press enter
  run   1s
  break if screen !~ "Add your own?"
end
wait    screen ~ "Entropy OK"                   within 30s
run     1s
press   enter
wait    region 0 14 250 226 ~ "Write these down"   within 10s
run     1s
# The words, one line each ("N word") left of the noise art (x < 250),
# 22 rows apart; one down scrolls a line.
press   down
run     1s
capture W9 region 0 35 250 192 words
png     catcard-q1-words.png
press   down
run     500ms
press   down
run     500ms
press   down
run     500ms
press   down
run     1s
# The end of the list: words 10 to 12 on its last three lines.
expect  region 0 14 250 226 ~ "12 "
capture W3 region 0 175 250 65 words
env     WORDS "$W9 $W3"
btc     mnemonic "$WORDS" count 12
press   enter
wait    region 0 14 250 226 ~ "Which is word"     within 20s
png     catcard-q1-quiz.png
repeat 12
  break if region 0 14 250 226 !~ "Which is word"
  run   1s
  capture T region 0 14 250 30
  nth   W "$WORDS" "$T"
  repeat 1
    break if region 0 14 250 226 !~ "1 $W"
    press 1
    run   3s
  end
  repeat 1
    break if region 0 14 250 226 !~ "2 $W"
    press 2
    run   3s
  end
  repeat 1
    break if region 0 14 250 226 !~ "3 $W"
    press 3
    run   3s
  end
end
wait    screen ~ "Wallet created"                within 20s
png     catcard-q1-wallet-created.png
repeat 5
  run   1s
  press enter
  run   1s
  break if screen !~ "Wallet created"
end
wait    screen ~ "Addresses"                     within 20s
# The status bar names the wallet: its master fingerprint, first on the
# screen's first line (read on the whole frame; a region of the bar alone
# binarises against the bar and reads its dim key hints instead).
run     1s
capture BAR screen line 0
prefix  XFP "$BAR" 8
btc     fingerprint "$WORDS" "$XFP"
png     catcard-q1-menu.png
