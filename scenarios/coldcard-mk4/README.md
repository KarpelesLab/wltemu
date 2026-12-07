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
| `usb.wlt` | USB switched back on (Settings -> Hardware On/Off -> USB Port -> Default On), then a desktop wallet's work over **ckcc's version 3 link** (`ckcc start v3`: HKDF keys, HMAC-tagged both ways): `mypb` and `mitm` checked against the words, `vers`, `blkc`, the BIP-84 account xpub, an address shown on the OLED, `unsigned.psbt` reviewed and signed, the download finalized and verified |

Every scenario marks the end of the blank unit with `checkpoint mk4-blank`
and those after the restore with `checkpoint mk4-abandon`, so with a
prefix cache (`--prefix-state DIR`) the factory flow and the restore run
once.

## What runs, and on what

**rsemu 0.0.28** (wltemu's `Cargo.toml`), 2026-12-07, stock v5.6.3 factory
image on the Mk4 board, `wltemu matrix --factory --versions 5.6.3`:

| scenario | result |
|---|---|
| onboarding.wlt | pass |
| restore.wlt | pass |
| passphrase.wlt | pass |
| sign-psbt.wlt | pass |
| usb.wlt | pass (v3 link) |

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

The Mk5 board (`model coldcard-mk5`) ran factory.inc and pin.inc on rsemu
master before 0.0.28; it has not been run through these scenarios on 0.0.28
yet.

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
