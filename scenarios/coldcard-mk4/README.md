# Coldcard Mk4 / Mk5 scenarios

Stock Coldcard Mk4 firmware (the v5.6.3 `-factory` image, which carries
the bootloader; plain Mk4+ releases do not) doing real work in the
emulator, driven on the device's own keypad, microSD slot and NFC antenna
and read off its OLED with the glyph matcher, as the Mk3's are
(`scenarios/coldcard-mk3/`). The Mk5 runs the same image on the same board
with its panel and strap set: `model coldcard-mk5`.

| file | what it does |
|---|---|
| `factory.inc` | a blank unit: SE provisioning and the replug, the factory self-test (display, PSRAM, an NFC tap, the twelve keys, the lights, the microSD slot), then out of factory mode: bagged over USB when the self-test passed, "Ship W/O Bag" when it did not; the terms |
| `pin.inc` | terms, bag story, PIN 12-3456 (prefix, anti-phishing words, rest, twice); ends on the Empty Wallet menu |
| `restore-abandon.inc` | Import Existing, 12 Words, "abandon ... about" through the Seed Word Nest Menu |
| `identity.inc` | Advanced/Tools -> View Identity |
| `onboarding.wlt` | New Seed Words, 12 words, 50 dice rolls of user entropy (the firmware insists on some), the words read off the screen and checked as BIP-39, the quiz answered from them; then the fingerprint |
| `restore.wlt` | the restore, then 73C5DA0A checked |
| `passphrase.wlt` | TREZOR applied in the passphrase editor, B4E3F5ED checked |
| `sign-psbt.wlt` | `unsigned.psbt` (the Mk3's fixture) signed from the card, the final transaction verified offline |

## What runs, and on what

Released rsemu 0.0.27 stops every Mk4 boot at the PSRAM (rsemu#154).
rsemu master (2026-12-06) has #154, #158, #163 and #164 fixed; build
against it locally (`cargo build --release --config
'patch.crates-io.rsemu.path="..."'`), and comment out the rsemu#158
STOP-GAPs, which master no longer needs: the two `FLASHSIZE_BASE` edits in
`src/wallet/coldcard.rs` and the option-byte `map`s in
`machines/coldcard-mk4.board`. On that build, 2026-12-06:

- `factory.inc` runs to the terms. The self-test passes everything up to
  the microSD step, NFC included (`nfc tap`, with a STOP-GAP for
  rsemu#176), and fails that step: the L4+ SDMMC model hands the SCR over
  before the HAL reads it (rsemu#177), so the unit leaves the factory by
  "Ship W/O Bag". (Bagging over USB is refused for a unit that has not
  passed: "err_Assertion usb.py:1059".)
- `pin.inc` runs. Both run on the Mk5 board too (`model coldcard-mk5`,
  same image), to the Empty Wallet menu; its light questions are worded
  for its lights ("^^-- Red?"), and factory.inc answers whatever it asks.
- `onboarding.wlt` runs through the words and the whole quiz: the 12
  words read off the screen are a valid BIP-39 mnemonic. Saving the new
  seed is the bootloader's, and it uses the L4+ AES coprocessor, which
  rsemu does not have (rsemu#179): the bus fault inside the firewall's call
  gate resets the part, and it comes back to its PIN prompt with no seed.
- `restore.wlt`, `passphrase.wlt`, `sign-psbt.wlt` run the restore's
  word entry, all twelve words (the last from the nest's checksum-valid
  list), and stop at the same place. Their later steps are the Mk3's, which run on
  the Mk3, and have not been checked against v5.6.3's screens.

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
