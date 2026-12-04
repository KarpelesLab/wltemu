# Coldcard

**Specification sources**, both ours and both clean (CLAUDE.md):

- `../coldcard/hw-reference/` — the hardware facts (MCUs, pin maps, buses,
  display init, SE protocols, flash layout, bootloader callgate ABI), with
  `[C]/[I]/[?]` confidence tags and datasheets under `datasheets/`.
- `../coldcard/coldcard-emu/docs/` — an emulator specification written for
  exactly this job: `MEMORY-MAP.md`, `BOOT-SEQUENCE.md`, `BOOTLOADER.md`,
  `PERIPHERALS.md`, `DEVICES.md`, `SECURE-ELEMENTS.md`,
  `SE2-DS28C36B-PROTOCOL.md`, `NFC-ST25DV-PROTOCOL.md`, `HOST-IO.md`,
  `FRONTEND-SKINS.md`, `OPEN-ITEMS.md`.

`coldcard-emu` also has its own Cortex-M core and devices (`crates/`). wltemu
does not reuse that code path — the core and STM32 peripherals come from rsemu
— but its docs are the spec, and its device tests are worth porting.

## Boards

| model | MCU | SE1 | SE2 | display | input | extra |
|---|---|---|---|---|---|---|
| Mk3 | STM32L496RGT6, 80 MHz | ATECC608A (1-wire over UART) | — | SSD1306 128×64 (SPI1) | 12-key membrane | SPI NOR, microSD |
| Mk4 | STM32L4S5VIT6, 120 MHz | ATECC608B | DS28C36B (I²C) | SSD1306 128×64 | 12-key membrane | QSPI PSRAM, ST25DV NFC, microSD |
| Mk5 | as Mk4, `STRAP_MK5` (PE0) low | as Mk4 | as Mk4 | SSD1306 (10 MHz-rated panel) | as Mk4 | as Mk4 |
| Q | STM32L4S5VIT6 | ATECC608B | DS28C36B | ST7789 320×240 RGB565, via an STM32C011 GPU co-processor | QWERTY | QR module (USART2), battery, NFC, microSD |

Mk2 (STM32L475-class, ATECC508A) runs the untagged images too; it is not
planned until its MCU is confirmed.

## Boot

Release `.dfu`: app at `0x08008000` (Mk3) / `0x08020000` (Mk4+), bootloader
at `0x08000000`, stopping just before the per-device pairing-secret page.
wltemu mints that secret and provisions SE1/SE2 to match, then resets into
the real bootloader. The bootloader owns the clock tree (120 MHz on L4S5) and
the firewall-protected callgate the firmware calls into.

## Bring-up status

**Mk3** (`machines/coldcard-mk3.board`, `src/wallet/coldcard.rs`), as of
2026-12-05:

- The board is rsemu's `stm32l476` (standing in for the STM32L496, rsemu#62)
  plus our wiring: firewall in the core's bus path, SSD1306 on SPI1 with
  software CS/DC/RESET, the numpad matrix, the MX25L8006E on SPI2, SE1 on an
  SWI link, the microSD slot.
- **A stock v3.0.6 release boots its real bootloader** (flash programmed from
  both `.dfu` elements), which configures the firewall and draws its first
  screen, **"Replug"**, upright: its answer to an SE1 that does not respond.
  SE1 cannot answer yet: no USART drives the SWI link (rsemu#75), and the
  ATECC model lacks what this bootloader needs (rsemu#76).
- Speed: about 15x slower than real time on the interpreter (5 s of virtual
  time in 76 s). The bootloader spends it polling for SE1.
- `tests/coldcard_mk3.rs` builds and runs the board on a synthetic image in
  CI; with `WLTEMU_MK3_DFU=<release.dfu>` it also checks the stock first
  screen.
- Next, once #75/#76 land: mint the pairing secret into the bootloader's
  secret page and SE1's slots, then the stock firmware's own UI; CatCard Mk3
  builds through the same path.

## rsemu work

- STM32L496 and STM32L4S5 machines (RM0351 / RM0432).
- Place `st.firewall` on the L4 boards (the callgate depends on it).
- DS28C36B device (Maxim datasheet).
- ATECC608 over the UART-1-wire bridge (rsemu has `bus-swi`; check Mk3 wiring).
- ST25DV is present; check the -64K variant's memory size.

## CatCard

`../coldcard/catcard` builds `out/catcard-{mk3,mk4-mk5,q1}.dfu`; `wltemu inspect`
reads them (one element at the app base, no bootloader element). It is the
bring-up firmware (PLAN §2.1).

## Open questions

- Mk3 SPI NOR part and size; Mk4 PSRAM part (marked `[?]` in the catalog).
- Q microSD slot count.
