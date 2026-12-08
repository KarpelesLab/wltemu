# OneKey Pro: onboarding, a new wallet, on the device.
#
# From a blank board (`factory.inc`, then the application's first screen),
# the device's own set-up: English, a PIN (1234, twice; it is set in the
# master SE), the fingerprint skipped, "Create New Wallet": the SE's random
# bytes make 12 words, which are read off the "Recovery Phrase" page (two
# numbered columns, in the monospaced font) and checked by wltemu's own
# BIP-39 (a valid mnemonic); then the device's quiz ("Word #N", the right
# one of three, found on the screen) for the three words it asks, and
# "Verified", "Wallet is Ready"; the introduction (Download, Connect
# Wallet), the lock screen, "Tap to unlock" and the PIN, the home screen.
# Then over USB (the Trezor wire protocol) the BIP-84 and BIP-44 addresses
# the device reports, checked against the words by wltemu's own BIP-32.

model      onekey-pro
image      fw:4.21.0
bootloader auto
resources  auto
font       onekey-pro.glyphs
seed       1

include factory.inc
wait    region 0 195 480 70 ~ "Language"   within 30s
settle  500ms within 10s
checkpoint pro-language

touch   240 327                       # English
settle  500ms within 20s
run     2s
# "Set a PIN": Continue, then the PIN pad, twice.
touch   240 744
settle  500ms within 20s
include pin-1234.inc
settle  500ms within 20s
include pin-1234.inc
settle  1s within 30s
run     3s
png     pin-set.png
# "PIN Set": Continue; "Fingerprint": Not Now; "Set Your Wallet".
touch   240 744
settle  1s within 30s
touch   240 744
settle  1s within 30s
png     set-wallet.png
touch   240 637                       # Create New Wallet
settle  1s within 60s
run     3s
# "Ready to Back Up": three acknowledgements, then Back Up.
touch   52 293
touch   52 401
touch   52 540
settle  500ms within 10s
touch   240 744
settle  1s within 30s
# "Recovery Phrase": 12 words in two numbered columns.
png     phrase.png
env     WORDS ""
append  WORDS region 12 225 226 368 words
append  WORDS region 242 225 226 368 words
btc     mnemonic "$WORDS" count 12
touch   240 744                       # Continue
# "Almost Done!": Continue, to the quiz.
settle  1s within 30s
touch   356 744
repeat  12
  settle  500ms within 10s
  break if region 0 55 480 70 !~ "Word"
  png     "check-$N.png"
  capture Q region 0 55 480 70
  nth     W "$WORDS" "$Q"
  tap-match "$W" region 12 510 456 90 region 12 606 456 90 region 12 702 456 90
end
wait    region 0 195 480 70 ~ "Verified"   within 10s
png     verified.png
touch   240 744                       # Continue
settle  1s within 30s
png     wallet-ready.png
# "Wallet is Ready": Continue, the introduction, the lock screen, the PIN,
# the home screen.
include unlock.inc
# The device's own account of it, over USB (the Trezor wire protocol).
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true unlocked=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address within 30s
capture ADDR84 trezor address
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR84
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$WORDS" m/44h/0h/0h/0/0 $ADDR
