# Coldcard Mk3, stock v4.2.0: the encrypted backup made over USB (as
# usb-backup.wlt makes it) restored on a blank unit, and the restored
# wallet checked over USB.
#
#  1. factory, PIN: a blank unit (no seed); kept as a snapshot;
#  2. "abandon ... about" restored, and a backup made over USB exactly as
#     usb-backup.wlt does (`back`, the 12-word password read off the OLED,
#     its quiz, the file downloaded and opened by wltemu's own 7-Zip
#     reader);
#  3. the unit put back to the snapshot: blank again (`mypb` gives no
#     fingerprint);
#  4. the archive on a microSD card, Import Existing -> Restore Backup, the
#     file picked, and the 12 password words read in step 2 entered in the
#     Seed Word Nest Menu (`nest-pick`); "Decrypting...", "Saving...",
#     "Success!";
#  5. the unit restarts; logged in with its PIN, the main menu; over USB:
#     the master fingerprint `mypb` gives is 73C5DA0A, and the
#     BIP-84 account xpub the device derives is the one the words derive.
#
# Over USB itself (`rest`, hw-reference usb-ckcc-protocol.md §3.5) the Mk3
# cannot restore: 4.2.0 answers `rest` with "Unknown cmd"
# (docs/wallets/coldcard.md). microSD is the Mk3's way in.
#
#   wltemu script scenarios/coldcard-mk3/restore-backup.wlt --out /tmp/mk3-rb
#
# Needs rsemu#160, #162 (stop-gap in wltemu) and #165: README.md.

model   coldcard-mk3
image   fw:4.2.0
font    coldcard-mk3.glyphs

include factory.inc
include pin.inc
checkpoint mk3-blank
snapshot blank

# 2. A wallet, and its backup over USB (usb-backup.wlt's steps).
include restore-abandon.inc
env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
ckcc    start
ckcc    expect mypb xfp=73c5da0a within 30s
ckcc    backup
wait    region 0 1 92 13 ~ "Record this"       within 60s
settle  500ms within 10s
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
ckcc    expect backup within 120s
ckcc    save backup usb-backup.7z
ckcc    backup-check "$BKWORDS" contains "$WORDS"

# 3. Blank again; the archive on a card. (The card step takes the backup
# the last `ckcc expect` returned, so it comes before the next one.)
restore blank
card    put backup.7z ckcc:backup
ckcc    start
ckcc    expect mypb xfp=00000000 within 30s

# 4. Import Existing -> Restore Backup (hw-reference menu-map-mk3-v4.2.0.md:
# the fourth entry, after 24, 18 and 12 Words), its story, the file.
run     500ms
press   8
settle  300ms within 5s
press   ok
settle  500ms within 5s
repeat  3
  press   8
  settle  300ms within 5s
end
press   ok
wait    screen ~ "backup to be"                within 10s
settle  500ms within 10s
press   ok
wait    screen ~ "backup.7z"                   within 10s
settle  500ms within 10s
png     restore-backup-file.png
press   ok
settle  1s within 10s
repeat  12
  nth       W "$BKWORDS" "$N"
  nest-pick "$W" region 0 0 112 58
end
wait    screen ~ "Everything has"              within 120s
settle  500ms within 10s
png     restore-backup-done.png
press   ok
# The unit restarts into its PIN prompt: log in (12-3456, pin.inc).
wait    region 0 0 128 17 ~ "Enter PIN Prefix"  within 60s
png     restore-backup-after.png
run     500ms
type    12
press   ok
wait    region 0 0 128 17 ~ "Recognize these"   within 30s
run     2s
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not region 0 0 128 17 ~ "Recognize these"
  end
  break if not region 0 0 128 17 ~ "Recognize these"
end
wait    region 0 0 128 17 ~ "Enter rest of PIN" within 20s
run     500ms
type    3456
press   ok
wait    region 0 0 122 64 ~ "Passphrase"        within 60s

# 5. The restored wallet, over USB.
ckcc    start
ckcc    expect mypb xfp=73c5da0a within 60s
ckcc    xpub m/84h/0h/0h
ckcc    expect xpub within 30s
capture XPUB ckcc xpub
btc     xpub "$WORDS" m/84h/0h/0h "$XPUB"
