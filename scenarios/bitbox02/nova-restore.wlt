# BitBox02 Nova: pair and restore over USB, as restore-optiga.inc does on
# the BitBox02 with the OPTIGA, on the Nova's board (the OPTIGA, the SPI
# NOR with the BLE image, the DA14531 stand-in on its UART, the flash
# saying "BitBox02 Plus"): "abandon x11 about" typed on the device, the
# device password typed twice, then the fingerprint, the BIP-84 account
# xpub and first address checked against an independent derivation
# (wltemu's `btc` steps, outscript). The DA14531 boots and takes its image
# before the host speaks, and is powered down when it does.
#
# The words are typed one by one with a pause after each (not `bitbox
# words`): at `bitbox words`' pace the device misses one of the host's
# polls on this board and drops the request after 500 ms
# (rsemu#207, a USB OUT packet acknowledged but never seen); this pace
# dodges it. About 165 s virtual, 5 min.

model   bitbox02-nova
image   fw:firmware-bitbox02nova-btconly.v9.29.0.signed.bin
keytime 200ms 800ms
env     WORDS abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about

wait    screen != 0000000000000000 within 5s
run     2s
png     orientation.png                             # "Tap this side", twice
touch   64 60                                       # the side the right way up
run     1s
png     see-the-app.png                             # "See the BitBoxApp"

bitbox start
bitbox info
bitbox expect info version=v9.29.0 initialized=false within 2s
bitbox reset
bitbox expect reset within 2s
bitbox pair
run     2s
png     pairing-code.png                            # the code the host shows too
touch   122 4                                       # confirm (top right)
bitbox expect paired confirmed=true within 10s
bitbox send device_info
bitbox expect device_info securechip_model=OPTIGA_TRUST_M_V3 within 5s   # not initialized: proto3 leaves false out

bitbox send restore_from_mnemonic timestamp=1700000000 timezone_offset=0
run     2s
png     how-many-words.png                          # "How many words? 12 | 24"
touch   10 60                                       # 12
run     1s
touch   122 4                                       # "Enter 12 words" OK
run     1s
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
bitbox word abandon
touch   122 4
run     500ms
# the twelfth on the keyboard of the 128 words that complete the checksum:
# "a" (left, left, middle), then "b" (left, middle), and "about" is the only
# one left (the taps `drive::bitbox::mnemonic_taps` gives)
touch   15 58
touch   15 58
touch   64 58
touch   15 58
touch   64 58
touch   122 4                                       # "about"
touch   122 4                                       # confirmed again
run     500ms
run     2s
png     set-password.png

# -- the device password, typed twice; each entry confirmed by holding both
# sliders at once until the arrows meet ------------------------------------------
bitbox pin 123456
png     password.png
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     1s
png     repeat-password.png                         # "Repeat password"
bitbox pin 123456
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
# The password stretched on the OPTIGA, the seed stored: done.
run     500ms
bitbox expect success within 120s
bitbox send device_info
bitbox expect device_info initialized=true securechip_model=OPTIGA_TRUST_M_V3 within 5s

diag                                                # the DA14531: image loaded, then powered down
bitbox send device_info
bitbox expect device_info initialized=true bluetooth.enabled=true within 5s
bitbox send fingerprint
bitbox expect fingerprint within 10s
btc     fingerprint "$WORDS" $BITBOX_FINGERPRINT
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h xpub_type=XPUB display=false
bitbox expect pub within 10s
btc     xpub "$WORDS" m/84h/0h/0h $BITBOX_PUB
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h/0/0 script_config.simple_type=P2WPKH display=false
bitbox expect pub pub=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 10s
btc     address "$WORDS" m/84h/0h/0h/0/0 $BITBOX_PUB
