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

**rsemu 0.0.32**, 2026-12-10, the same matrix: **85 of 105** on the Mk4
(9,550 s of host time) and **38 of 42** on the Mk5 (3,216 s), release by
release as on 0.0.31 below.

**rsemu 0.0.31**, 2026-12-10, the 23 stock factory images on the Mk4
board, `wltemu matrix --factory --versions all` (3 jobs, 9,797 s of host
time): **85 of 105** on the fifteen releases that leave the factory, the
same results as on 0.0.29 and 0.0.30, release by release (the table
below). The Mk5 (`--model coldcard-mk5`, the six `mk` images) gives 38 of
42 (3,331 s), the other four ckcc v3 refused, as before. SE1's tap no
longer holds anything back: 0.0.31 hands each SE1 token on with the instant its frame was on the wire (rsemu#225),
and the tap forwards that (docs/wallets/coldcard.md, "Watching SE1").

On rsemu 0.0.30 the same matrix gave the same 85 of 105 and the Mk5 38 of
42, once wltemu's SE1 tap held back the tokens the busy part ignores (a
STOP-GAP, now gone): every unit first stopped on a blank screen five
seconds after its first reset, the bootloader's SE1 provisioning mute on
rsemu#225. The font was re-learned on 2026-12-10 (it carries `pitch 13`).

On rsemu 0.0.29, 2026-12-08, the same matrix gave the same 85 of 105:

| release | onboarding | restore | passphrase | sign-psbt | usb (ckcc v3) | usb-v1 | usb-restore |
|---|---|---|---|---|---|---|---|
| 5.6.3, 5.6.2 | pass | pass | pass | pass | pass | pass | pass |
| 5.6.1, 5.6.0, 5.5.1, 5.5.0, 5.4.5 | pass | pass | pass | pass | refused: `fram` "bad ncry version" | pass | pass |
| 5.4.4 | pass | pass | pass | pass | refused | pass | pass |
| 5.4.3 - 5.3.0 (8) | the factory self-test fails its microSD step (the release's own bug, below): no scenario gets past `factory.inc` | | | | | | |
| 5.2.2 - 5.1.1 (7) | pass | pass | pass | pass | refused: `err_` "Confused usb.py:65x" | pass | n/a: no `rest` (no "Restore uploaded" in the image) |

5.3.0 to 5.4.3 open the self-test's microSD file by its bare name instead
of its path (from the image's code; 5.4.4 fixed it) and stop on "Yikes ...
ENODEV": they never leave the factory, here or, by the same code, on a
real unit (docs/wallets/coldcard.md). 5.1.x and 5.2.x test the card before
the keys, order some menus otherwise, and ask "Enable NFC/Tap?" and
"Disable USB port?" after the first seed; the scenarios read their way
through either (`factory.inc`, `welcome.inc`, `menu-pick`). On rsemu
0.0.28 the seven releases from 5.4.5 passed 44 of 49, the same as now.

`usb-restore.wlt` holds the backup password's keys 150 ms (`keytime`), as
a person does: held 80 ms, 5.6.1 and 5.6.2 lost the last word's OK. The
numpad wakes on an edge whose handler is a scheduled Python callback, and
with the session's heap a garbage collection (about 44 ms, one every
~50 ms while the key wait polls) can start its three-sample scan 30-45 ms
into a press (docs/wallets/coldcard.md).

So ckcc's version 3 link arrived in 5.6.2; older releases answer `ncry` 3
with a `fram` "bad ncry version" (5.2.x and older: `err_` "Confused") and speak version 1 (`usb-v1.wlt`). The
dice-roll entropy step arrived in 5.6.1 (5.6.0 and older show the words at
once; onboarding.wlt takes either), and Codex32 on the Empty Wallet menu
in 5.6.3 (restore-abandon.inc looks for it).

What 0.0.28 brought: the PSRAM (rsemu#154), the option bytes and
`FLASHSIZE_BASE` (#158), SysTick at HCLK/8 (#163), SPI DMA through DMAMUX
at speed (#164), the L4+ SDMMC's SCR read (#177: the microSD self-test now
passes, so the unit is bagged), the AES coprocessor the bootloader uses to
store the seed (#179), and RF_ACTIVITY on the tag's GPO (#176: `nfc tap`
needs no write-back any more).

**rsemu 0.0.29** (2026-12-08): wltemu's one STOP-GAP for these runs is
gone. The firmware switches USB off after its first seed, which closes the
HID endpoints; rsemu 0.0.28's `usb.dwc2` completed the OUT endpoint
disable inside the `DOEPCTL` store and raised `EPDISD` before the firmware
masked the endpoint, and the firmware's handler does not acknowledge it,
so the OTG interrupt was re-taken forever ("Applying..." for good), and
`Coldcard::drop_early_epdisd` acknowledged it between USB frames
(**rsemu#190**). 0.0.29 completes the disable only under Global OUT NAK,
as RM0432 says, and `restore.wlt` passes on the Mk4 with 5.6.3 without the
stop-gap. The whole Mk4 matrix above is on 0.0.29.

**The Mk5** (`model coldcard-mk5`, the `mk` factory images 5.5.0 to
5.6.3, the ones built for it) runs every scenario on 0.0.29, on 0.0.30
(2026-12-10, 3,699 s of host time) and on 0.0.31 (2026-12-10, 3,331 s): `wltemu matrix --model coldcard-mk5
--factory --versions all`, 38 of 42, the four others ckcc v3 refused as on
the Mk4, with the Mk4's font and regions. On
0.0.28 it passed only factory.inc and pin.inc: its bootloader sends the
panel an SSD1309-style `29h` with seven parameters, rsemu parsed five, and
the leftover `7Fh` set the display start line to 63, so every frame from
the PIN prefix on sat one row low (**rsemu#200**). The board's OLED is now
`variant = "ssd1309"`, which 0.0.29 parses with seven
(docs/wallets/coldcard.md has the details).

| release | onboarding | restore | passphrase | sign-psbt | usb (v3) | usb-v1 | usb-restore |
|---|---|---|---|---|---|---|---|
| Mk5, 5.6.3, 5.6.2 | pass | pass | pass | pass | pass | pass | pass |
| Mk5, 5.6.1, 5.6.0, 5.5.1, 5.5.0 | pass | pass | pass | pass | refused: "bad ncry version" | pass | pass |

## The font

`coldcard-mk4.glyphs`, learned from emulator renders (kept out of the
repository; looked up beside the scenarios, then in
`~/.local/share/wltemu/glyphs/`). It carries `pitch 13`
(docs/automation.md, "Reading text"): the story lines touch. A run that
meets a glyph its font lacks fails with `�` (U+FFFD) in the text it shows; the
`final.png` it leaves is the frame to learn from:

```sh
wltemu glyphs learn coldcard-mk4.glyphs final.png --region 0,0,122,17 --text "Word 7 is?"
```

A line with a descender (`g`, `p`) touches the next one: read such lines as
bands (`region 0 Y 122 13`), as the scenarios do.
