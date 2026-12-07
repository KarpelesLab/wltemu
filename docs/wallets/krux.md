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
— [rsemu#166](https://github.com/KarpelesLab/rsemu/issues/166) — and the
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

Both start with `load-abandon.inc` (boot to the loaded wallet), which ends
at `checkpoint krux-abandon` for `--prefix-state`.

Verified by `tests/krux.rs` (a synthetic kfpkg in CI; a release with
`WLTEMU_KRUX_ZIP`, which prints the console and can dump registers,
continue from a save state with `WLTEMU_KRUX_STATE`, press buttons with
`WLTEMU_KRUX_KEYS` and save every new frame with `WLTEMU_KRUX_FRAMES`) and
`tests/save_state.rs` (save states fork identically).

### The font

`krux-m5stickv.glyphs` (in `~/.local/share/wltemu/glyphs/`, never
committed) is learned from this board's screens: `png` the disclaimer, the
login menu, the Load Mnemonic menu, the words screen, the wallet card, the
home menu, the address list and an address, then `wltemu glyphs learn`
each with its text. Text in a grey panel (the status bar, the wallet card)
is read with a `--region` inside the panel, so that its edges are the
panel's colour; the scenario reads those with `capture ... region`.
Krux takes a button press only once a page has settled: the scenario waits
for the text, then `settle 700ms`, before each press.

## Next

- A single camera code of a 488-character PSBT (version 14 at level M)
  is not decoded: the scanner's preview shows it cropped at the sides.
  Whether a real StickV reads it from a phone is not known; the scenario
  uses pMofN parts, as Krux itself does for output.
- More scenarios: a new mnemonic from dice or camera entropy, the
  passphrase, BBQr and BC-UR (the screen reader does not assemble those
  yet).

- The Maix Amigo (ILI9486-class 480 x 320 panel [?], FT6x36 touch, GC0328
  camera) and the other boards in the release.
- The TF card on SPI with a GPIO select.
- Checking the release signature (`SHA256SUMS.sig`, Krux's key
  `selfcustody.pem`) for zips without a GitHub digest.
