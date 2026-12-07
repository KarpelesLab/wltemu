# Krux (Kendryte K210 boards)

Catalog id `krux-m5stickv`; the board is rsemu's own `m5stickv` machine
(the `k210-soc` base and the StickV's parts, from M5Stack's schematic);
glue `src/wallet/krux.rs`; release format `src/firmware/krux.rs`.

## Provenance

Krux (`selfcustody/krux`), its MaixPy fork (`selfcustody/MaixPy`) and Kboot
(`selfcustody/Kboot`) are MIT / Apache-2.0: licence-safe to read. Hardware
docs come first (M5Stack's M5StickV page, the Kendryte K210 datasheet, the
parts' data sheets); MaixPy's board code was read for the pads the firmware
routes, and Kboot's stage-1 source for what it needs of the ROM. Facts not
confirmed against a schematic carry `[?]`.

## Hardware: M5StickV

rsemu's `machines/m5stickv.machine` carries the whole board, from M5Stack's
schematic (`k210_CAMv2.pdf`); wltemu adds nothing to it.

| part | wiring | in the model |
|---|---|---|
| Kendryte K210 | 26 MHz crystal, 16 MiB NOR on SPI3 | rsemu `k210-soc` |
| ST7789, 1.14" 135 x 240 | SPI0 (SCL IO19, SDA IO18, CS IO22), D/CX IO20, RST IO21; glass at column 52, row 40 of the controller's RAM | `sitronix.st77xx` |
| AXP192 | I2C0 at 0x34 (IO28/IO29); backlight on LDO2/LDO3; the power key | `xpowers.axp192`; its PEK is the host port `pek`, the `power` button |
| OV7740 | the DVP; SCCB on IO40/IO41, driven from I2C2; product ID 0x7742 | `camera.sensor` (`ov7740`), scene `camera` |
| buttons A and B | IO36 (A, front) and IO37 (B, side), to ground | a 1 x 2 `keypad.matrix` (`A`, `B`) |
| TF card | SPI on IO30-IO33 | not modelled (MaixPy prints `mount sdcard failed`) |
| MPU6886, microphone, speaker, RGBW LED | | not modelled |

Buttons: `a` (front) = enter, `b` (side) = next, `power` = previous, as Krux
uses them.

## Firmware and boot

Releases: GitHub `selfcustody/krux`, `krux-v<version>.zip` (the catalog
pattern `krux-v*.zip`). Each holds `maixpy_<board>/` with `firmware.bin`
(MaixPy with Krux frozen in) and `kboot.kfpkg`, the package Krux's flasher
writes: a zip with `flash-list.json` naming Kboot stage 1 at 0, stage 2 at
0x1000, its configuration at 0x4000 and 0x5000, MaixPy at 0x80000, each
wrapped in kflash's header where `sha256Prefix` says so. Releases from
v25.09.0 carry GitHub digests; older zips have none (their `.sha256.txt`
and signature are not checked yet), so the fetcher does not offer them.
`wltemu` accepts the release zip or a board's `kboot.kfpkg`.

The board programs the NOR exactly as the flasher would, and boots the
real chain: rsemu's boot ROM model checks and loads Kboot stage 1 from
flash address 0, Kboot prints its banner (`K210 bootloader by LoBo
v.1.4.1`) through the ROM's `printf`, reads its configuration, checks
MaixPy at `0x80000` and starts it. (Until rsemu 0.0.28 this could not run
— [rsemu#166](https://github.com/rsemu/rsemu/issues/166) — and the
ROM model loaded MaixPy directly as a stop-gap; that is gone.)

## Status

v26.11.0: Kboot starts MaixPy, which formats SPIFFS on the fresh NOR,
finds the OV7740, and Krux draws its splash at about 2.4 s of virtual time.
The login menu, the camera scanner (it decodes a `camera qr` code of the
12 words within a second), the loaded wallet's home menu and the address
list and address screens all work. About x0.04 of real time on the
interpreter.

`scenarios/krux/restore-camera.wlt` **runs**: through the disclaimer, Load
Mnemonic -> QR Code, the words as a QR code, the fingerprint checked on the
words screen and in the status bar, Load Wallet, Address -> List Addresses
-> Receive -> the first address, read as text and from its QR code
(`capture QA qr`, wltemu's screen QR reader), both checked against the
words by `btc address`.

`scenarios/krux/sign-psbt.wlt` **runs**: Sign -> PSBT -> Load from camera,
`unsigned.psbt` (the Coldcard scenarios' one) as three pMofN codes held in
turn in front of the lens until Krux has them all, the summary's amounts
(inputs, spend, change, fee) and the spend address checked on the screen,
Sign to QR code, and the signed PSBT read off Krux's animated codes as they
cycle (`capture SIGNED qr parts`): `btc psbt` finalizes it, the input's
signature verifies under Bitcoin Core's script rules and the outputs are
the ones asked for.

`scenarios/krux/sign-psbt-ur.wlt` **runs**: the same PSBT in as a
`crypto-psbt` UR (seven fountain parts of 159 characters, upper case, in
alphanumeric-mode codes, as a phone wallet shows them; `qrparts PARTS ur
60 $PSBT` cuts them with outscript's encoder), the same review, and the
signed PSBT read back as Krux shows it, a UR again (25 parts as it cycles;
`capture SIGNED qr parts` fountain-decodes them through outscript).

`scenarios/krux/sign-psbt-bbqr.wlt` **runs**: the same PSBT in as BBQr
(five `B$ZP` parts of 104 characters, deflated, alphanumeric-mode codes:
Krux's BBQr parser refuses a byte-mode part), the same review, and the
signed PSBT read back as seven BBQr parts, joined and inflated. Krux draws
the last of them (version 2-M, mask 5) with its bottom-right module light
where the masked mode bit says dark, one codeword a reader must correct
(*Open questions*); the screen reader corrects it, as a phone would.

`scenarios/krux/new-mnemonic-camera.wlt` **runs**: New Mnemonic -> Via
Camera -> 12 words, a picture of random colours in front of the lens
(`camera noise`, the same every run), Krux's entropy estimate ("Good"),
its Shannon figure and the SHA-256 of the snapshot, then the new words: all
12 read off the editor (the twelfth sits under the Go button, which hides
the end of a long word; four letters name a BIP-39 word), checked as a
mnemonic and against the fingerprint above them and on the wallet card
("No Passphrase"), the wallet loaded, and its first receive address read
as text and from its QR code, checked against the words.

`scenarios/krux/new-mnemonic-dice.wlt` **runs** (2026-12-08): New
Mnemonic -> Via D6 -> 12 words, 50 rolls typed on Krux's keypad with the
buttons (a `repeat 50` over the roll string: power wraps the cursor from
"1" to Go, `repeat $D` presses of B land on the digit, A enters it; each
roll checked in the title, "Rolls: N"), Go, the rolls read back off
Krux's panel, its Shannon figure (126 bits), the SHA-256 of the roll
string on its screen, then the words: read off the editor, a valid
mnemonic, and the fingerprint on the editor and the wallet card is both
theirs and that of the mnemonic computed outside the emulator from the
SHA-256 of the rolls (Krux's `dice_rolls.py`: the words are BIP-39 of the
hash's first 16 bytes), as is the first receive address, text and QR.
The rolls were chosen for 126 bits by Krux's measure (its floor, 128
less 2) and no arithmetic pattern, so no "Proceed anyway?". 190 s of
virtual time, about 40 minutes on a busy host (the rolls are about 175
presses); `checkpoint krux-dice-rolled` keeps the state after the rolls.

`scenarios/krux/passphrase.wlt` **runs**: the abandon words, then on the wallet
card Passphrase -> Type BIP39 Passphrase, and TREZOR typed on Krux's
keypad with B, power and A (lower case, "ABC" to upper case, each letter by
walking the cursor), the passphrase seed's fingerprint checked where Krux
shows it, on the card ("Passphrase (6)") and in the status bar, and the
first receive address of the passphrase wallet, as text and as a QR code.

The scenarios share `boot.inc` (to the login menu, `checkpoint
krux-login`), `words-abandon.inc` (the abandon words through the camera,
to the wallet card, `checkpoint krux-abandon-card`), `load-abandon.inc`
(the loaded wallet, `checkpoint krux-abandon`), and for signing
`sign-start.inc` (to Load from camera, `$PSBT`) and `sign-review.inc` (the
summary, spend and change, Sign to QR code), so `--prefix-state` skips
the boot.

### A single code of a whole PSBT

A single camera code of the 488-character PSBT (version 14 at level M) is
not decoded, and that is Krux's own processing, not the emulated camera:
on the StickV Krux runs every QVGA frame through `lens_corr(strength=1.0,
zoom=0.56)` before `find_qrcodes` (`krux.display.render_image`, which
corrects the image in place; MaixPy's `imlib_lens_corr` samples the
source at `1/zoom` times the radius), so the whole field of view lands in
the middle 185 x 135 pixels, the region the preview shows. A version-14
code that fills 84 % of the scene's height is 73 modules in about 120
pixels there (1.6 pixels a module, checked on the preview: the symbol is
whole, quiet zone included); even filling the frame it could not reach two
pixels a module. A real StickV goes through the same steps, so it would
not read such a code either; Krux itself shows a PSBT this size as parts.
What the emulation lacks is the lens: the StickV's barrel distortion,
which the correction is there to undo, is not modelled (rsemu's camera
sees a rectilinear scene), so the corrected image of an emulated scene is
slightly pincushioned at its edges; it does not change the scale.

Verified by `tests/krux.rs` (a synthetic kfpkg in CI; a release with
`WLTEMU_KRUX_ZIP`, which prints the console and can dump registers,
continue from a save state with `WLTEMU_KRUX_STATE`, press buttons with
`WLTEMU_KRUX_KEYS` and save every new frame with `WLTEMU_KRUX_FRAMES`) and
`tests/save_state.rs` (save states fork identically).

### The font

`krux-m5stickv.glyphs` (in `~/.local/share/wltemu/glyphs/`, never
committed) is learned from this board's screens: `png` the disclaimer, the
login menu, the Load Mnemonic menu, the words screen, the wallet card, the
home menu, the address list and an address, the New Mnemonic menu ("Via
D6": V, D), the snapshot's SHA-256 screen (H) and the upper-case keypad
(J, X, Y, Z), then `wltemu glyphs learn`
each with its text. Text in a grey panel (the status bar, the wallet card)
is read with a `--region` inside the panel, so that its edges are the
panel's colour; the scenario reads those with `capture ... region`.
Krux takes a button press only once a page has settled: the scenario waits
for the text, then `settle 700ms`, before each press.

## Open questions

- The last BBQr part of the signed PSBT (`sign-psbt-bbqr.wlt`, version
  2-M, mask 5) has its bottom-right module light where the masked first
  mode bit is dark; one codeword wrong, which Reed-Solomon corrects (as a
  phone does). The six version-3 parts before it, whose masks leave that
  module light, read as drawn. Whether Krux / MaixPy's QR bitmap does this
  on a real StickV, or the emulated CPU computes the module wrong, is not
  known: a photo of a real StickV showing a version-2 BBQr part with mask
  5, 6 or 0 would settle it.

## Next

- The Maix Amigo (`krux-amigo`): MaixPy's board config (`amigo.config.json`,
  `builtin_py/board.py`, Krux's fork) has an ILI9486 480 x 320 panel
  (`lcd_type: 1`) on SPI0 in octal mode (RST IO37, D/CX IO38, CS IO36,
  SCLK IO39), an AXP173 PMU, buttons on IO16 / IO20 / IO23 (A, B, C), an
  FT6x36 touch panel on I2C (SDA IO27, SCL IO24, IRQ IO33) and an OV7740 or
  GC0328 camera [?]. rsemu has the K210, the AXP173 (`xpowers.axp192`,
  `variant = "axp173"`), the FT6x06 and both sensors, but no ILI9486:
  [rsemu#196](https://github.com/rsemu/rsemu/issues/196). The
  machine file waits on it; then the other boards in the release.
- The TF card on SPI with a GPIO select.
- Checking the release signature (`SHA256SUMS.sig`, Krux's key
  `selfcustody.pem`) for zips without a GitHub digest.
