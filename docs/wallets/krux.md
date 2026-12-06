# Krux (Kendryte K210 boards)

Catalog id `krux-m5stickv`; board `machines/krux-m5stickv.board` on rsemu's
`k210`; glue `src/wallet/krux.rs`; release format `src/firmware/krux.rs`.

## Provenance

Krux (`selfcustody/krux`), its MaixPy fork (`selfcustody/MaixPy`) and Kboot
(`selfcustody/Kboot`) are MIT / Apache-2.0: licence-safe to read. Hardware
docs come first (M5Stack's M5StickV page, the Kendryte K210 datasheet, the
parts' data sheets); MaixPy's board code was read for the pads the firmware
routes, and Kboot's stage-1 source for why it does not boot here. Facts not
confirmed against a schematic carry `[?]`.

## Hardware: M5StickV

| part | wiring | in the model |
|---|---|---|
| Kendryte K210 | 26 MHz crystal, 16 MiB NOR on SPI3 | rsemu `k210` |
| ST7789, 1.14" 135 x 240 | SPI0 (SCLK IO19, D0 IO18, SS0 IO22 [?]), D/CX IO20, RESX IO21; glass at column 52, row 40 of the controller's RAM, inverted | the MCU file's `sitronix.st77xx`, its D/CX and RESX moved to IO20/IO21 and its size and offsets set (MaixPy `py_lcd.c`, M5Stick case) |
| AXP192 | I2C0 at 0x34 (SCL IO28, SDA IO29); backlight on LDO2/LDO3; the power key | `xpowers.axp192`; its PEK is the `power` button |
| OV7740 | the DVP and its SCCB master | `camera.sensor` (`ov7740`) on the `sccb` bus, scene `camera` |
| buttons A and B | IO36, IO37, to ground [?] | a 1 x 2 `keypad.matrix`, the pads pulled up |
| TF card | SPI on IO30-IO33 (CS a GPIOHS pad) | not modelled yet |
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

The board programs the NOR exactly as the flasher would. **Boot is direct
(lower fidelity, a stop-gap):** Kboot cannot run on rsemu 0.0.27 — it calls
the mask ROM's `printf` at `0x88001418`, expects both harts released at
once, and reads its stage 2 through SPI3's XIP window
([rsemu#166](https://github.com/KarpelesLab/rsemu/issues/166)). So the boot
ROM model loads MaixPy (`firmware.bin`) into SRAM itself, as Kboot would
have.

## Status

v26.11.0: MaixPy starts, prints `[MAIXPY]` on the
UARTHS console, finds no filesystem on the fresh NOR and starts formatting
SPIFFS, where a DMA read from SPI3 overflows the SSI's RX FIFO and never
completes ([rsemu#166](https://github.com/KarpelesLab/rsemu/issues/166)).
Nothing is drawn yet. About x0.2 of real time on the interpreter.

Verified by `tests/krux.rs` (a synthetic kfpkg in CI; a release with
`WLTEMU_KRUX_ZIP`, which prints the console and can dump registers).

## Next

- The Maix Amigo (ILI9486-class 480 x 320 panel [?], FT6x36 touch, GC0328
  camera) and the other boards in the release.
- The TF card on SPI with a GPIO select.
- Checking the release signature (`SHA256SUMS.sig`, Krux's key
  `selfcustody.pem`) for zips without a GitHub digest.
