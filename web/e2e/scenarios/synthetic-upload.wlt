# Synthetic Model One: a `trezor upload` of a published version, by name
# (web/e2e/run.mjs). In the tab, the page gathers the file before the run:
# the test chooses one for it (the synthetic image, nothing a bootloader
# would take; the stand-in spins and answers nothing). The step reads it
# and starts the upload; what the device makes of it is not the point.

model   trezor-t1b1
run     100ms
trezor  start
trezor  upload fw:0.0.1-e2e
run     100ms
diag
