# Synthetic OneKey Touch: a `resources` package installed on the eMMC
# (web/e2e/run.mjs). In the tab, the page gathers the file before the run:
# the test chooses a tiny ZIP for it. The image is tests/onekey_boards.rs's
# direct-boot stand-in, which spins: the run proves the package reached the
# board (a package the board refuses fails the run), not anything about
# OneKey's firmware.

model     onekey-touch
resources e2e-res.zip
run       100ms
diag
