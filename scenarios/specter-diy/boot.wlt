# Specter DIY: the published initial firmware, from an empty board to the
# main firmware's first screen.
#
# First boot: the start-up code and the bootloader (real ones, out of the
# image) set read protection level 1 and ask for a power cycle, as the
# device does. After it the bootloader checks and starts the main firmware,
# which creates its file system in internal flash and asks for a PIN on a
# scrambled keypad (the order comes from the MCU's TRNG, so it is the same
# on every run of the same machine seed). Screens are checked by hash: no
# glyph font for the Specter's anti-aliased fonts yet.
#
# About 16 s of virtual time, most of it the bootloader's check and the
# first start's file systems (docs/wallets/specter.md, *Boot timeline*).

model   specter-diy
image   fw:1.10.5

wait    screen == 438b9ea39f0cdc03 within 5s     # "Read protection is now: Level 1"
png     read-protection.png
replug
wait    screen == 2756cac50916876c within 200s   # "Choose your PIN code"
png     choose-pin.png
