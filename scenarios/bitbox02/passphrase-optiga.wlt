# BitBox02 with the OPTIGA Trust M: the optional passphrase. The seed is
# restored first (restore-optiga.inc); the passphrase is enabled over the
# host protocol (`SetMnemonicPassphraseEnabled`, confirmed on the device),
# the unit is power-cycled, and the host unlocks it inside the paired
# channel (`Unlock`, firmware 9.28 on): the device password and then the
# passphrase TREZOR typed on the device's own keyboard, which the device
# shows back to be confirmed. The passphrase wallet's fingerprint, BIP-84
# account xpub and first address are checked against an independent
# derivation (wltemu's `btc` steps, outscript). About 200 s virtual.

include restore-optiga.inc

env     PASS TREZOR

# -- enable the passphrase: "Enable / Optional passphrase", the gesture --------
bitbox send set_mnemonic_passphrase_enabled enabled=true
run     2s
png     enable-passphrase.png
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
bitbox expect success within 10s
bitbox send device_info
bitbox expect device_info mnemonic_passphrase_enabled=true within 5s

# -- a new start: locked, the host known --------------------------------------
power   cycle
wait    screen != 0000000000000000 within 5s
run     2s
png     reboot-orientation.png
touch   64 60
run     1s
bitbox start
bitbox info
bitbox expect info initialized=true unlocked=false within 2s
bitbox reset
bitbox expect reset within 2s
bitbox pair
bitbox expect paired confirmed=true known=true within 10s

# -- unlock: the device password, then the passphrase, on the device ----------
bitbox send unlock
run     2s
png     enter-password.png                          # "Enter password"
bitbox pin 123456
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
bitbox expect unlock within 60s                     # PASSPHRASE_PENDING: state 0, which proto3 leaves out
run     1s
png     enter-passphrase.png                        # "Optional passphrase"
bitbox type $PASS
png     passphrase-typed.png
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
run     1s
bitbox send unlock_continue
bitbox expect unlock state=PASSPHRASE_ENTERED within 10s
bitbox send unlock_continue
run     1s
png     confirm-visually.png                        # "You will be asked to visually confirm..."
touch   122 4
run     1s
png     confirm-passphrase.png                      # "Confirm / TREZOR"
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
bitbox expect unlock state=DONE within 60s

# -- the passphrase wallet ---------------------------------------------------------
bitbox send fingerprint
bitbox expect fingerprint within 10s
btc     fingerprint "$WORDS" $BITBOX_FINGERPRINT passphrase $PASS
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h xpub_type=XPUB display=false
bitbox expect pub within 10s
btc     xpub "$WORDS" m/84h/0h/0h $BITBOX_PUB passphrase $PASS
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h/0/0 script_config.simple_type=P2WPKH display=false
bitbox expect pub within 10s
btc     address "$WORDS" m/84h/0h/0h/0/0 $BITBOX_PUB passphrase $PASS
