# BitBox02 Nova: first start, pairing over USB, and the device info, on
# the Nova's board (docs/wallets/bitbox02.md, "BitBox02 Nova"): the OPTIGA
# Trust M, the SPI NOR with the BLE image, the DA14531 stand-in on its
# UART, the flash saying "BitBox02 Plus". The SH1107 stands in for its
# SSD1312: rsemu 0.0.29 has the SSD1312 but cannot describe the Nova's
# glass yet (rsemu#208). About 10 s of virtual time.

model   bitbox02-nova
image   fw:firmware-bitbox02nova-btconly.v9.29.0.signed.bin
keytime 200ms 800ms

run     3s
png     orientation.png                             # "Tap this side"
touch   64 60
diag                                                # the DA14531 model: booted, its image loaded
run     2s
bitbox start
bitbox info
bitbox expect info version=v9.29.0 platform=2 edition=1 within 3s   # platform 2: the Nova
bitbox reset
bitbox expect reset within 2s
bitbox pair
run     2s
png     pairing-code.png
touch   122 4
bitbox expect paired confirmed=true within 10s
bitbox send device_info
bitbox expect device_info securechip_model=OPTIGA_TRUST_M_V3 monotonic_increments_remaining=590000 bluetooth.enabled=true within 5s
diag                                                # powered down once USB spoke
