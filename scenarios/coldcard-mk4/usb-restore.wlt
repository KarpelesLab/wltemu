# Coldcard Mk4, stock v5.6.3 (factory image): an encrypted backup made
# over USB, restored **over USB** (`rest`) on a blank unit, as a desktop
# wallet would do it in Coinkite's ckcc protocol (hw-reference
# usb-ckcc-protocol.md §3.5), spoken by wltemu (`ckcc` steps).
#
#  1. factory, PIN: a blank unit (no seed); kept as a snapshot;
#  2. "abandon ... about" restored, USB switched back on (usb-enable.inc),
#     and a backup made over USB on the version 1 link, which every
#     release here speaks (5.6.1 and older refuse version 3) (`back`): the 12-word backup password
#     read off the OLED, its quiz, "use these same words next time?"
#     declined, the file downloaded (`bkok`/`strx`/`dwld`) and opened by
#     wltemu's own 7-Zip reader with the words read off the screen;
#  3. the unit put back to the snapshot: blank again (`mypb` gives
#     fingerprint 00000000; USB is on until a first seed is saved);
#  4. the archive uploaded (`upld`) and `rest` sent with its length,
#     SHA-256 and flag 0: "Are you SURE ??? Restore uploaded backup as a
#     master seed?", OK; the password's 12 words entered in the Seed Word
#     Nest Menu (`nest-pick`); the decrypted backup's fingerprint shown,
#     "[73C5DA0A] Above is the master fingerprint ...", checked, OK;
#  5. the first-seed story (USB, NFC, VirtDisk disabled), the main menu,
#     "Success!", the reboot, the PIN, the main menu, and View Identity:
#     the fingerprint the words derive.
#
# The Mk3 has no `rest` (4.2.0 answers "Unknown cmd"), so its
# restore-backup.wlt goes through the microSD card instead.
#
#   wltemu script scenarios/coldcard-mk4/usb-restore.wlt --out /tmp/mk4-ur \
#       [--prefix-state ~/.cache/wltemu/prefix]
#
# Ran on rsemu 0.0.28 (with wltemu's rsemu#190 STOP-GAP) on all seven
# factory releases (5.4.5 to 5.6.3); on 0.0.29, without it, on the Mk5
# with 5.6.3 (README.md).

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc
include pin.inc
checkpoint mk4-blank
snapshot blank

# 2. A wallet, USB on, and its backup over USB.
include restore-abandon.inc
env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
include usb-enable.inc

ckcc    start
ckcc    expect mypb xfp=73c5da0a within 30s
ckcc    backup
# "Record this (12 word) backup file password:", then the words, one to a
# line ("1: confirm") beside the entropy art, moved a line at a time with
# 8. Each is read from the fourth line (row 40).
wait    screen ~ "Record this"                 within 60s
settle  500ms within 10s
png     usb-backup-words.png
env     BKWORDS ""
append  BKWORDS region 0 40 90 13 words
repeat  11
  press   8
  settle  300ms within 10s
  append  BKWORDS region 0 40 90 13 words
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
# "Would you like to use these same words next time you perform a
# backup? Press (1) to save them": no.
wait    screen ~ "same"                        within 30s
settle  500ms within 10s
press   ok
ckcc    expect backup within 120s
ckcc    save backup usb-backup.7z
ckcc    backup-check "$BKWORDS" contains "$WORDS"

# 3. Blank again. `ckcc restore` takes the backup the last `ckcc expect`
# returned, so it is queued before the next one.
restore blank
ckcc    start
ckcc    restore
ckcc    expect mypb xfp=00000000 within 30s

# 4. The device asks, then wants the password.
#
# The password's keys are held 150 ms, as a person holds them, not 80 ms.
# The numpad idles on a column edge interrupt whose handler is a scheduled
# Python callback, which then starts the 60 Hz scan that wants three
# samples of the key down (hw-reference input.md). Here the heap holds the
# whole session, a garbage collection takes about 44 ms and the key wait
# (`sleep_ms(1)` polls, from the image's code) runs one about every 50 ms,
# so the scan can start 30-45 ms into a press: an 80 ms press then gets two
# samples and is dropped, and the unit sits on the word list for good,
# waiting for an OK it never saw. 5.6.1 and 5.6.2 lost the last word's OK
# that way (docs/wallets/coldcard.md); any release can, by timing alone.
# The other way the numpad drops a key: pressed just as the scan goes idle
# (rows driven low, edges re-armed), it is missed until its release.
keytime 150ms 120ms
wait    screen ~ "Restore uploaded"            within 30s
settle  500ms within 10s
png     usb-restore-sure.png
press   ok
wait    region 0 0 90 58 ~ "b-"                within 30s
png     usb-restore-nest.png
# The selection bar moves down the list; the line the panel cuts off
# (from row 59) is left out.
repeat  12
  nth       W "$BKWORDS" "$N"
  nest-pick "$W" region 0 0 90 58
end
# "Decrypting..." (the busy bar along the bottom, over the list), then,
# from 5.4.5 on, the backup's fingerprint ("Above is the master
# fingerprint"); 5.4.4 and older go straight to the first-seed story.
repeat  120
  run     1s
  break if screen ~ "master"
  break if screen ~ "best security"
end
repeat  1
  break if not screen ~ "master"
  settle  500ms within 10s
  png     usb-restore-fingerprint.png
  expect  region 0 0 122 16 ~ "73C5DA0A"
  press   ok
end
# Back to the default hold for the rest: the reboot empties the heap, and
# the PIN prompt's keys are the ones every other scenario presses at 80 ms
# (held 150 ms, 5.6.1 lost the PIN's OK the second way above).
keytime 80ms 120ms

# 5. The first-seed story (welcome.inc's, opened on its second line
# here), then "Success! Everything has been successfully restored. We must
# now reboot"; the unit restarts into its PIN prompt: log in (12-3456,
# pin.inc), and the main menu.
wait    screen ~ "best security"               within 60s
settle  500ms within 10s
png     usb-restore-welcome.png
repeat  3
  press ok
  repeat 25
    run 100ms
    break if not screen ~ "best security"
  end
  break if not screen ~ "best security"
end
wait    screen ~ "successfully"                within 60s
settle  500ms within 10s
png     usb-restore-success.png
press   ok
wait    region 0 0 128 17 ~ "Enter PIN Prefix"  within 90s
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
png     usb-restore-main-menu.png
include identity.inc
expect  region 0 40 122 13 ~ "73C5DA0A"
capture FP region 0 40 122 13 nospace
btc     fingerprint "$WORDS" "$FP"
