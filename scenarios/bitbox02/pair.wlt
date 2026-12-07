# BitBox02: first start, then a host pairs with the device and names it,
# as the BitBoxApp does at the start of its set-up, spoken by the
# scenario's own BitBox host over the emulated USB (`bitbox` steps:
# U2F-HID framing, Noise_XX, protobuf; docs/automation.md).
#
# The released firmware direct-booted on rsemu's `bitbox02` board, the unit
# factory-installed (docs/wallets/bitbox02.md). The sliders are touched on
# the picture: the upper half is the slider above the glass, the lower half
# the one below. Taps are 200 ms down and 800 ms apart. About 12 s of
# virtual time.
#
# Checked: the pairing code the device shows is the one the host derives
# from the handshake (the screen, by hash, holds the code of this run: the
# device's ephemeral key comes from its TRNG, the same on every run), the
# device takes the pairing only once confirmed on its slider, and the name
# set over the encrypted channel is the one it then reports.

model   bitbox02
image   fw:9.29.0
keytime 200ms 800ms

# -- first start: which way up ---------------------------------------------------
run     2s
png     orientation.png                             # "Tap this side", twice
touch   64 60                                       # the lower one: upright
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
png     pairing-code.png                            # "Pairing code" and the code
touch   122 4                                       # confirm (top right)
bitbox expect paired confirmed=true within 10s
bitbox send device_info
bitbox expect device_info name="My BitBox" securechip_model=ATECC608A within 5s

# -- a name, confirmed on the device ---------------------------------------------
bitbox send device_name name=Emu
run     2s
png     name.png                                    # "Name / Emu"
touch   122 4                                       # confirm
bitbox expect success within 10s
bitbox send device_info
bitbox expect device_info name=Emu within 5s
