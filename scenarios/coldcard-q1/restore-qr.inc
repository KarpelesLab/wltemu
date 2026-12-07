# From the Empty Wallet menu (pin.inc): the QR key opens the scanner ("Scan
# XPRV/Words/Codex32, or CANCEL"), and BIP-39's test mnemonic "abandon ...
# about" is held up to it as text (`qr`, the scanner module modelled in
# src/wallet/coldcard/qr.rs). "Applying...", the first-seed story (USB, NFC
# and VirtDisk disabled, as on the Mk4), ENTER, the main menu.

run     500ms
press   qr
wait    region 0 16 310 224 ~ "Scan XPRV/Words"      within 10s
settle  500ms within 10s
png     restore-scan.png
qr      abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about
wait    region 0 16 310 224 ~ "Applying"             within 10s
wait    region 0 16 310 22 ~ "Welcome"               within 120s
settle  1s within 30s
png     restore-welcome.png
press   enter
wait    region 0 16 310 224 ~ "Advanced/Tools"       within 30s
settle  500ms within 10s
png     restore-main-menu.png
