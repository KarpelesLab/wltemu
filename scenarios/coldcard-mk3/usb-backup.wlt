# Coldcard Mk3, stock v4.2.0, making an encrypted backup over USB, as a
# desktop wallet asks for one in Coinkite's ckcc protocol (hw-reference
# usb-ckcc-protocol.md §3.5), spoken by wltemu (`ckcc` steps), on the
# "abandon ... about" wallet (restore-abandon.inc).
#
#  1. `back`: the device shows the backup file's 12-word password; a person
#     writes it down (read off the OLED with the glyph font) and passes the
#     quiz on it; "Encrypting...";
#  2. `bkok` polled until it answers `strx` (length, SHA-256), then the file
#     downloaded (`dwld`, from staging region 0 on the Mk3) and its digest
#     checked; saved as usb-backup.7z;
#  3. checked by code that is not Coinkite's (src/drive/ckcc/backup.rs, from
#     7-Zip's published format): a 7-Zip archive whose header CRCs hold,
#     encrypted with AES-256 (SHA-256 key derivation) under the 12 words
#     read off the screen, whose one file decrypts, passes its CRC, and
#     holds the wallet's seed words.
#
#   wltemu script scenarios/coldcard-mk3/usb-backup.wlt --out /tmp/mk3-backup \
#       [--prefix-state ~/.cache/wltemu/prefix]
#
# Needs rsemu#160, #162 (stop-gap in wltemu) and #165: README.md.

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

include factory.inc
include pin.inc
include restore-abandon.inc
checkpoint mk3-abandon

env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

ckcc    start
ckcc    expect mypb xfp=73c5da0a within 30s

# 1. "Record this (12 word) backup file password:", the words numbered one
# to a line with the entropy art beside them, moved a line at a time with 8.
# Each is read from the fourth line (row 40), the last fully on the panel.
ckcc    backup
wait    region 0 1 92 13 ~ "Record this"       within 60s
settle  500ms within 10s
png     usb-backup-words.png
env     BKWORDS ""
append  BKWORDS region 0 40 92 13 words
repeat  11
  press   8
  settle  300ms within 10s
  append  BKWORDS region 0 40 92 13 words
end
repeat  6
  press   8
  settle  300ms within 10s
end
press   ok
# The quiz: "Word N is?" over three numbered choices.
wait    region 0 0 122 17 ~ "is?"               within 60s
repeat  30
  settle  300ms within 10s
  capture Q region 0 0 78 17
  nth     W "$BKWORDS" "$Q"
  press-match "$W" 1 region 20 22 72 13 2 region 20 35 72 13 3 region 20 48 72 13
  wait    screen changed within 10s
  settle  500ms within 10s
  break if not region 0 0 122 17 ~ "is?"
end
png     usb-backup-encrypting.png

# 2. The file, downloaded once the device has made it.
ckcc    expect backup within 120s
ckcc    save backup usb-backup.7z

# 3. The archive, opened with the words read off the screen.
ckcc    backup-check "$BKWORDS" contains "$WORDS"
