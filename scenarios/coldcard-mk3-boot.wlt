# Coldcard Mk3, stock v3.0.6: the real bootloader boots and draws its first
# screen, "Replug" (docs/wallets/coldcard.md), 3.1 s of virtual time
# after reset. At the emulator's ~x0.05 (rsemu#87) this takes ~80 s.
#
#   wltemu script scenarios/coldcard-mk3-boot.wlt
#   wltemu matrix --scenario scenarios/coldcard-mk3-boot.wlt --versions 3.0.6,3.2.2,4.1.9
#
# The image is fetched from Coinkite's signed list and cached (`wltemu fw`).

model   coldcard-mk3
image   fw:3.0.6

# The exact frame the v3.0.6 bootloader draws: FNV-1a over the 128x64 RGBA
# screen (`show` prints it). An image whose bootloader draws anything else
# fails here, with the hash it showed instead.
wait    screen == 48ff88c5fd5dc0ca      within 5s

# It seeded itself from the STM32 RNG on the way (rsemu#73 meters).
expect  entropy STM32L496RGT6 delivered >= 32

# With a glyph font learned from this screen (docs/automation.md):
#   wltemu glyphs learn coldcard-mk3.glyphs coldcard-mk3-replug.png --text Replug
# the check can read the text instead of comparing pixels:
#   font    coldcard-mk3.glyphs
#   expect  screen ~ "Replug"

png     coldcard-mk3-replug.png
show
