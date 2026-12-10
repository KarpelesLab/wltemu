# Trezor Safe 5: restore "abandon x11 about" (the BIP-39 test vector) on
# the device's own multi-tap keyboard, natively: wltemu is the host
# (`trezor` steps), each word asked for ("Word N of 12") is read off the
# screen, its first four letters typed (BIP-39 words are unique in them)
# and the suggestion above the keyboard taken. Shared by the scenarios that
# need a known seed.

model      trezor-t3t1
image      fw:2.13.1
bootloader auto
font       trezor-t3t1.glyphs
seed       1

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

wait    screen lit  within 20s
run     3s
include first-boot.inc          # 2.9.0's first-boot crash: replug
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 30s
# Tap only once the terms are up, as a person does: the device sends its
# ButtonRequest when they are. The lock screen can hold still for 500 ms
# before (2.8.9, depending on timing), and a tap then is lost but for its
# lift-up (`WLTEMU_TOUCH_I2C=1`), so every later tap lands a screen early.
trezor  autoack off
trezor  send   RecoveryDevice word_count=12 label=wltemu enforce_wordlist=true
trezor  expect ButtonRequest within 30s
trezor  send   ButtonAck
trezor  autoack on
settle  500ms within 30s
include next.inc                # the terms
# "Select the number of words in your backup": 12. Wait for it (a tap
# while the terms are still up is lost to them), and tap again while it
# stays; a release that words it otherwise reads no match and just taps.
repeat  10
  break if screen ~ "number of"
  run     300ms
end
repeat  3
  touch   60 78
  settle  500ms within 30s
  break if not screen ~ "number of"
end
include next.inc                # "Enter each word of your wallet backup in order"
repeat  12
  wait    region 30 10 180 30 ~ "of 12" within 60s
  settle  300ms within 10s      # a tap during the fade-in is lost
  capture Q region 30 10 180 30
  nth     W "$MNEMONIC" $Q
  prefix  W4 $W 4
  multitap $W4 abc=40,82 def=120,82 ghi=200,82 jkl=40,147 mno=120,147 pqr=200,147 stu=40,212 vwx=120,212 yz=200,212
  run     300ms
  touch   170 28                # the suggestion: the word typed
  settle  300ms within 30s
  # That tap completes the word in a green box (with a check mark); a
  # second one takes it.
  repeat  3
    run     300ms
    break if not region 70 16 130 24 ~ "$W"
    touch   150 28
    settle  500ms within 30s
  end
end
png     words-entered.png
# "Wallet recovered": move on until the device says Success.
repeat  4
  settle  500ms within 120s
  break if trezor received Success
  png     after-recovery.png
  include next.inc
end
trezor  expect Success within 120s
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 30s

# The end of the shared prefix: with a prefix cache (`wltemu matrix`,
# `wltemu script --prefix-state DIR`), the state here is kept and the
# scenarios that include this resume from it (docs/automation.md, "Prefix
# states").
checkpoint restored
