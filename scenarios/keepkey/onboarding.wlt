# KeepKey: onboarding, a new wallet.
#
# `ResetDevice` (12 words); the seed is generated on the device from its
# TRNG and the host's entropy (`EntropyAck`; fixed here, so a run is
# reproducible with `seed`). The backup words are read off the OLED, page by
# page, each page confirmed by holding the button. Checked by wltemu's own
# BIP-39/32: the words are a valid mnemonic and derive the address the
# device then reports.

model      keepkey-k1-14
image      fw:7.14.2
bootloader auto
font       keepkey-k1-14.glyphs
seed       1

wait    screen lit  within 20s
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 10s
trezor  send   ResetDevice strength=128 label=wltemu
trezor  expect EntropyRequest within 30s
trezor  send   EntropyAck entropy=hex:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
wait    screen ~ "recovery seed will only be shown" within 30s
settle  800ms within 20s
png     backup-intro.png
hold    confirm
run     1200ms
release confirm
# Pages of four or five numbered words ("1.essence 2.sport"), read from the
# left half of the panel (docs/wallets/keepkey.md, *Open questions*: the
# right half shows the same, inverted), each held to go on, until Success.
env     WORDS ""
repeat  8
  settle  800ms within 20s
  break if trezor received Success
  append  WORDS region 0 24 128 40 words
  png     backup-$N.png
  hold    confirm
  run     1200ms
  release confirm
end
trezor  expect Success within 30s
btc     mnemonic "$WORDS" count 12
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$WORDS" m/44h/0h/0h/0/0 $ADDR
png     onboarded.png
