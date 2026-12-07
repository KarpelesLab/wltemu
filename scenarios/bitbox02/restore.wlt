# BitBox02: restore "abandon x11 about" on the device, driven over USB by
# the scenario's own BitBox host (no BitBoxApp), then check what the device
# derives against an independent BIP-32 derivation. DRAFT: stops at the
# secure chip's KDF, which rsemu does not model yet (rsemu#194).
#
# The released firmware direct-booted on rsemu's `bitbox02` board, the unit
# factory-installed (docs/wallets/bitbox02.md). The sliders are touched on
# the picture: the upper half is the slider above the glass, the lower half
# the one below. Taps are 200 ms down and 800 ms apart.

model   bitbox02
image   fw:9.29.0
keytime 200ms 800ms
env     WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

# -- first start: which way up ---------------------------------------------------
wait    screen != 0000000000000000 within 5s
run     2s
png     orientation.png                             # "Tap this side", twice
touch   64 60                                       # the side the right way up
run     1s
png     see-the-app.png                             # "See the BitBoxApp"

# -- the host: device info, session reset, pairing -----------------------------
bitbox start
bitbox info
bitbox expect info version=v9.29.0 edition=1 initialized=false within 2s
bitbox reset
bitbox expect reset within 2s
bitbox pair
run     2s
png     pairing-code.png                            # the code the host shows too
touch   122 4                                       # confirm (top right)
bitbox expect paired confirmed=true within 10s
bitbox send device_info
bitbox expect device_info securechip_model=ATECC608A within 5s   # not initialized: proto3 leaves false out

# -- restore from the recovery words, entered on the device ------------------------
bitbox send restore_from_mnemonic timestamp=1700000000 timezone_offset=0
run     2s
png     how-many-words.png                          # "How many words? 12 | 24"
touch   10 60                                       # 12
run     1s
touch   122 4                                       # "Enter 12 words" OK
run     1s
bitbox words $WORDS                                 # typed, each confirmed
run     2s
png     set-password.png

# -- the device password, typed twice; each entry confirmed by holding both
# sliders at once until the arrows meet ------------------------------------------
bitbox type wltemu
png     password.png
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     1s
png     repeat-password.png                         # "Repeat password"
bitbox type wltemu
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
# STOP (rsemu#194): the password stretch asks the secure chip for KDF, which
# rsemu's ATECC608 does not model; the device shows "Error SecureChip(210)"
# and answers the host with a generic error. When this changes, the checks
# below take over.
run     500ms
png     securechip-error.png
bitbox expect error code=103 within 60s

# Next, once rsemu#194 is fixed:
#   bitbox expect success within 60s
#   bitbox send device_info
#   bitbox expect device_info initialized=true within 5s
#   bitbox send fingerprint
#   bitbox expect fingerprint within 10s
#   btc     fingerprint "$WORDS" $BITBOX_FINGERPRINT
#   bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h xpub_type=XPUB display=false
#   bitbox expect pub within 10s
#   btc     xpub "$WORDS" m/84h/0h/0h $BITBOX_PUB
