# BitBox02 (the ATECC608A, model bitbox02): sign a message with the key at
# m/84'/0'/0'/0/0 over the native host protocol (`BTCRequest.sign_message`,
# no anti-klepto nonce), confirmed on the device, and check the signature
# recovers to BIP-84's first address (wltemu's `btc message`, outscript).
# The seed is restored first (restore.inc). About 175 s virtual.

include restore.inc

env     ADDR bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu
bitbox send btc sign_message.coin=BTC sign_message.script_config.script_config.simple_type=P2WPKH sign_message.script_config.keypath=m/84h/0h/0h/0/0 "sign_message.msg=Hello from wltemu"
run     2s
png     sign-message-coin.png                       # "Sign message / Coin: Bitcoin"
touch   122 4
run     2s
png     sign-message-address.png                    # "Address / bc1q cr8t e4kr 609..."
touch   122 4
run     2s
png     sign-message-text.png                       # "Sign message / Hello from wltemu"
run     500ms                                       # a pause before the gesture (rsemu#207)
# Confirmed by the gesture: both sliders held at their right ends until
# the arrows meet (`src/ui/components/confirm_gesture.c`).
touch   122 4 down
run     300ms
touch   122 60 down
run     3s
touch   122 4 up
touch   122 60 up
bitbox expect btc within 10s
btc     message $ADDR $BITBOX_SIGNATURE "Hello from wltemu"
