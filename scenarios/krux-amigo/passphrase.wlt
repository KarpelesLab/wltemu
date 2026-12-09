# Krux on the Maix Amigo: "abandon x11 about" with the BIP-39 passphrase
# TREZOR, typed on Krux's on-screen keypad by tapping its keys. The
# passphrase seed's fingerprint is read off the screen where Krux shows it
# after the passphrase, and its first receive address read off the
# address screen as text and from its QR code, each checked against the
# words and the passphrase (the values are computed by the `btc` steps,
# not compared with constants).
#
# The keypad (Krux's `Keypad`: 30 cells, five a row, 64 pixels square from
# row 83) holds a keyset, then "ABC" (the next keyset), "<", "Esc" and
# "Go", each row left to right ("a b c d e"; Go bottom right, as Krux
# lays it out: docs/wallets/krux.md, "The panel's mirror"). Columns at x
# 36, 98, 160, 222, 284; rows at y 114, 178, 242, 306, 370, 434.
#
#   wltemu script scenarios/krux-amigo/passphrase.wlt [--prefix-state DIR]

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

include words-abandon.inc

# The wallet card: Passphrase (its second band) -> Type BIP39 Passphrase.
touch   160 257
wait    screen ~ "Type BIP39"             within 10s
settle  700ms                             within 10s
touch   160 80
wait    screen ~ "Passphrase"             within 10s
settle  700ms                             within 10s
png     krux-amigo-keypad.png

# "ABC": upper case.
touch   98 434
wait    screen ~ "swipe"                  within 10s
settle  700ms                             within 10s
png     krux-amigo-keypad-upper.png
# T, R, E, Z, O, R.
touch   284 306
settle  500ms                             within 10s
touch   160 306
settle  500ms                             within 10s
touch   284 114
settle  500ms                             within 10s
touch   36 434
settle  500ms                             within 10s
touch   284 242
settle  500ms                             within 10s
touch   160 306
settle  500ms                             within 10s
png     krux-amigo-keypad-trezor.png
expect  screen ~ "TREZOR"
# Go.
touch   284 434

# The passphrase seed's fingerprint and the passphrase, then Proceed (Yes).
wait    screen ~ "Passphrase (6):"      within 30s
settle  700ms                             within 10s
png     krux-amigo-passphrase.png
expect  screen ~ "TREZOR"
capture PFP region 120 10 120 24 nospace
btc     fingerprint $WORDS $PFP passphrase TREZOR
touch   240 443

# Back on the wallet card, with the passphrase: Load Wallet.
wait    screen ~ "Load Wallet"            within 30s
settle  700ms                             within 10s
png     krux-amigo-passphrase-card.png
expect  region 20 10 280 120 ~ "Passphrase (6)"
touch   160 171
wait    screen ~ "Backup Mnemonic"        within 60s
settle  700ms                             within 10s

# The first receive address of the passphrase wallet, as text and from its
# QR code.
include address.inc
png     krux-amigo-passphrase-address.png
btc     address $WORDS m/84h/0h/0h/0/0 $A1$A2$A3 passphrase TREZOR
capture QA qr
btc     address $WORDS m/84h/0h/0h/0/0 $QA passphrase TREZOR
