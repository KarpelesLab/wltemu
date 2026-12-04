# Trezor

**Provenance:** the Trezor firmware, its bootloaders and the documentation in
its repository are GPL-3.0. Never read them (CLAUDE.md). Sources here are
datasheets of the parts, public teardowns and FCC filings, and black-box
observation of the published images and of the host software.

## Boards

Every hardware fact below is `[?]` until a source is cited here.

| internal | model | MCU | SE | display | input |
|---|---|---|---|---|---|
| T1B1 | Model One | STM32F205 (RET6, later RGT6 [?]), 1 MiB of flash in use, 120 MHz | — | 128×64 OLED, SSD1306 command set, 4-wire SPI | 2 buttons |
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
against the file length, the manifest version and the URL's slug. Model One
1.8.0 to 1.11.2 are a `TRZR` header whose code is a whole `TRZF` image (for
older bootloaders to install).

## Model One (T1B1)

`machines/trezor-t1b1.board`, `src/wallet/trezor/t1.rs` (shared helpers in
`src/wallet/trezor/boot.rs`), `tests/trezor_t1b1.rs`. Status in the catalog:
**Runs**.

### Board facts and how each was established

Everything was learned by running published bootloaders and firmware on
rsemu's `stm32f205` and reading what they programmed (GPIO `MODER`/`PUPDR`/
`AFR`, `SPI1_CR1`, RCC), plus the datasheets.

