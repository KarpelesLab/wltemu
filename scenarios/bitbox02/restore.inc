# BitBox02 (the ATECC608A, model bitbox02): restore "abandon x11 about"
# on the device through to the end: the words typed on its keyboard, the
# device password (`wltemu`, on the lowercase keyboard an ATECC unit opens
# on) typed twice, the password stretched with the ATECC608's KDF (rsemu
# 0.0.29, rsemu#194). Shared by the scenarios that need a known seed on this
# model. About 165 s of virtual time, 5 min of host time.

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
# The password stretched on the ATECC608 (KDF), the seed stored: done.
run     500ms
bitbox expect success within 120s
bitbox send device_info
bitbox expect device_info initialized=true securechip_model=ATECC608A within 5s
