# Synthetic Model One: the browser tests' scenario (web/e2e/run.mjs).
#
# The image is uploaded with the run: tests/save_state.rs's TRZF stand-in,
# which spins at its reset vector. The scenario proves the tab runs a
# scenario to the end and reports it, not anything about a Trezor.

model   trezor-t1b1
run     200ms
diag
mark    screen
run     100ms
expect  screen unchanged
