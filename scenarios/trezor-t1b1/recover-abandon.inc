# Trezor Model One: restore "abandon x11 about" (the BIP-39 test vector) by
# matrix recovery, natively: wltemu is the host (`trezor` steps), each
# grid is read off the OLED and answered with the keypad position of the
# cell holding the word asked for (1.3.6-1.4.2, which have no matrix
# recovery, ask for scrambled words instead: `trezor matrix` types the word
# each screen names). Shared by the scenarios that need a known seed.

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
# 1.6.1 and later ask "recover the device?" first; 1.5.x-1.6.0 go
# straight to the first grid.
repeat  60
  break if screen ~ "recover the device?"
  break if screen ~ "of your mnemonic"
  run   500ms
end
repeat  1
  break if screen ~ "of your mnemonic"
  press right
end
trezor  matrix $MNEMONIC
trezor  send   Initialize
trezor  expect Features initialized=true label=wltemu within 10s

# The end of the shared prefix: with a prefix cache (`wltemu matrix`,
# `wltemu script --prefix-state DIR`), the state here is kept and the
# scenarios that include this resume from it (docs/automation.md, "Prefix
# states").
checkpoint restored
