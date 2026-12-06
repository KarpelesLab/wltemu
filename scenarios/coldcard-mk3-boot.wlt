# Coldcard Mk3, stock v3.0.6: the real bootloader boots, self-provisions SE1
# (the screen meanwhile is a field of noise with a hatched bottom band) and
# draws "Replug" (docs/wallets/coldcard.md), 5.7 s of virtual time after
# reset on rsemu 0.0.27 (3.1 s on the rsemu it was first measured on), about
# as long of host time. wltemu replugs it 300 ms later; "Verifying" follows.
#
#   wltemu script scenarios/coldcard-mk3-boot.wlt
#   wltemu matrix --scenario scenarios/coldcard-mk3-boot.wlt --versions 3.0.6,4.1.9,4.2.0   # all pass, 7 s each
#
# The image is fetched from Coinkite's signed list and cached (`wltemu fw`).

model   coldcard-mk3
image   fw:3.0.6

font    coldcard-mk3.glyphs

# The word, read with the glyph font (learned from this screen:
#   wltemu glyphs learn coldcard-mk3.glyphs coldcard-mk3-replug.png --text Replug
# docs/automation.md); any bootloader that asks for a replug passes.
wait    screen ~ "Replug"               within 10s

# And the exact frame the v3.0.6 bootloader draws: FNV-1a over the 128x64
# RGBA screen (`show` prints it), unchanged since it was first recorded.
expect  screen == 48ff88c5fd5dc0ca

# It seeded itself from the STM32 RNG on the way (rsemu#73 meters).
expect  entropy STM32L496RGT6 delivered >= 32

png     coldcard-mk3-replug.png
show
