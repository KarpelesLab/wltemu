# Trezor Safe 5: onboarding, a new wallet, natively.
#
# wltemu is the host (`trezor` steps): `ResetDevice` (12 words, BIP-39);
# the device's own screens are driven by touch: the terms ("Tap to
# continue"), "Create wallet" held, the backup intro, the 12 words one to a
# page, "I wrote down all 12 words in order" held, then the backup check,
# where the device asks for word N among three answers: the scenario reads
# N and the three answers off the screen and taps the right one. Checked
# by wltemu's own BIP-39/32: the words read are a valid mnemonic and derive
# the address the device then reports.

model      trezor-t3t1
image      fw:2.13.1
bootloader auto                 # the one releases.json names (2.1.16)
font       trezor-t3t1.glyphs
seed       1

wait    screen lit  within 20s
run     3s
include first-boot.inc          # 2.9.0's first-boot crash: replug
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 30s
trezor  autoack off              # tap only once the terms are up (recover-abandon.inc)
trezor  send   ResetDevice strength=128 label=wltemu backup_type=Bip39
trezor  expect ButtonRequest within 30s
trezor  send   ButtonAck
trezor  autoack on
settle  500ms within 20s
png     terms.png
include next.inc                # Tap to continue
settle  500ms within 20s
png     create-wallet.png
touch   120 120 3000ms          # Hold to confirm
trezor  expect EntropyRequest within 60s
trezor  send   EntropyAck entropy=hex:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
settle  500ms within 120s
png     wallet-created.png
# "Wallet created", "Create wallet backup", "contains 12 words", "Never put
# your backup anywhere digital", "Instructions": until the first word.
repeat  8
  settle  500ms within 30s
  break if region 0 72 30 18 ~ "1."
  break if region 0 92 30 18 ~ "1."   # 2.7.2: the word page laid out lower
  include next.inc
end

env     WORDS ""
repeat  12
  settle  500ms within 30s
  append  WORDS region 10 90 220 60 or 30 110 200 50 nospace
  png     word-$N.png
  include next.inc
end
btc     mnemonic "$WORDS" count 12
settle  500ms within 30s
png     wrote-down.png
touch   120 130 3000ms          # Hold to confirm
settle  500ms within 30s
png     check-intro.png
include next.inc                # "Let's do a quick check of your backup."

# Three questions for a 12-word backup: "Select word N of 12", three
# answers one under the other.
repeat  3
  wait    region 0 22 180 18 ~ "of 12" within 30s
  settle  300ms within 30s
  capture Q region 0 22 180 18
  nth     W "$WORDS" $Q
  png     check-$N.png
  tap-match $W region 0 60 240 40 region 0 125 240 40 region 0 190 240 40
  settle  500ms within 30s
end
# Whatever the device says after the check, tap on until it says Success.
repeat  6
  settle  500ms within 30s
  break if trezor received Success
  png     after-check-$N.png
  include next.inc
end
trezor  expect Success within 60s

trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 30s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 60s
capture ADDR trezor address
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR
png     onboarded.png
