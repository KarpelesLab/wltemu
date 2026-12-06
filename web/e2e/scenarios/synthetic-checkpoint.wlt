# Synthetic Model One: a prefix state (web/e2e/run.mjs).
#
# The first run keeps the state at the checkpoint; the next resumes there
# and ends on the same screen.

model   trezor-t1b1
run     200ms
press   left
checkpoint booted
run     100ms
press   right
run     50ms
