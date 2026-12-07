# From the main menu: Advanced/Tools -> View Identity, "Master Key
# Fingerprint:" and the fingerprint on the line below it, in `FP`.

# Advanced/Tools (fifth: Ready To Sign, Passphrase, Scan Any QR Code,
# Address Explorer, Advanced/Tools) -> View Identity (seventh: Backup,
# Export Wallet, Upgrade Firmware, File Management, Secure Notes &
# Passwords, Derive Seeds (BIP-85), View Identity).
press   down
press   down
press   down
press   down
run     500ms
press   enter
wait    region 0 16 310 224 ~ "View Identity"        within 10s
run     500ms
press   down
press   down
press   down
press   down
press   down
press   down
run     500ms
press   enter
wait    region 0 16 310 22 ~ "Master Key Fingerprint" within 10s
settle  500ms within 10s
png     restore-identity.png
capture FP region 0 60 310 22 nospace
