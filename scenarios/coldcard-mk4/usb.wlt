# Coldcard Mk4, stock v5.6.3 (factory image), driven over USB as a desktop
# wallet drives it: Coinkite's ckcc protocol (hw-reference
# usb-ckcc-protocol.md), spoken by wltemu itself (`ckcc` steps,
# src/drive/ckcc.rs), on the "abandon ... about" wallet
# (restore-abandon.inc), over the **version 3** link: per-direction AES-CTR
# keys from HKDF, every message HMAC-tagged (§2.4-§2.6).
#
#  0. USB on: v5.6 switches it off with the first seed ("Welcome! ... USB
#     disabled", welcome.inc); Settings -> Hardware On/Off -> USB Port ->
#     Default On;
#  1. the v3 link (`ncry` 3); the device's mypb carries its master
#     fingerprint and xpub, and `mitm` has it sign the session key with
#     that master key (checked here);
#  2. version and chain over the link;
#  3. xpub at BIP-84's account path, checked against the words;
#  4. an address shown on the screen and returned (`show`), checked;
#  5. unsigned.psbt uploaded, reviewed and approved on the device, the
#     signed PSBT downloaded (`upld`/`stxn`/`stok`/`dwld`), finalized and
#     checked here: its input verifies against the output it spends.
#
#   wltemu script scenarios/coldcard-mk4/usb.wlt --out /tmp/mk4-usb \
#       [--prefix-state ~/.cache/wltemu/prefix]

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc
include pin.inc
checkpoint mk4-blank
include restore-abandon.inc
checkpoint mk4-abandon

env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

# 0. Settings (fifth on the main menu) -> Hardware On/Off (second) -> USB
# Port (first): a chooser, "Default On" above "Disable USB", which is
# ticked; 5 moves up.
run     500ms
repeat  12
  break if region 0 0 122 64 ~ ">Settings"
  press   8
  settle  300ms within 5s
end
press   ok
wait    region 0 0 122 64 ~ "Hardware On/Off"   within 10s
run     300ms
press   8
settle  300ms within 5s
press   ok
wait    region 0 0 122 64 ~ "USB Port"          within 10s
run     300ms
press   ok
wait    region 0 0 122 64 ~ "Default On"        within 10s
run     300ms
press   5
settle  300ms within 5s
expect  region 0 0 122 17 ~ ">Default On"
press   ok
settle  500ms within 10s
# The host enumerates the device again.
run     3s

# 1. The link, version 3.
ckcc    start v3
ckcc    expect mypb xfp=73c5da0a within 30s
capture MASTER ckcc xpub
btc     xpub "$WORDS" m "$MASTER"
ckcc    mitm
ckcc    expect mitm within 30s

# 2. What it is: date, version, bootloader, build, hardware.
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

# 4. An address, shown on the device: "Address:" over lines of a
# fixed-pitch font, read as bands.
ckcc    addr m/84h/0h/0h/0/0 p2wpkh
ckcc    expect addr address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
wait    region 0 21 122 15 ~ "bc1qcr8te4kr"      within 10s
expect  region 0 36 122 15 ~ "609gcawutmrz"
expect  region 0 51 122 13 ~ "a0j4xv80jy8z"
png     usb-address.png
press   ok
settle  500ms within 10s

# 5. A PSBT, reviewed and signed on the device.
ckcc    sign-psbt unsigned.psbt
wait    region 0 0 122 17 ~ "TO SEND?"          within 60s
settle  500ms within 10s
expect  region 0 34 122 13 ~ "0.00060000 BTC"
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
