# Coldcard Q, stock 1.5.3Q (factory image): Ready To Sign with three PSBTs
# on the card shows a file picker ("[Sign All]" and the files by name),
# and a highlighted file name is drawn in the highlighted face (dark on
# amber). The names are chosen for what the menus never show highlighted:
# the capitals of BGJQ.psbt and XYZ.psbt, and the digits of 4580.psbt. The
# Q font learned J Q X Y Z from this screen (2026-12-11; B, G, 4, 5, 0 and
# 8 already read); the scenario checks every name reads, plain and
# highlighted, with each highlighted in turn.
#
#   wltemu script scenarios/coldcard-q1/file-picker.wlt --out /tmp/q1-picker \
#       [--prefix-state ~/.cache/wltemu/prefix]

model   coldcard-q1
image   fw:1.5.3Q:factory
font    coldcard-q1.glyphs

include factory.inc
include pin.inc
checkpoint q1-blank

env     WORDS "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"

include restore-qr.inc
checkpoint q1-abandon

# The same PSBT three times, under the three names.
card    put BGJQ.psbt unsigned.psbt
card    put XYZ.psbt unsigned.psbt
card    put 4580.psbt unsigned.psbt
run     1s
press   enter
wait    region 0 16 320 92 ~ "[Sign All]"           within 30s
settle  500ms within 10s
expect  region 0 16 320 92 ~ "4580.psbt"
expect  region 0 16 320 92 ~ "BGJQ.psbt"
expect  region 0 16 320 92 ~ "XYZ.psbt"
png     picker-sign-all.png
# Down: 4580.psbt highlighted (the names are sorted).
press   down
settle  500ms within 10s
expect  region 0 16 320 92 ~ "4580.psbt"
expect  region 0 16 320 92 ~ "BGJQ.psbt"
expect  region 0 16 320 92 ~ "XYZ.psbt"
png     picker-4580.png
# Down: BGJQ.psbt highlighted.
press   down
settle  500ms within 10s
expect  region 0 16 320 92 ~ "4580.psbt"
expect  region 0 16 320 92 ~ "BGJQ.psbt"
expect  region 0 16 320 92 ~ "XYZ.psbt"
png     picker-bgjq.png
# Down: XYZ.psbt highlighted.
press   down
settle  500ms within 10s
expect  region 0 16 320 92 ~ "4580.psbt"
expect  region 0 16 320 92 ~ "BGJQ.psbt"
expect  region 0 16 320 92 ~ "XYZ.psbt"
png     picker-xyz.png
