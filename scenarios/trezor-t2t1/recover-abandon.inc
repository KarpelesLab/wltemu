# Trezor Model T: restore "abandon x11 about" (the BIP-39 test vector),
# natively. The words are entered on the device's own multi-tap keyboard:
# for each "Type word N of 12" the scenario picks word N and types its
# first four letters
# (`multitap`, the key layout as the screen draws it), then taps the
# suggestion bar to accept it. Shared by the scenarios that need a known
# seed.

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
touch   172 212                 # RECOVER WALLET
wait    region 0 45 240 30 ~ "Select the number of" within 60s
settle  500ms within 10s        # touches during a screen's fade-in are not taken
touch   40 152                  # 12
wait    region 0 50 240 30 ~ "Enter your backup." within 60s
settle  500ms within 10s
touch   172 212                 # CONTINUE
repeat  12
  wait    region 0 15 240 35 ~ "of 12" within 60s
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
