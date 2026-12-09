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
| boot chain | the published `initial_firmware_v1.10.5.bin` runs its start-up code and bootloader; first boot sets RDP level 1 and asks for a power cycle ("Read protection is now: Level 1 / Press power button to reboot"), as on the device; after `replug` the bootloader verifies and starts the main firmware (VTOR `0x08020000`); the firmware's own reboot (`NVIC_SystemReset`) goes through the same chain | `scenarios/specter-diy/boot.wlt`, `restore.wlt`; `tests/specter.rs` |
| onboarding | "Generate new key": the twelve words read off the screen (glyph font), a valid BIP-39 mnemonic whose fingerprint, m/84h/0h/0h xpub and first address are the device's (over USB); "Show recovery phrase" after the PIN again, the words and the "Plaintext" QR code read off the screen derive the same fingerprint | `scenarios/specter-diy/onboarding.wlt` |
| passphrase | Settings, "Enter passphrase", TREZOR typed (shift, letters), Done: fingerprint `b4e3f5ed`, the xpub and `bc1qv5rmq0kt9yz3pm36wvzct7p3x6mtgehjul0feu` checked against BIP-39's seed for the passphrase | `passphrase.wlt` |
| wallet | "abandon x11 about" restored: master fingerprint `73c5da0a`, the m/84h/0h/0h xpub and the first receive address `bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu`, each checked against outscript; a PSBT signed through the scanner, the signed PSBT read off the screen and its transaction verified under Bitcoin Core's script rules | `restore.wlt` |
| main firmware | runs (MicroPython), formats its internal flash file system on first start, then LVGL draws | see *Boot timeline* |
| display | DSI → OTM8009A, LTDC + DMA2D: the bootloader's screens render exactly | PNGs of the scenario |
| touch | FT6x06 on I2C1 (rsemu's), `InputEvent::Touch`: the scrambled PIN keypad read and typed (`tap-match`), the PIN set (choose, confirm), the main menu, "Enter recovery phrase" and its QWERTY keyboard (twelve words typed key by key, Next word, Done), Device settings and its menus, the transaction review | `scenarios/specter-diy/restore.wlt` |
| QSPI NOR (`/qspi`) | the firmware formats, mounts and keeps its wallets and settings there (FAT on the N25Q128A, rsemu 0.0.28's `flash.spinor` with `family = "n25q"`): the default wallet after a key is loaded, the USB setting kept across the reboot | `restore.wlt` (fixed upstream: [rsemu#183](https://github.com/rsemu/rsemu/issues/183)) |
| QR scanner | rsemu's `grow.gm65` on USART6, codes from `Wallet::show_code` / the `qr` scenario step; main menu *Scan QR code* reads a PSBT (Base64) at once, shows the transaction, and on *Confirm* shows the signed PSBT as a QR code, which `capture NAME qr` reads back off the screen | `restore.wlt` |
| USB | OTG FS on bus `usb`, the host on the CDC data interface. The firmware leaves USB off (`pyb.usb_mode(None)` at boot) until *Device settings → Communication → USB communication* is switched on and the device rebooted; it then serves its text protocol only with VBUS high on PA9 and once the host has opened the port (DTR/RTS: `SET_CONTROL_LINE_STATE`, which the board's host sends after configuring the device, as a PC's serial driver does). `fingerprint`, `xpub`, `showaddr` answered (`usb line`, `capture NAME usb`) | `restore.wlt` |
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

## Boot timeline (v1.10.5, rsemu 0.0.30, interpreter)

| virtual time | what |
|---|---|
| 0 – 0.2 s | start-up code, bootloader: clocks, the LCD (a DSI read of the panel's DDB, `A1h`, times out; see below) |
| ~0.3 s | first boot: "Read protection is now: Level 1", waits for the power button |
| `replug` (at ~1.9 s in `boot.wlt`) | |
| +0 – ~14 s | the bootloader checks the firmware, the main firmware starts and creates its file systems (internal flash, the QSPI NOR) |
| 16.0 s | LVGL draws "Choose your PIN code" |
| +7.7 s after the PIN is confirmed | "Processing... Setting up PIN code" (internal flash writes) |

The same on 0.0.28 and 0.0.30 (2026-12-10: `boot.wlt` 16 010 ms). On
rsemu 0.0.27 (with the stop-gaps 0.0.28 made unnecessary) the first start
took about 145 s of virtual time; the slow flash programming of
[rsemu#175](https://github.com/rsemu/rsemu/issues/175) is gone (a word
program at the datasheet's tPROG): setting up the PIN takes 7.7 s, where
it took about 50 s. Of `restore.wlt`'s 195 s, 94 s is typing the twelve
words at the keyboard's pace.

Wall time is about 3.5× virtual on an M-series Mac with the interpreter
(6× on a heavily loaded 64-core host).

## Stop-gaps (each goes when rsemu has the fix)

None open.

Gone with rsemu 0.0.30: the software reset as a system reset
([rsemu#210](https://github.com/rsemu/rsemu/issues/210)): `stm32f469`
sets the RCC's `system-reset = true` itself, so the board's edit that did
so is gone. Before it, 0.0.29 reset the core alone and *Scan QR code* was
dead after the firmware's "Reboot required" (checked 2026-12-08 on 1.10.5).
Re-checked on 0.0.30 (2026-12-10): `restore.wlt` passes, its PSBT read
through the GM65 after that reboot, so the scanner comes back with the
machine's system reset.

Gone with rsemu 0.0.28: the core clock following the RCC
([rsemu#153](https://github.com/rsemu/rsemu/issues/153)), byte stores
to the flash registers
([rsemu#171](https://github.com/rsemu/rsemu/issues/171)), and the QSPI
NOR read as a Micron part
([rsemu#183](https://github.com/rsemu/rsemu/issues/183)).

## Board wiring

| what | where | source |
|---|---|---|
| panel | DSI Host → OTM8009A (480 × 800), LTDC, DMA2D, SDRAM on FMC `SDNE0` | rsemu `stm32f469` (UM1932) |
| touch | FT6x06 on I2C1 at `0x38`, `INT` on PJ5 | rsemu `stm32f469` (UM1932) |
| QSPI NOR | N25Q128A, 16 MiB | rsemu `stm32f469` (UM1932) |
| QR scanner | Arduino D0 (scanner TX) and D1 (scanner RX): PG9 / PG14 [?], USART6 (the firmware reads codes there) | Specter docs/assembly.md (wiring photo); the pins from UM1932's Arduino table [?] |
| microSD | SDIO; card detect PG2, pulled up, low with a card in [?] | UM1932 (detect pin as ST's BSP names it [?]) |
| USB | OTG FS (micro-USB CN13); VBUS sensed on PA9 (OTG_FS_VBUS), tied high since the host end is always plugged in | UM1932; the pin name `USB_VBUS` from MicroPython's `STM32F469DISC` board (MIT) |

## Driving the UI

The PIN keypad is scrambled on every screen (the order comes from the TRNG,
so it is the same on every run of a machine seed, but differs between the
"Choose" and "Confirm" screens and with any change in timing). A scenario
reads the digits off the screen and taps them: `tap-match D` over the ten
key cells (three columns of 160 px from x = 0, rows of 120 px from y = 220,
the tenth digit in the middle of the bottom row; the bottom left is the
erase key), with a glyph font of the keypad's digits. The font is a render
of the firmware's, so it stays out of the repository; learn it from the
"Choose your PIN code" screen of `boot.wlt` (`choose-pin.png`), one cell at
a time, reading the digits off the picture:

```sh
F=~/.local/share/wltemu/glyphs/specter-diy.glyphs
wltemu glyphs learn $F choose-pin.png --region 0,220,160,120 --text 0
wltemu glyphs learn $F choose-pin.png --region 160,220,160,120 --text 3
# ... the other eight cells, then check:
wltemu glyphs show choose-pin.png --font $F --region 0,220,480,480
```

`onboarding.wlt` reads the generated recovery phrase with the same font
file, which then also holds the phrase's lowercase letters (the table's
typeface is anti-aliased, but binarises the same on every frame). Learn
them from its `new-phrase.png`, one word cell at a time (the words at
x = 60, rows of 34 px from y = 105; the TRNG gives the same twelve words
on every run of the machine seed), and check with `wltemu glyphs show
new-phrase.png --font $F --region 60,105,175,408`. The reader spaces
narrow letters apart, so the scenario reads each cell with `nospace`.

The passphrase keyboard (Settings, "Enter passphrase"): rows at y = 512
(digits), 576 (q-p), 640 (`#@`, a-l), 702 (shift, z-m, erase), 765
(Back, space, Done at (397, 765)), ten 48 px keys a row; the shift key
(28, 702) turns the letters to capitals and stays. Its text field's
cursor blinks, so the screen never settles while it is open.

A key generated on the device makes its default wallet at the first host
request: "Processing host data..." shows for a few seconds before the
address of `showaddr`.

Taps are 200 ms down and 800 ms apart (`keytime 200ms 800ms`): the firmware
redraws after each key (the anti-phishing words, the phrase being typed)
and misses a finger that comes and goes during the redraw, as it would on
the device under a fast typist. The recovery keyboard is QWERTY, keys at
fixed places (rows at y = 573, 637, 701), typed with `multitap` with one
letter per key; "Next word" at (237, 765), "Done" at (397, 765). The
"Processing..."/"Generating keys..." dialogs are waited out on their top
strip (`region 45 205 390 20`).

USB: off at boot (`boot.py`: `pyb.usb_mode(None)`), switched on in *Device
settings → Communication → USB communication* (toggle at (237, 204),
Confirm, Close), which asks for a reboot; after it the PIN is entered again
and the key loaded again (the key is not stored unless the user saves it).
Then Specter's text commands of `docs/communication.md` (`fingerprint`,
`xpub <path>`, `showaddr <type> <path>`, `sign <psbt>`): `usb line TEXT`
sends a line, the device answers `ACK` and then the result, which
`capture NAME usb` takes. `showaddr` shows the address with a QR code and
answers once the screen is closed (Close at (240, 734)).

The QR scanner: *Scan QR code* (240, 439) on the main menu, then `qr TEXT`
(the PSBT in Base64); "Parsing..." and then the review (Confirm at
(355, 734)); "Signing..." and then "Transaction is signed!" with the signed
PSBT as a QR code on a white card, which `capture NAME qr` reads off
the frame. The signed PSBT
carries only the transaction and the partial signatures, as Specter's
`docs/communication.md` says; `btc psbt ... spends ...` finalizes and
verifies it from the spent outputs given.

Sources read for this (MIT, after the black-box runs): Specter's
`docs/communication.md`; `boot/main/boot.py`, `src/main.py` and
`src/platform.py` (v1.10.5) for the storage paths and `usb_connected()`
(the VBUS pin); `src/hosts/usb.py` for the USB host's line protocol and its
CTS flow control; the `STM32F469DISC`
board of its MicroPython fork (`diybitcoinhardware/micropython`,
`ports/stm32/boards/STM32F469DISC/`, `ports/stm32/qspi.c`, `main.c`) for
how `/qspi` is mounted and read.

## Not modelled / open questions

- The panel's DDB read (`A1h`): the bootloader reads five bytes and accepts
  `01 8B 80 09`; rsemu's OTM8009A does not answer it, so the read times out
  (HAL's 1000-tick wait) and the bootloader falls back to its other panel
  set-up. Costs time, changes nothing visible. To file upstream once the
  datasheet value is confirmed.
- The scanner's pins: the firmware reads its codes through USART6 (a code
  shown on `qr` is read and acted on: `restore.wlt`), whose Arduino-header
  pins PG9/PG14 are taken from UM1932's table [?], not from a schematic.
- The scanner is modelled at its serial protocol: no picture is decoded,
  so a code the module would fail to read (too dense, animated faster than
  it scans) reads anyway.
- The power button: "Press power button to reboot" is a power cycle (the
  `replug` step). The DISCO's reset (NRST) and user (PA0) buttons are not
  inputs yet.
- The Shield / Shield Lite (smartcard, battery) are not modelled.
- rsemu's JIT (`wltemu --engine jit`, docs/automation.md "Engines") made
  this board slower, not faster, on 0.0.29: 3 s of virtual time from
  power-on took 13.2 s on the interpreter and 18.2 s on the JIT (the same
  final state). rsemu 0.0.30 closes
  [rsemu#220](https://github.com/rsemu/rsemu/issues/220) (blocks through
  the SRAM remap alias, refused pages stepped as the interpreter does);
  not re-measured here yet (the default build has no `jit` feature).
  As filed: **`cpu.arm.v7m` `jit-host`: code run
  through the SRAM-at-`0x0` remap is never translated, and the hand-back
  costs more than interpreting.** STM32F469 (`stm32f469`, rsemu 0.0.29),
  Specter DIY `initial_firmware_v1.10.5.bin`: the start-up code copies the
  bootloader into SRAM and remaps SRAM to `0x00000000` (SYSCFG `MEMRMP`);
  the bootloader then runs there (pc `0x0000078e` at 3 s). `jit_stats`
  after 3 s: `lifted:63 compiled:138838 retired:887780
  interpreted:277625190`, so nearly every instruction is run by the
  interpreter in a block's place (the page at `0x0` is presumably not a
  plain `ReadCache` span, so `admissible` refuses it), and that path is
  1.38 times the interpreter's own cost. Wanted: blocks through the remap
  alias (it is plain SRAM behind it), and in any case a refused page
  remembered so it costs no more than the interpreter.
