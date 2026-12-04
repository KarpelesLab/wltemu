# Trezor Model One: restore a known seed phrase.
#
# The BIP-39 test vector "abandon x11 about" goes in through the device's
# matrix recovery (recover-abandon.inc: the scenario reads each grid off the
# OLED and answers it), then the device's addresses and account xpub must be
# the vector's: BIP-84 and BIP-44 published test vectors, and an
# independent derivation with embit (tools/verify.py).
#
# Prerequisites and how to run: scenarios/trezor-t1b1/README.md.

include recover-abandon.inc
png     restored.png

host run @a84 ${TREZORCTL:-trezorctl} -p $BRIDGE btc get-address -n "m/84h/0h/0h/0/0" -t segwit
expect  host @a84 output ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
host run @a44 ${TREZORCTL:-trezorctl} -p $BRIDGE btc get-address -n "m/44h/0h/0h/0/0"
expect  host @a44 output ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA"
host run @xpub ${TREZORCTL:-trezorctl} -p $BRIDGE btc get-public-node -n "m/84h/0h/0h" -t segwit
expect  host @xpub output ~ "zpub6rFR7y4Q2AijBEqTUquhVz398htDFrtymD9xYYfG1m4wAcvPhXNfE3EfH1r1ADqtfSdVCToUG868RvUUkgDKf31mGDtKsAYz2oz2AGutZYs"
capture XPUB host @xpub output
host run ${PYTHON:-python3} tools/verify.py mnemonic-xpub "$MNEMONIC" "m/84h/0h/0h" "$XPUB"
capture ADDR host @a84 output
host run ${PYTHON:-python3} tools/verify.py mnemonic-address "$MNEMONIC" "m/84h/0h/0h/0/0" "$ADDR"
