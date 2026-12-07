# Krux on the M5StickV, from a freshly flashed NOR to the login menu:
# the real boot chain (boot ROM, Kboot, MaixPy), Krux v26.11.0, its splash
# and disclaimer. Shared by the Krux scenarios (`include boot.inc`), ending
# at `checkpoint krux-login` with "Load Mnemonic" selected.
#
# Buttons: A (front) = enter, B (side) = next, power = previous. Krux takes
# a press only once a page has settled, so each press waits for its page's
# text and then 700 ms of a still screen.

model   krux-m5stickv
image   fw:26.11.0
font    krux-m5stickv.glyphs

# Kboot, MaixPy, Krux's splash, then its disclaimer.
wait    screen ~ "research and"           within 30s
settle  700ms                             within 10s
png     krux-disclaimer.png
press   a
wait    screen ~ "I understand"           within 10s
settle  700ms                             within 10s
press   a

# The login menu: "Load Mnemonic" is the first entry.
wait    screen ~ "Load Mnemonic"          within 10s
settle  700ms                             within 10s
checkpoint krux-login
