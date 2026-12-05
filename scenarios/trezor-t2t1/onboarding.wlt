# Trezor Model T: onboarding, a new wallet, natively.
#
# wltemu is the host (`trezor` steps): `ResetDevice` (12 words, BIP-39);
# the device's own screens are driven by touch: "Create wallet", the backup
# intro, the 12 words on three pages (swiped), "hold to confirm", then the
# backup check, where the device asks for word N among three answers: the
# scenario reads N and the three answers off the screen and taps the right
# one. Checked by wltemu's own BIP-39/32: the words read are a valid
# mnemonic and derive the address the device then reports.
#
# The TFT's fonts are anti-aliased: a region is binarised against its own
# background (dark text on the light answer buttons reads as ink), and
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
# BACK UP, CONTINUE ("contains 12 words"), OK, I UNDERSTAND (2.6 and 2.7
# have one screen fewer): until the first page of words ("1. ...").
repeat  5
  settle  500ms within 30s
  break if region 0 45 215 105 ~ "1."
  touch   172 207
end

env     WORDS ""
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
touch   172 208 2500ms          # HOLD TO CONFIRM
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
