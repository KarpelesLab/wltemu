# Coldcard Q, stock 1.5.3Q (factory image): restore BIP-39's test mnemonic
# "abandon ... about" (12 words) by scanning it. The unit leaves the factory
# (factory.inc), gets its PIN (pin.inc), and at the Empty Wallet menu the
# QR key opens the scanner ("Scan XPRV/Words/Codex32, or CANCEL"); the
# words as text are held up to the scanner module (`qr`, the protocol-level
# model in src/wallet/coldcard/qr.rs). The fingerprint the unit then shows
# must be 73C5DA0A, the published one, derived again by wltemu (outscript).
#
#   wltemu script scenarios/coldcard-q1/restore-qr.wlt --out /tmp/q1-restore \
#       [--prefix-state ~/.cache/wltemu/prefix]

model   coldcard-q1
image   fw:1.5.3Q:factory
font    coldcard-q1.glyphs

include factory.inc
include pin.inc
checkpoint q1-blank

env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

include restore-qr.inc
checkpoint q1-abandon
include identity.inc
btc     fingerprint "$WORDS" "$FP"
