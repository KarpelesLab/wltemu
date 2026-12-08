# OneKey Touch: restore a wallet on the device.
#
# From a blank board (`factory.inc`, then the application's first screen),
# "Import Wallet" in the device's own set-up: a PIN (1234), 12 words, and
# BIP-39's "abandon x11 about" test vector typed on the device's keyboard
# a letter at a time (`type-word.inc`). Then over USB (the Trezor wire
# protocol) the BIP-84 and BIP-44 addresses and the BIP-84 account's
# extended public key, checked against the vector by wltemu's own BIP-32
# (`btc`).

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
# Over USB (the Trezor wire protocol): the vector's addresses and account.
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true within 10s
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA
trezor  send   GetPublicKey address_n=m/84h/0h/0h script_type=SPENDWITNESS
trezor  expect PublicKey within 30s
capture XPUB trezor xpub
btc     xpub "$MNEMONIC" m/84h/0h/0h $XPUB
