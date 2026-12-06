# KeepKey: restore a known seed, check what it derives.
#
# "abandon x11 about" restored by cipher recovery (recover-abandon.inc),
# then the BIP-84 and BIP-44 first receive addresses, each shown on the
# OLED and confirmed there, and the BIP-84 account key. Checked against the
# published BIP-84/BIP-44 vectors, and derived again from the mnemonic by
# wltemu's own BIP-32 (`btc` steps), not by KeepKey code.

include recover-abandon.inc

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS show_display=true
wait    screen ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu" within 30s
settle  800ms within 30s
png     address-84.png
hold    confirm
run     1200ms
release confirm
trezor  expect Address address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu

trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS show_display=true
wait    screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA" within 30s
settle  800ms within 30s
png     address-44.png
hold    confirm
run     1200ms
release confirm
trezor  expect Address address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA

trezor  send   GetPublicKey address_n=m/84h/0h/0h script_type=SPENDWITNESS
trezor  expect PublicKey within 30s
capture XPUB trezor xpub
btc     xpub "$MNEMONIC" m/84h/0h/0h $XPUB
png     restored.png
