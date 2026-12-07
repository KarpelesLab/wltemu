# Coldcard Q scenarios

Stock Coldcard Q firmware (the v1.5.3Q `-factory` image, which carries the
bootloader) on the Q board (`machines/coldcard-q1.board`): the ST7789 LCD,
the QWERTY keyboard, the QR scanner module, the battery, SE1, SE2, the NFC
tag and the STM32C011 GPU co-processor. Driven on the keyboard (`press
enter`, `press down`, `type`; each key by its legend, docs/automation.md)
and the scanner (`qr TEXT`), read off the LCD with `coldcard-q1.glyphs`.

| file | what it does |
|---|---|
| `factory.inc` | a blank unit: SE provisioning and the power-off the replug stands for, the factory self-test (the battery test with the USB plug pulled, the three colours), which fails at the GPU step (below); "Ship W/O Bag", the unplug; the terms |
| `pin.inc` | terms, "NOT BAGGED", Choose PIN Code, the warning read to the end and 6, PIN 12-3456 on the Q's one-screen entry (first part, anti-phishing words, second part; again to confirm); ends on the Empty Wallet menu |
| `restore-qr.inc` | the QR key at the Empty Wallet menu ("Scan XPRV/Words/Codex32, or CANCEL"), "abandon ... about" held up to the scanner as text (`qr`), "Applying...", the first-seed story (USB, NFC, VirtDisk disabled), the main menu |
| `identity.inc` | Advanced/Tools -> View Identity: "Master Key Fingerprint:" and the fingerprint, in `FP` |
| `restore-qr.wlt` | the restore by scan; the fingerprint shown is 73C5DA0A, checked against the words (`btc fingerprint`) |
| `passphrase.wlt` | on that wallet, TREZOR typed on the keyboard (SHIFT held, as the firmware reads it from the matrix with the letters) in "Your BIP-39 Passphrase" and applied: the story titled "[B4E3F5ED]" and the main menu headed by it, checked against the derivation |

`checkpoint q1-blank` marks the end of the shipped, PIN-set unit and
`checkpoint q1-abandon` the restored one.

## What runs, and on what

rsemu 0.0.28, 2026-12-08, 1.5.3Q factory image: factory.inc and pin.inc
pass, and `restore-qr.wlt` and `passphrase.wlt` pass (the seed is saved, with wltemu's
rsemu#190 STOP-GAP as on the Mk4; the Q also switches USB off after its
first seed). The self-test cannot pass the GPU step yet: the
C011 is on the board (rsemu#184), blank as from ST, and the firmware takes
its ROM bootloader for dead because rsemu's Get answer is one command short
(rsemu#192); with that corrected, the firmware programs the C011 by itself,
but every byte the GPU sends back reads `FF` (rsemu#193).
docs/wallets/coldcard.md, "The Q's GPU", has the bus traffic.

## The font

`coldcard-q1.glyphs`, learned from emulator renders of the vendor's
fonts, so not in the repository; looked up beside the scenarios, then in
`~/.local/share/wltemu/glyphs/`. The text sits in 22-pixel lines below the
16-pixel status bar, and the scroll bar is right of x = 310, so a line is
`region 0 Y 310 22` with Y = 16 + 22 k:

```sh
S=<run dir>
wltemu glyphs learn coldcard-q1.glyphs $S/final.png --region 0,38,310,22 --text "Version: 1.5.3Q"
```

A highlighted menu item is dark on amber; its letters are separate
templates, learned the same way from a screen where it is highlighted. The
colour screens of the self-test put their question in black boxes, which
the scenarios do not read.
