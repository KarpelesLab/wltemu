# OneKey Pro: from a blank board to a device as it leaves the factory.
#
# What the stock bootloader 2.8.4 does on its first start, driven as the
# factory would (docs/wallets/onekey.md, *Pro bootloader 2.8.4*): it reads
# each of its four SEs' ECDH public keys and pins them in its flash OTP,
# then, with no serial number and no certificate in its master SE, shows
# "Factory Mode" on USB, where the factory sets the serial number (message
# 10001), writes OneKey's certificate into the master SE (10006, the SE's
# `00 F6 00 01`) and reboots it (30000).
#
# The serial number is wltemu's, not OneKey's numbering: 7 characters and a
# date, as the Touch's [?]. The certificate is a 300-byte stand-in
# (OneKey's is signed by its CA [?]).

keytime 100ms 200ms

run     2s
trezor  start
trezor  send   Initialize
trezor  expect Features within 10s
# 10001: the serial number, "WLTEMU-20240601-0001".
trezor  send   "#10001" hex:0a14574c54454d552d32303234303630312d30303031
trezor  expect Success within 10s
# 10006: the certificate (300 bytes 00 01 02 ... a stand-in).
trezor  send   "#10006" hex:0aac02000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b2c2d2e2f303132333435363738393a3b3c3d3e3f404142434445464748494a4b4c4d4e4f505152535455565758595a5b5c5d5e5f606162636465666768696a6b6c6d6e6f707172737475767778797a7b7c7d7e7f808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9fa0a1a2a3a4a5a6a7a8a9aaabacadaeafb0b1b2b3b4b5b6b7b8b9babbbcbdbebfc0c1c2c3c4c5c6c7c8c9cacbcccdcecfd0d1d2d3d4d5d6d7d8d9dadbdcdddedfe0e1e2e3e4e5e6e7e8e9eaebecedeeeff0f1f2f3f4f5f6f7f8f9fafbfcfdfeff000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f202122232425262728292a2b
trezor  expect Success within 10s
# 30000: reboot, into the application.
trezor  send   "#30000" hex:0800
run     1s
keytime 80ms 120ms
