# Specter DIY

Crypto Advance's do-it-yourself wallet: an ST **STM32F469I-DISCO** board
(ST UM1932) running Specter's MicroPython firmware (MIT,
`cryptoadvance/specter-diy`), with a GM65-class (Waveshare) QR scanner on the
Arduino header. The firmware is run, not read: what is below is from the
published images run black-box, Specter's own `docs/` (assembly,
communication, security model), UM1932 and the part datasheets.

## Status

| what | state | verified by |
|---|---|---|
| boot chain | the published `initial_firmware_v1.10.5.bin` runs its start-up code and bootloader; first boot sets RDP level 1 and asks for a power cycle ("Read protection is now: Level 1 / Press power button to reboot"), as on the device; after `replug` the bootloader verifies and starts the main firmware (VTOR `0x08020000`) | `scenarios/specter-diy/boot.wlt`; `tests/specter.rs` |
| main firmware | runs (MicroPython), formats its internal flash file system on first start, then LVGL draws | see *Boot timeline* |
| display | DSI → OTM8009A, LTDC + DMA2D: the bootloader's screens render exactly | PNGs of the scenario |
| touch | FT6x06 on I2C1 (rsemu's), `InputEvent::Touch`: on the PIN screen each tap enters a digit (the anti-phishing words grow by one), Next goes to "Confirm your PIN code", a mismatch gives "PIN codes are different!" | bring-up runs from a snapshot at the PIN screen |
| QR scanner | rsemu's `grow.gm65` on USART6, codes from `Wallet::show_code` / the `qr` scenario step; the module reads a shown code at once in its factory (continuous) mode | `tests/specter.rs`; the firmware's use of it not yet exercised |
| USB | OTG FS on bus `usb`, the host on the CDC data interface (`usb send`/`usb expect`) | not yet seen enumerating |
| save states | the machine (touch contacts and the scanner's queued codes are device state in it) and the USB host; saved, loaded and run on, bit for bit the straight run | `tests/save_state.rs` (synthetic, and the published image with `WLTEMU_SPECTER_BIN`) |
| microSD | the SDIO socket with `sd.card`, 32 MiB, empty at power-on; `Wallet::insert_card`/`card`/`eject_card` (scenario `card` steps); its detect switch on PG2 [?], high while empty | `tests/specter.rs` (in, out, power cycle, save state) |

## Firmware

GitHub releases of `cryptoadvance/specter-diy` (catalog source `Specter`,
prefix `initial_firmware_`): from v1.4.0, `initial_firmware_vX.bin` (the
whole flash from `0x08000000`, 1 966 048 bytes), `specter_upgrade_vX.bin`
(an SD-card upgrade for a device that already has the bootloader) and a
PGP-signed `sha256.signed.txt`. Before v1.4.0, `specter-diy.bin` (no
bootloader; not supported here). Every asset is checked against the GitHub
API's SHA-256 digest (docs/firmware.md).

Layout of `initial_firmware_v1.10.5.bin` (black-box, from its contents):

| flash | what |
|---|---|
| `0x08000000`, < 16 KiB | start-up code: vector table (stack `0x20050000`, reset `0x0800063d`) |
| `0x08020000` – `0x08174000` | the main firmware (vector table at `0x08020000`) |
| `0x081C0000` – `0x081D8000` | the bootloader, linked to run at `0x0` (its vector table holds `0x0001xxxx` handlers): the start-up code copies it to SRAM and remaps SRAM to `0x0` |
| `0x081DC000` – `0x081E0000` | integrity-check records (`INTG` at the end) |

## Boot timeline (v1.10.5, rsemu 0.0.27, interpreter)

| virtual time | what |
|---|---|
| 0 – 0.2 s | start-up code, bootloader: clocks, the LCD (a DSI read of the panel's DDB, `A1h`, times out; see below) |
| ~0.3 s | first boot: "Read protection is now: Level 1", waits for the power button |
| `replug` | |
| +0 – 10 s | the bootloader checks the firmware (hashing) |
| ~+15 s | the main firmware starts |
| ~+15 – 90 s | writes its internal flash (file system created on first start) |
| ~+90 s | LVGL draws |

Wall time is about 3.5× virtual on an M-series Mac with the interpreter.

## Stop-gaps (each goes when rsemu has the fix)

- **The core clock follows the RCC** (`EDITS` in `src/wallet/specter.rs`):
  rsemu 0.0.27's `stm32f469` keeps the core at a fixed 168 MHz while the
  bootloader runs on HSI (16 MHz) and programs SysTick for 1 ms at that
  rate; its two-tick wait for `PLLRDY` then times out ("Platform error").
  The edit gives the core a `sysclk` domain the RCC re-rates. Fixed upstream
  as [rsemu#153](https://github.com/KarpelesLab/rsemu/issues/153) (not
  released).
- **Byte stores to the flash registers** (`src/wallet/specter/lanes.rs`):
  rsemu's `st.flash` faults on any access narrower than a word; the
  bootloader stores `FLASH_ACR`'s latency byte (BusFault at `0x40023C00`)
  and `OPTCR`'s bytes. A byte-lane adapter answers at the registers'
  address and forwards word accesses to them, moved to `0x5FF00000`.
  [rsemu#171](https://github.com/KarpelesLab/rsemu/issues/171).

## Board wiring

| what | where | source |
|---|---|---|
| panel | DSI Host → OTM8009A (480 × 800), LTDC, DMA2D, SDRAM on FMC `SDNE0` | rsemu `stm32f469` (UM1932) |
| touch | FT6x06 on I2C1 at `0x38`, `INT` on PJ5 | rsemu `stm32f469` (UM1932) |
| QSPI NOR | N25Q128A, 16 MiB | rsemu `stm32f469` (UM1932) |
| QR scanner | Arduino D0 (scanner TX) and D1 (scanner RX): PG9 / PG14, USART6 [?] | Specter docs/assembly.md (wiring photo); the pins from UM1932's Arduino table [?] |
| microSD | SDIO; card detect PG2, pulled up, low with a card in [?] | UM1932 (detect pin as ST's BSP names it [?]) |
| USB | OTG FS (micro-USB CN13) | UM1932 |

## Driving the UI

The PIN keypad is scrambled on every screen (the order comes from the TRNG,
so it is the same on every run of a machine seed, but differs between the
"Choose" and "Confirm" screens and with any change in timing). A scenario
therefore has to read the digits off the screen and tap them: a glyph font
for Specter's anti-aliased digits (`wltemu glyphs learn`, kept outside the
repository) and `tap-match`. Not done yet; it is the next step towards the
restore scenario (PIN, then the recovery phrase on the touch keyboard, then
an address shown and checked with `btc address`).

USB: Specter turns its USB interface on from its settings menu [?]; until
then the OTG FS port stays detached (seen: `usb=detached` through the first
start).

## Not modelled / open questions

- The panel's DDB read (`A1h`): the bootloader reads five bytes and accepts
  `01 8B 80 09`; rsemu's OTM8009A does not answer it, so the read times out
  (HAL's 1000-tick wait) and the bootloader falls back to its other panel
  set-up. Costs time, changes nothing visible. To file upstream once the
  datasheet value is confirmed.
- Which USART the firmware really drives for the scanner (USART6 assumed
  from the header pins [?]): confirm from the firmware's register writes.
- The power button: "Press power button to reboot" is a power cycle (the
  `replug` step). The DISCO's reset (NRST) and user (PA0) buttons are not
  inputs yet.
- The Shield / Shield Lite (smartcard, battery) are not modelled.
