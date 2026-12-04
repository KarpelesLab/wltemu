# Shared steps (`include recover-abandon.inc`): boot, bridge, and restore the
# BIP-39 test vector "abandon x11 about" through the device's matrix
# ("advanced") recovery, the only kind firmware 1.14.3 accepts.
#
# For each word the device draws a grid of letter ranges and the host answers
# with the keypad position of the cell that holds the word (7 8 9 / 4 5 6 /
# 1 2 3). The scenario reads the grid off the screen; tools/matrix.py picks
# the cell. trezorctl reads those keys from a terminal, so it runs under
# `script` for a pty.

model   trezor-t1b1
image   fw:1.14.3
font    trezor-t1b1.glyphs
seed    1

bridge  udp:0                       # sets $BRIDGE (udp:127.0.0.1:<port>)
host timeout 600s
env     MNEMONIC "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

wait    screen lit  within 20s        # the home screen (its text varies by release)
host run ${TREZORCTL:-trezorctl} -p $BRIDGE wait-for-emulator -t 60

host start @recover script -qfec "${TREZORCTL:-trezorctl} -p $BRIDGE device recover -w 12 -l wltemu" /dev/null
wait    screen ~ "recover the device?"  within 60s
press   right

# One key per grid until the prompt goes away.
repeat  300
  settle  300ms within 30s
  break if not screen ~ "of your mnemonic"
  capture GRID screen
  host run @pick ${PYTHON:-python3} tools/matrix.py "$GRID" "$MNEMONIC"
  capture KEY host @pick output
  mark
  host type @recover $KEY
  wait    screen changed  within 30s
end
host wait @recover
expect  host @recover exit
