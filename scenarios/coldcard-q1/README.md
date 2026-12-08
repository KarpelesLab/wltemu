# Coldcard Q scenarios

Stock Coldcard Q firmware (the v1.5.3Q `-factory` image, which carries the
bootloader) on the Q board (`machines/coldcard-q1.board`): the ST7789 LCD,
the QWERTY keyboard, the QR scanner module, the battery, SE1, SE2, the NFC
tag and the STM32C011 GPU co-processor. Driven on the keyboard (`press
enter`, `press down`, `type`; each key by its legend, docs/automation.md)
and the scanner (`qr TEXT`), and the two microSD slots (`card ...` for
slot A, `card slot 1 ...` for slot B), read off the LCD with
`coldcard-q1.glyphs`.

| file | what it does |
|---|---|
| `factory.inc` | a blank unit: SE provisioning and the power-off the replug stands for, the factory self-test (the battery test with the USB plug pulled, the three colours, the GPU's test pattern, the NFC light and a phone's tap, the keyboard test, the lights, microSD slots A and B) to "PASS / Selftest complete"; "Bag Me Now" with the bag's barcode scanned (`qr 1234567890`), "Put into bag and seal now.", the unplug; the terms |
| `pin.inc` | terms, the bag number story (titled 1234567890), Choose PIN Code, the warning read to the end and 6, PIN 12-3456 on the Q's one-screen entry (first part, anti-phishing words, second part; again to confirm); ends on the Empty Wallet menu |
| `restore-qr.inc` | the QR key at the Empty Wallet menu ("Scan XPRV/Words/Codex32, or CANCEL"), "abandon ... about" held up to the scanner as text (`qr`), "Applying...", the first-seed story (USB, NFC, VirtDisk disabled), the main menu |
| `identity.inc` | Advanced/Tools -> View Identity: "Master Key Fingerprint:" and the fingerprint, in `FP` |
| `restore-qr.wlt` | the restore by scan; the fingerprint shown is 73C5DA0A, checked against the words (`btc fingerprint`) |
| `passphrase.wlt` | on that wallet, TREZOR typed on the keyboard (SHIFT held, as the firmware reads it from the matrix with the letters) in "Your BIP-39 Passphrase" and applied: the story titled "[B4E3F5ED]" and the main menu headed by it, checked against the derivation |

`checkpoint q1-blank` marks the end of the shipped, PIN-set unit and
`checkpoint q1-abandon` the restored one.

## What runs, and on what

**rsemu 0.0.29**, 2026-12-08, 1.5.3Q factory image, with wltemu's
C011 APB-bridge STOP-GAP and slot B: factory.inc (self-test PASS, Bag Me
Now), pin.inc, `restore-qr.wlt` (73C5DA0A) and `passphrase.wlt`
(B4E3F5ED) pass, the screens clean.

The GPU co-processor (STM32C011) works as gpu.md describes the bench:
blank from ST, the firmware programs it through ST's ROM I2C bootloader at
boot (0.0.29 fixed the bootloader's framing, rsemu#192, and the I2C
transmitter's clock stretch, rsemu#193), and it answers `v` with "1.3.3".
That needed a 20 us scheduler quantum on this board, so the two chips run
in short enough turns for the C011 to serve each I2C command
(docs/wallets/coldcard.md, "The Q's GPU"). So the self-test goes on, and
factory.inc answers its steps: "GPU Test okay?", "NFC light green?", the
phone tap, the keyboard test (it asks for keys in an order that changes
from run to run, so factory.inc sweeps every key until it is over), the
lights and the microSD test, slot A and then slot B (the board's SD mux on
SD_MUX, PC13). G_RESET is wired to the C011's NRST (rsemu#186). The seed
save needs no stop-gap any more (rsemu#190).

The GPU draws the text cursor and the busy bar. Until the STOP-GAP it drew
wrong: runs of orange and purple stripes over text the main MCU drew,
because its SPI bytes were cut by its own CS, which it raises as soon as
the Tx FIFO reads empty; on silicon the C011's APB bridge gives the byte
time to finish, and rsemu's C011 template has none (docs/wallets/coldcard.md,
"Stray pixels, traced"). The cursor also blinks, so a `settle` on a screen
with a cursor never ends; factory.inc waits with `run` there.

On rsemu 0.0.28 factory.inc and pin.inc passed and `restore-qr.wlt` and
`passphrase.wlt` passed with wltemu's rsemu#190 STOP-GAP, the self-test
failing at the GPU step.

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
