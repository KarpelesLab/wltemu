# OneKey

OneKey publishes its firmware source, but **its licence is not yet
established**: the GitHub API reports "Other", and the Classic line derives
from Trezor's GPL-3.0 code. Until someone records the licence finding here,
treat the source as GPL: do not read it (CLAUDE.md). Everything below was
learned black-box: from the published images' headers and vector tables, a
scan of the 32-bit constants they hold (peripheral base addresses, compared
against the ST reference manuals' memory maps; no code was decoded), and
what the firmware does when it runs in the emulator (which registers and pins
it programs, which buses it drives, what it draws).

## Status

| model | status | what runs | where it stops |
|---|---|---|---|
| Classic | boots | the stock **bootloader 2.0.0** (from the `classic-boot` updater) draws its first screen: logo, "Bootloader 2.0.0" | stays in its bootloader screen; does not hand over to the application yet (open question) |
| Classic 1S | boots | the stock **bootloader the 3.21.0 application carries**: clocks, GPIO, SPI1 OLED init and clear, USB, then its SE wake-up ping on I2C1 (0x10) | on rsemu 0.0.24, that ping: a STOP during EV6 that rsemu's I2C never generated (**rsemu#104**, fixed in 0.0.25). On 0.0.25 the OLED is still blank after 5 s; not investigated yet |
| Pro | boots | the published **bootloader 2.8.4** (direct-booted: no boardloader is published), clocks and RNG, and since rsemu 0.0.25 past its first DMA2D access without a fault | draws nothing yet; not investigated. rsemu's H743 has DMA2D, LTDC and FMC SDRAM since 0.0.25 (#102, #106); the board fits no SDRAM (its size is open) |
| Touch | boots | the published **bootloader 2.5.2**, clocks, a USART, timers | the bootloader settles in a wait loop (cause open); the direct-booted application stopped at DMA2D on 0.0.24 (**rsemu#102**, fixed in 0.0.25), not re-tried |

A screen dump of the Classic (`OneKey::open_with_bootloader("onekey-classic",
classic.3.12.0…, classic-boot.2.0.0…)`, 1.5 s):

```
|                         ▄▄██████████▄▄           █▄▄▄▀ ▄▀▀▀▄ ▄▀▀▀▄ ▀█▀▀  █  ▄▀▀▀▄  ▀▀▀█ ▄▀▀▀█ ▄▀▀▀▄ █▀▀▄ |
|                      ▄██████████████████▄        █   █ █   █ █   █  █    █  █   █ ▄▀▀▀█ █   █ █▀▀▀▀ █    |
|                     ▄████████▀▀▀█████████▄       ▀▀▀▀   ▀▀▀   ▀▀▀    ▀▀  ▀▀  ▀▀▀   ▀▀▀▀  ▀▀▀▀  ▀▀▀▀ ▀    |
|                    ███████████  ███████████      ▄▀▀▀▄   ▄▀▀▀▄   ▄▀▀▀▄                                   |
|                    ███████████  ███████████         ▄▀   █ ▄▀█   █ ▄▀█                                   |
|                    ████████  ████  ████████      ▀▀▀▀▀ ▀  ▀▀▀  ▀  ▀▀▀                                    |
```

Tests: `tests/onekey_boards.rs` (synthetic images in CI; real releases with
`WLTEMU_ONEKEY_CLASSIC1S`, `WLTEMU_ONEKEY_CLASSIC` + `WLTEMU_ONEKEY_CLASSIC_BOOT`,
`WLTEMU_ONEKEY_PRO` + `WLTEMU_ONEKEY_PRO_BOOT`).

## Identifying the MCUs

| image | header | linked at | initial SP | vectors | MCU |
|---|---|---|---|---|---|
| `classic.3.12.0`, `classic-boot.2.0.0`, `mini.*` | `TRZF`, tag `T1B1` (`MINI` magic for the Mini) | 0x08010000 | 0x2001FFF8 (128 KiB) | 16 + **81** | STM32F2 (F205-class: 81 IRQs is the F2's table, RM0033 Table 25). 772 KiB of code from 0x08010000: a **1 MiB** part (F205RG/VG) |
| `classic1s.3.21.0` | `TRZF`, tag `C2B2` | 0x08010000 | 0x2002FFF8 (**192 KiB**) | 16 + **91** | STM32F42x/F43x: 91 IRQs ends at DMA2D (RM0090 Table 62), 192 KiB contiguous SRAM is SRAM1+2+3, and 1.5 MiB of code from 0x08010000 needs the 2 MiB part. A Cortex-M4F, not the M3 the catalog first assumed |
| `touch.4.12.0` | `OKTV` (0x600) + `OKTF` | 0x08060000 | 0x20020000 (DTCM top) | 16 + **150** | STM32H7 (RM0433 Table 145's 150 vectors). The code holds GPIOK, DSI, LTDC, DMA2D, MDMA, QUADSPI, FMC/SDRAM, DCMI and JPEG constants |
| `pro.4.21.0` | `OKTV` (0x600) + `TC2F` | 0x08060000 | 0x20020000 | 16 + **150** | STM32H7, as the Touch; the image is 3.9 MiB, more than the 1.6 MiB of flash above 0x08060000, and its pointers stop at 0x081C0000: the rest (translations, fonts: no absolute pointers into it) is placed elsewhere by a mechanism not yet seen |
| `pro.bootloader.2.8.4` / `bootloader.2.5.2` (Touch) | `TC2B` / `OKTB`, 0x400 | 0x08020000 | 0x20020000 | 16 + 150 | STM32H7 |

How: the link address is the base at which the most 32-bit words point at
the starts of strings in the image (e.g. 8381 hits at 0x08060000 for the Pro,
4918 at 0x08010000 for the Classic 1S). The vector count is the run of
odd code addresses after the initial SP. The H7 images keep a 47-entry table
at +0xA00 and the full one at +0xC00 (1 KiB aligned, which a 166-entry VTOR
needs).

**Exact part numbers are still open** (`[?]` in the catalog): F427 vs F429 vs
F437/F439 for the 1S (the CRYP/HASH constants are few, so no conclusion),
H743 vs H747/H757 for Touch and Pro (DSI constants are present; DSI exists only
on H747/H757). The emulator boards use rsemu's `stm32f427`, `stm32f205` (with
1 MiB) and `stm32h743`.

## Boot chains, and what each board does

- **Classic 1S**: no bootloader asset is published, but the application
  carries the 64 KiB bootloader it installs at 0x08000000 (a vector table for
  0x08000000 at file offset 0x8D174, zero-padded to exactly 64 KiB, just after
  a "Bootloader update" string). The board programs it and the real chain runs
  from reset.
- **Classic**: the bootloader is published only inside `classic-boot.2.0.0`,
  an updater application (`TRZF`/`T1B1`) that carries it after its own code.
  `OneKey::open_with_bootloader` takes it from there (from its vector table to
  the end of the file: where it ends is not marked). Through `wallet::open`
  (one image) the application is direct-booted instead (below).
- **Touch / Pro**: the bootloader is published (`TC2B`/`OKTB`, 1 KiB header,
  linked at 0x08020000); the boardloader at 0x08000000 is not. The board boots
  the bootloader through its own vector table (reset `VTOR` = 0x08020400).
- **Direct boot** (Classic without its bootloader, Touch/Pro without theirs):
  reset `VTOR` points at the application's own vector table.

**Declared stand-in.** Code that runs first without its real predecessor
reads the RNG without enabling it, and spins for ever on a disabled RNG. The
board sets `RCC_AHB2ENR.RNGEN` and `RNG_CR.RNGEN` (bus writes before the first
instruction) on the Classic when direct-booted and on Touch/Pro always. This
is the emulator doing a step the device's earlier stage does; it is named in
`src/wallet/onekey.rs` (`stand_in`). Nothing else is pre-initialised.

## Board wiring (observed)

From the GPIO mode/AF registers the bootloaders program, and the buses they
drive. Classic and Classic 1S bootloaders program the same pins:

| function | pins | evidence |
|---|---|---|
| OLED 128x64 | SPI1: SCK PA5, MOSI PA7 (AF5); D/C PB0; RESET PB1; CS PA4 on the Classic (output), none configured on the 1S | ~1 KiB per frame over SPI1; the Classic's picture is right through rsemu's SSD1306 |
| secure element | Classic 1S: I2C1 PB6/PB7 (AF4), 7-bit address **0x10** | the bootloader's first transfer after the display |
| second I2C | I2C2 PB10/PB11 (AF4) | initialised by both bootloaders, not addressed during boot |
| BLE co-processor | USART2 PA2/PA3 (AF7) | the Classic bootloader sends `5A A5 00 04 cc 01 01 ss` frames (cc = 04, 06, 05; ss = a checksum) and gets no answer |
| USB | OTG FS PA11/PA12 (AF10) | enumeration set-up |
| outputs | PA0, PB13, PC4, PC9 | function unknown |
| internal pull-ups | PC2, PC3, PC5 (pull-down PC11) | candidates for buttons |

The bootloaders also poll inputs that they give no pull (PA1, PA6, PA8, PA9,
PC0, PC1, PC6-PC8, PC10, PC12). Left floating they read low and the 1S
bootloader waits on them for ever, so the boards pull them up [?]. With the
pull-ups the Classic bootloader draws a battery icon instead of a USB plug:
one of the GPIOC pins senses power [?]. **The four buttons are not identified
yet**: the input labels are wired to nothing.

## Secure element

Releases include the SE application (`thd89_app_*.enc*.bin`), encrypted. It
cannot run as code in the emulator, so the THD89 will be a **protocol-level**
model. Today `onekey.thd89` (src/wallet/onekey/thd89.rs) is a **stub**: it
acknowledges its address, records every transfer (`OneKey::se_log`) and reads
back 0xFF. No protocol is modelled yet: the only traffic seen so far is the
address-only wake-up ping, after which rsemu#104 stops the bootloader. THD89 is
a vendor-specific part (no public datasheet found), so it stays in wltemu; no
rsemu issue.

## rsemu issues

In rsemu 0.0.25, and the boards' stand-ins for them removed: #104 (`st.i2c`
generates a STOP requested while `ADDR` is pending), #105 (`stm32f427`
SPI1-6, I2C2/3, GPIOF-K, USARTs), #101 (`stm32f427` OTG FS/HS, OTP), #94
(F2/F4 option bytes at 0x1FFFC000, the factory values), #102 (DMA2D, on
`stm32h743` too), #106 (`stm32h743` LTDC and FMC SDRAM) and #96 (the `gnd`
rail). The H7 boards set the MCU file's `lcd-height` to 800 for the
catalog's 480 x 800 panel.

