# BitBox02 with the OPTIGA Trust M: restore "abandon x11 about" typed on
# the device (restore-optiga.inc), then check what the device derives
# against an independent derivation (wltemu's `btc` steps, outscript): the
# master key fingerprint, the BIP-84 account xpub and the first receive
# address (BIP-84's test vector). About 170 s of virtual time, 5 min.

include restore-optiga.inc

bitbox send fingerprint
bitbox expect fingerprint within 10s
btc     fingerprint "$WORDS" $BITBOX_FINGERPRINT
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h xpub_type=XPUB display=false
bitbox expect pub within 10s
btc     xpub "$WORDS" m/84h/0h/0h $BITBOX_PUB
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h/0/0 script_config.simple_type=P2WPKH display=false
bitbox expect pub pub=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 10s
btc     address "$WORDS" m/84h/0h/0h/0/0 $BITBOX_PUB
