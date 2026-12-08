# OneKey Touch: onboarding, a new wallet, on the device.
#
# From a blank board (`factory.inc`, then the application's first screen),
# the device's own set-up: English, "Create New Wallet", 12 words, a PIN
# (1234) after the two acknowledgements, then the backup: the 12 words are
# read off the "Recovery Phrase" page (two numbered columns, in the
# monospaced font), the device's quiz is answered from them ("Word #N":
# the right one of three found on the screen). Checked by wltemu's own
# BIP-39/32: the words are a valid mnemonic, and derive the addresses the
# device then reports over USB (the Trezor wire protocol).

model      onekey-touch
image      fw:4.12.0
bootloader auto
resources  auto
font       onekey-touch.glyphs
seed       1

include factory.inc
wait    screen ~ "Language"           within 20s
settle  500ms within 10s
expect  screen ~ "English"
checkpoint touch-language

touch   120 330                       # English
settle  500ms within 10s
png     quick-start.png
touch   240 637                       # Create New Wallet
# The language list again, a spinner, then "Create New Wallet": Cancel /
# Continue.
wait    region 240 690 240 110 ~ "Continue" within 30s
settle  500ms within 10s
png     create.png
touch   397 742                       # Continue
settle  500ms within 10s
expect  region 0 510 480 290 ~ "12 Words"
png     word-count.png
touch   240 562                       # 12 Words
settle  500ms within 10s
png     pin-intro.png
# "Enable PIN Protection": both acknowledgements, then Continue.
touch   32 332
touch   32 451
touch   240 744
wait    screen ~ "Enter New PIN"      within 10s
include pin-1234.inc
wait    screen ~ "Enter PIN Again"    within 10s
include pin-1234.inc
# The wallet is generated (a spinner): "Wallet is Ready", Continue.
wait    region 0 690 480 110 ~ "Continue" within 60s
settle  500ms within 10s
png     wallet-ready.png
touch   240 742
# "Ready to Back Up": three acknowledgements, then Back Up.
settle  500ms within 10s
touch   32 367
touch   32 469
touch   32 589
touch   240 744
# "Recovery Phrase": 12 words in two numbered columns.
settle  500ms within 10s
png     phrase.png
env     WORDS ""
append  WORDS region 4 310 232 356 words
append  WORDS region 244 310 232 356 words
btc     mnemonic "$WORDS" count 12
touch   240 744                       # Continue
# "Almost Done!": Continue, to the quiz.
settle  500ms within 10s
touch   356 744
repeat  12
  settle  500ms within 10s
  break if region 0 60 480 70 !~ "Word"
  png     "check-$N.png"
  capture Q region 0 60 480 70
  nth     W "$WORDS" "$Q"
  tap-match "$W" region 8 514 464 94 region 8 610 464 94 region 8 706 464 94
end
wait    screen ~ "Verified"           within 10s
png     verified.png
touch   240 744                       # Continue
# "Back Up with KeyTag": Not Now; "Skip Backup": Skip (a tap while the
# page is still coming in is not taken: tap until it goes).
settle  500ms within 10s
touch   240 744
settle  500ms within 10s
repeat  3
  touch 356 744
  settle 500ms within 10s
  break if region 0 200 480 150 ~ "Ready"
end
# "Wallet is Ready", then the two pages of the introduction (Download,
# Connect Wallet), then the home screen.
expect  region 0 200 480 150 ~ "Ready"
touch   240 744
settle  500ms within 10s
touch   356 744
settle  500ms within 10s
touch   356 744
settle  1s within 20s
png     home.png
# The device's own account of it, over USB (the Trezor wire protocol).
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture ADDR84 trezor address
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR84
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$WORDS" m/44h/0h/0h/0/0 $ADDR
