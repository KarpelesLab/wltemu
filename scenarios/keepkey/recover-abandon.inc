# KeepKey: restore "abandon x11 about" (the BIP-39 test vector) by cipher
# recovery, natively: wltemu is the host (`trezor` steps). For every letter
# the device asks for, it draws a fresh substitution cipher (the alphabet
# over a scrambled one); `trezor cipher` reads it off the OLED and answers
# `CharacterAck` with the word's next letter through it: the first four
# letters of each word (the device completes it), a space between words,
# `done` after the last. Shared by the scenarios that need a known seed.

model      keepkey-k1-14
image      fw:7.14.2
bootloader auto
font       keepkey-k1-14.glyphs
seed       1

env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

wait    screen lit  within 20s
trezor  start
trezor  send   Initialize
trezor  expect Features initialized=false within 10s
trezor  send   RecoveryDevice word_count=12 label=wltemu enforce_wordlist=true
wait    screen ~ "substitution cipher" within 30s
settle  800ms within 20s
hold    confirm
run     1200ms
release confirm
trezor  cipher $MNEMONIC
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s
