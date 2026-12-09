# Coldcard Q, stock 1.5.3Q (factory image): sign a PSBT from the microSD
# card on the "abandon ... about" wallet restored by scan (restore-qr.inc).
# `unsigned.psbt` is the Mk3's fixture (made by
# wltemu::drive::btc::psbt::unsigned): one input, 100000 sat on the first
# BIP-84 address of that seed (a made-up previous transaction, never
# broadcast), 60000 sat out, 39000 back to change. The review is read off
# the LCD; the signed PSBT and the final transaction come back on the card
# (slot A) and are checked by wltemu (Bitcoin Core's standard script rules,
# BIP-174 finalizing), offline.
#
#   wltemu script scenarios/coldcard-q1/sign-psbt.wlt --out /tmp/q1-sign \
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

# The card in slot A, then Ready To Sign (first on the main menu): the
# firmware finds the one PSBT on it and shows "OK TO SEND?": "Sending" and
# the amount, the network fee, the inputs and outputs, each output's amount
# and address; down scrolls a page, to "Change back:" and the change.
card    put unsigned.psbt unsigned.psbt
run     1s
press   enter
wait    region 0 16 310 22 ~ "OK TO SEND?"           within 60s
settle  500ms within 10s
expect  region 0 60 310 22 ~ "Sending 0.00060000 BTC"
expect  region 0 82 310 22 ~ "Network fee 0.00001000 BTC"
png     sign-review.png
press   down
settle  500ms within 10s
expect  region 0 82 310 22 ~ "Change back:"
expect  region 0 104 310 22 ~ "0.00039000 BTC"
png     sign-review-change.png
# "Press ENTER to approve and sign transaction. CANCEL to abort."
press   enter
wait    region 0 16 285 22 ~ "PSBT Signed"           within 60s
settle  500ms within 10s
expect  region 0 104 310 22 ~ "unsigned-signed.psbt"
png     sign-done.png

card    expect unsigned-signed.psbt             within 10s
card    get unsigned-signed.psbt signed.psbt
card    get unsigned-final.txn final.txn
host    run cat "$WLT_OUT/final.txn"
capture TX host output
btc     tx "$TX" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
host    run cat "$WLT_OUT/signed.psbt"
capture SIGNED host output
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
