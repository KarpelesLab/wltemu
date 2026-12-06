# Trezor Safe 5: restore a known seed, check what it derives.
#
# "abandon x11 about" entered on the device's multi-tap keyboard
# (recover-abandon.inc), then the BIP-84 and BIP-44 first receive
# addresses and the BIP-84 account key: the published vectors, derived
# again from the mnemonic by wltemu's own BIP-32 (`btc` steps).

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
trezor  expect Address address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 60s
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS
trezor  expect Address address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 60s
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA
trezor  send   GetPublicKey address_n=m/84h/0h/0h script_type=SPENDWITNESS
trezor  expect PublicKey within 60s
capture XPUB trezor xpub
btc     xpub "$MNEMONIC" m/84h/0h/0h $XPUB
png     restored.png
