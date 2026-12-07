# What usb.wlt and usb-v1.wlt check once the link is up (`ckcc expect
# mypb` just done): the master xpub, mitm, version and chain, an account
# xpub, an address on the OLED, a PSBT signed after an OK on the device.

capture MASTER ckcc xpub
btc     xpub "$WORDS" m "$MASTER"
ckcc    mitm
ckcc    expect mitm within 30s

# 2. What it is: date, version, bootloader, build, hardware.
ckcc    send vers
ckcc    expect asci within 10s
capture VERS ckcc text
ckcc    send blkc
ckcc    expect asci text=BTC within 10s

# 3. An account xpub.
ckcc    xpub m/84h/0h/0h
ckcc    expect xpub within 30s
capture XPUB ckcc xpub
btc     xpub "$WORDS" m/84h/0h/0h "$XPUB"

# 4. An address, shown on the device: "Address:" over lines of a
# fixed-pitch font, read as bands.
ckcc    addr m/84h/0h/0h/0/0 p2wpkh
ckcc    expect addr address=bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu within 30s
wait    region 0 21 122 15 ~ "bc1qcr8te4kr"      within 10s
expect  region 0 36 122 15 ~ "609gcawutmrz"
expect  region 0 51 122 13 ~ "a0j4xv80jy8z"
png     usb-address.png
press   ok
settle  500ms within 10s

# 5. A PSBT, reviewed and signed on the device.
ckcc    sign-psbt unsigned.psbt
wait    region 0 0 122 17 ~ "TO SEND?"          within 60s
settle  500ms within 10s
expect  region 0 34 122 13 ~ "0.00060000 BTC"
png     usb-sign-review.png
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 122 17 ~ "TO SEND?"
  end
  break if not region 0 0 122 17 ~ "TO SEND?"
end
ckcc    expect psbt within 120s
capture SIGNED ckcc psbt:base64
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
png     usb-signed.png
