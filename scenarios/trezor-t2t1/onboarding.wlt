# Trezor Model T: onboarding, a new wallet, natively.
#
# wltemu is the host (`trezor` steps): `ResetDevice` (12 words, BIP-39);
# the device's own screens are driven by touch: "Create wallet", the backup
# intro, the 12 words on swiped pages, "hold to confirm", then the backup
# check, where the device asks for word N among three answers: the
# scenario reads N and the three answers off the screen and taps the right
# one. Checked by wltemu's own BIP-39/32: the words read are a valid
# mnemonic and derive the address the device then reports.
#
# Releases before 2.6 (the older UI) show the words on four pages ("Recovery
# seed: Write down these 12 words:", two words, then four, four and two
# with "I wrote down all 12 words in order." and Hold to confirm), each
# with an animated "Swipe" hint, so those pages never settle: the scenario
# waits for the words instead. Their backup check ("Check seed: Select word
# N of 12:") has its three answers lower on the screen, white on grey.
# 2.1.1 and earlier (2.0.10, 2.1.0) ask for two words typed instead ("Type
# the Nth word:"), on the recovery's multi-tap keyboard.
#
# The TFT's fonts are anti-aliased: a region is binarised against its own
# background (text on the grey answer buttons reads as ink), and
# letters that touch in the bold face are learned as one glyph (`{ab}`).

model      trezor-t2t1
image      fw:2.13.1
bootloader auto                 # the one releases.json names (2.1.16)
font       trezor-t2t1.glyphs
seed       1

wait    screen lit  within 20s
run     5s
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 30s
trezor  send   ResetDevice strength=128 label=wltemu backup_type=Bip39
settle  500ms within 20s
png     create-wallet.png
touch   155 212                 # CREATE WALLET
trezor  expect EntropyRequest within 60s
trezor  send   EntropyAck entropy=hex:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
settle  500ms within 120s
png     wallet-created.png
touch   172 207                 # BACK UP
# "Never make a digital copy ..." (before 2.8: OK, I UNDERSTAND; before
# 2.6: "Caution", I understand), or 2.8's "contains 12 words" (CONTINUE).
# Before 2.1.4 there is no such screen: the words come straight away.
run     1500ms
repeat  1
  break if region 0 50 200 30 ~ "1."
  settle  500ms within 30s
  touch   172 207
  # Before 2.6 the words come next, under an animated hint that never
  # settles: a fixed time instead.
  run     1500ms
end

env     WORDS ""
repeat  1                       # 2.6 and later
  break if screen ~ "Swipe"
  # 2.8 and later: OK, I UNDERSTAND first. Until the first page of words
  # ("1. ...").
  repeat  3
    settle  500ms within 30s
    break if region 0 45 215 105 ~ "1."
    touch   172 207
  end
  append  WORDS region 0 45 215 105 words
  png     words-1.png
  swipe   120 180 120 40
  settle  500ms within 30s
  append  WORDS region 0 45 215 105 words
  png     words-2.png
  swipe   120 180 120 40
  settle  500ms within 30s
  append  WORDS region 0 45 215 105 words
  png     words-3.png
  btc     mnemonic "$WORDS" count 12
  touch   172 208 2500ms        # HOLD TO CONFIRM
  settle  500ms within 30s
  # Three questions for a 12-word backup.
  repeat  3
    wait    region 0 30 240 28 ~ "of 12" within 30s
    capture Q region 0 30 240 28
    nth     W "$WORDS" $Q
    png     check.png
    tap-match $W region 16 82 208 32 region 16 138 208 32 region 16 194 208 32
    settle  500ms within 30s
  end
