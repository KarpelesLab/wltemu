# Trezor Model T: restore "abandon x11 about" (the BIP-39 test vector),
# natively. The words are entered on the device's own multi-tap keyboard:
# for each "Type word N of 12" the scenario picks word N and types its
# first four letters (`multitap`, the key layout as the screen draws it),
# then taps the suggestion bar to accept it. Shared by the scenarios that
# need a known seed. Releases before 2.6 (the older UI) put up a few
# different screens first and want a second tap per word; both are handled
# below.

model      trezor-t2t1
image      fw:2.13.1
bootloader auto
font       trezor-t2t1.glyphs
seed       1

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

wait    screen lit  within 20s
run     5s
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 30s
trezor  send   RecoveryDevice word_count=12 label=wltemu enforce_wordlist=true
settle  500ms within 30s
touch   172 212                 # RECOVER WALLET (the confirm button)
# 2.6 and later: "Select the number of words in your backup." and the
# choice at once. Before, "Select number of words" first, with a Select
# button that brings up the choice ("Number of words?"); 2.1.1 puts that
# choice up at once, under "Device recovery".
wait    screen ~ "umber of" within 60s
settle  500ms within 10s        # touches during a screen's fade-in are not taken
# 2.0.5 - 2.0.7 ask no number and go straight to the keyboard ("Type the
# 1st word:"); they then ask for a 13th word, so this 12-word restore does
# not finish there (docs/wallets/trezor.md, *Model T scenarios*).
repeat  1
  break if region 0 15 240 35 ~ "Type the"
  repeat  1
    break if not screen ~ "Select number of words"
    touch   160 208             # Select
    settle  500ms within 30s
  end
  touch   40 152                # 12
end
# "Enter your backup." (2.6 and later), "Enter recovery seed" before;
# 2.1.1 and earlier go straight to the keyboard ("Type the 1st word:").
repeat  120
  break if screen ~ "Enter"
  break if region 0 15 240 35 ~ "Type the"
  run     500ms
end
repeat  1
  break if not screen ~ "Enter"
  settle  500ms within 10s
  touch   172 212               # CONTINUE
end
repeat  12
  # "Type word N of 12", or "Type the Nth word:" (2.1.1 and earlier).
  wait    region 0 15 240 35 ~ "word" within 60s
  settle  300ms within 10s      # a tap during the fade-in is lost
  capture Q region 0 15 240 35
  nth     W "$MNEMONIC" $Q
  # BIP-39 words are unique in their first four letters: type those, then
  # take the suggestion.
  prefix  W4 $W 4
  multitap $W4 abc=40,92 def=120,92 ghi=200,92 jkl=40,150 mno=120,150 pqr=200,150 stu=40,208 vwx=120,208 yz=200,208
  run     300ms
  touch   150 35                # the suggestion: the word typed
  settle  300ms within 30s
  # Before 2.6 that tap completes the word in a green box (with a check
  # mark); a second one takes it. The region reaches left of the box's
  # centre: 2.1.1 and earlier set the word further left.
  repeat  1
    break if not region 70 18 125 36 ~ "$W"
    touch   150 35
    settle  300ms within 30s
  end
end
png     words-entered.png
repeat  4
  settle  500ms within 120s
  break if trezor received Success
  png     after-recovery.png
  touch   172 212               # CONTINUE
end
trezor  expect Success within 120s
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 30s

# The end of the shared prefix: with a prefix cache (`wltemu matrix`,
# `wltemu script --prefix-state DIR`), the state here is kept and the
# scenarios that include this resume from it (docs/automation.md, "Prefix
# states").
checkpoint restored
