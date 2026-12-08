# Synthetic Model One: files a run reads that the page does not bundle
# (web/e2e/run.mjs). The image is named by a path, the include is not in
# the bundle, and the include sets the variable that names the file the
# `btc` step reads: in the tab, the page asks for each and keeps it; the
# CLI and the server read them beside the scenario (the test writes them
# there). The image is the TRZF stand-in, which spins; the multisig setup
# file is scenarios/coldcard-mk3/multisig.txt, whose 0/0 address is pinned
# in tests/coldcard_mk3.rs.

model   trezor-t1b1
image   e2e-image.bin
include e2e-private.inc
btc     multisig-address $MS 0/0 bc1qm43n7nnev58aj3nrznz2xscgv98t7gxycq5pmp20a5vzfp5t0q2s7r6twa
run     50ms
diag
