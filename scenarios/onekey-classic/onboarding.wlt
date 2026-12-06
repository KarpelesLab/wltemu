# OneKey Classic: onboarding, a new wallet, on the device.
#
# "Create New Wallet" from the device's own setup: the 12-word recovery
# phrase is generated on the device and shown, then read off the OLED from
# the phrase's list pages; the device's quiz is answered from those words
# (each "Check Word #N" choice found on the screen); then the PIN. Checked
# by wltemu's own BIP-39/32 against what the device reports over USB: the
# words are a valid mnemonic and derive the address the device gives.

model   onekey-classic
image   fw:3.12.0
bootloader auto
font    onekey-classic.glyphs
seed    1
keytime 150ms 700ms

wait    screen ~ "English"                    within 30s
press   ok
wait    screen ~ "key to continue"            within 10s
press   ok
wait    screen ~ "instructions to set up"     within 10s
press   ok
wait    region 3 0 122 11 ~ "Set Up"          within 10s
expect  screen ~ "Create New Wallet"
press   ok
wait    screen ~ "recovery phrase."           within 10s
press   ok
wait    region 3 0 122 11 ~ "Select Number of Word" within 10s
expect  screen ~ "12 Words"
press   ok
wait    screen ~ "display 12 words"           within 10s
press   ok
repeat  12
  wait  region 3 0 122 11 ~ "Word #$N"        within 10s
  png   "word-$N.png"
  press ok
end
wait    screen ~ "check the written 12"       within 10s
press   ok
# The whole phrase, two pages of six: numbered in two columns.
wait    region 3 0 122 11 ~ "Recovery Phrase (1-6)" within 10s
png     phrase-1.png
env     WORDS ""
append  WORDS region 0 12 62 38 words
append  WORDS region 62 12 62 38 words
press   ok
wait    region 3 0 122 11 ~ "Recovery Phrase (7-12)" within 10s
png     phrase-2.png
append  WORDS region 0 12 62 38 words
append  WORDS region 62 12 62 38 words
btc     mnemonic "$WORDS" count 12
press   ok
wait    screen ~ "check words one by one"     within 10s
press   ok
repeat  12
  wait  region 3 0 122 11 ~ "Check Word #"    within 10s
  settle 300ms
  png   "check-$N.png"
  capture Q region 3 0 122 11
  nth   W "$WORDS" "$Q"
  repeat 1
    break if region 0 14 128 13 ~ "$W"
    press down
    break if region 0 27 128 11 ~ "$W"
    press down
  end
  press ok
end
wait    screen ~ "Your backup is complete."   within 10s
press   ok
wait    region 3 0 122 11 ~ "Almost Done!" within 10s
press   ok
wait    region 3 0 122 11 ~ "Set PIN"     within 10s
press   ok
wait    region 3 0 122 11 ~ "Enter New PIN" within 10s
include pin-1234.inc
wait    region 3 0 122 11 ~ "Enter New PIN Again" within 10s
include pin-1234.inc
include setup-done.inc
png     home.png
# The device's own account of it, over USB (the Trezor wire protocol).
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true within 10s
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$WORDS" m/44h/0h/0h/0/0 $ADDR
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture ADDR84 trezor address
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR84
