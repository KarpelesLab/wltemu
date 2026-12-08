# OneKey Touch: from a blank board to the application's first screen.
#
# The bootloader's factory flow (`factory.inc`), then application 4.12.0:
# it mounts the two FAT volumes of its eMMC (OneKey's resource package on
# the first, `resources auto`), reads its fonts off it and draws the first
# screen of its set-up, the language list.

model      onekey-touch
image      fw:4.12.0
bootloader auto
resources  auto
font       onekey-touch.glyphs
seed       1

include factory.inc
wait    screen ~ "Language"           within 20s
settle  500ms within 10s
expect  screen ~ "English"
checkpoint touch-language
png     language.png
