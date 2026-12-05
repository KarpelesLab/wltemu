# Trezor Model One: restore "abandon x11 about" (the BIP-39 test vector) by
# matrix recovery, natively: wltemu is the host (`trezor` steps), each
# grid is read off the OLED and answered with the keypad position of the
# cell holding the word asked for. Shared by the scenarios that need a
# known seed.

model   trezor-t1b1
image   fw:1.14.3
font    trezor-t1b1.glyphs
seed    1

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

wait    screen lit  within 20s          # the home screen (its text varies by release)
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 10s
trezor  send   RecoveryDevice word_count=12 input_method=Matrix label=wltemu enforce_wordlist=true
wait    screen ~ "recover the device?" within 30s
press   right
trezor  matrix $MNEMONIC
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s
