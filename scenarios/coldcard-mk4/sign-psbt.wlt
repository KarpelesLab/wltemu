# Coldcard Mk4, stock v5.6.3 (factory image): sign a PSBT from the microSD
# card on the restored "abandon ... about" wallet. `unsigned.psbt` is the
# Mk3's fixture (made by wltemu::drive::btc::psbt::unsigned; a test keeps
# the two copies equal): one input, 100000 sat on the first BIP-84 address
# of that seed (a made-up previous transaction, never broadcast), 60000 sat
# out, 39000 back to change. The review is read off the screen; the signed
# PSBT and the final transaction come back on the card and are checked by
# wltemu (Bitcoin Core's standard script rules, BIP-174 finalizing),
# offline.
#
# DRAFT past restore-abandon.inc: the seed cannot be saved yet (rsemu#179),
# and the card needs rsemu#177 (the L4+ SDMMC hands the SCR over before the
# HAL reads it, so the firmware cannot use the card). README.md. The review
# steps are the Mk3's (scenarios/coldcard-mk3/sign-psbt.wlt, which runs).
#
#   wltemu script scenarios/coldcard-mk4/sign-psbt.wlt --out /tmp/mk4-sign

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc
include pin.inc
include restore-abandon.inc

card    put unsigned.psbt unsigned.psbt
run     1s
press   ok
wait    region 0 0 122 17 ~ "TO SEND?"          within 60s
settle  500ms within 10s
expect  region 0 20 122 13 ~ "0.00060000 BTC"
png     sign-review.png
repeat  20
  press   8
  settle  300ms within 10s
  break if region 0 14 122 13 ~ "0.00039000 BTC"
end
png     sign-review-change.png
press   ok
wait    region 0 0 122 17 ~ "PSBT Signed"       within 60s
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
