# OneKey Touch: from a blank board to a device as it leaves the factory.
#
# What the stock bootloader 2.5.2 does on its first start, driven as the
# factory would (docs/wallets/onekey.md, *Touch bootloader 2.5.2*): it
# draws its colour bars and waits for a tap; its factory touch test (a
# checkerboard of 80-pixel squares, the red ones tapped away); it
# provisions its ATECC and runs its factory tests, two of which ("BEEP
# test", "MOTOR test") wait for *Yes*; then "Factory Mode" on USB, where
# the factory sets the serial number (message 10001) and writes OneKey's
# certificate into the ATECC (10006), and reboots it (30000).
#
# The serial number: 7 characters, then the date of manufacture as
# YYYYMMDD. The application compares those 8 characters with "20220910" to
# tell the board revision (the touch controller is on I2C1 from that date,
# on I2C2 before), the bootloader with "20230201" too: boards made from
# then on run a burn-in test through the JPEG codec, which rsemu does not
# model yet (from the images' code). So December 2022. Ours is wltemu's,
# not OneKey's numbering.
# The certificate is a 300-byte stand-in (OneKey's is signed by its CA [?];
# 4.12.0 is not seen to check it).
#
# Then the application starts on the eMMC the factory prepared (the
# resource package in `0:res/`, `resources auto`).

keytime 100ms 200ms

run     1500ms
# Off the colour bars.
touch   240 400
run     500ms
# The touch test: every red square (row + column even) of the 6 x 10
# checkerboard, row by row.
touch   40 40
touch   200 40
touch   360 40
touch   120 120
touch   280 120
touch   440 120
touch   40 200
touch   200 200
touch   360 200
touch   120 280
touch   280 280
touch   440 280
touch   40 360
touch   200 360
touch   360 360
touch   120 440
touch   280 440
touch   440 440
touch   40 520
touch   200 520
touch   360 520
touch   120 600
touch   280 600
touch   440 600
touch   40 680
touch   200 680
touch   360 680
touch   120 760
touch   280 760
touch   440 760
# The ATECC provisioned and the factory tests: "SE test done", "SPI-FLASH
# test done", "EMMC test done", then the beeper and the motor, each
# confirmed on *Yes*.
run     9s
repeat  4
  touch 384 672
  run   700ms
end
run     2s
# Factory Mode, on USB.
trezor  start
trezor  send   Initialize
trezor  expect Features within 10s
# 10001: the serial number, "WLTEMU-20221201-0001".
trezor  send   "#10001" hex:0a14574c54454d552d32303232313230312d30303031
trezor  expect Success within 10s
# 10006: the certificate (300 bytes 00 01 02 ... a stand-in).
trezor  send   "#10006" hex:0aac02000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b
trezor  expect Success within 10s
# 30000: reboot, into the application.
trezor  send   "#30000" hex:0800
trezor  expect Success within 10s
run     1s
keytime 80ms 120ms
