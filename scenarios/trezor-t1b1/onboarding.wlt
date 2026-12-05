# Trezor Model One: onboarding, a new wallet.
#
# `ResetDevice` (12 words); the seed is generated on the device from its
# TRNG and the host's entropy (`EntropyAck`; fixed here, so a run is
# reproducible with `seed`), and the backup words are read off the OLED,
# both passes, and must agree. Checked by wltemu's own BIP-39/32: the words
# are a valid mnemonic and derive the address the device then reports.

model   trezor-t1b1
image   fw:1.14.3
font    trezor-t1b1.glyphs
seed    1

wait    screen lit  within 20s
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 10s
trezor  send   ResetDevice strength=128 label=wltemu
# 1.7 and later ask "create a new wallet?"; older releases go straight
# to EntropyRequest.
repeat  60
  break if screen ~ "create a new wallet?"
  break if trezor received EntropyRequest
  run   500ms
end
repeat  1
  break if trezor received EntropyRequest
  press right
end
trezor  expect EntropyRequest within 30s
trezor  send   EntropyAck entropy=hex:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08
env     WORDS ""
repeat  12
  wait    screen ~ "word is:"           within 30s
  settle  300ms
  expect  screen ~ "Write down the seed"
  append  WORDS region 24 31 80 20 or 0 26 128 24 nospace   # on a bar (1.10+), or large on the panel
  capture ORD region 18 16 110 10 nospace   # "1stwordis:", for the file name
  png     "word-$ORD.png"                     # to learn a glyph a run did not know
  press   right
end
env     CHECK ""
repeat  12
  wait    screen ~ "check the seed" within 30s
  settle  300ms
  append  CHECK region 24 31 80 20 or 0 26 128 24 nospace
  press   right
end
trezor  expect Success within 30s
btc     mnemonic "$WORDS" count 12
btc     mnemonic "$CHECK" count 12
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s
# BIP-44 (legacy): every release can show it (1.5.x has no native segwit).
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address within 30s
capture ADDR trezor address
btc     address "$WORDS" m/44h/0h/0h/0/0 $ADDR
png     onboarded.png