| fact | source | confidence |
|---|---|---|
| MCU is an STM32F205, Cortex-M3 | the images run on the F205 model; the clock tree they program is RM0033's | high |
| 1 MiB of flash | firmware 1.12.1 is 763,676 bytes and is placed at `0x0801_0000`, past a 512 KiB array, and boots | high (observed) |
| Marking STM32F205RET6, later RGT6 | third-party dev-kit page ([mcudev](https://mcudev.github.io/trezor-dev-kit)) | low `[?]`: no board photo checked |
| 120 MHz from an 8 MHz HSE (PLL M=8 N=240 P=2 Q=5), APB1 /4, APB2 /2 | `RCC_PLLCFGR = 0x0540_3C08`, `RCC_CFGR = 0x940A` at the bootloader's hand-off | high for the setup; the 8 MHz crystal is inferred from the arithmetic (48 MHz for USB) |
| OLED on SPI1: SCK PA5, MOSI PA7 (AF5), master mode 0, PCLK/8 | `GPIOA_AFRL = 0x5050_0000`, `SPI1_CR1 = 0x54` | high |
| OLED CS = PA4, D/C = PB0, RESET = PB1 | outputs configured; with this wiring every bootloader and firmware draws correctly on the SSD1306 model, any other swap does not | high |
| OLED speaks the SSD1306 command set, 128×64 | correct pictures from all 38 releases | high (the controller's part number is not confirmed) |
| Buttons: switches to ground on PC5 (left) and PC2 (right), MCU pull-ups | `GPIOC_PUPDR = 0x410`, nothing drives them; which is which from bootloader 1.6.1's "Unofficial firmware" screen, which labels its left choice *Abort* and its right one *I'll take the risk*: PC5 aborts, PC2 proceeds | high |
| USB OTG FS on PA11/PA12 (AF10), PA10 (ID) pulled up | `GPIOA_AFRH = 0x000A_AA00`; the device enumerates as `1209:53C1` (1.7.1 on) or `534C:0001` (1.5.0 to 1.6.3) | high |
| Flash layout: bootloader in sectors 0-1 (32 KiB), firmware from `0x0801_0000` | see *Boot* below | high (observed) |
| Bootloaders set `RDP` level 2 and write-protect sectors 0-1 | `FLASH_OPTCR = 0x0FFC_CCEC` at hand-off | high |

### Boot

A real Model One runs its bootloader from `0x0800_0000`; it checks the
firmware and starts it. wltemu runs the **real bootloader** whenever one is
available, in this order:

1. one the caller supplies (`wallet::open_with`, CLI `WLTEMU_BOOTLOADER=<file>`):
   a 32 KiB bootloader file, or another published firmware image that
   carries one;
2. the one the firmware image itself carries: every release from 1.6.1 on
   contains the bootloader it ships with, verbatim (docs/firmware.md);
3. otherwise **direct boot** (lower fidelity): a stub of ours puts the clocks,
   pins, SPI, RNG and OLED in the state the stock bootloaders were observed to
   hand over in (register snapshot at the hand-off, identical for bootloader
   1.6.1 starting 1.3.6 and 1.12.1 starting 1.14.3), then jumps to the
   firmware. No signature check, no bootloader screens, option bytes left at
   factory values. `diag()` says `boot=DIRECT` on every line.
   `WLTEMU_BOOTLOADER=direct` forces it.

Where the bootloaders expect the firmware (found by placing it one way or
another and seeing which one they start):

| firmware | flash |
|---|---|
| `TRZF` (1.12.1 on) | the image at `0x0801_0000`, vectors at `0x0801_0400` |
| `TRZR` wrapping `TRZF` (1.8.0 to 1.11.2) | the inner `TRZF` image at `0x0801_0000` |
| `TRZR` (up to 1.7.3) | the 256-byte header at `0x0800_8000`, code at `0x0801_0000` |

### Version matrix

All 38 releases on `data.trezor.io` (`releases.json`, 2026-12-05), 10 s of
virtual time each, rsemu 0.0.24:

| firmware | bootloader | result |
|---|---|---|
| 1.3.6 – 1.4.2 | none carried: direct boot, or 1.4.0 supplied | home screen ("Go to mytrezor.com"); identical picture both ways. USB stays soft-disconnected within 10 s (open question) |
| 1.5.0 – 1.6.0 | direct boot, or 1.4.0 supplied | home screen, USB `534C:0001` enumerates |
| 1.6.1 | 1.4.0 (carried) | home screen, USB enumerates |
| 1.6.2 – 1.7.3 | 1.5.0, 1.5.1, 1.6.0, 1.6.1 (carried) | home screen, USB enumerates. Needs the rsemu#107 stopgap (below) |
| 1.8.0 – 1.9.3 | 1.8.0 (carried) | **blocked**: fatal error from the firmware's storage layer (`flash_write_word`), rsemu#107 |
| 1.9.4 – 1.14.3 | 1.8.0, 1.10.0, 1.11.0, 1.12.1 (carried) | home screen ("Go to trezor.io/start"), USB `1209:53C1` enumerates |

Direct boot of 1.6.1 and later stops at the firmware's own "Unknown
bootloader detected" screen: those releases check the bootloader. That is the
device's behaviour, and it is why direct boot is only the fallback for the
releases that carry no bootloader.

Speed: about ×0.2–×0.5 of real time natively, one run at a time (1.14.3
reaches its home screen after ~3 s of virtual time, ~20 s of host time;
1.3.6 runs 3 s in ~6 s).

### What is modelled, and what is not

- Frame (SSD1306 on SPI1), the two buttons (`left`, `right`), the RNG's
  entropy meter (`rng`), `diag()` (core registers, boot mode and bootloader
  version, USB state).
- USB: a small host in `t1.rs` enumerates the OTG FS device (reset, device
  descriptor, `SET_ADDRESS`, configuration, `SET_CONFIGURATION`) and then
  moves 64-byte packets on the first IN/OUT endpoints through
  `usb_send`/`usb_take`. The Trezor wire protocol on top is the caller's; it
  has not been exercised end to end yet.
- Not modelled: the option bytes beyond a factory-value stand-in (rsemu#94),
  VBUS sensing, the bootloader's write protection as the MPU enforces it
  (rsemu's MPU is used as is, not checked against this firmware).

### Workarounds in wltemu (each to be removed with its rsemu issue)

- **Option bytes** (rsemu#94): a 16-byte `rom` at `0x1FFF_C000` with the
  factory values; every bootloader reads it and the unmapped address faults.
- **Buttons to ground** (rsemu#96): a 1×2 `keypad.matrix` whose row is wired
  from PI0, a pad the LQFP64 package does not bond, so the net is never
  driven and reads low.
- **`SET_ADDRESS`** (rsemu#98): rsemu's `dwc2` (variant `f4`) moves to the
  new address before the status stage; the host collects the status ZLP at
  the new address.
- **Flash program time** (rsemu#107): `program-time = 1` on `eflash`. The F2
  stalls an access during a program; rsemu does not, and 1.6.2–1.9.3 access
  the flash inside that window. One tick is enough for 1.6.2–1.7.3, not for
  1.8.0–1.9.3.

## rsemu work

- STM32U585 exists: audit TrustZone (SAU, GTZC), OCTOSPI, the display path.
- Model One: rsemu#94 (option bytes), #96 (ground / push-button), #98
  (`dwc2` `SET_ADDRESS`), #107 (flash stall).
- OPTIGA Trust M (Infineon's public protocol and command docs), TROPIC01
  (Tropic Square's public docs), FT6x06-class touch.

## Open questions

- Every `[?]` above, and the Model One's MCU marking from a board photo.
- Model One 1.3.6–1.4.2: USB stays soft-disconnected in 10 s; whether those
  releases wait for something (VBUS sensing on PA9, a host action) is not
  established.
- Model One releases before 1.6.1 carry no bootloader, and the bootloaders
  they shipped with (1.2.x/1.3.x) are not published; 1.4.0 (carried by 1.6.1)
  is the oldest one available.
- Safe 3 rev. A MCU part.
- Safe 7 MCU part, display resolution, BLE part.
