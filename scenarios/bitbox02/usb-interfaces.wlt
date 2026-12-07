# BitBox02: what the host enumerates. The multi edition presents two HID
# interfaces, the BitBox protocol (HWW) on #0 and U2F/FIDO on #1; the
# Bitcoin-only edition only the first (BitBox02 firmware `src/usb/usb.c`,
# Apache-2.0: the U2F interface is built only into the multi edition).
# The host's own HWW session answers on #0. The U2F interface is enumerated,
# not spoken to (docs/wallets/bitbox02.md). About 4 s of virtual time.
#
#   wltemu script usb-interfaces.wlt                 # multi: 2 interfaces
#   wltemu script usb-interfaces.wlt --image fw:9.29.0 \
#       # btconly: fails on "usb interfaces 03 2", seeing 1

model   bitbox02
image   fw:firmware-bitbox02-multi.v9.29.0.signed.bin
keytime 200ms 800ms

run     2s
touch   64 60                                       # orientation: upright
run     1s
usb interfaces 03 2                                 # #0 03/00/00 (HWW), #1 03/00/00 (U2F)
bitbox start
bitbox info
bitbox expect info version=v9.29.0 edition=0 within 2s   # multi
