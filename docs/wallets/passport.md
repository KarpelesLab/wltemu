# Foundation Passport (Founder's Edition)

Catalog id `passport-founders`; board `machines/passport-founders.board` on
rsemu's `stm32h753`; glue `src/wallet/passport.rs`; image format
`src/firmware/passport.rs`.

## Provenance

The firmware (`Foundation-Devices/passport2`) derives from Coldcard's (MIT +
Commons Clause) and is partly GPL: **never read** (CLAUDE.md). The hardware
is Foundation's own published design, `Foundation-Devices/passport-electronics`
(schematics, ODB++ netlist, BOMs), which is the source of every pin below,
with the parts' data sheets. Facts the repository does not state carry `[?]`.
What the firmware does was observed black-box: register reads of the running
board, its debug console, and the published image's machine code
(disassembled, marked "from the image's code").

## Hardware

From the main board rev. E1 ("Passport v1": schematic print
`SCH_FD-JL-PCB-MB_E1.PDF`, the netlist for pin numbers, the production BOM
for what is fitted) and camera board C1. That E1 is the board that shipped
as the Founder's Edition is inferred `[?]`: the repository never names it.

| part | wiring | in the model |
|---|---|---|
| STM32H753VIT6, LQFP100 | 8 MHz ceramic resonator; **no LSE** (PC14/PC15 open) | rsemu `stm32h753` |
| Sharp memory LCD, LS018B7DH02 `[?]` (230 x 303) | SPI1: SCLK PA5, SI PA7, SCS PA15 (active high, the inverter U19 not fitted); EXTCOMIN PA8 (TIM1_CH1; EXTMODE tied high); DISP PE15; frontlight enable PB8 (TIM4_CH3) | `sharp.memlcd` on SPI1's bus, selected by the SPI's NSS (black-box: PA15 is AF, `CFG2.SSOE`, `SSIOP`), `bit-order = msb`; frontlight not modelled |
| ATECC608A | single wire on PA0 (4.7 k pull-up); its GPIO drives the red/blue LEDs | `atmel.atecc` (608A) on the `se` SWI link, UART4 its host end (from the image's code: 230.4k 7N1 half-duplex, a 24-bit receiver timeout, the wake a `0x00` at 115.2k); configured and locked as a bootloader leaves it (stand-in, below); its own 1 MHz oscillator, the domain of the model's execution times |
| ADP5587 keypad controller | I2C2 (PB10, PB11), INT PB12, reset PE2 (ANDed with NRST); address 0x34 (data sheet, `-R7`) | `adi.adp5587`; every key a switch from one ADP5587 pin to ground (two `keypad.matrix`, 16 + 2 keys) |
| OVM7690 camera | DCMI: D0-D7 PC6 PC7 PE0 PE1 PE4 PD3 PE5 PE6, PIXCLK PA6, HSYNC PA4, VSYNC PB7; SCCB on I2C1 (PB6, PB9); PWDN PE7; XCLK a 24 MHz oscillator on the camera board | `camera.sensor` (`ovm7690`) on I2C1, the MCU file's DCMI |
| MX25V1635F, 16 Mbit SPI NOR | SPI4: NSS PE11, SCK PE12, MISO PE13, MOSI PE14 | `flash.spinor` on SPI4's wired link, selected by PE11 (black-box: a GPIO, `SSM`) |
| microSD | SDMMC1 (D0-D3 PC8-PC11, CK PC12, CMD PD2); card detect PE3, 10 k pull-up | `sd.card` (a 32 MiB card; the slot starts empty, `Wallet::insert_card`); `cd` on PE3, low with a card (the firmware sees a card so wired) `[?]`; SDMMC1's IDMA on rsemu's `sdmmc1bus` (0.0.31) |
| power | push-button load switch (XC6192) with PWR_SHDN on PB2; 2 x AAA; no PMIC or fuel gauge; PWRMON_V on PC4 (ADC12_INP4) = supply x 47.5k/(22k+47.5k) (R6, R34); PWRMON_I on PC5 (ADC12_INP8) = 5 ohm x load current (R28 50 mohm, U14 x100); ADC reference VREF+ = 2.5 V (MCP1501-25, U20) | the ADC levels: VREF+ 2.5 V, PWRMON_V 2050 mV (3.0 V of cells), PWRMON_I 250 mV (50 mA `[?]`); the load switch is not modelled (PWR_SHDN high leaves the core spinning) |
| avalanche noise source | two channels on PC0/PC1 (ADC), enables PD8-PD10 | not modelled (reads as the ADC's default) |
| light sensor, board revision | PC2_C (ADC3_INP0); revision ladder PC3_C (ADC3_INP1) = 1.4 V ("Rev D1/E1", against the 2.5 V VREF+) | the ladder at 1400 mV; the light sensor mid-scale |

No USB (PA9-PA12 open). SWD on PA13/PA14. The debug console is **USART2**
(PA2/PA3, open on the board): the firmware prints its clock tree, its heap
and Python tracebacks there; `Passport::uart_log` keeps it.

Keys, in catalog order, with the ADP5587 pin each closes to ground: `1` C7,
`2` R6, `3` C6, `4` C9, `5` C4, `6` C5, `7` C2, `8` C3, `9` C1, `0` R0, `up`
R7, `down` R4, `left` R5, `right` R3, `back` C8, `select` R2, `fn` C0,
`power` R1 (through D1; the power key also drives the load switch). The
navigation keys' and the bottom-right key's labels are inferred from their
positions `[?]`.

## Firmware and boot

Releases: GitHub `Foundation-Devices/passport2`, assets
`v<version>-founders-passport.bin` (the catalog pattern
`v*-founders-passport.bin`; `v<version>-passport.bin` is the later
"Passport" / Batch 2 board). Each asset has a GitHub digest.

The image: a 2 KiB header (`SSAP` magic, build time and date, version, code
length, signatures), then the code, linked at `0x08020800`
(`src/firmware/passport.rs` has the layout and how it was established).

**Direct boot (lower fidelity).** No bootloader image is published. The image
is programmed at `0x08020000` and the core starts with VTOR at `0x08020800`,
as if a bootloader had verified and started it. Not done: the signature
check and the bootloader's screens.

**What the bootloader leaves behind: a declared stand-in**
(`src/wallet/passport/provision.rs`, minted by the emulator from a fixed
stream: one emulated unit, nothing copied from a device). The firmware
drives the ATECC608A itself (from the image's code: its own `Read`,
`Write`, `Nonce`, `GenDig`, `MAC`, `CheckMac`, `SHA` and `Counter`, the
Coldcard Mk3 bootloader's SE driver and PIN logic moved into the firmware;
never `Lock` or a configuration write), so it needs:

- the **secrets page** at `0x0801FF00` (the end of the bootloader's sector),
  laid out as the firmware reads it (from the image's code): pairing secret
  (32) at `0x00`, the SE's serial number (9) at `0x20`, a one-time-pad key
  (72) at `0x29`, a hash-cache secret (32) at `0x71`;
- the **secure element configured and locked**, with the pairing secret in
  slot 1. Slots as the firmware uses them (from the image's code): 1
  pairing, 2 PIN stretch key, 3 main PIN, 4 attempt key, 5 last good, 6
  attempt limit, 9 seed (encrypted under 3): the Coldcard Mk3's map, so its
  configuration template is the Mk3's as `../coldcard/hw-reference/
  secure-elements.md` tabulates it, laid out per DS40001977 §2.2. Which
  template Foundation's bootloader really writes is not known `[?]`. A
  blank unit's slot 3 is 32 zero bytes, because the firmware hashes an
  empty PIN to zeros and calls the unit blank when a `CheckMac` of those
  matches; slot 6 starts at 32, what the firmware itself writes for counter
  0 (`(counter + 53) & !31`);
- the LCD's **`DISP` high**: the firmware never configures PE15 (it is still
  in its reset mode, analog, with the UI up) and the net has only a 560 pF
  capacitor to ground on it (C21, J2), so the bootloader must leave it an
  output, high. `BOOT_LEFTOVERS` in `src/wallet/passport.rs` does that by
  bus writes before the first instruction.

**Gone with rsemu 0.0.31: the SE's 1 GHz oscillator
([rsemu#225](https://github.com/rsemu/rsemu/issues/225), fixed).** rsemu's
ATECC model takes each command's data-sheet *maximum* execution time
(`Nonce` 29 ms) and, as the part does, ignores the wire while busy. The
firmware asks for the answer with the transmit flag (`0x88`) right after a
command, then again every 0.42 ms, up to 101 times without a wake in
between, so the command ends in the middle of one of those flags. After a
busy spell the part starts its next byte only on a token that follows an
idle line ([rsemu#214](https://github.com/rsemu/rsemu/issues/214), 0.0.30).
Up to 0.0.30 it stamped each token from the UART with its own last
published tick, not the instant the frame was on the wire, so inside one
flag some tokens landed on the same tick and the next two frames later;
the part took that gap for the idle line, started a byte mid-flag, read
every poll as `0x11` and never answered (`pin_setup_attempt() ERROR: 1`).
wltemu ran the part on an oscillator of its own at 1 GHz meanwhile, so
every command ended before the first poll (and answered at once, faster
than a unit). Since 0.0.31 a token carries its edge's instant on the wire,
so the part is back on its own 1 MHz oscillator with the data sheet's
default watchdog and I/O timeout: a PIN check or a seed read takes the
execution times a unit's does. The four scenarios pass on it (below; each
a few seconds of virtual time longer than with the stop-gap).

**Gone with rsemu 0.0.31: SDMMC1's IDMA bus
([rsemu#230](https://github.com/rsemu/rsemu/issues/230)).** `stm32h753`
now gives `sdmmc1` its own bus (`sdmmc1bus`, RM0433 §55.3: the IDMA is a
bus master on the D1 matrix), so the board's edit adding `space = mem` is
gone. Confirmed on 0.0.31 by the microSD scenarios: onboarding's backup
written to a blank card and `sign-psbt.wlt`'s PSBT read and the signed one
written back (2026-12-10).

## Status

v2.4.0 on rsemu 0.0.31 (the Cortex-M7's double-precision FPU,
[rsemu#187](https://github.com/rsemu/rsemu/issues/187), fixed: the
`vadd.f64` that stopped 0.0.28 runs since 0.0.29): the board init prints its clocks on
USART2 (480/480/240/120/120 MHz), MicroPython starts `main.py`, reads its
SPI NOR, probes the keypad controller and prints its banner; the SE
answers (pair unlock by `CheckMac`, `MAC`/`GenDig` checks, encrypted reads
of slots 5 and 6, `Counter`) and the firmware finds a blank unit
(`pin_setup_attempt() ERROR: 3 (BLANK PIN!): result = 1` is its "blank PIN"
notice, not a failure). Its battery check reads the supply monitor; before
the ADC levels above it read mid-scale as a flat battery and the firmware
powered itself off (PWR_SHDN on PB2) 2.4 s in. LVGL then flushes its first
full frame (303 lines through SPI1, `0x80` and the line address in each
line's header) and the UI waits for input.

**The panel draws** since rsemu 0.0.30
([rsemu#213](https://github.com/rsemu/rsemu/issues/213), fixed). The
firmware addresses the panel's lines from 0 (from the image's code and
the line buffer at `0x2403025C`: line *n* goes out with address *n*, 0 to
302); the LS018B7DH02's gate lines are numbered 1 to 303 (LD-29604B Table
6-4-1), and 0.0.30's `sharp.memlcd` skips a line whose address names none
(it costs its data period) instead of ending the frame. The board keeps the
data sheet's numbering (no `first-address = 0`): the firmware's line *n*
lands on row *n* - 1, its line 0 is dropped and the bottom row is never
written, as on glass numbered as the table says. A one-row shift of a
frame whose top and bottom rows are background does not show; whether the
part really is an LS018B7DH02 is still open (below). The first screen,
"Welcome to Passport", is up 1.65 s after power-on.

**Speed: about x0.07 to x0.12 of real time** on the interpreter since rsemu 0.0.30
(the welcome screen in 30 s; the restore scenario, 95 s virtual, in 13 min;
measured 2026-12-10 on a loaded 64-thread host). 0.0.29 ran at about x0.01:
the firmware leaves TIM3 running PWM with its interrupts off, and every
compare match ended a scheduler round; 0.0.30 lets a timer that moves only
its own registers end no round
([rsemu#219](https://github.com/rsemu/rsemu/issues/219), still open for the
SPI NOR on SPI4's wired link, about 12 000 rounds per virtual ms while the
firmware reads it). The JIT (`--engine jit`) was not measured again on
0.0.30.

### Scenarios

`scenarios/passport/` drives v2.4.0 from a blank unit on its keypad, reads
its screens with a font learned from the board's own frames
(`passport-founders.glyphs`, kept out of the repository: `wltemu glyphs
learn`, as docs/automation.md says), and checks what the device derives
with wltemu's btc steps (outscript), never with Foundation's software.

| scenario | what it does | checks | result (rsemu 0.0.32, 2026-12-10) |
|---|---|---|---|
| `setup.inc` | welcome, Manual Setup, Terms of Use, PIN 123456 set twice (stored by the ATECC608A), firmware update declined; `checkpoint passport-seed-menu` | the screens' texts | shared prefix |
| `abandon.inc` | Import Seed -> Save Seed -> 12 Words; each word typed as its phone-keypad digits (abandon 2226366, about 22688) and the first match read before it is picked; the repeat-words warning; the first backup skipped; `checkpoint passport-abandon` | the match list | shared prefix |
| `restore.wlt` | `abandon.inc`, then Settings -> Device -> About and Account Tools -> Explore Addresses -> Segwit -> Receive | master fingerprint 73C5DA0A; the first receive address read as text and from its QR code, both the words' m/84'/0'/0'/0/0 | **PASSED**, 106 s virtual, 11 min from an early prefix state |
| `passphrase.wlt` | `abandon.inc`, More -> Enter Passphrase, `TREZOR` multi-tap in capitals (8, 777, 33, 9999, 666, 777) | the fingerprint the device shows (B4E3F5ED) is the words' with passphrase TREZOR; the passphrase wallet's first address (text and QR) | **PASSED**, 110 s virtual, 2.2 min from `passport-abandon` |
| `onboarding.wlt` | a blank card in, Create New Seed -> 12 Words; the 20-digit Backup Code read off the screen and typed back for its quiz; the backup written to `/sd/backups/<fingerprint>-backup-001.7z`; the 12 words viewed and read | a valid BIP-39 mnemonic; the backup on the card; the About fingerprint and the first address (text and QR) derived from the words read | **PASSED**, 88 s virtual, 5.8 min from `passport-seed-menu` |
| `sign-psbt.wlt` | `abandon.inc`, a card with `unsigned.psbt`, Sign with microSD; the device verifies the change, shows output, change and fee, signs, writes `unsigned-signed-001.psbt` (Base64, as it came) | the amounts and the destination read off the review; the signed PSBT finalized and extracted, its input verified under Bitcoin Core's script rules, the outputs paid | **PASSED**, 106 s virtual, 2.0 min from `passport-abandon` |
| `sign-qr-single.wlt` | `abandon.inc`, Sign with QR Code: `unsigned.psbt` as one `crypto-psbt` UR (757 characters, QR version 18), held close (`camera qr-close`) | as `sign-qr.wlt` | **PASSED**, 109 s virtual, 12 min from power-on (the prefixes made on the way) |
| `sign-qr.wlt` | `abandon.inc`, Sign with QR Code: `unsigned.psbt` as 13 animated `crypto-psbt` UR parts (fragments of at most 30 bytes) in front of the camera; the review read and confirmed as from the card; the signed PSBT read off the screen as the device animates it | the same as `sign-psbt.wlt`, on the PSBT read from the screen | **PASSED**, 114 s virtual, 13 min from power-on (the prefixes made on the way) |

Notes from driving it:

- A page takes a key only once its slide-in is over, so the scenarios
  press with `keytime 100ms 200ms settle 400ms` and settle before reading
  numbers; digits for the word entry, the passphrase and the Backup Code
  are typed without the settle.
- The title bar sits on a dithered background, which the glyph reader
  cannot binarise; text is read in the card (region `14 46 202 210`), its
  black heading bar (`20 52 190 18`) and, on menu pages framed by the
  scroll bar, `40 46 165 210`. A selected menu entry is a rounded bar,
  which the reader does not take for a highlight bar (its corners have no
  ink), so the scenarios wait for an entry that is not selected.
- The font reads capital I as l (identical bitmaps: "PlN").
- On top-level pages (Account, Settings, More) the back key is the power
  key: Settings is left with `right`.
- **Signing over QR** (`sign-qr.wlt`, since 2026-12-10). Sign with QR
  Code scans the PSBT as an animated `crypto-psbt` UR (`qrparts`,
  outscript's encoder; fragments of at most 30 bytes, 13 parts, each held
  up for 400 ms), shows the same review as from the card, and after
  "Sign transaction?" animates the signed PSBT as a UR, which the
  scenario reads off the screen (`capture SIGNED qr parts`).

  Until then every animated code failed: "Fountain decoding error: Part
  declares 13 fragments, this decoder supports at most 0" (the count for
  any fragment size), and parts of more than 54 bytes "The fragment size
  (66 bytes) is too big for the decoder". **The cause: memory the
  firmware never initialises, which the emulator gave as zeros.** Found
  black-box (2026-12-10) by a scratch probe outside the tree (a `b .`
  written by debugger over an instruction, the registers and memory read
  where the core stops), from the image's code:
  - the UR decoder is a static at `0x20006800` in **DTCM**, its fountain
    decoder at `+0x288`. The reset handler copies `.data` (load image at
    `0x081AF560`, the image's last 20 KiB) into AXI SRAM at `0x24000000`
    and zeroes `.bss` up to `0x240332C0`, and nothing else: the image
    holds no load image for the DTCM, and the decoder is never
    constructed at run time, only cleared (`decoder_clear`), which resets
    its counters, part queue and bitmap but leaves four words alone;
  - those words are limits the decoder checks every part against: at
    fountain `+0xBC94` the longest message (a part's fragments times its
    fragment length must fit, and the UR layer allows a part of 54 bytes
    plus it), at `+0xBC98` the most fragments (clamped to 128), at
    `+0xBCA0` the part queue's limit. All read 0 in rsemu, which
    zero-fills RAM; on a unit they hold whatever the SRAM held (SRAM has
    no defined power-on content; RM0433 gives the SRAMs no reset value),
    and the bootloader runs first. With the words given non-zero values by
    the probe, the device took the 19 parts of 20 bytes and went to the
    review.

  So the board now gives the H753's SRAMs (ITCM, DTCM, AXI SRAM, SRAM1-3,
  SRAM4) a power-on pattern instead of zeros: a fixed SplitMix64 stream
  written by debugger before the first instruction, the same every run.
  This is a **STOP-GAP** for
  [rsemu#243](https://github.com/rsemu/rsemu/issues/243) (filed
  2026-12-10: a RAM's power-on content, which belongs in rsemu), not a
  shortcut around the firmware: the firmware reads the words as it does
  on a unit, and what it finds there is as undefined as a unit's. Not
  modelled: the RAMECC flags a read of never-written ECC RAM can raise.
  The other four scenarios pass with the pattern as they did without.

- **A single dense code** (`sign-qr-single.wlt`, since 2026-12-10): the
  whole PSBT as one `crypto-psbt` UR (757 characters, a version 18 code at
  level M, 89 x 89 modules). Held at `camera qr`'s distance it showed
  whole in the viewfinder for 15 s and nothing was decoded. **The cause:
  how the scene reaches the frame, in rsemu's sensor model**
  ([rsemu#245](https://github.com/rsemu/rsemu/issues/245), filed
  2026-12-10). Found black-box with pictures put in front of the lens
  from a save state at "Scanning" (`camera <file.png>`):
  - v2.4.0 sets the OVM7690's scaler to a **576 x 480 input** (from the
    image's code: its sensor init table writes `0xC8:0xC9` = 576,
    `0xCA:0xCB` = 480, `0xCC:0xCD` = 396, `0xCE:0xCF` = 330), so the
    frame is the array's central 576 columns scaled by 0.6875 both ways.
    rsemu's `ovm7690` decodes only the output size and stretches the
    whole 4:3 scene into 396 x 330 (0.62 across, 0.69 down): a wider,
    squeezed field;
  - and it **scales by nearest neighbour**: the code's 4-pixel modules
    (`camera qr` draws them in 640 x 480) land as an irregular mix of 2-
    and 3-pixel columns and rows (2.5 to 2.75 a module), which the device
    does not read, with the window cropped or not;
  - the same code drawn on the frame directly with 2- or 3-pixel modules
    is read in under 3.5 s, and so is a picture box-filtered down to 396 x
    330 first. Averaged by area instead (grey edge pixels, as optics
    would give), it is not read even at 3.4 pixels a module, and
    thresholded back to black and white it is: v2.4.0's decoder wants
    clean edges, at least on a picture this fine.

  So the board crops the scene to the scaler's input window before the
  model sees it (`scaler_window`, a **STOP-GAP** for rsemu#245; centred
  `[?]`, the window registers `0x17`-`0x1A` not decoded), and the scenario
  holds the code as a person holds a dense one, close enough to fill the
  viewfinder: `camera qr-close` draws the code and its quiet zone across
  the field's height, 3.4 pixels a module on the frame. Read at once (the
  review within 4 s), signed, and the signed PSBT read back off the screen
  as an animated UR. At `camera qr`'s distance it is still not read
  (2.75 pixels, nearest neighbour): whether a unit's camera reads it there
  is open (below). The animated `sign-qr.wlt` passes with the crop as
  before (114 s virtual).

Verified by `tests/passport.rs` (synthetic image in CI; a release with
`WLTEMU_PASSPORT_BIN`, which prints the UART log, the entropy counts and
the interrupt state, and takes `WLTEMU_PASSPORT_STATE`, `_SAVE`, `_KEYS`
and `_FRAMES` for bring-up), the provisioning's unit tests, and
`tests/save_state.rs` (section `passport-founders/1`). The SE traffic was
read with a decoder on the wire (a local bring-up patch, not committed).

### rsemu issues filed

1. [rsemu#213](https://github.com/rsemu/rsemu/issues/213) (fixed in 0.0.30) **`sharp.memlcd`: LS018B7DH02 line addresses.** Foundation Passport
   v2.4.0 (a shipping LS018B7DH02 product) writes its 303 lines with
   addresses 0 to 302 in the 9-bit field after the four dummy bits; the
   model accepts 1..=303 (`State::address`) and ends the frame at address
   0, so nothing it sends lands. Check LD-29604B Table 6-4-1 for the
   part's address range; and either way, a line whose address is out of
   range should probably cost its data period and go on to the next
   header (as the glass would clock it), not end the frame.
2. [rsemu#214](https://github.com/rsemu/rsemu/issues/214) (fixed in 0.0.30) **`atmel.atecc` (SWI): a host that polls with the transmit flag while a
   command runs loses byte alignment.** The Passport firmware sends `0x88`
   every 0.42 ms after a command, up to 101 times, with no wake between.
   With the maximum execution times the command ends mid-flag, the part
   assembles the flag's remaining tokens as the start of a byte and stays
   misaligned (every poll after it is a different flag value), so it never
   answers. Either typical execution times (a 608A answers a `Nonce` well
   inside one flag) or a resync rule (what the silicon does when it comes
   out of busy in the middle of a host byte) would fix it; wltemu clocks
   the part at 1 GHz meanwhile.

3. [rsemu#225](https://github.com/rsemu/rsemu/issues/225) (fixed in 0.0.31) **`atmel.atecc` (SWI): tokens from a UART host are stamped with the
   part's last published tick, so the #214 resync fires mid-flag.** The
   tokens of one flag arrive 39, 39, 0, 78 µs apart in the part's ticks;
   after a busy spell the part starts a byte on the fourth token of a
   transmit flag and reads every poll as `0x11`. Syncing the part in
   `SwiSlave::token` before stamping fixes it (checked with a local patch:
   the firmware then reaches its blank-unit path with the part on its own
   1 MHz clock). Fixed in 0.0.31 (a link token carries its edge's
   instant); the 1 GHz stop-gap is gone.

4. [rsemu#243](https://github.com/rsemu/rsemu/issues/243) (open, filed
   2026-12-10) **RAM power-on content: rsemu zero-fills the SRAMs,
   silicon's are indeterminate.** v2.4.0's UR decoder reads limits from a
   DTCM static it never initialises; zero-filled, no animated QR code is
   taken. Asked for a seeded power-on pattern per RAM region; the board
   writes one meanwhile (STOP-GAP, *Signing over QR*). (rsemu master has
   since added a power-on pattern for `ram` objects, not yet released.)
5. [rsemu#245](https://github.com/rsemu/rsemu/issues/245) (open, filed
   2026-12-10) **`ovm7690` ignores the scaler's input size, and scenes are
   scaled by nearest neighbour.** v2.4.0's 576 x 480 -> 396 x 330 scaler
   comes out as the whole 4:3 scene squeezed into the frame, and a dense
   code's modules land unevenly; the board crops the scene to the window
   meanwhile (STOP-GAP, *Signing over QR*).

### Upstream: [rsemu#219](https://github.com/rsemu/rsemu/issues/219)

**Scheduler overhead dominates the STM32H753 board, so `jit-host` cannot
pay.** rsemu 0.0.29, `stm32h753` with the Passport's wiring
(machines/passport-founders.board: `sharp.memlcd` on SPI1 with EXTCOMIN
from TIM1, ADP5587 on I2C2, `atmel.atecc` on a UART single wire clocked
at 1 GHz, SPI NOR). Foundation's v2.4.0 image, 2 s of virtual time from
power-on: 234 s on `engine = "interp"`, 252 s on `engine = "jit-host"`
(aarch64 macOS; identical final state). The core is not the cost: in the
150-400 ms stretch it retires about 21 M instructions per 100 ms of
virtual time (`jit_stats`), which either engine runs in well under a
second, yet the stretch takes about 15 s per 100 ms. A host profile
(`sample`, interpreter) puts about 70 % of the time in
`Scheduler::run_quantum_bounded` (804 of ~3 000 samples at the top of the
stack), `Scheduler::visit_lazy` (426), `Scheduler::turn_line` (345),
`LazySlot::disarm`, `Scheduler::stop_view`, `publish_lazy_positions`,
`LazySlot::sync`, `LazyAdapter::next_event_tick`, `ClockForest::units_at_global`,
with `Exec::execute_one` at 97. So rounds are very short (something on
the board has an event every few core cycles: the SPI's `publish_lines`
and `current_tick`, TIM's `advance_to`, the I2C v2 controller's
`next_event_tick` show up), and the translated engine's per-round cost
(entering `advance`, the block chain cut at every round end) then makes
`jit-host` slower than the interpreter, against `Engine::effective`'s
promise of never being slower. Wanted: longer rounds where no device needs
the core (or a cheaper round), and a JIT entry that costs nothing on a
round of a few instructions.

## Open questions

- The LCD part (LS018B7DH02 fits the pinout, the 5 V supply and the
  firmware's 9-bit addresses) and which board revision shipped as the
  Founder's Edition (the revision ladder the firmware reads is set to
  D1/E1's 1.4 V).
- The SE configuration Foundation's bootloader writes (the Mk3 template is
  assumed), what else it leaves in the secrets page, and the GPIO mode
  that drives the LEDs.
- The load current on PWRMON_I.
- Key labels of the navigation cluster and the bottom-right key.
- Card-detect polarity (low with a card is what the firmware accepts).
- What a unit's DTCM holds where v2.4.0's UR decoder keeps its limits
  (fountain decoder `+0xBC94`, `+0xBC98`, `+0xBCA0`, never written by the
  firmware: *Signing over QR*): power-on noise, or what Foundation's
  bootloader leaves there. The board gives a fixed pattern (rsemu#243).
- Whether a unit reads a single dense code (a whole PSBT as one UR part,
  version 18) held so it fills only 81 % of the viewfinder's height (2.75
  pixels a module): the board does not, with rsemu's nearest-neighbour
  scaling; held to fill it, it does (*Signing over QR*). And where the
  OV7690's scaler window sits in the array (centred is assumed; the
  window registers `0x17`-`0x1A` need the data sheet).
