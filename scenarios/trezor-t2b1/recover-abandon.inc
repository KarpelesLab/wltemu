# Trezor Safe 3: restore "abandon x11 about" (the BIP-39 test vector) on
# the device's own keyboard, natively: wltemu is the host (`trezor`
# steps), each word asked for ("WORD N OF 12") is read off the OLED and
# typed a letter at a time on the carousel keyboard (`letter.inc`) until
# the device offers the word itself (`word-check.inc`; BIP-39 words are
# unique in their first four letters), which is selected. Shared by the
# scenarios that need a known seed.

model      trezor-t2b1
image      fw:2.13.1
bootloader auto
font       trezor-t2b1.glyphs
seed       1

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

wait    screen lit  within 20s
run     3s
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 30s
trezor  send   RecoveryDevice word_count=12 label=wltemu enforce_wordlist=true
settle  500ms within 30s
# "RECOVER WALLET" 1/2 (the terms), 2/2 (RECOVER WALLET), "Select the
# number of words" (CONTINUE), until NUMBER OF WORDS. Pressed until the
# title says so rather than three times: 2.6.x lets a press on 2/2 pass
# unseen now and then.
repeat  6
  break if region 0 0 128 12 ~ "OF WORDS"
  press   right
  settle  500ms within 20s
end
expect  region 0 0 128 12 ~ "OF WORDS"
# NUMBER OF WORDS: 12 is boxed first (in a face not learned); both buttons
# select it.
hold    left
hold    right
run     200ms
release left
release right
settle  500ms within 20s
# "Enter your backup" 1/3, 2/3, 3/3 (CONTINUE), until the first word.
repeat  6
  break if region 0 0 128 12 ~ "OF 12"
  press   right
  settle  500ms within 20s
end
repeat  12
  wait    region 0 0 128 12 ~ "OF 12" within 60s
  settle  300ms within 10s
  capture Q region 0 0 128 12
  nth     W "$MNEMONIC" $Q
  env     K 1
  include letter.inc
  env     K 2
  include letter.inc
  include word-check.inc
  repeat  1
    break if region 30 30 68 14 ~ "$W"
    env     K 3
    include letter.inc
    include word-check.inc
  end
  repeat  1
    break if region 30 30 68 14 ~ "$W"
    env     K 4
    include letter.inc
    include word-check.inc
  end
  expect  region 30 30 68 14 ~ "$W"
  hold    left
  hold    right
  run     150ms
  release left
  release right
  settle  300ms within 20s
end
png     words-entered.png
# "Wallet recovered": right on until the device says Success.
repeat  4
  settle  500ms within 120s
  break if trezor received Success
  png     after-recovery.png
  press   right
end
trezor  expect Success within 120s
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 30s

# The end of the shared prefix: with a prefix cache (`wltemu matrix`,
# `wltemu script --prefix-state DIR`), the state here is kept and the
# scenarios that include this resume from it (docs/automation.md, "Prefix
# states").
checkpoint restored
