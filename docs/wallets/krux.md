# Krux (Kendryte K210 boards)

Catalog ids `krux-m5stickv` and `krux-amigo`; the boards are rsemu's own
`m5stickv` and `maix-amigo` machines (the `k210-soc` base and each board's
parts); glue `src/wallet/krux.rs`; release format `src/firmware/krux.rs`.
Scenarios: `scenarios/krux/` (M5StickV, buttons) and
`scenarios/krux-amigo/` (Maix Amigo, touch).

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

## Hardware: Maix Amigo

rsemu's `machines/maix-amigo.machine` (rsemu 0.0.29, rsemu#196) carries the
board; wltemu adds nothing to it. Sipeed's schematic was not to hand
upstream either: the wiring is MaixPy's Amigo config and Krux's
`maixpy_amigo` `board.py`, so the machine file marks it `[?]` where no
drawing confirms it.

| part | wiring | in the model |
|---|---|---|
| Kendryte K210 | as the StickV | rsemu `k210-soc` |
| ILI9486, 3.5" 320 x 480 IPS | SPI0 in octal frame format as the 8080 8-bit bus, CS IO36, WR IO39, RST IO37, D/CX IO38 | `ilitek.ili9488` (`variant = "ili9486"`, `mirror = true`) |
| AXP173 | I2C0 at 0x34 (SCL IO24, SDA IO27) | `xpowers.axp192` (`variant = "axp173"`) |
| FT6x36 touch panel | I2C0 at 0x38, INT IO33 | `focaltech.ft6x06` (`mirror-x = true`), host port `touch` |
| OV7740 (rear) | the DVP, SCCB from I2C2 `[?]` | `camera.sensor` (`ov7740`), scene `camera` |
| buttons A, B, C | IO16 (enter), IO20 (next), IO23 (back), to ground | a 1 x 3 `keypad.matrix` |
| TF card, ESP8285, front camera, speaker, microphones, LEDs | | not modelled |

The catalog lists the buttons `a`, `b`, `c` and the touch panel; a touch
is a `Wallet::input` `Touch` in the display's pixels (the web face's
screen takes clicks, scripts use `touch x y`). The AXP173's power key is
not wired to a host input (upstream does not model it as one).

Krux on a touchscreen lays every menu out as full-width bands (a tap
anywhere in a band selects it) and its keypads as grids of cells, so the
Amigo's scenarios tap instead of counting presses.

### The panel's mirror

Krux's Amigo setting "Mirror X Coordinates" (`flipped_x`, on by default)
makes its `Display` draw every string, rectangle and line at `width - x -
w` (`krux.display`), and it sets the ILI9486's MADCTL MX (`lcd.mirror`).
On rsemu's Amigo the glyphs are upright, but every position Krux mirrors
stays mirrored on the glass: Krux's "Esc | Go" shows as "Go | Esc", the
mnemonic's words are right-aligned, the keypads' rows run right to left
("e d c b a", Go bottom left), progress bars fill from the right, and
where Krux draws a highlighted prefix or an address's alternate groups
over a centred line (address screens, the PSBT summary's headings) the
overlay lands at the mirrored place and scrambles the text. The touch
panel's `mirror-x` matches this picture, so a tap lands on the key drawn
under it, and every flow works.

A real Amigo cannot show that: the overlays would scramble the address
screen of every unit on default settings. So on the device positions are
mirrored and glyphs upright, which a full MX mirror (positions and pixel
order together) plus a mirrored module cannot produce; the ILI9486 model's
MX, or what the glass does, differs from the part. Upstream question
(rsemu, drafted in the Amigo bring-up report). Until then the scenarios
tap where things are drawn, read addresses from their QR codes (whole),
and check only the summary lines that are drawn whole; the signed PSBT
carries every amount and address and `btc psbt` checks it.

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

### Maix Amigo

v26.11.0's `maixpy_amigo` build boots the same real chain on rsemu's
`maix-amigo` (Kboot, MaixPy, the disclaimer at 3.2 s of virtual time, the
login menu at 5.8 s), and every Krux flow the StickV runs runs here, driven
by taps on the touch panel. About x0.05 of real time on the interpreter
(30 s of virtual time in 9 minutes), less on a busy host. The seven
scenarios in `scenarios/krux-amigo/` are the StickV's, ported (14 to 23 s
of virtual time each, the dice one 55 s; each run's final screen hash is
the same from a cold boot and from a prefix state):

