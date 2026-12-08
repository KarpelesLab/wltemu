# OneKey Touch: from a blank board to a wallet restored from "abandon x11
# about" on the device ("Import Wallet"), PIN 1234, at the home screen, and
# a USB session open. Shared by restore.wlt, sign-btc.wlt,
# sign-message.wlt and passphrase.wlt: with a prefix cache the restore runs
# once (`checkpoint touch-restored`) and the others resume from it.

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

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
touch   120 330                       # English
settle  500ms within 10s
touch   240 744                       # Import Wallet
# "Import Wallet": Cancel / Continue.
wait    region 240 690 240 110 ~ "Continue" within 30s
settle  500ms within 10s
touch   356 744
# "Enable PIN Protection": both acknowledgements, then Continue.
settle  500ms within 10s
touch   32 332
touch   32 451
touch   240 744
wait    screen ~ "Enter New PIN"      within 10s
include pin-1234.inc
wait    screen ~ "Enter PIN Again"    within 10s
include pin-1234.inc
# "Ready to Import": 12 Words.
wait    region 0 510 480 290 ~ "12 Words" within 30s
settle  500ms within 10s
touch   240 562
# "Enter Recovery Phrase": Continue, to the keyboard.
wait    region 240 690 240 110 ~ "Continue" within 10s
settle  500ms within 10s
touch   356 744
settle  500ms within 10s
png     keyboard.png
repeat  12
  nth   W "$MNEMONIC" "$N"
  include type-word.inc
end
# "Wallet is Ready": "You have successfully recovered your wallet."
wait    region 0 200 480 150 ~ "Ready" within 60s
settle  500ms within 10s
png     imported.png
touch   240 744                       # Continue
# The two pages of the introduction (Download, Connect Wallet), then the
# home screen.
settle  500ms within 10s
touch   356 744
settle  500ms within 10s
touch   356 744
settle  1s within 20s
png     home.png
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true within 10s

# The end of the shared prefix (docs/automation.md, "Prefix states").
checkpoint touch-restored
