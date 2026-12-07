# BitBox02 (multi edition) with the OPTIGA Trust M: FIDO U2F on the
# second HID interface, spoken natively (`drive::bitbox::u2f`). The seed
# is restored first over the HWW interface, as restore-optiga.inc does
# (the multi edition asks "Is now?" first); then the host moves to
# interface 1, opens a U2F channel, registers a credential for a test
# application id and signs in with it twice, each request confirmed on the
# device ("U2F register" / "U2F auth" and the site as four words). The
# host checks the registration's attestation signature under the
# certificate's P-256 key and each assertion under the registered key, and
# that the counter climbs from the restore's timestamp (`restore.rs` sets
# it so, after a restore). About 170 s virtual, 5 min.

model   bitbox02-optiga
image   fw:firmware-bitbox02-multi.v9.29.0.signed.bin
keytime 200ms 800ms
env     WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about
env     APP https://wltemu.example

# -- first start, pairing on the HWW interface (#0) -----------------------------
wait    screen != 0000000000000000 within 5s
run     2s
touch   64 60
run     1s
bitbox start
bitbox info
bitbox expect info version=v9.29.0 edition=0 initialized=false within 2s
bitbox reset
bitbox expect reset within 2s
bitbox pair
run     2s
touch   122 4
bitbox expect paired confirmed=true within 10s

# -- restore "abandon x11 about" on the device ------------------------------------
bitbox send restore_from_mnemonic timestamp=1700000000 timezone_offset=0
run     2s
png     is-now.png                                  # "Is now? Tue 2023-11-14 22:13"
touch   122 4
run     2s
png     how-many-words.png                          # "How many words? 12 | 24"
touch   10 60                                       # 12
run     1s
touch   122 4                                       # "Enter 12 words" OK
run     1s
bitbox words $WORDS
run     2s
png     set-password.png
bitbox pin 123456
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     1s
bitbox pin 123456
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     500ms
bitbox expect success within 120s

# -- U2F on interface #1 -------------------------------------------------------------
usb     interfaces 03 2
usb     select 1
bitbox  u2f-init
bitbox  expect u2f_init interface=2 major=9 minor=29 within 2s

bitbox  u2f-register $APP "register challenge"
run     2s
png     u2f-register.png                            # "U2F register / Unknown site: walk remember journey satoshi"
touch   122 4
bitbox  expect u2f_register attestation=verified within 10s

bitbox  u2f-auth $APP "login challenge 1"
run     2s
png     u2f-auth.png                                # "U2F auth / Unknown site: ..."
touch   122 4
bitbox  expect u2f_authenticate user_present=true signature=verified counter=1700000001 within 10s
bitbox  u2f-auth $APP "login challenge 2"
run     2s
touch   122 4
bitbox  expect u2f_authenticate user_present=true signature=verified counter=1700000002 within 10s
