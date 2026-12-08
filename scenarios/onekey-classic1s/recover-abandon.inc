# OneKey Classic 1S, from power-on to a wallet restored from "abandon x11
# about" on the device ("Import Wallet"), PIN 1234, and a USB session open.
# Shared by restore.wlt, passphrase.wlt, sign-btc.wlt and sign-message.wlt.

model   onekey-classic1s
image   fw:3.21.0
font    onekey-classic1s.glyphs
seed    1
keytime 150ms 700ms

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

# The language list (in Chinese until one is picked); "English" is first.
wait    screen ~ "English"                    within 30s
press   ok
wait    screen ~ "to continue"                within 10s
press   ok
wait    screen ~ "instructions to set up"     within 10s
press   ok
wait    region 3 0 122 11 ~ "Set Up"          within 10s
press   down
expect  screen ~ "Import Wallet"
press   ok
wait    screen ~ "previously used from a"     within 10s
press   ok
wait    screen ~ "12 Words"                   within 10s
press   ok
wait    screen ~ "Enter your 12"              within 10s
press   ok
keytime 100ms 300ms
repeat  12
  wait  region 3 0 122 11 ~ "Enter Word #$N" within 10s
  nth   W "$MNEMONIC" "$N"
  include type-word.inc
end
keytime 150ms 700ms
# The device shows back what it took, two pages of six.
wait    screen ~ "you just entered"           within 10s
press   ok
wait    region 3 0 122 11 ~ "(1-6)"           within 10s
env     ENTERED ""
append  ENTERED region 0 12 62 38 words
append  ENTERED region 62 12 62 38 words
press   ok
wait    region 3 0 122 11 ~ "(7-12)"          within 10s
append  ENTERED region 0 12 62 38 words
append  ENTERED region 62 12 62 38 words
btc     mnemonic "$ENTERED" count 12
btc     address "$ENTERED" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
press   ok
# "You wallet is restored." in 3.0.0-3.8.0, "Your wallet ..." by 3.10.0.
wait    screen ~ "wallet is restored."        within 60s
press   ok
wait    region 3 0 122 11 ~ "Set PIN"         within 10s
press   ok
wait    region 3 0 122 11 ~ "Enter New PIN"   within 10s
include pin-1234.inc
wait    region 3 0 122 11 ~ "Enter New PIN Again" within 10s
include pin-1234.inc
include setup-done.inc
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=true pin_protection=true within 10s

# The end of the shared prefix: with a prefix cache (`wltemu matrix`,
# `wltemu script --prefix-state DIR`), the state here is kept and the
# scenarios that include this resume from it (docs/automation.md, "Prefix
# states").
checkpoint restored
