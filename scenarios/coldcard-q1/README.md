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
| `onboarding.wlt` | New Seed Words -> 12 Words -> Dice Rolls (the entropy-source menu: Mash Keys, Dice Rolls, Coin Flips, View TRNG Words), 50 rolls typed, "Record these 12 secret words!" (all twelve on one screen, two columns) read off the LCD and checked as BIP-39 (`btc mnemonic`), the quiz ("Word N is?", three choices) answered from them, the first-seed story, the main menu; then View Identity's fingerprint checked against the words |
| `sign-psbt.wlt` | on the restored wallet, `unsigned.psbt` (the Mk3's fixture, copied) from the card in slot A: Ready To Sign, "OK TO SEND?" (sending 0.00060000 BTC, fee 0.00001000 BTC, then "Change back: 0.00039000 BTC"), ENTER, "PSBT Signed"; the signed PSBT and the final transaction taken off the card and verified offline (txid 68dffdb4..., the one the Mk3 and Mk4 make from the same PSBT) |
| `reflash-gpu.wlt` | on the PIN-set unit, Advanced/Tools -> I Am Developer. -> Reflash GPU: "We have version: 1.3.3", ENTER; the C011 back into its ROM bootloader (`b`, the application's EMPTY flag, G_RESET), erased and programmed again, "Upgraded/reflashed. New version is: 1.3.3" (rsemu 0.0.32 on; 0.0.31 said "GPU Flash Failed! gpu.py:294", rsemu#237). The menu presses are 300 ms apart, as a person follows the cursor |
| `file-picker.wlt` | on the restored wallet, three PSBTs on the card (4580.psbt, BGJQ.psbt, XYZ.psbt): Ready To Sign shows a file picker, "[Sign All]" and the three names, each highlighted in turn with the down key | every name reads in the body face and highlighted (dark on amber): the capitals and digits the menus never show highlighted. 19 s of host time from the wallet's prefix state (2026-12-12) |

`checkpoint q1-blank` marks the end of the shipped, PIN-set unit and
`checkpoint q1-abandon` the restored one.

## What runs, and on what

**rsemu 0.0.32**, 2026-12-10, 1.5.3Q factory image, on rsemu's default
1 ms scheduler quantum (wltemu's 20 us STOP-GAP for rsemu#233 is gone):
**all five pass**, each run with `wltemu script ... --prefix-state DIR`
sharing one prefix cache. On 2026-12-12 (rsemu 0.0.32) `onboarding.wlt`
passed again with the whole quiz title given to `nth` (1,830 s of host time
from a blank unit), and the sixth, `file-picker.wlt`, passes (19 s from the
restored wallet's prefix state). factory.inc (self-test PASS with the GPU's
version read, Bag Me Now), pin.inc, `restore-qr.wlt` (73C5DA0A, 1,756 s
of host time from a blank unit), `passphrase.wlt` (B4E3F5ED, 84 s from
`q1-abandon`), `sign-psbt.wlt` (67 s from `q1-abandon`), `onboarding.wlt`
(512 s from `q1-blank`) and `reflash-gpu.wlt` ("We have version: 1.3.3",
then "Upgraded/reflashed. New version is: 1.3.3"; 1,523 s from a blank
unit, 121 s from `q1-blank`), the screens clean. Reflash GPU passes since
rsemu#237 (0.0.32 keeps the C011's `FLASH_ACR.EMPTY` across a system
reset). Host time is about the same at either quantum (the whole
`reflash-gpu.wlt` from a blank unit: 1,523 s at 1 ms, 1,659 s at 20 us,
side by side): the Q runs about 5x slower than real time, and the
quantum is not what makes it slow.

On rsemu 0.0.31 (2026-12-10, `wltemu matrix --factory --versions 1.5.3Q`,
602 s of host time with prefix states) the four acceptance scenarios
passed with the 20 us quantum; `reflash-gpu.wlt` failed on rsemu#237.

On rsemu 0.0.30 (2026-12-10) the same four passed, with wltemu's SE1 tap
STOP-GAP for rsemu#225 (gone).

On rsemu 0.0.29 (2026-12-08) factory.inc, pin.inc, `restore-qr.wlt` and
`passphrase.wlt` passed with wltemu's C011 APB-bridge STOP-GAP.

The GPU co-processor (STM32C011) works as gpu.md describes the bench:
blank from ST, the firmware programs it through ST's ROM I2C bootloader at
boot (0.0.29 fixed the bootloader's framing, rsemu#192, and the I2C
transmitter's clock stretch, rsemu#193), and it answers `v` with "1.3.3".
Up to rsemu 0.0.31 that needed a 20 us scheduler quantum on this board,
so the two chips ran in short enough turns for the C011 to serve each I2C
command; 0.0.32 serves them at the default 1 ms (rsemu#233,
docs/wallets/coldcard.md, "The Q's GPU"). So the self-test goes on, and
factory.inc answers its steps: "GPU Test okay?", "NFC light green?", the
phone tap, the keyboard test (it asks for keys in an order that changes
from run to run, so factory.inc sweeps every key until it is over), the
lights and the microSD test, slot A and then slot B (the board's SD mux on
SD_MUX, PC13). G_RESET is wired to the C011's NRST (rsemu#186). The seed
save needs no stop-gap any more (rsemu#190).

The GPU draws the text cursor and the busy bar. On 0.0.29 without a bridge
it drew wrong: runs of orange and purple stripes over text the main MCU
drew, because its SPI bytes were cut by its own CS, which it raises as soon
as the Tx FIFO reads empty; on silicon the C011's APB bridge gives the byte
time to finish (docs/wallets/coldcard.md, "Stray pixels, traced"). rsemu
0.0.30's template has the bridge. The cursor also blinks, so a `settle` on a screen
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
templates, learned the same way from a screen where it is highlighted.
(Relearned 2026-12-10 from 1.5.3Q renders, about 170 templates; the
body face's upper-case J and Z were added the same day from the
passphrase editor with "JKQXZ" typed, where K, Q and X already read.
On 2026-12-10 the highlighted face's `x ( ) v / V f b` were learned from
the Empty Wallet, Advanced/Tools and Settings menus with each item
highlighted in turn; every item of those three menus now reads
highlighted, and so does the title "Are you SURE ?!?", which
`reflash-gpu.wlt` checks. On 2026-12-11 the highlighted J Q X Y Z were
learned, and B G checked, from Ready To Sign's file picker with two PSBTs
named BGJQ.psbt, XYZ.psbt and 4580.psbt (`file-picker.wlt` keeps checking
them), and the highlighted 7, 8 and 9 from the quiz: every capital and
digit now reads highlighted.)
Since an unknown glyph reads as U+FFFD rather than `?`, `nth` is given the
whole quiz title, "Word 6 is?" (`region 0 16 310 22`), and refuses a
title whose number it cannot read instead of misreading it. The
colour screens of the self-test put their question in black boxes, which
the scenarios do not read.
