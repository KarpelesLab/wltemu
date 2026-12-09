# Specter DIY: a new key generated on the device ("Generate new key"),
# its recovery phrase read off the display, and checked against what the
# device derives.
#
# From setup.inc (a PIN set, USB on, the main menu with no key): "Generate
# new key" shows twelve words drawn from the MCU's TRNG, read off the
# screen with the glyph font (`specter-diy.glyphs`, which also holds the
# phrase's lowercase letters: docs/wallets/specter.md "Driving the UI";
# the TRNG gives the same words on every run of the machine seed); Done
# loads the key. Then Settings, "Show recovery phrase" (the PIN asked
# again, on a keypad scrambled anew), the words shown again, "Show as QR
# code", "Plaintext": the phrase as a QR code on the display, read off
# the frame (`capture NAME qr`).
#
# Checked independently (outscript): the words read off the screen are a
# valid BIP-39 mnemonic; their master fingerprint, m/84h/0h/0h xpub and
# first receive address are the ones the device answers over USB; the
# phrase shown again and the one in the QR code derive the same
# fingerprint. About 30 s of virtual time after setup.inc's `usb-on`.

include setup.inc

keytime 200ms 800ms
env     PIN 1234

# -- "Generate new key": twelve words, read off the screen, Done --------------
touch   240 139                                   # Generate new key
settle  1s within 30s
png     new-phrase.png                            # "Your recovery phrase:", 12 words
capture WORDS region 60 105 175 34 nospace
append  WORDS region 60 139 175 34 nospace
append  WORDS region 60 173 175 34 nospace
append  WORDS region 60 207 175 34 nospace
append  WORDS region 60 241 175 34 nospace
append  WORDS region 60 275 175 34 nospace
append  WORDS region 60 309 175 34 nospace
append  WORDS region 60 343 175 34 nospace
append  WORDS region 60 377 175 34 nospace
append  WORDS region 60 411 175 34 nospace
append  WORDS region 60 445 175 34 nospace
append  WORDS region 60 479 175 34 nospace
btc     mnemonic "$WORDS" count 12
touch   355 734                                   # Done
# "Generating keys...": the dialog's top strip, until it goes.
wait    region 45 205 390 20 == 48a9f13a9ede839c within 20s
wait    region 45 205 390 20 != 48a9f13a9ede839c within 300s
settle  2s within 60s
png     keyed-menu.png                            # Wallets, ..., Settings
run     2s                                        # a tap as the menu settles is missed

# -- what the key is, over USB -------------------------------------------------
usb line fingerprint
capture FP usb
btc     fingerprint "$WORDS" $FP
usb line xpub m/84h/0h/0h
capture XPUB usb
btc     xpub "$WORDS" m/84h/0h/0h $XPUB
usb line showaddr wpkh m/84h/0h/0h/0/0
# A new key's first request makes its default wallet: "Processing host
# data..." for a few seconds, then the address with its QR code (a
# `bitcoin:` URI of the same address): waited for by reading it.
capture QRADDR qr within 60s
settle  1s within 30s
png     address.png
touch   240 734                                   # Close
capture ADDR usb within 5s
btc     address "$WORDS" m/84h/0h/0h/0/0 $ADDR
settle  1s within 20s
run     2s

# -- the phrase shown again, and as a QR code -----------------------------------
touch   240 739                                   # Settings
settle  1s within 30s
png     settings.png
touch   240 457                                   # Show recovery phrase
settle  1s within 30s
png     show-warning.png                          # "You need to confirm your PIN code"
touch   355 734                                   # Confirm
settle  1s within 30s
repeat 4
  char D $PIN $N
  tap-match $D region 0 220 160 120 region 160 220 160 120 region 320 220 160 120 region 0 340 160 120 region 160 340 160 120 region 320 340 160 120 region 0 460 160 120 region 160 460 160 120 region 320 460 160 120 region 160 580 160 120
end
touch   240 735                                   # Next
run     2s
settle  2s within 300s
png     phrase-again.png
capture AGAIN region 60 85 175 34 nospace
append  AGAIN region 60 119 175 34 nospace
append  AGAIN region 60 153 175 34 nospace
append  AGAIN region 60 187 175 34 nospace
append  AGAIN region 60 221 175 34 nospace
append  AGAIN region 60 255 175 34 nospace
append  AGAIN region 60 289 175 34 nospace
append  AGAIN region 60 323 175 34 nospace
append  AGAIN region 60 357 175 34 nospace
append  AGAIN region 60 391 175 34 nospace
append  AGAIN region 60 425 175 34 nospace
append  AGAIN region 60 459 175 34 nospace
btc     fingerprint "$AGAIN" $FP
touch   240 544                                   # Show as QR code
settle  1s within 30s
png     encoding.png                              # SeedQR, Compact SeedQR, Plaintext
touch   240 302                                   # Plaintext
settle  1s within 30s
png     phrase-qr.png
capture QRWORDS qr
btc     fingerprint "$QRWORDS" $FP
