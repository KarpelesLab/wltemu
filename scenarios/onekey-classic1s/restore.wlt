# OneKey Classic 1S: restore a wallet on the device.
#
# "Import Wallet" from the device's own setup: the 12 words of BIP-39's
# "abandon x11 about" test vector typed on the device letter by letter
# (`type-word.inc`), read back off the device's own summary, then the PIN.
# The BIP-84 and BIP-44 addresses are shown on the device with their paths
# and confirmed there, and checked against the vector, derived again by
# wltemu's own BIP-32 (`btc address`); then the BIP-84 account's extended
# public key.

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS show_display=true
wait    region 3 0 122 11 ~ "Bitcoin Address" within 30s
expect  screen ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
png     address-84.png
press   ok
wait    screen ~ "m/84'/0'/0'/0/0" within 10s
press   ok
trezor  expect Address address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu

trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS show_display=true
wait    screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA" within 30s
press   ok
wait    screen ~ "m/44'/0'/0'/0/0" within 10s
press   ok
trezor  expect Address address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA

trezor  send   GetPublicKey address_n=m/84h/0h/0h script_type=SPENDWITNESS
trezor  expect PublicKey within 30s
capture XPUB trezor xpub
btc     xpub "$MNEMONIC" m/84h/0h/0h $XPUB
png     restored.png
