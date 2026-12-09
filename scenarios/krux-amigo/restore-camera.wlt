# Krux on the Maix Amigo: load the BIP-39 test mnemonic through the
# camera, as a QR code of its words, and check the fingerprint and the
# first native-segwit receive address it shows against the words. Every
# step is a tap on the touch panel.
#
# The real boot chain (boot ROM, Kboot, MaixPy) from a freshly flashed NOR
# to the loaded wallet is `load-abandon.inc`. The font is learned from this
# board's screens (`krux-amigo.glyphs`, kept out of the repository:
# docs/automation.md, "Reading text"); docs/wallets/krux.md has how.
#
# The words are BIP-39's test mnemonic "abandon x11 about": the
# fingerprint (read off the words screen) and the first BIP-84 address
# (read as text and from its QR code) are checked by `btc` steps, not
# compared with constants.
#
#   wltemu script scenarios/krux-amigo/restore-camera.wlt
#
# About 15 s of virtual time.

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include load-abandon.inc
png     krux-amigo-loaded.png
include address.inc
png     krux-amigo-address.png
btc     address $WORDS m/84h/0h/0h/0/0 $A1$A2$A3
capture QA qr
btc     address $WORDS m/84h/0h/0h/0/0 $QA
