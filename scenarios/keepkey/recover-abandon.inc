# KeepKey: restore "abandon x11 about" (the BIP-39 test vector) natively:
# wltemu is the host (`trezor` steps). Shared by the scenarios that need a
# known seed. The release decides how the words go in:
#
# - 6.3 and later, cipher recovery: for every letter the device asks for,
#   it draws a fresh substitution cipher (the alphabet over a scrambled
#   one); `trezor cipher` reads it off the OLED and answers `CharacterAck`
#   with the word's next letter through it: the first four letters of each
#   word (the device completes it), a space between words, `done` after
#   the last.
# - 6.2.2 and before, scrambled words typed on the host: 24 steps, each
#   naming a word to type, a decoy outright ("Enter the word "nose".") or
#   one of the seed by its place ("Enter the 12th word of your recovery
#   sentence."); the same step reads it and answers `WordAck`.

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
# An intro to confirm: "... substitution cipher ..." from 6.3, "When
# entering your recovery seed, enter the words in the order that the
# device asks for them" before.
repeat  300
  break if screen ~ "substitution cipher"
  break if screen ~ "recoveryseed"
  run     100ms
end
settle  800ms within 20s
png     recovery-intro.png
include confirm.inc
trezor  cipher $MNEMONIC
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s

# The end of the shared prefix: with a prefix cache (`wltemu matrix`,
# `wltemu script --prefix-state DIR`), the state here is kept and the
# scenarios that include this resume from it (docs/automation.md, "Prefix
# states").
checkpoint restored
