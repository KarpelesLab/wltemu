# OneKey Pro: the JPEG wallpapers, checked against the resource package's
# own files.
#
# With "abandon x11 about" restored (`recover-abandon.inc`): the app drawer,
# Settings -> General -> Wallpaper -> Lock Screen -> Change. "Change
# Wallpaper" lists the package's wallpapers as 144 x 240 thumbnails
# (`res/zoom-wallpaper-N.jpg`), each decoded by the H7's JPEG codec (MDMA)
# and turned into RGB565 by DMA2D (YCbCr input); the first row's three
# are checked by their mean colour against the same files decoded by an
# independent decoder (Pillow; docs/wallets/onekey.md, *Pro application
# 4.21.0*). The second is picked, its preview confirmed (the check mark),
# and the device locked over USB: the lock screen then shows
# `res/wallpaper-2.jpg` (480 x 800), dimmed. A decoder, conversion or
# blend that goes wrong (LVGL's "No data", a white or black screen, wrong
# chroma) fails a colour check.
#
# Expected colours (`region ... colour RRGGBB T`, the region's mean within
# T levels on every channel), computed from the package files with
# Pillow, each region inset 16 pixels from the thumbnail's rounded corners:
#   zoom-wallpaper-1.jpg 684f67, -2 8a7189, -3 171f2e (the third, darkest
#   and most detailed, draws 141d2b: within 3);
#   the lock screen, region 40 300 400 350: wallpaper-2.jpg's mean there
#   (7d6b9d) dimmed to 63 %, 4f4463; the screen draws 4d4362 (the dimming
#   is the application's overlay, measured here: per pixel the screen is
#   wallpaper-2 x 0.632 within 3.4 levels, and 12 off its `-blur` file).
#
#   wltemu script wallpaper.wlt --out DIR [--prefix-state DIR]

include recover-abandon.inc

# The home screen; swipe up for the app drawer, then Settings.
swipe   240 760 240 250 600ms
settle  1s within 30s
touch   344 530
settle  1s within 30s
touch   240 195                       # General
settle  1s within 30s
touch   240 286                       # Wallpaper
settle  1s within 30s
png     wallpaper-menu.png
touch   240 190                       # Lock Screen
settle  1s within 30s
touch   240 740                       # Change
settle  1s within 30s
png     wallpaper-collection.png
expect  region 24 476 112 208 colour 684f67 8
expect  region 184 476 112 208 colour 8a7189 8
expect  region 344 476 112 208 colour 171f2e 8

# The second: its preview, then the check mark.
touch   250 580
settle  1s within 30s
png     wallpaper-preview.png
touch   443 80
settle  1s within 30s

# Locked: the chosen wallpaper behind "Tap to unlock".
trezor  send   LockDevice
trezor  expect Success within 10s
run     3s
png     wallpaper-locked.png
expect  region 40 300 400 350 colour 4f4463 8
