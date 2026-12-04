# Trezor Model One: clear signing of a Bitcoin (regtest) transaction.
#
# A private Bitcoin Core regtest node (tools/regtest.py, its own ports and
# datadir under $WLT_OUT) mines a coinbase to the device's first native
# segwit key of "abandon x11 about". `trezorctl btc sign-tx` spends it: 1 BTC
# to a fixed address, a 12 345 sat fee, the change back to the device. The
# device shows the payment (amount and address) and then the total and the
# fee; the scenario reads both screens off the OLED, checks them against what
# was asked, and confirms each with the button. The signed transaction must
# pass Bitcoin Core's testmempoolaccept and be mined; tools/regtest.py also
# checks the outputs, the fee and the witness signature itself with embit.
#
# Prerequisites (bitcoind, bitcoin-cli) and how to run: README.md.

include recover-abandon.inc

host start @node ${PYTHON:-python3} tools/regtest.py node
host run @addr ${TREZORCTL:-trezorctl} -p $BRIDGE btc get-address -c Regtest -n "m/84h/1h/0h/0/0" -t segwit
capture ADDR host @addr output
host run ${PYTHON:-python3} tools/verify.py mnemonic-address "$MNEMONIC" "m/84h/1h/0h/0/0" "$ADDR" --network regtest
host run @fund ${PYTHON:-python3} tools/regtest.py fund "$ADDR" "m/84h/1h/0h/0/0"
capture PAY_TO host @fund output

host start @sign sh -c '${TREZORCTL:-trezorctl} -p $BRIDGE btc sign-tx "$WLT_OUT/tx.json" > "$WLT_OUT/signed.txt"'

# The payment: "Confirm sending / 1 REGTEST to / <address on three lines>".
wait    screen ~ "Confirm sending"  within 60s
settle  300ms
png     sign-output.png
expect  screen ~ "1 REGTEST to"
expect  screen ~ "$PAY_TO"
press   right

# The total and the fee: "1.00012345 REGTEST / including fee: / 0.00012345 REGTEST".
wait    screen ~ "including fee:"  within 30s
settle  300ms
png     sign-fee.png
expect  screen ~ "1.00012345 REGTEST"
expect  screen ~ "0.00012345 REGTEST"
press   right

host wait @sign
expect  host @sign exit
host run @check ${PYTHON:-python3} tools/regtest.py check "$WLT_OUT/signed.txt"
expect  host @check output ~ "testmempoolaccept allowed"
expect  host @check output ~ "mined in block"
