# OneKey Pro: restore a wallet on the device.
#
# From a blank board (`factory.inc`, then the application's first screen),
# a PIN (1234), then "Import Wallet", "Recovery Phrase", 12 Words, and
# BIP-39's "abandon x11 about" test vector typed on the device's keyboard
# a letter at a time (`recover-abandon.inc`, `type-word.inc`); "Wallet is
# Ready", the lock screen and the PIN (`unlock.inc`). Then over USB (the
# Trezor wire protocol) the BIP-84 and BIP-44 addresses and the BIP-84
# account's extended public key, checked against the vector by wltemu's
# own BIP-32 (`btc`).

include recover-abandon.inc

# Over USB (the Trezor wire protocol): the vector's addresses and account.
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA
trezor  send   GetPublicKey address_n=m/84h/0h/0h script_type=SPENDWITNESS
trezor  expect PublicKey within 30s
capture XPUB trezor xpub
btc     xpub "$MNEMONIC" m/84h/0h/0h $XPUB
