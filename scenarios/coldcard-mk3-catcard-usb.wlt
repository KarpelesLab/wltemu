# CatCard on the Mk3 board, over USB: first in its own protocol (CatCard
# docs/USB.md, "The protocol"), then, switched to its ckcc USB mode, in
# Coinkite's (hw-reference usb-ckcc-protocol.md, spoken by wltemu's `ckcc`
# steps).
#
# The stock v3.0.6 bootloader provisions SE1 and hands over; CatCard
# attaches the OTG core and enumerates as 39F2:0401 (its 118-byte
# configuration descriptor in one control transfer: rsemu#228, fixed in
# rsemu 0.0.31). At its "No PIN set" screen it answers `Ping` (0x0001,
# payload echoed) and `Identify` (0x0002: protocol version, board,
# firmware version) in the clear. Framing: a START report is kind 01, seq,
# u16 opcode/status, u32 length (little-endian), payload; the reply's
# status 0000 is Ok. `usb expect` takes its hex as one word.
#
# Then a person chooses PIN 12-3456, logs in, makes a 12-word wallet from
# the device's TRNGs (its quiz answered off the screen), and picks Settings -> Hardware
# On/Off -> USB mode -> ckcc ("computers will see it as a Coldcard"); the
# device re-enumerates as D13E:CC10 and a desktop wallet's ckcc session
# runs: `ncry` v1 and `mypb`, `vers`, `ping`, the BIP-84 account xpub. The
# fingerprint and the xpubs are checked against the words
# (wltemu::drive::btc), which were read off the screen on 2026-12-10: the
# TRNGs are seeded, so this machine seed always draws them.
#
# Most keys are pressed on timing, checked at the quiz and at "Wallet
# created" against the screen (`catcard-mk3.glyphs`, made from CatCard's
# font tables) and at times against screenshots (the png steps); the USB
# replies are what is checked.
#
# Both halves come from the firmware cache: CatCard 7.0.0-beta1 from its
# GitHub release (TibaneLabs/catcard, the plain build: every chain, no
# games) and the stock v3.0.6 release, whose bootloader element it runs on
# (docs/firmware.md, "CatCard").
#
#   wltemu script scenarios/coldcard-mk3-catcard-usb.wlt --out /tmp/catcard-usb

model      coldcard-mk3
font       catcard-mk3.glyphs
image      fw:7.0.0-beta1
bootloader fw:3.0.6

env     WORDS "rescue fish sun spoil bulk negative blade chronic say rural east bacon"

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

# "No PIN set": choose a PIN. New PIN prefix 12, then the anti-phishing
# words (accepted), suffix 3456; the same again to confirm ("Repeat
# prefix"); then the login with it. The run times are the ones the words
# below were drawn with.
press ok
run 1s
type 12
run 500ms
press ok
run 2s
press ok
run 2s
type 3456
run 500ms
press ok
run 3s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 5s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 10s
png     catcard-menu.png
# The menu (New, Import, Utils, Settings, ...): New -> 12 words (second)
# -> "Create wallet?" -> "Add your own?" (device only) -> "Entropy OK" ->
# the words, scrolled to the end -> the quiz ("Which is word N?", three
# numbered choices), answered from the words: read off the OLED with
# CatCard's own faces (`catcard-mk3.glyphs`, docs/wallets/coldcard.md,
# "CatCard"), the word picked by its number, its choice's key pressed.
press ok
run 2s
press 8
run 300ms
press ok
run 3s
press ok
run 5s
press ok
run 5s
press ok
run 5s
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
# The last page of words (the numbers and words left of x = 80; the
# picture right of them is noise art): the twelfth is the last of WORDS.
expect  region 0 46 80 18 ~ "12 bacon"
press ok
run 3s
wait    region 0 0 122 64 ~ "Which is word"   within 10s
png     catcard-quiz.png
repeat 12
  break if region 0 0 122 64 !~ "Which is word"
  # Which word: the title's number (`nth` refuses a text with a `?`, which
  # reads like an unknown glyph, so each title is matched whole).
  repeat 1
    break if region 0 0 122 15 !~ "word 1?"
    nth   W "$WORDS" "1"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 2?"
    nth   W "$WORDS" "2"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 3?"
    nth   W "$WORDS" "3"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 4?"
    nth   W "$WORDS" "4"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 5?"
    nth   W "$WORDS" "5"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 6?"
    nth   W "$WORDS" "6"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 7?"
    nth   W "$WORDS" "7"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 8?"
    nth   W "$WORDS" "8"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 9?"
    nth   W "$WORDS" "9"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 10?"
    nth   W "$WORDS" "10"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 11?"
    nth   W "$WORDS" "11"
  end
  repeat 1
    break if region 0 0 122 15 !~ "word 12?"
    nth   W "$WORDS" "12"
  end
  repeat 1
    break if region 0 0 122 64 !~ "1 $W"
    press 1
    run   2s
  end
  repeat 1
    break if region 0 0 122 64 !~ "2 $W"
    press 2
    run   2s
  end
  repeat 1
    break if region 0 0 122 64 !~ "3 $W"
    press 3
    run   2s
  end
end
wait    region 0 0 122 64 ~ "Wallet created"  within 10s
png     catcard-wallet-created.png
# "Wallet created": the home menu (Sign, Addresses, Utils, Derive,
# Settings, Help), "Mstr [5DB1E991]".
press ok
run 3s
press 8
press 8
press 8
press 8
press 8
run 500ms
# Settings (Login, Passphrase, Multisig, Idle timeout, Display units, Max
# network fee, SLIP-132 export, Hardware On/Off, Menu wrapping, Chains):
# down to Chains and back up to Hardware On/Off -> USB mode -> ckcc
# (second), "computers will see it as a Coldcard", confirmed: "saved".
press 5
run 300ms
press ok
run 2s
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 8
press 8
press 8
run 300ms
press 5
press 5
run 300ms
press ok
run 2s
press ok
run 2s
press 8
run 300ms
press ok
run 3s
run 5s
png     catcard-usb-mode.png
press ok
run 5s
diag
# Back to the home menu: requests that need the seed are served from it.
press   x
run     1s
press   x
run     1s
press   x
run     1s

ckcc    start
ckcc    expect mypb xfp=5db1e991 within 20s
btc     fingerprint "$WORDS" 5db1e991
capture MASTER ckcc xpub
btc     xpub "$WORDS" m "$MASTER"
ckcc    send vers
ckcc    expect asci within 20s
capture VERS ckcc text
ckcc    send ping hex:0102
ckcc    expect biny data=0102 within 20s
ckcc    xpub m/84h/0h/0h
ckcc    expect xpub within 30s
capture XPUB ckcc xpub
btc     xpub "$WORDS" m/84h/0h/0h "$XPUB"
diag