Still open: DSI (#106); the Pro and Touch draw nothing yet on 0.0.25.

No display or touch controller issue yet: the OLED is SSD1306-compatible
(rsemu has it), and the Touch/Pro panels and touch controllers are not reached
before the display pipeline stops them.

## Image format

- Classic / Classic 1S / Mini: `TRZF`, 1024-byte header, code length at +12,
  model tag at +24 (`T1B1` on the Classic, the Trezor One's; `C2B2` on the 1S).
  The Mini uses `MINI` as its magic. The 1S header's word at +4 is the
  application's reset vector.
- Touch: `OKTV` vendor header (length at +4, 0x600) then `OKTF`. Pro: `OKTV`
  then `TC2F`. Bootloaders: `TC2B` (Pro) / `OKTB` (Touch), 0x400 bytes.
- Header version reads `2.99.99` in every application seen; the release version
  is in the asset name.
- Assets carry a GitHub `digest` from mid-2025 on; older ones (classic-boot
  2.0.0, bootloader 2.5.2, mini) have none, and the web UI does not list an
  asset it cannot check.
  Tags with a slash (`classic/v3.12.0`) are served by the
  `gh-release.tibane.net` mirror both raw and URL-encoded (checked
  2026-12-05).

## Open questions

- Licence.
- Why the Classic bootloader 2.0.0 stays in its own screen with a 3.12.0
  application present (an old bootloader with a newer image, the BLE
  co-processor not answering, or the inputs).
- The buttons' pins, the power-sense pin, the outputs PA0/PB13/PC4/PC9.
- Where the Pro's image beyond 2 MiB lives on the device.
- The exact MCU part numbers; the H7 boards' displays and touch controllers.
- The Touch and Pro SDRAM: whether fitted, on which bank, and its size.
- What the Touch bootloader waits for after configuring a USART and a timer.
- The OneKey Mini (`mini.*`, STM32F2-class like the Classic) has no catalog
  entry.
