# BitBox02 with the OPTIGA Trust M: sign a P2WPKH transaction over the
# native host protocol (`bitbox sign-tx`: `btc_sign_init`, then every
# input, previous transaction and output the device asks for), confirmed on
# the device, and check the signed transaction under Bitcoin Core's script
# rules with the BIP-143 sighash (`btc tx`, outscript). The input spends a
# made-up transaction paying 100000 sat to m/84'/0'/0'/0/0; 90000 go out,
# 9000 to change at m/84'/0'/0'/1/0, 1000 fee. The seed is restored first
# (restore-optiga.inc). About 180 s virtual.

include restore-optiga.inc

env     IN bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
env     TO bc1qnjg0jd8228aq7egyzacy8cys3knf9xvrerkf9g
bitbox send btc_pub coin=BTC keypath=m/84h/0h/0h xpub_type=XPUB display=false
bitbox expect pub within 10s
bitbox sign-tx m/84h/0h/0h $BITBOX_PUB in m/84h/0h/0h/0/0 100000 out $TO 90000 change m/84h/0h/0h/1/0 9000
run     3s
png     sign-btc-recipient.png                      # "0.00090000 BTC / bc1q njg0 jd82 28a..."
touch   122 4
run     2s
png     sign-btc-total.png                          # "Total 0.00091000 BTC / Fee 0.00001000 BTC"
touch   122 4 down                                  # the confirm gesture
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
bitbox expect signed within 30s
btc     tx $BITBOX_TX spends $IN 100000 pays $TO 90000
