# Foundation Passport Founder's Edition, v2.4.0: from a blank unit to the
# seed menu (Create New Seed / Import Seed / Restore Backup). Shared by the
# Passport scenarios (`include setup.inc`); ends at `checkpoint
# passport-seed-menu` with "Create New Seed" selected.
#
# The device's own flow, read off its screen: the welcome screens, Manual
# Setup (not Envoy), the Terms of Use, the PIN 123456 set twice (the
# firmware stores it in the ATECC608A), the firmware update declined. The
# keys are the catalog's: `select` is the check key (bottom right), `back`
# the X / back key, `up`/`down` the D-pad.
#
# Text is read in two places with `passport-founders.glyphs`: the card
# (region 14 46 202 210, black on white) and the black heading bar at its
# top (region 20 52 190 18, white on black). The title bar above them sits
# on a dithered background, which the glyph reader cannot binarise, so it
# is not read. The font reads a capital I as l ("PlN").

model   passport-founders
image   fw:2.4.0
font    passport-founders.glyphs
# A page takes a key once its slide-in is over: after each key, wait for a
# still screen (a blinking cursor caps that wait at 5 s, not an error).
keytime 100ms 200ms settle 400ms

wait    region 14 46 202 210 ~ "Welcome to Passport"    within 10s
png     passport-welcome.png
press   select
wait    region 14 46 202 210 ~ "quiet and secure"       within 10s
press   select
wait    region 14 46 202 210 ~ "Manual Setup"           within 10s
press   down
press   select
wait    region 14 46 202 210 ~ "Manual setup is for"    within 10s
press   select
wait    region 14 46 202 210 ~ "setup guide"            within 10s
press   select
wait    region 14 46 202 210 ~ "Terms of Use"           within 10s
press   select
wait    region 14 46 202 210 ~ "time to set"            within 10s
press   select
wait    region 14 46 202 210 ~ "no way to"              within 10s
press   select
checkpoint passport-pin-intro
wait    region 14 46 202 210 ~ "Please record your"     within 10s
press   select
wait    region 20 52 190 18 ~ "Enter PlN"               within 10s
type    123456
press   select
wait    region 20 52 190 18 ~ "Confirm PlN"             within 10s
type    123456
press   select
wait    region 14 46 202 210 ~ "set successfully"       within 60s
press   select
wait    region 14 46 202 210 ~ "update Passport"        within 10s
press   back
wait    region 14 46 202 210 ~ "earliest convenience"   within 10s
press   select
wait    region 14 46 202 210 ~ "import a wallet seed"   within 10s
press   select
wait    region 14 46 202 210 ~ "Restore Backup"         within 10s
checkpoint passport-seed-menu
