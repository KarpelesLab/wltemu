# CatCard on the Mk3 board, over USB: first in its own protocol (CatCard
# docs/USB.md, "The protocol"), then, switched to its ckcc USB mode, in
# Coinkite's (hw-reference usb-ckcc-protocol.md, spoken by wltemu's `ckcc`
# steps).
#
# The stock v3.0.6 bootloader provisions SE1 and hands over; CatCard
# attaches the OTG core and enumerates as 39F2:0401 (its 118-byte
# configuration descriptor in one control transfer: rsemu#228, fixed in
# rsemu 0.0.31). At its "No PIN set" screen it answers `Ping` (0x0001,
# payload echoed) and `Identify` (0x0002: protocol version, board,
# firmware version) in the clear. Framing: a START report is kind 01, seq,
# u16 opcode/status, u32 length (little-endian), payload; the reply's
# status 0000 is Ok. `usb expect` takes its hex as one word.
#
# Then a person chooses PIN 12-3456, logs in, makes a 12-word wallet from
# the device's TRNGs (its quiz answered off the screen), and picks Settings -> Hardware
# On/Off -> USB mode -> ckcc ("computers will see it as a Coldcard"); the
# device re-enumerates as D13E:CC10 and a desktop wallet's ckcc session
# runs: `ncry` v1 and `mypb`, `vers`, `ping`, the BIP-84 account xpub. The
# fingerprint and the xpubs are checked against the words
# (wltemu::drive::btc), which were read off the screen on 2026-12-10: the
# TRNGs are seeded, so this machine seed always draws them.
#
# Most keys are pressed on timing, checked at the quiz and at "Wallet
# created" against the screen (`catcard-mk3.glyphs`, made from CatCard's
# font tables) and at times against screenshots (the png steps); the USB
# replies are what is checked.
#
# Both halves come from the firmware cache: CatCard 7.0.0-beta1 from its
# GitHub release (TibaneLabs/catcard, the plain build: every chain, no
# games) and the stock v3.0.6 release, whose bootloader element it runs on
# (docs/firmware.md, "CatCard").
#
#   wltemu script scenarios/coldcard-mk3-catcard-usb.wlt --out /tmp/catcard-usb

model      coldcard-mk3
font       catcard-mk3.glyphs
image      fw:7.0.0-beta1
bootloader fw:3.0.6

include coldcard-mk3-catcard-wallet.inc
# "Wallet created": the home menu (Sign, Addresses, Utils, Derive,
# Settings, Help), "Mstr [5DB1E991]".
press ok
run 3s
press 8
press 8
press 8
press 8
press 8
run 500ms
# Settings (Login, Passphrase, Multisig, Idle timeout, Display units, Max
# network fee, SLIP-132 export, Hardware On/Off, Menu wrapping, Chains):
# down to Chains and back up to Hardware On/Off -> USB mode -> ckcc
# (second), "computers will see it as a Coldcard", confirmed: "saved".
press 5
run 300ms
press ok
run 2s
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 5
press 5
run 300ms
press ok
run 2s
press ok
run 2s
press 8
run 300ms
press ok
run 3s
run 5s
png     catcard-usb-mode.png
press ok
run 5s
diag
# Back to the home menu: requests that need the seed are served from it.
press   x
run     1s
press   x
run     1s
press   x
run     1s

ckcc    start
ckcc    expect mypb xfp=5db1e991 within 20s
btc     fingerprint "$WORDS" 5db1e991
capture MASTER ckcc xpub
btc     xpub "$WORDS" m "$MASTER"
ckcc    send vers
ckcc    expect asci within 20s
capture VERS ckcc text
ckcc    send ping hex:0102
ckcc    expect biny data=0102 within 20s
ckcc    xpub m/84h/0h/0h
ckcc    expect xpub within 30s
capture XPUB ckcc xpub
btc     xpub "$WORDS" m/84h/0h/0h "$XPUB"
diag
