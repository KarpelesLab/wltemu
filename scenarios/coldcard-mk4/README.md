# Coldcard Mk4 / Mk5 scenarios

Stock Coldcard Mk4 firmware (the v5.6.3 `-factory` image, which carries
the bootloader; plain Mk4+ releases do not) doing real work in the
emulator, driven on the device's own keypad, microSD slot, NFC antenna and
USB port and read off its OLED with the glyph matcher, as the Mk3's are
(`scenarios/coldcard-mk3/`). The Mk5 runs the same image on the same board
with its panel and strap set: `model coldcard-mk5`.

| file | what it does |
|---|---|
| `factory.inc` | a blank unit: SE provisioning and the replug, the factory self-test (display, PSRAM, an NFC tap, the twelve keys, the lights, the microSD slot), PASS, then bagged over USB (`bagi`, the number 1234567890) and unplugged; the terms |
| `pin.inc` | terms, bag story, PIN 12-3456 (prefix, anti-phishing words, rest, twice); ends on the Empty Wallet menu |
| `restore-abandon.inc` | Import Existing, 12 Words, "abandon ... about" through the Seed Word Nest Menu, the save, the first-seed story (`welcome.inc`) |
| `welcome.inc` | v5.6's story after the first seed: "Welcome! Your COLDCARD has been configured for best security: USB disabled, NFC disabled, VirtDisk disabled"; OK, the main menu |
| `identity.inc` | Advanced/Tools -> View Identity |
| `onboarding.wlt` | New Seed Words, 12 words, 50 dice rolls of user entropy (the firmware insists on some), the words read off the screen and checked as BIP-39, the quiz answered from them; then the fingerprint, checked against the words |
| `restore.wlt` | the restore, then 73C5DA0A checked |
| `passphrase.wlt` | TREZOR applied in the passphrase editor, B4E3F5ED checked (on applying it and under View Identity) |
| `sign-psbt.wlt` | `unsigned.psbt` (the Mk3's fixture) signed from the card ("OK TO SEND?", then "PSBT Signed"), the signed PSBT and the final transaction verified offline |
| `usb-enable.inc`, `usb-checks.inc` | the two halves `usb.wlt` and `usb-v1.wlt` share |
| `usb-v1.wlt` | the same over the version 1 link (every release here) |
| `usb-restore.wlt` | a blank unit kept as a snapshot; the wallet restored, USB switched back on, and a backup made over USB (version 1 link: `back`, the 12-word password read off the OLED, its quiz, "use these same words next time?" declined, the file downloaded and opened by wltemu's own 7-Zip reader); the snapshot put back (`mypb` fingerprint 00000000), and **the archive restored over USB**: `upld`, then `rest` (length, SHA-256, flag 0), "Restore uploaded backup as a master seed?", the password in the Seed Word Nest Menu (`nest-pick`), the fingerprint the backup holds ("[73C5DA0A] Above is the master fingerprint"), the first-seed story, "Success!", the reboot and the PIN; View Identity's fingerprint checked against the words |
| `usb.wlt` | USB switched back on (Settings -> Hardware On/Off -> USB Port -> Default On), then a desktop wallet's work over **ckcc's version 3 link** (`ckcc start v3`: HKDF keys, HMAC-tagged both ways): `mypb` and `mitm` checked against the words, `vers`, `blkc`, the BIP-84 account xpub, an address shown on the OLED, `unsigned.psbt` reviewed and signed, the download finalized and verified |

Every scenario marks the end of the blank unit with `checkpoint mk4-blank`
and those after the restore with `checkpoint mk4-abandon`, so with a
prefix cache (`--prefix-state DIR`) the factory flow and the restore run
once.

## What runs, and on what

**rsemu 0.0.28** (wltemu's `Cargo.toml`), 2026-12-07/08, stock factory
images on the Mk4 board, `wltemu matrix --factory --versions
5.6.3,5.6.2,5.6.1,5.6.0,5.5.1,5.5.0,5.4.5` (44 of 49 pass, rerun
2026-12-08). `--versions all` lists 23 factory images; the 16 before 5.4.5
have not been run:

| release | onboarding | restore | passphrase | sign-psbt | usb (v3) | usb-v1 | usb-restore |
|---|---|---|---|---|---|---|---|
| 5.6.3 | pass | pass | pass | pass | pass | pass | pass |
| 5.6.2 | pass | pass | pass | pass | pass | pass | pass |
| 5.6.1 | pass | pass | pass | pass | refused: "bad ncry version" | pass | pass |
| 5.6.0 | pass | pass | pass | pass | refused | pass | pass |
| 5.5.1 | pass | pass | pass | pass | refused | pass | pass |
| 5.5.0 | pass | pass | pass | pass | refused | pass | pass |
| 5.4.5 | pass | pass | pass | pass | refused | pass | pass |

`usb-restore.wlt` holds the backup password's keys 150 ms (`keytime`), as
a person does: held 80 ms, 5.6.1 and 5.6.2 lost the last word's OK. The
numpad wakes on an edge whose handler is a scheduled Python callback, and
with the session's heap a garbage collection (about 44 ms, one every
~50 ms while the key wait polls) can start its three-sample scan 30-45 ms
into a press (docs/wallets/coldcard.md).

So ckcc's version 3 link arrived in 5.6.2; older releases answer `ncry` 3
with a `fram` "bad ncry version" and speak version 1 (`usb-v1.wlt`). The
dice-roll entropy step arrived in 5.6.1 (5.6.0 and older show the words at
once; onboarding.wlt takes either), and Codex32 on the Empty Wallet menu
in 5.6.3 (restore-abandon.inc looks for it).

What 0.0.28 brought: the PSRAM (rsemu#154), the option bytes and
`FLASHSIZE_BASE` (#158), SysTick at HCLK/8 (#163), SPI DMA through DMAMUX
at speed (#164), the L4+ SDMMC's SCR read (#177: the microSD self-test now
passes, so the unit is bagged), the AES coprocessor the bootloader uses to
store the seed (#179), and RF_ACTIVITY on the tag's GPO (#176: `nfc tap`
needs no write-back any more).

One STOP-GAP in wltemu: **rsemu#190**. The firmware switches USB off after
its first seed, which closes the HID endpoints; rsemu's `usb.dwc2`
completes the OUT endpoint disable inside the `DOEPCTL` store and raises
`EPDISD` before the firmware masks the endpoint, and the firmware's handler
does not acknowledge it, so the OTG interrupt was re-taken forever
("Applying..." for good). `Coldcard::drop_early_epdisd` acknowledges such
an `EPDISD` between USB frames.

The Mk5 board (`model coldcard-mk5`, same 5.6.3 image) passes factory.inc
(bagged) and pin.inc on 0.0.28, and every scenario then stops on a line it
cannot read (`wltemu matrix --model coldcard-mk5`, 0 of 6, 2026-12-08).
It is not the font, because the glyphs are the Mk4's. From the PIN prefix
on, every frame is the Mk4's frame rotated down one row: the bootloader
sends the Mk5 panel an SSD1309-style `29h` with seven parameters, rsemu
parses five, and the leftover `7Fh` sets the display start line to 63
(**rsemu#200**; docs/wallets/coldcard.md has the details). The Mk5 runs
these scenarios unchanged once the board's panel is an `ssd1309` with
that fixed.

## The font

`coldcard-mk4.glyphs`, learned from emulator renders (kept out of the
repository; looked up beside the scenarios, then in
`~/.local/share/wltemu/glyphs/`). It carries `pitch 13`
(docs/automation.md, "Reading text"): the story lines touch. A run that
meets a glyph its font lacks fails with `?` in the text it shows; the
`final.png` it leaves is the frame to learn from:

```sh
wltemu glyphs learn coldcard-mk4.glyphs final.png --region 0,0,122,17 --text "Word 7 is?"
```

A line with a descender (`g`, `p`) touches the next one: read such lines as
bands (`region 0 Y 122 13`), as the scenarios do.
