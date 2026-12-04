# Trezor Model One: set up a new wallet.
#
# trezorctl asks for a new 12-word seed; the firmware generates it on the
# device (its TRNG plus the host's entropy), the buttons confirm, and the
# OLED shows the backup words twice. The scenario reads every word off the
# screen with the glyph matcher, checks the second pass matches the first,
# then asks the device for an address and checks, with an independent
# BIP-39/BIP-32 implementation, that the words read off the screen derive it.
#
# Prerequisites and how to run: scenarios/trezor-t1b1/README.md.

model   trezor-t1b1
image   fw:1.14.3
font    trezor-t1b1.glyphs
seed    1

bridge  udp:0                       # sets $BRIDGE (udp:127.0.0.1:<port>)
host timeout 300s

# The home screen, and the device seen over USB.
wait    screen lit  within 20s        # the home screen (its text varies by release)
host run ${TREZORCTL:-trezorctl} -p $BRIDGE wait-for-emulator -t 60

host start @setup ${TREZORCTL:-trezorctl} -p $BRIDGE device setup -t 128 -l wltemu
wait    screen ~ "create a new wallet?"   within 60s
press   right

# First pass: "Write down the seed / Nth word is: <word>".
env     WORDS ""
repeat  12
  wait    screen ~ "word is:"           within 30s
  settle  300ms
  expect  screen ~ "Write down the seed"
  append  WORDS region 24 31 80 20 nospace
  capture ORD region 18 16 110 10 nospace   # "1stwordis:", for the file name
  png     "word-$ORD.png"                     # to learn a glyph a run did not know
  press   right
end

# Second pass: "Please check the seed / Nth word is: <word>".
env     CHECK ""
repeat  12
  wait    screen ~ "Please check the seed" within 30s
  settle  300ms
  append  CHECK region 24 31 80 20 nospace
  press   right
end
host run test "$WORDS" = "$CHECK"

host wait @setup
expect  host @setup exit
png     onboarded.png

# The words on the screen are the device's seed: they derive the address
# the device reports.
host run @addr ${TREZORCTL:-trezorctl} -p $BRIDGE btc get-address -n "m/84h/0h/0h/0/0" -t segwit
capture ADDR host @addr output
host run ${PYTHON:-python3} tools/verify.py mnemonic-address "$WORDS" "m/84h/0h/0h/0/0" "$ADDR"
