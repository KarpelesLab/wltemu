# OneKey Pro: from a blank board to a wallet restored from "abandon x11
# about" on the device ("Import Wallet", "Recovery Phrase", 12 Words), PIN
# 1234, unlocked at its home screen, and a USB session open. Shared by
# restore.wlt, sign-btc.wlt, sign-message.wlt and passphrase.wlt: with a
# prefix cache the restore runs once (`checkpoint pro-restored`) and the
# others resume from it.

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

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
touch   240 327                       # English
settle  500ms within 20s
run     2s
# "Set a PIN": Continue, then the PIN pad, twice; "PIN Set": Continue;
# "Fingerprint": Not Now.
touch   240 744
settle  500ms within 20s
include pin-1234.inc
settle  500ms within 20s
include pin-1234.inc
settle  1s within 30s
run     3s
touch   240 744
settle  1s within 30s
touch   240 744
settle  1s within 30s
# "Set Your Wallet": Import Wallet; "Import Wallet": Recovery Phrase;
# "Ready to Import": 12 Words; "Enter Recovery Phrase": Continue.
touch   240 744
settle  1s within 30s
png     import.png
touch   240 650
settle  1s within 30s
touch   240 362
settle  1s within 30s
touch   240 744
settle  1s within 30s
png     keyboard.png
repeat  12
  nth   W "$MNEMONIC" "$N"
  include type-word.inc
end
# "Wallet is Ready": "You have successfully recovered your wallet."
wait    region 0 195 480 70 ~ "Ready" within 60s
settle  500ms within 10s
png     imported.png
include unlock.inc
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true unlocked=true within 10s

# The end of the shared prefix (docs/automation.md, "Prefix states").
checkpoint pro-restored
