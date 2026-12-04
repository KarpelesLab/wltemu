# Trezor

**Provenance:** the Trezor firmware, its bootloaders and the documentation in
its repository are GPL-3.0. Never read them (CLAUDE.md). Sources here are
datasheets of the parts, public teardowns and FCC filings, and black-box
observation of the published images and of the host software.

## Boards

Every hardware fact below is `[?]` until a source is cited here.

| internal | model | MCU | SE | display | input |
|---|---|---|---|---|---|
| T1B1 | Model One | STM32F205RE (Cortex-M3) | — | 128×64 OLED (SSD1306-class, SPI) | 2 buttons |
| T2T1 | Model T | STM32F427VI (Cortex-M4F) | — | 240×240 TFT (ST7789V-class, 8080 via FMC) | capacitive touch (FT6206-class), microSD |
| T2B1 | Safe 3 rev. A | STM32F4-class | OPTIGA Trust M | 128×64 OLED | 2 buttons |
| T3B1 | Safe 3 rev. B | STM32U585 (Cortex-M33, TrustZone) | OPTIGA Trust M | 128×64 OLED | 2 buttons |
| T3T1 | Safe 5 | STM32U585 | OPTIGA Trust M | 240×240 colour, touch | touch, haptic |
| T3W1 | Safe 7 | STM32U5-class | OPTIGA Trust M + TROPIC01 | colour, touch | touch, BLE, battery, wireless charging |

The internal names and firmware slugs are confirmed (`data.trezor.io`).

## Image format

`src/firmware/trezor.rs`: `TRZR` (Model One ≤ 1.7.x, 256-byte header),
`TRZF` (Model One ≥ 1.8, 1024 bytes), `TRZV` vendor header + `TRZF` (Model T
and later). Learned from the images; every field relied on is cross-checked
against the file length, the manifest version and the URL's slug.

## Boot

Update images carry the firmware only. See PLAN §5.2 for the options
(own-device dump, first-party bootloader image, direct boot).

## rsemu work

- STM32U585 exists: audit TrustZone (SAU, GTZC), OCTOSPI, the display path.
- STM32F205, STM32F427 machines (from `stm32f407`).
- OPTIGA Trust M (Infineon's public protocol and command docs), TROPIC01
  (Tropic Square's public docs), FT6x06-class touch.

## Open questions

- Every `[?]` above.
- Safe 3 rev. A MCU part.
- Safe 7 MCU part, display resolution, BLE part.
