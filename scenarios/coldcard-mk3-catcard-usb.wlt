# CatCard on the Mk3 board, over USB in its own protocol (CatCard
# docs/USB.md, "The protocol"): the stock v3.0.6 bootloader provisions SE1
# and hands over, CatCard attaches the OTG core and enumerates as
# 39F2:0401 (its 118-byte configuration descriptor in one control
# transfer: rsemu#228, fixed in rsemu 0.0.31), and at its "No PIN set"
# screen it answers `Ping` (0x0001, payload echoed) and `Identify`
# (0x0002: protocol version, board, firmware version) in the clear.
#
# Framing: a START report is kind 01, seq, u16 opcode/status, u32 length
# (little-endian), payload. The reply's status 0000 is Ok; `usb expect`
# takes its hex as one word.
#
# Neither image is in the firmware cache's manifest: give CatCard's image
# and the stock release whose bootloader it runs on, e.g.
#
#   WLTEMU_BOOTLOADER=~/.cache/wltemu/fw/files/coinkite/2019-12-19T1623-v3.0.6-coldcard.dfu \
#     wltemu script scenarios/coldcard-mk3-catcard-usb.wlt \
#       --image catcard-mk3-7.0.0-beta1.dfu --out /tmp/catcard-usb

model   coldcard-mk3
image   catcard-mk3.dfu

# CatCard attaches USB from bring-up, before the PIN prompt.
run     45s
diag
png     catcard-no-pin.png

# Ping "hello": Ok, 5 bytes, "hello".
usb     send   01 00 0100 05000000 68656c6c6f
usb     expect 010000000500000068656c6c6f within 5s

# Identify: Ok, 16 bytes: protocol 2, then the board ("mk3", length
# prefixed) and the version string ("7.0.0b1" for 7.0.0-beta1).
usb     send   01 00 0200 00000000
usb     expect 01000000100000000200 within 5s
diag