end
repeat  1                       # 2.0.10 – 2.1.5
  break if not region 0 50 200 30 ~ "1."
  # "Recovery seed": four words a page, three pages, the third with Hold
  # To Confirm; then the check, as before 2.6.
  run     500ms
  append  WORDS region 0 50 200 110 words
  png     words-1.png
  swipe   120 180 120 40
  wait    region 0 50 200 30 ~ "5." within 10s
  run     500ms
  append  WORDS region 0 50 200 110 words
  png     words-2.png
  swipe   120 180 120 40
  wait    region 0 50 200 30 ~ "9." within 10s
  run     500ms
  append  WORDS region 0 50 200 110 words
  png     words-3.png
  btc     mnemonic "$WORDS" count 12
  touch   120 208 2500ms        # Hold To Confirm
  settle  500ms within 30s
  png     check-intro.png
  repeat  3
    # 2.1.4 and 2.1.5 ask "Select word N of 12:" among three answers;
    # 2.1.1 and earlier have the word typed ("Type the Nth word:") on the
    # keyboard the recovery uses.
    repeat  60
      break if region 0 55 240 25 ~ "of 12"
      break if region 0 15 240 35 ~ "Type the"
      break if trezor received Success
      run     500ms
    end
    png     check-$N.png
    repeat  1
      break if not region 0 55 240 25 ~ "of 12"
      capture Q region 0 55 240 25 nospace
      nth     W "$WORDS" $Q
      tap-match $W region 0 99 240 40 region 0 142 240 42 region 0 186 240 40
      settle  500ms within 30s
    end
    repeat  1
      break if not region 0 15 240 35 ~ "Type the"
      settle  300ms within 10s
      capture Q region 0 15 240 35
      nth     W "$WORDS" $Q
      prefix  W4 $W 4
      multitap $W4 abc=40,92 def=120,92 ghi=200,92 jkl=40,150 mno=120,150 pqr=200,150 stu=40,208 vwx=120,208 yz=200,208
      run     300ms
      # The first tap completes the word in a green box, the second takes
      # it (a unique four-letter prefix always completes). The box's font
      # is not the title's, so it is not read here.
      touch   150 35
      settle  300ms within 30s
      touch   150 35
      settle  300ms within 30s
    end
  end
end
repeat  1                       # 2.1.8 – 2.5
  break if not screen ~ "Swipe"
  # Page 1: the title, "Write down these 12 words:", words 1 and 2.
  wait    region 0 120 200 50 ~ "2" within 10s
  run     500ms
  append  WORDS region 0 120 200 50 words
  png     words-1.png
  swipe   120 180 120 40
  wait    region 0 55 200 25 ~ "3" within 10s
  run     500ms
  append  WORDS region 0 55 200 108 words
  png     words-2.png
  swipe   120 180 120 40
  wait    region 0 55 200 25 ~ "7" within 10s
  run     500ms
  append  WORDS region 0 55 200 108 words
  png     words-3.png
  swipe   120 180 120 40
  # Words 11 and 12, then "I wrote down all 12 words in order." and Hold
  # to confirm.
  wait    region 0 55 200 25 ~ "11" within 10s
  run     500ms
  append  WORDS region 0 55 200 52 words
  png     words-4.png
  btc     mnemonic "$WORDS" count 12
  touch   120 207 2500ms        # Hold to confirm
  settle  500ms within 30s
  # "Check seed: Select word N of 12:", the answers on three grey buttons
  # (regions reaching the black panel on both sides, so the grey reads as
  # background like the panel).
  repeat  3
    wait    region 0 55 240 25 ~ "of 12" within 30s
    capture Q region 0 55 240 25 nospace   # "1 2": the gap in 12 is as wide as a space
    nth     W "$WORDS" $Q
    png     check.png
    tap-match $W region 0 99 240 40 region 0 142 240 42 region 0 186 240 40
    settle  500ms within 30s
  end
end
# "You have finished verifying your wallet backup.", then "Your backup is
# done.": CONTINUE on each until the device says Success.
repeat  4
  settle  500ms within 30s
  break if trezor received Success
  png     after-check.png
  touch   120 210                   # CONTINUE
end
trezor  expect Success within 60s

trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 30s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 60s
capture ADDR trezor address
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR
png     onboarded.png
