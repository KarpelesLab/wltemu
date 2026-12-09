# Foundation Passport Founder's Edition, v2.4.0: sign a PSBT from the
# microSD card with the restored "abandon x11 about" (`abandon.inc`), the
# transaction reviewed on the device's screen, and the signed PSBT checked
# independently (wltemu's btc steps, outscript).
#
# The PSBT is unsigned.psbt (scenarios/coldcard-mk3/unsigned.psbt)
# (`wltemu::drive::btc::psbt::unsigned` makes it): it spends 100 000 sat
# from the words' first BIP-84 address, pays 60 000 to
# bc1qw508d6qejxtdg4y5r3zarvary0c5xw7kv8f3t4 and 39 000 back to the
# wallet's first change address, 1 000 fee.
#
# Sign with microSD -> the file -> the device checks the change, then
# shows the output, the change and the fee, a page each (each page is
# scrolled to its end before the check key takes it), and asks "Sign
# transaction?". It writes `unsigned-signed-001.psbt` beside the original.
#
# Checks: the amounts and the destination read off the review pages; the
# signed PSBT (Passport writes it in Base64, as the unsigned one came),
# finalized and extracted, spends the input under Bitcoin
# Core's script rules and pays those outputs, the destination as read.
#
# Signing over QR (Sign with QR Code, an animated `crypto-psbt` UR) does
# not work yet: the device scans the parts but its decoder reports a
# capacity of 0 fragments (docs/wallets/passport.md, open questions).
#
#   wltemu script scenarios/passport/sign-psbt.wlt --out DIR [--prefix-state DIR]

include abandon.inc

card    put unsigned.psbt unsigned.psbt
press   down
press   select
wait    region 20 52 170 18 ~ "microSD"                within 10s
press   select

# The output.
wait    region 14 80 190 180 ~ "Destination"           within 30s
settle  500ms                                          within 10s
expect  region 14 80 190 180 ~ "0.00060000 BTC"
capture D1 region 30 186 165 70 line 0 nospace
capture D2 region 30 186 165 70 line 1 nospace
capture D3 region 30 186 165 70 line 2 nospace
capture D4 region 30 186 165 70 line 3 nospace
env     DEST $D1$D2$D3$D4
png     passport-sign-output.png
press   down
press   down
press   down
press   select
# The change: its amount, then its address.
wait    region 14 80 190 60 ~ "Change Amount"          within 10s
expect  region 14 80 190 60 ~ "0.00039000 BTC"
press   select
wait    region 14 80 190 180 ~ "Destination"           within 10s
expect  region 14 80 190 180 ~ "0.00039000 BTC"
press   down
press   down
press   down
press   select
# The fee.
wait    region 14 80 190 60 ~ "Network Fee"            within 10s
expect  region 14 80 190 60 ~ "0.00001000 BTC"
png     passport-sign-fee.png
press   select
wait    region 14 46 202 210 ~ "Sign transaction"      within 10s
press   select
wait    region 20 52 170 18 ~ "Signature added"        within 120s
png     passport-sign-done.png

# What came back on the card.
card    expect unsigned-signed-001.psbt                within 10s
card    get unsigned-signed-001.psbt signed.psbt
host    run cat "$WLT_OUT/signed.psbt"
capture SIGNED host output
btc     psbt "$SIGNED" spends bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu 100000 pays $DEST 60000 bc1q8c6fshw2dlwun7ekn9qwf37cu2rn755upcp6el 39000
