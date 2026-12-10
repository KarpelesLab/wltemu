# Coldcard Q, stock 1.5.3Q (factory image): Reflash GPU, the path back into
# the STM32C011's ROM bootloader (gpu.md: "Enter the BL via the app `b`
# command + `reset()` pulse"). On the PIN-set unit, Advanced/Tools -> I Am
# Developer. (the "Are you SURE ?!?" story read to its end and accepted)
# -> Reflash GPU: "We have version: 1.3.3 / Continue?", ENTER. The main
# firmware sends the GPU application `b` (it answers "OK") and pulses
# G_RESET (PE6, the C011's NRST); the C011 must come back up in its ROM
# bootloader at 0x64 (RM0490 Table 9, note 1: the EMPTY flag the
# application sets forces system memory, and §3.1.4: a system reset does
# not touch it), which the firmware erases and programs as at first boot,
# then "Upgraded/reflashed. New version is: 1.3.3".
#
# FAILS on rsemu 0.0.31: its flash model reruns the empty check on a system
# reset, so EMPTY is lost, the C011 boots its application again, and the Q
# says "GPU Flash Failed! gpu.py:294" (rsemu#237; checked with a local
# rsemu that keeps EMPTY across a warm reset, where this passes).
#
#   wltemu script scenarios/coldcard-q1/reflash-gpu.wlt --out /tmp/q1-reflash \
#       [--prefix-state ~/.cache/wltemu/prefix]

model   coldcard-q1
image   fw:1.5.3Q:factory
font    coldcard-q1.glyphs

include factory.inc
include pin.inc
checkpoint q1-blank

# The Empty Wallet menu: New Seed Words, Codex32, Import Existing, Migrate
# Coldcard, Key Teleport (start), Advanced/Tools (sixth), Settings. The
# status bar keeps changing, so the steps run for a while rather than wait
# for a still screen.
run     2s
press   down
press   down
press   down
press   down
press   down
run     500ms
press   enter
wait    region 0 16 310 224 ~ "Temporary Seed"       within 10s
run     1s
# I Am Developer. is the eighth item.
press   down
press   down
press   down
press   down
press   down
press   down
press   down
run     500ms
press   enter
wait    region 0 16 310 224 ~ "Do not proceed unless you know" within 10s
run     1s
press   down
press   down
press   down
press   down
press   down
run     1s
press   enter
# DevelopersMenu: Serial REPL, Warm Reset, Restore Bkup, Reflash GPU.
wait    region 0 16 310 224 ~ "Reflash GPU"          within 10s
run     1s
press   down
press   down
press   down
run     500ms
press   enter
wait    region 0 16 310 224 ~ "We have version: 1.3.3" within 10s
run     500ms
png     reflash-ask.png
press   enter
wait    region 0 16 310 224 ~ "Reflashing"           within 10s
wait    region 0 16 310 22 ~ "Upgraded/reflashed."   within 60s
png     reflash-done.png
expect  region 0 60 310 22 ~ "New version is: 1.3.3"
diag
