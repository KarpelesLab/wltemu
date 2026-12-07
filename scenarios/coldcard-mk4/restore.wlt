# Coldcard Mk4, stock v5.6.3 (factory image): restore BIP-39's test
# mnemonic "abandon ... about" (12 words) on the device and check the master
# key fingerprint it shows: 73C5DA0A, the published one, derived again by
# wltemu (outscript).
#
# Runs on rsemu 0.0.28 (README.md), with wltemu's rsemu#190 STOP-GAP.
#
#   wltemu script scenarios/coldcard-mk4/restore.wlt --out /tmp/mk4-restore

model   coldcard-mk4
image   fw:5.6.3:factory
font    coldcard-mk4.glyphs

include factory.inc
include pin.inc
checkpoint mk4-blank
include restore-abandon.inc
png     restore-main-menu.png

include identity.inc
expect  region 0 40 122 13 ~ "73C5DA0A"
capture FP region 0 40 122 13 nospace
btc     fingerprint "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about" "$FP"
