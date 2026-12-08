# Krux on the Maix Amigo, from a freshly flashed NOR to the login menu:
# the real boot chain (boot ROM, Kboot, MaixPy), Krux v26.11.0's
# `maixpy_amigo` build, its splash and disclaimer. Shared by the Amigo's
# Krux scenarios (`include boot.inc`), ending at `checkpoint
# krux-amigo-login`.
#
# The Amigo has a touch panel over its 320 x 480 screen and three buttons
# (A enter, B next, C back). Krux on a touchscreen lays every menu out as
# full-width bands and takes a tap anywhere in a band as that entry; the
# scenarios tap. Krux takes input only once a page has settled, so each tap
# waits for its page's text and then 700 ms of a still screen.

model   krux-amigo
image   fw:26.11.0
font    krux-amigo.glyphs

# Kboot, MaixPy, Krux's splash, then its disclaimer.
wait    screen ~ "research and"           within 40s
settle  700ms                             within 10s
png     krux-amigo-disclaimer.png
touch   160 240
wait    screen ~ "I understand"           within 10s
settle  700ms                             within 10s
png     krux-amigo-understand.png
touch   160 240

# The login menu.
wait    screen ~ "Load Mnemonic"          within 10s
settle  700ms                             within 10s
png     krux-amigo-login.png
checkpoint krux-amigo-login
