# KeepKey: restore a known seed, check what it derives.
#
# "abandon x11 about" restored (recover-abandon.inc: by cipher, or by
# scrambled words before 6.3),
# then the BIP-84 and BIP-44 first receive addresses, each shown on the
# OLED and confirmed there, and the BIP-84 account key. Checked against the
# published BIP-84/BIP-44 vectors, and derived again from the mnemonic by
# wltemu's own BIP-32 (`btc` steps), not by KeepKey code.

include recover-abandon.inc

# Releases up to 5.7.0 have no native segwit: asked for SPENDWITNESS, they draw
# and answer the P2PKH address of the path (1JaUQDVNRdhfNsVncGkXedaPSM5Gc54Hso),
# checked as that; every later release the BIP-84 vector.
env     KIND p2pkh
mark    screen
trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS show_display=true
wait    screen changed within 30s
# Until the address is drawn: 5.11.0 fades the home screen out and
# leaves the panel dark for about a second first, longer than a settle
# (four 16 KiB flash sector erases: docs/wallets/keepkey.md).
repeat  300
  break if screen ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
  break if screen ~ "dhfNsVncGkXed"
  run     100ms
end
settle  800ms within 30s
png     address-84.png
repeat  1
  break if not screen ~ "bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu"
  env     KIND p2wpkh
end
include confirm.inc
trezor  expect Address within 30s
capture ADDR84 trezor address
btc     address "$MNEMONIC" m/84h/0h/0h/0/0 $ADDR84 script $KIND

trezor  send   GetAddress address_n=m/44h/0h/0h/0/0 script_type=SPENDADDRESS show_display=true
wait    screen ~ "1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA" within 30s
settle  800ms within 30s
png     address-44.png
include confirm.inc
trezor  expect Address address=1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA within 30s
btc     address "$MNEMONIC" m/44h/0h/0h/0/0 1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA

trezor  send   GetPublicKey address_n=m/84h/0h/0h script_type=SPENDWITNESS
trezor  expect PublicKey within 30s
capture XPUB trezor xpub
btc     xpub "$MNEMONIC" m/84h/0h/0h $XPUB
png     restored.png
