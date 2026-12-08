# OneKey Pro: from a blank board to the application's first screen.
#
# The bootloader's first boot and Factory Mode (`factory.inc`), then
# application 4.21.0: its SE sessions (master and fingerprint SE), its
# BLE co-processor's check, its two FAT volumes (OneKey's resource
# package on the first, `resources auto`), and the first screen of its
# set-up, the language list.

model      onekey-pro
image      fw:4.21.0
bootloader auto
resources  auto
font       onekey-pro.glyphs
seed       1

include factory.inc
wait    region 0 195 480 70 ~ "Language"   within 30s
settle  500ms within 10s
expect  region 20 300 440 60 ~ "English"
checkpoint pro-language
png     language.png
