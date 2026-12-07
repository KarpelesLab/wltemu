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

include usb-enable.inc

# 1. The link, version 3.
ckcc    start v3
ckcc    expect mypb xfp=73c5da0a within 30s
include usb-checks.inc
