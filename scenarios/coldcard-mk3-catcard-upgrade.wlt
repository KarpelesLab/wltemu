# CatCard upgraded over USB on the Mk3 board: 7.0.0-alpha5 takes
# 7.0.0-beta1 through its own protocol (CatCard docs/USB.md, "The device
# takes a raw image; the host unwraps the container", "One offer at a
# time", "Enumeration is not gated by the PIN; upgrades are"), the stock
# v3.0.6 bootloader installs it, and beta1 runs with the PIN chosen under
# alpha5.
#
# - alpha5 from the firmware cache (`image fw:7.0.0-alpha5`) on the v3.0.6
#   bootloader. `Identify` in the clear: protocol 2, the state byte BLANK
#   (02: no PIN set), capabilities d2, board "mk3", "7.0.0a5". An offer
#   before the PIN is `NotNow` on its first report: the device stages
#   nothing;
# - PIN 12-3456 chosen and logged in, as in the other CatCard scenarios;
# - `catcard upgrade fw:7.0.0-beta1`: the DfuSe file unwrapped on the host
#   (its one element, the signed image with its header at 0x3F80), sent as
#   one `UpgradeOffer` message of 850,944 bytes in 64-byte reports; the
#   device stages it, checks it and answers Ok;
# - the device asks "Install firmware?" with the image's version and build
#   time and whose key signed it ("dev key (not genuine)": the release is
#   signed with CatCard's published development key); OK installs: the
#   device reboots, the stock bootloader verifies and copies the staged
#   image ("Verifying", then its red-light "Danger! Caution!" for an image
#   not signed by Coinkite) and CatCard 7.0.0-beta1 asks for the PIN;
# - `Identify` now says "7.0.0b1", the state locked (00); the PIN chosen
#   under alpha5 logs in to beta1's menu, and `Identify` says unlocked (01).
#
#   wltemu script scenarios/coldcard-mk3-catcard-upgrade.wlt --out /tmp/catcard-upgrade

model      coldcard-mk3
font       catcard-mk3.glyphs
image      fw:7.0.0-alpha5
bootloader fw:3.0.6

run     45s
wait    region 0 0 122 64 ~ "No PIN set"            within 10s
png     upgrade-alpha5.png
catcard clear  Identify
catcard expect Ok 020002d2036d6b3307372e302e306135 within 5s
# Locked: an offer is "not now" on its first report.
catcard clear  UpgradeOffer 00000000
catcard expect NotNow within 5s

# "No PIN set": PIN 12-3456 chosen (prefix, the anti-phishing words
# accepted, suffix; the same again to confirm), then the login with it.
press ok
run 1s
type 12
run 500ms
press ok
run 2s
press ok
run 2s
type 3456
run 500ms
press ok
run 3s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 5s
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 10s
wait    region 0 0 122 15 ~ "CatCard"               within 10s

# The offer, and the person's answer on the device.
catcard upgrade fw:7.0.0-beta1 within 120s
wait    region 0 0 122 64 ~ "Install firmware?"     within 10s
expect  region 0 0 122 64 ~ "7.0.0b1 2026-11-13 13:39"
expect  region 0 0 122 64 ~ "dev key (not genuine)"
png     upgrade-offer.png
press   ok
# The stock bootloader: "Verifying", the red-light warning, then beta1.
wait    region 0 0 122 64 ~ "Verifying"             within 30s
wait    region 0 0 122 64 ~ "Danger! Caution!"      within 60s
wait    region 0 0 122 64 ~ "PIN prefix"            within 90s
png     upgrade-beta1-pin.png
diag
catcard clear  Identify
catcard expect Ok 020000d2036d6b3307372e302e306231 within 5s

# The PIN chosen under alpha5 opens beta1: its menu, and unlocked.
type 12
run 500ms
press ok
run 3s
press ok
run 2s
type 3456
run 500ms
press ok
run 10s
wait    region 0 0 122 15 ~ "CatCard"               within 10s
expect  region 0 15 122 15 ~ "New"
png     upgrade-beta1-menu.png
catcard clear  Identify
catcard expect Ok 020001d2036d6b3307372e302e306231 within 5s
