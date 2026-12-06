# Coldcard Mk3, stock v4.2.0, driven over USB as a desktop wallet drives it:
# Coinkite's ckcc protocol (hw-reference usb-ckcc-protocol.md), spoken by
# wltemu itself (`ckcc` steps, src/drive/ckcc.rs), on the "abandon ...
# about" wallet (restore-abandon.inc).
#
#  1. the encrypted link: ncry (secp256k1 ECDH, AES-256-CTR); the device's
#     mypb carries its master fingerprint and xpub, and `mitm` has it sign
#     the session key with that master key (checked here);
#  2. version and chain over the link;
#  3. xpub at BIP-84's account path, checked against the words;
#  4. an address shown on the screen and returned (`show`), checked;
#  5. a message signed after an OK on the device (`smsg`/`smok`), checked
#     as Bitcoin Core's verifymessage would;
#  6. unsigned.psbt uploaded, reviewed and approved on the device, the
#     signed PSBT downloaded (`upld`/`stxn`/`stok`/`dwld`), finalized and
#     checked here: its input verifies against the output it spends;
#     then again with FINALIZE, and the device returns the final
#     transaction, checked the same way;
#  7. the passphrase "TREZOR" applied (`pass`/`pwok`) after an OK on the
#     device; the new master xpub is the one the words and it derive.
#
#   wltemu script scenarios/coldcard-mk3/usb.wlt --out /tmp/mk3-usb \
#       [--prefix-state ~/.cache/wltemu/prefix]
#
# With a prefix cache the factory flow, the PIN and the restore run once
# (`checkpoint mk3-abandon`, shared by every scenario here) and later runs
# resume there (docs/automation.md, "Prefix states").
#
# Needs rsemu#160, #162 (stop-gap in wltemu) and #165: README.md.

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

include factory.inc
include pin.inc
include restore-abandon.inc
checkpoint mk3-abandon

env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

# 1. The link.
ckcc    start
ckcc    expect mypb xfp=73c5da0a within 30s
capture MASTER ckcc xpub
btc     xpub "$WORDS" m "$MASTER"
ckcc    mitm
ckcc    expect mitm within 30s

# 2. What it is.
ckcc    send vers
ckcc    expect asci within 10s
capture VERS ckcc text
ckcc    send blkc
ckcc    expect asci text=BTC within 10s

# 3. An account xpub.
ckcc    xpub m/84h/0h/0h
ckcc    expect xpub within 30s
capture XPUB ckcc xpub
btc     xpub "$WORDS" m/84h/0h/0h "$XPUB"

# 4. An address, shown on the device.
ckcc    addr m/84h/0h/0h/0/0 p2wpkh
ckcc    expect addr address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
# The address in three lines of a fixed-pitch font, read as bands.
wait    region 0 20 122 14 ~ "bc1qcr8te4kr609gc" within 10s
expect  region 0 33 122 14 ~ "awutmrza0j4xv80jy"
expect  region 0 46 60 14 ~ "8z306fyu"
png     usb-address.png
press   ok
settle  500ms within 10s

# 5. A message, signed once the device's OK is given.
# "Ok to sign this?", the message, then (scrolled to) the path and the
# address it signs with. Answered as a person does: read to the end, OK,
# and OK again if the first press came before the story listened.
ckcc    msg m/84h/0h/0h/0/0 p2wpkh Hello from wltemu
wait    region 0 0 122 14 ~ "Ok to sign this?"  within 30s
settle  500ms within 10s
png     usb-message.png
repeat  6
  press   8
  settle  200ms within 5s
end
png     usb-message-end.png
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 14 ~ "Ok to sign this?"
  end
  break if not region 0 0 122 14 ~ "Ok to sign this?"
end
ckcc    expect msg address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 60s
capture SIG ckcc signature
btc     message bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu "$SIG" "Hello from wltemu"

# 6. A PSBT, reviewed and signed on the device.
ckcc    sign-psbt unsigned.psbt
wait    region 0 0 122 17 ~ "TO SEND?"          within 60s
settle  500ms within 10s
expect  region 0 20 122 13 ~ "0.00060000 BTC"
png     usb-sign-review.png
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 17 ~ "TO SEND?"
  end
  break if not region 0 0 122 17 ~ "TO SEND?"
end
ckcc    expect psbt within 120s
capture SIGNED ckcc psbt:base64
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
png     usb-signed.png

# 6b. The same PSBT with `stxn`'s FINALIZE flag (§3.3): approved the same
# way, and what comes back is the final transaction itself, not a PSBT.
ckcc    sign-psbt unsigned.psbt finalize
wait    region 0 0 122 17 ~ "TO SEND?"          within 60s
settle  500ms within 10s
expect  region 0 20 122 13 ~ "0.00060000 BTC"
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 17 ~ "TO SEND?"
  end
  break if not region 0 0 122 17 ~ "TO SEND?"
end
ckcc    expect tx within 120s
capture FINALTX ckcc tx
btc     tx "$FINALTX" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
png     usb-finalized.png

# 7. A passphrase, applied over USB once the device's OK is given.
mark
ckcc    passphrase TREZOR
wait    screen changed                          within 30s
settle  1s within 10s
png     usb-passphrase.png
press   ok
ckcc    expect pass within 60s
capture PPXPUB ckcc xpub
btc     xpub "$WORDS" m "$PPXPUB" passphrase TREZOR
