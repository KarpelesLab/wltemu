# Trezor Safe 3 (rev. B): onboarding, a new wallet, natively.
#
# wltemu is the host (`trezor` steps): `ResetDevice` (12 words, BIP-39);
# the device is driven with its two buttons: right moves on, both at once
# take the middle choice ("OK, I UNDERSTAND", "SELECT"), right held is
# "HOLD TO CONFIRM". The 12 words are read off four pages of three; the
# backup check asks for word N on a carousel: the scenario reads N, steps
# right until the boxed choice is that word and selects it. Checked by
# wltemu's own BIP-39/32: the words read are a valid mnemonic and derive
# the address the device then reports.

model      trezor-t3b1
image      fw:2.13.1
bootloader auto                 # the one releases.json names (2.1.18)
font       trezor-t3b1.glyphs
seed       1

wait    screen lit  within 20s
run     3s
include first-boot.inc          # 2.9.0's first-boot crash: replug
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 30s
trezor  send   ResetDevice strength=128 label=wltemu backup_type=Bip39
settle  500ms within 20s
png     create-wallet.png
press   right                   # 1/2: the terms, down
settle  500ms within 20s
press   right                   # 2/2: CREATE WALLET
trezor  expect EntropyRequest within 60s
trezor  send   EntropyAck entropy=hex:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
settle  500ms within 120s
png     wallet-created.png
# "Wallet created", "BACK UP WALLET" (two pages), "contains 12 words":
# right until "REMEMBER ... OK, I UNDERSTAND", which takes both buttons.
repeat  4
  press   right
  settle  500ms within 30s
end
png     remember.png
hold    left
hold    right
run     200ms
release left
release right
# "STANDARD BACKUP: Write the following 12 words": right until "1.".
repeat  4
  settle  500ms within 30s
  break if region 0 3 24 15 ~ "1."
  press   right
end

env     WORDS ""
repeat  4
  settle  500ms within 30s
  png     words-$N.png
  append  WORDS region 24 3 70 15 nospace     # left of 2.12's page dots
  append  WORDS region 24 18 104 15 nospace
  append  WORDS region 24 33 104 15 nospace
  press   right
end
btc     mnemonic "$WORDS" count 12
settle  500ms within 30s
png     wrote-down.png
hold    right                   # HOLD TO CONFIRM
run     3s
release right
settle  500ms within 30s
png     check-intro.png
press   right                   # "Select the correct word": CONTINUE

# Three questions for a 12-word backup: "WORD N OF 12" (2.8.10: "SELECT
# 4TH WORD"), the choices on a carousel, the current one boxed in the
# middle. N is the first number in the title either way.
repeat  3
  wait    region 0 0 128 12 ~ "WORD" within 30s
  settle  300ms within 30s
  capture Q region 0 0 128 12
  nth     W "$WORDS" $Q
  png     check-$N.png
  repeat  6
    break if region 30 25 68 13 ~ "$W"
    press   right
    settle  300ms within 10s
  end
  expect  region 30 25 68 13 ~ "$W"
  hold    left
  hold    right
  run     200ms
  release left
  release right
  settle  500ms within 30s
end
# Whatever the device says after the check, right on until Success.
repeat  6
  settle  500ms within 30s
  break if trezor received Success
  png     after-check-$N.png
  press   right
end
trezor  expect Success within 60s

trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 30s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 60s
capture ADDR trezor address
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR
png     onboarded.png
