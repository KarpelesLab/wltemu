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

**Mk3** (`machines/coldcard-mk3.board`, `src/wallet/coldcard.rs`), on
rsemu 0.0.24, as of 2026-12-05:

- The board is rsemu's `stm32l496` (STM32L496RG, firewall enforced, rsemu#62)
  plus our wiring: SSD1306 on SPI1 with software CS/DC/RESET, the numpad
  matrix, the MX25L8006E on SPI2, SE1 on UART4's single-wire link (rsemu#75,
  `timing = "brr"`, kernel clock 80 MHz), the microSD slot.
- **A stock v3.0.6 release boots its real bootloader** (flash programmed from
  both `.dfu` elements), which configures the firewall, talks to SE1 over the
  single wire, and draws its first screen, **"Replug"**, upright. It does not
  get past SE1 yet: the remaining ATECC model gaps (rsemu#76) and the
  per-device pairing secret, which wltemu does not mint yet, are the
  suspects. That bring-up is next.
- Entropy meters (rsemu#73) are live: in its first 1.5 s the bootloader reads
  ~491 KB from the STM32 RNG (122,882 draws) and nothing from SE1.
- Speed: about x0.05 of real time (rsemu#87).
- `tests/coldcard_mk3.rs` builds and runs the board on a synthetic image in
  CI; with `WLTEMU_MK3_DFU=<release.dfu>` it also checks the stock first
  screen.

**Mk4 and Mk5** (`machines/coldcard-mk4.board`, `src/wallet/coldcard.rs`), on
rsemu 0.0.24, as of 2026-12-05:

- One board for both. It is rsemu's `stm32l4s5` (STM32L4S5VI, rsemu#63) plus our
  wiring:
  - the SSD1306 on SPI1 (CS PA4, D/C PA8, RESET PA6);
  - the numpad on its Mk4 pins (rows PD8–PD11, columns PB0–PB2);
  - SE1, an ATECC608B, on UART4's single-wire link (`kernel-hz` 120 MHz,
    PCLK1 as the bootloader sets it);
  - SE2, a DS28C36B (`maxim.ds28c36`), blank, on I2C2 (wired link);
  - the ST25DV64K on PB6/PB7, which the firmware bit-bangs as I2C1;
  - 8 MiB of PSRAM (`psram.qspi`) on OCTOSPI1's port;
  - the microSD slot.
- The Mk5 is the same board with two `param`s set: the panel mount is
  `normal` instead of `rotated` (the Mk5 drives both remaps 0), and STRAP_MK5
  (PE0) has a pull-down. The Mk5 has a resistor to ground there. The model
  resolves it against the internal pull-up as low and counts a weak
  contention.
- **Plain Mk4+ releases carry no bootloader**, so a board boots from a
  `-factory` image. Opening a plain release fails with an error that says so.
  On the web: `?model=coldcard-mk4&version=5.6.3 (factory)`.
- **The stock v5.6.3 (`mk`) and v5.4.5 (`mk4`) factory bootloaders run.** In
  about 1.7 s of virtual time they bring up the 120 MHz clock tree, read the
  MCU RNG, find the secrets page blank, and self-provision. They talk to SE2,
  which draws its ROM-options random and generates a key (8 B delivered,
  32 B internal). They write the pairing secret and its complement to
  `0x0801c000`, and draw **"Replug"**: upright on the Mk4, and upright
  through the other mount on the Mk5. The Mk5 bootloader reads the strap and
  uses the Mk5 panel settings (lower contrast, remaps 0).
- **It does not get further, because SE1 never answers.** SE1 sees no draws
  in that run, and the SE1 serial number field of the secrets page (offset
  64) stays erased. After a replug (`Wallet::power_cycle`; in the CLI,
  `WLTEMU_REPLUG=<ms>`), the bootloader sees that and re-runs SE1 setup,
  then shows "Replug" again. This is the Mk3's blocker: the ATECC model gaps
  of rsemu#76, the first of which is the 34.7 µs wake pulse the model
  refuses. PSRAM setup comes after this step, so it has not run yet. When it
  does, every write will be lost to rsemu#95 (the model drops `02h` in QPI
  mode).
- `wltemu run` prints `secrets=blank|pending|no-se1-serial|ok|zero|corrupt`
  in its diagnostics. These are the bootloader's own acceptance rules
  (platform.md), read black-box from the flash array.
- Entropy meters in `Model::entropy_sources` order: `rng`, `se1`, `se2`.
- Not modelled: V12EN (PC1; the SSD1306 model has no supply pin), the SD
  card-detect and activity LEDs (PC13, PC6, PC7), NFC_ED (PC4), and the
  genuine light (SE1's GPIO, rsemu#76).
- `tests/coldcard_mk4.rs` builds and runs both boards on a synthetic factory
  image in CI, checks that a plain release is refused, and checks a power
  cycle. With `WLTEMU_MK4_FACTORY_DFU=<factory.dfu>` it also boots the stock
  bootloader on both boards and checks that a screen is drawn and the
  secrets page is written.

**Q** is not built yet.

## rsemu work

- STM32L496 and STM32L4S5 machines (RM0351 / RM0432).
- Place `st.firewall` on the L4 boards (the callgate depends on it).
- DS28C36B device: in 0.0.24 (`dev-ds28c36`, built to the #28 spec).
- ATECC608 over the UART-1-wire bridge (rsemu has `bus-swi`; check Mk3 wiring).
- ST25DV is present; check the -64K variant's memory size.
- PSRAM: `02h` in QPI mode is a quad write (rsemu#95).

## CatCard

`../coldcard/catcard` builds `out/catcard-{mk3,mk4-mk5,q1}.dfu`; `wltemu inspect`
reads them (one element at the app base, no bootloader element). It is the
bring-up firmware (PLAN §2.1).

## Open questions

- Mk3 SPI NOR part and size (marked `[?]` in the catalog). The Mk4 PSRAM is the ESP-PSRAM64H (hw-reference storage.md).
- Q microSD slot count.