- `restore-camera.wlt` **runs**: the abandon words as a QR code through
  the camera, the fingerprint read off the words screen, Load Wallet, and
  the first BIP-84 address from its QR code, checked against the words.
- `new-mnemonic-camera.wlt` **runs**: Via Camera with a `camera noise`
  scene, the Shannon and snapshot SHA-256 screens, the twelve words read
  off the screen (a valid mnemonic), their fingerprint and first address
  (QR).
- `new-mnemonic-dice.wlt` **runs**: the StickV's 50 rolls, each a tap on
  the 3 x 3 keypad, the rolls read back in the grey panel, the entropy
  (126) and the SHA-256 of the rolls on screen, and the words checked
  against BIP-39 of that hash (fingerprint and address). 55 s of virtual
  time, about 21 minutes on a busy host; `checkpoint
  krux-amigo-dice-rolled` keeps the state after the rolls.
- `passphrase.wlt` **runs**: TREZOR tapped on the keypad ("ABC", then six
  keys), the passphrase seed's fingerprint on the passphrase screen, the
  card's "Passphrase (6)", and the passphrase wallet's first address (QR).
- `sign-psbt.wlt`, `sign-psbt-ur.wlt`, `sign-psbt-bbqr.wlt` **run**: the
  same PSBT in as pMofN, UR and BBQr, the summary lines drawn whole, the
  spend and change amounts and the spend address's groups, Sign to QR
  code, and the signed PSBT read off the screen in the same format and
  finalized by `btc psbt` (input verifies, outputs as asked).

The Amigo's shared prefixes are `boot.inc` (`checkpoint krux-amigo-login`),
`words-abandon.inc` (`krux-amigo-abandon-card`), `load-abandon.inc`
(`krux-amigo-abandon`), `address.inc` (Address -> List Addresses ->
Receive -> the first address's QR screen), `sign-start.inc` and
`sign-review.inc`. Krux does not apply lens correction on the Amigo (the
StickV's `lens_corr` is StickV-only in `render_image`), so the preview is
the camera's whole QVGA frame.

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

`krux-amigo.glyphs` is the Amigo's own (Krux's larger font there: 12
pixels wide, 16 rows above the baseline, a menu line every 30): learned
the same way from the disclaimer, "I understand", the login, Load
Mnemonic and New Mnemonic menus, the words screens (the abandon words and
a camera mnemonic), the wallet card's panel (`--region 20,10,280,120`),
the home menu, the address menus and list, the entropy and SHA-256
screens, the passphrase screen (Z), the upper-case keypad's title (the
guillemets) and the PSBT summary (the bitcoin sign, `%`, `~`). Two things
do not read: the keypads (their cells' outlines join the letters into one
blob, so the scenarios read the typed text above them, not the keys), and
cyan text on the grey status bar and card panel (the fingerprint there:
cyan's luminance is within a quarter of the grey's, so the reader's
binarisation sees no ink); the fingerprint is read where Krux draws it on
black (the words screen, the passphrase screen). The menu dividers read as
dashes or `?`, which `~` matches ignore.

## Open questions

- The last BBQr part of the signed PSBT (`sign-psbt-bbqr.wlt`, version
  2-M, mask 5) has its bottom-right module light where the masked first
  mode bit is dark; one codeword wrong, which Reed-Solomon corrects (as a
  phone does). The six version-3 parts before it, whose masks leave that
  module light, read as drawn. Whether Krux / MaixPy's QR bitmap does this
  on a real StickV, or the emulated CPU computes the module wrong, is not
  known: a photo of a real StickV showing a version-2 BBQr part with mask
  5, 6 or 0 would settle it.

- The Amigo's panel mirror ("The panel's mirror"): how the ILI9486 on
  the Amigo maps MADCTL MX (the window's place, the order of its pixels)
  and whether its glass is mounted mirrored. A photo of a real Amigo on
  Krux's defaults showing an address screen or the "Esc | Go" prompt,
  with the ILI9486 data sheet's MX figures, would settle it; then the
  touch panel's `mirror-x` follows.

## Next

- The other boards in the release (Dock, Cube, Yahboom, WonderMV, ...),
  each as rsemu gains its machine.
- The Amigo's panel mirror upstream (rsemu; "The panel's mirror" above);
  then the Amigo scenarios can read addresses as text and every summary
  line, as the StickV's do.
- The TF card on SPI with a GPIO select.
- Checking the release signature (`SHA256SUMS.sig`, Krux's key
  `selfcustody.pem`) for zips without a GitHub digest.
