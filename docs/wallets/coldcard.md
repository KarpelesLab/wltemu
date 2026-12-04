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
The bootloader owns the clock tree (120 MHz on L4S5) and the
firewall-protected callgate the firmware calls into.

### A unit starts factory-fresh, and provisions itself

There are two ways to give the bootloader a unit whose MCU flash and SE1
agree on a pairing secret (coldcard-emu `BOOTLOADER.md` §4.1, and the SE1
analysis on rsemu#27 §5):

- **(A) self-provision**: leave the secrets page erased and SE1 blank
  (unlocked, data zone `FF`). The stock bootloader then does what it does on
  a unit's first factory power-up: it picks the pairing secret from the MCU
  TRNG, writes SE1's config template and locks it, writes the data slots
  (copyright line, pairing secret, two TRNG keys it forgets, zeros, the
  1024 match count), locks slots 0, 2 and 4 and then the data zone, saves the
  SE1 serial and commits the secret and its complement to flash, and draws
  **Replug**.
- **(B) pre-provision**: write a state byte-identical to what (A) leaves.

**wltemu does (A).** It needs no knowledge of the layout beyond what the
bootloader itself does, and every pairing secret is minted by the
emulator's own seeded TRNG, so it is deterministic and belongs to no real
device. When the secrets page turns valid during a run, wltemu leaves
"Replug" up for 300 ms of virtual time and power-cycles the board
(`Coldcard::replug_if_asked`, through `Wallet::power_cycle`): flash and SE1
keep their contents, everything else resets, and the next boot is a
provisioned unit's. The diagnostics line says `replugs=1`. On the Mk3 the
first boot costs about 3 s of virtual time.

(B) is the faster start the web build will want, and is not done yet: it
needs rsemu's `eeprom` and `serial` properties for the ATECC (on rsemu master
after #76, not in 0.0.24) to put SE1 in the exact post-provisioning state,
including `SlotLocked = EA FF`, which the 0.0.24 `lock` property cannot
express. When it lands, a test should compare (B) against (A) byte for
byte.

### Watching SE1

Every Coldcard board routes UART4 to a link called `se1-host`, and SE1
listens on `se1`; `src/wallet/coldcard/se.rs`'s `Se1Tap` joins the two and
decodes the traffic (DS40002249B §8 tokens and flags, the §9 packet layer).
`WLTEMU_SE1=1 wltemu run …` prints every exchange:

```
se1 -> wake (34700 ns low)
se1 -> Nonce (16) p1=00 p2=0000 data[20]=91d3…
se1   <- 35 bytes: 23 30 e3 bc …
se1 -> CheckMac (28) p1=01 p2=0001 data[77]=…
se1   <- status 00 (ok)
```

The diagnostics line carries `se1-commands=`, the last decoded line and the
part's serial.

## Bring-up status

**Mk3** (`machines/coldcard-mk3.board`, `src/wallet/coldcard.rs`), on
rsemu 0.0.24, as of 2026-12-05:

- The board is rsemu's `stm32l496` (STM32L496RG, firewall enforced, rsemu#62)
  plus our wiring: SSD1306 on SPI1 with software CS/DC/RESET, the numpad
  matrix, the MX25L8006E on SPI2, SE1 on UART4's single-wire link (rsemu#75,
  `timing = "brr"`, kernel clock 80 MHz), the microSD slot.
- **On rsemu 0.0.24 the stock bootloader stops at "Replug" because every
  SE1 read fails**, not because of the wake (the 34.7 µs wake is accepted,
  and SE1 sees `Info` and `Read` commands). The host never gets a whole
  answer: the `f7` USART ignores `RQR.RXFRQ`, so the bootloader's flush of
  its own half-duplex echo does nothing, and every response is decoded one
  token late (**rsemu#91**). It retries each read 8 times and gives up. The
  ATECC model in 0.0.24 also misdecodes config-zone addresses and lacks the
  rest of what provisioning needs (rsemu#76).
- **With rsemu master (#76's fixes, `6219ba61`) plus a one-line local fix
  for #91, the whole factory flow runs**, from v3.0.6, v4.1.9 and the CatCard
  combination below alike:
  1. the bootloader self-provisions SE1 (31 config words, config lock, 16
     data slots, three slot locks, data lock, every status `00`), commits
     the pairing secret and draws "Replug";
  2. wltemu replugs; the second boot draws "Verifying" with its progress
     bar, verifies the signature, and passes the pairing check (Nonce,
     CheckMac on slot 1 → `00`);
  3. the genuine-light check (CheckMac on slot 14 against the world digest)
     answers `01`, because slot 14 is still the zeros provisioning wrote:
     the unit has never been blessed. The light stays red, as on a real
     unit at this point, and the bootloader hands over to the firmware.
- **The verify needed rsemu#97**: the world digest hashes ST's system memory
  (`0x1FFF0000`, 28 KiB) and both option-byte areas, which rsemu does not
  map, and the read bus-faults into a lockup at the end of the progress bar.
  `machines/coldcard-mk3.board` maps three fixed-fill `rom` objects there as
  a marked stopgap. The fill only changes the digest, so only the genuine
  light.
- **The firmware's UI does not appear yet: rsemu#114.** v4.1.9 formats its
  internal `/flash` (flash programming, then SysTick and the flash IRQ
  running), then sends its first frame to the SSD1306 with **DMA1 channel 3
  → SPI1** (`CSELR` = SPI1_TX, 1024 bytes from SRAM2). rsemu's `stm32.spi`
  raises no DMA requests and the L4 machine wires none, so nothing is drawn,
  and the firmware idles in its main loop under the bootloader's last screen
  (". . ."). v3.0.6 also never draws; it is the one Mk3 build that senses its
  keypad with the TSC (coldcard-emu `OPEN-ITEMS.md`), which rsemu does not
  model either, so **use v4.1.9 or v4.2.0** as the Mk3 reference image.
- **After #114, expect the next two gates** (coldcard-emu
  `FIRMWARE-STARTUP.md`): with the bag number blank (offset 80 of the secrets
  page) and RDP below 2 the firmware is in *factory mode* and starts its
  self-test rather than the PIN screen; and the PIN prompt waits for the
  keypad interrupts. Neither has been exercised yet.
- Entropy meters (rsemu#73): the first boot reads ~1 MB from the STM32 RNG
  (256,192 draws by the end of the verify); SE1 delivers 64 B (two random
  Nonces on the second boot).
- Speed: about x0.05 of real time (rsemu#87): the factory flow to the
  firmware handover is ~8 s of virtual time, 2-3 minutes of host time.
- `tests/coldcard_mk3.rs` builds and runs the board on a synthetic image in
  CI. With `WLTEMU_MK3_DFU=<release.dfu>` it checks the stock first screen
  and, on an rsemu with #76 and #91, the whole factory flow to the firmware
  handover.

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
  then shows "Replug" again. The SE1 tap shows why: SE1 wakes and gets its
  commands, but every read reaches the host with half its tokens lost
  (`ORE`). The part's tokens are timed at 230 400 Bd and the bootloader's
  `BRR = 521` at 120 MHz is 230 326 Bd; rsemu's USART holds each received
  frame until the end of its stop bit, so the next token always overruns
  (**rsemu#110**; with a local fix the Mk4 provisions SE1). PSRAM setup comes after this step, so it has not run yet. When it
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

**Q** (`machines/coldcard-q1.board`), on rsemu 0.0.24, as of 2026-12-05:

- The board is the Mk4's MCU, SE1, SE2, NFC and PSRAM wiring, plus:
  - the ST7789 (`sitronix.st77xx`, 240×320 glass) on SPI1, with the same
    CS/DC/RESET pins;
  - the 10×6 keyboard matrix: rows PD8–PD12 and PD7, columns PB0, PB1, PB2,
    PB5, PB8, PB9, PB10, PD13–PD15. Keys are named by their base legend, in
    input.md's `kn = row*10 + col` order;
  - straps: REV_D (PC3) low, as on rev D and later; NOT_BATTERY (PE7) high,
    for USB power; PWR_BTN (PB12) released; G_BUSY (PE2) pulled down.
- Keys arrive as `InputEvent::Key`, with the shared codes: the Unicode
  scalar of a printable legend, or `0x110000` + n for the others. Each code
  is one physical key, and the firmware does its own SHIFT/SYMBOL. POWER is
  PWR_BTN, not a matrix key, and is not wired yet.
- **The GPU co-processor is absent.** Its firmware ships inside the Q's main
  firmware and is installed through the STM32C011's ST ROM I²C bootloader,
  which rsemu does not model (rsemu#103).
  With nothing at 0x64/0x65, stock firmware takes its documented "co-MCU
  absent" path (gpu.md): no cursor and no busy bar, and the main MCU keeps
  the LCD.
- **The stock v1.5.3Q factory bootloader runs.** It provisions SE2, writes
  the pairing secret, and stops for the same SE1 reason as the Mk4
  (`secrets=no-se1-serial`, rsemu#76). It draws a clock icon and "SE Setup:
  Wait…", but **the picture is not right yet**:
  - the icon and text appear about four times across the width;
  - anti-aliased pixels come out in false colours.

  The cause is not established; the next suspect is how the RGB565 stream
  reaches the controller.
- The bootloader polls LCD_TEAR (PB11) before it draws: about 2 M GPIOB
  reads in its first 0.7 s. rsemu's st77xx drives no TE pin (rsemu#99), and
  the firmware clocks its keyboard scan from that interrupt, so **the
  keyboard cannot work until #99 lands**.
- The capture is turned to landscape and un-inverted in wltemu
  (`q1_glass`). The panel is mounted landscape and driven with `MADCTL 60h`,
  and the IPS glass needs `INVON`, which the model shows as an inversion.
  This is a workaround until the st77xx can describe its glass (#99, last
  paragraph).
- Not modelled: the QR scanner (USART2 is a bare port), the battery
  (VIN_SENSE ADC, TURN_OFF), the second SD slot (SD_MUX), the backlight and
  the activity LEDs.
- `tests/coldcard_q1.rs` builds and runs the board on a synthetic image in
  CI. With `WLTEMU_Q1_FACTORY_DFU` it also runs the stock bootloader and
  checks that it draws and writes the secrets page.

## Host I/O: microSD, USB, ckcc

What the acceptance scenarios (onboarding, restore, passphrase, signing a
PSBT from a card; `scenarios/coldcard-mk3/`) need from the outside world,
on every Coldcard board (`src/wallet/coldcard.rs`):

- **microSD.** The board's `sd.card` socket holds a 32 MiB SDSC card that
  `Wallet::insert_card` / `card` / `eject_card` load and read back as whole
  images (rsemu's removable-media door, `dev::medium`). The socket is built
  holding a blank card, which wltemu takes out before the first
  instruction, so a unit starts empty. The card-detect pin follows the
  socket: SD_SW (PA9, Mk3) and SD_DETECT (PC13, Mk4/Mk5) read high with a
  card, through a `wire.not`; SD_DETECT (PD3, Q) reads low (hw-reference
  storage.md). A card stays in across a replug. `wltemu::fat` puts files on
  an image and takes them off; the scenario steps are `card insert|eject|
  put|get|expect|save` and the CLI's `wltemu run --card` (docs/automation.md,
  "Cards"). Not modelled: the activity LED (SD_ACTIVE, PC7), the Q's slot B.
- **USB.** The MCU file's OTG FS core (`usb.dwc2` on bus `usb`) has
  wltemu's USB host at the other end of the cable, the one the Trezor boards
  use (`src/wallet/usb.rs`), preferring the endpoints of the HID interface.
  It enumerates as a PC does (the 2 ms SetAddress recovery, the
  configuration descriptor's 9-byte head before the whole set, a 5 s
  transfer timeout and two retries with a port reset), then moves 64-byte
  reports (`Wallet::usb_send` / `usb_take`; `usb_ready` once configured).
- **ckcc.** `wltemu run ... --bridge ckcc[:<path>]` binds the Unix datagram
  socket Coinkite's simulator would, so stock `ckcc -x` reaches the emulated
  device unmodified (src/bridge/ckcc.rs; docs/automation.md, "Bridges").
  Give ckcc time: `CKCC_DEFAULT_TIMEOUT=600000`.

### Checked against CatCard Mk3

CatCard v7.0.0-beta1 (`catcard-mk3-7.0.0-beta1.dfu`, from the GitHub
release), on the v3.0.6 bootloader, on rsemu master plus the local #91 fix,
2026-12-05. Driven with `wltemu run --card blank --bridge ckcc` and keys on
stdin: PIN 12-34 chosen and logged in (about 135 s of virtual time from
reset, ~15 min of host time), then Settings → Debug:

- **The card works both ways.** Debug → microSD with the blank card in:
  `slot: card detected`, `32 MiB rca 0001`, `SDSC 1 bit`, `block 0 ok (55
  aa)` (the MBR wltemu's formatter wrote), `block 1 rewrite ok`. After
  `card eject`: `slot: empty`, `init: no card`. After `card put hello.txt`
  (card out, file on, card in), Debug → Save log to SD answered "Log saved
  /CATCARD.LOG", and `card ls` on the host listed `hello.txt` (16 bytes) and
  `CATCARD.LOG` (565 bytes); `card get CATCARD.LOG` read it back (it starts
  `boot: loader left NVIC ...`, and logs `usb: started`).
- **USB does not enumerate yet, so ckcc cannot reach CatCard.** CatCard
  attaches the OTG core at 36.4 s ("usb: started" in its log). The host
  reads the device descriptor at address 0 and sets address 1; at address 1
  the configuration descriptor's first 9 bytes come back, but the read of
  the whole set (its wTotalLength) is NAKed from its first packet until the
  host's 5 s timeout, on every try (three, with port resets; CatCard's own
  self-heal re-initialises the core once, at 44.4 s, at its PIN prompt).
  Short EP0 replies work and the long one does not: CatCard sends replies
  over 127 bytes (its configuration with the CCID reader beside the HID
  interface) through a second, held path, one packet per transfer, each
  started on the previous one's XFRC. Whether that path or rsemu's `dwc2`
  (variant `l4`, on master with local changes) is at fault is not
  established; the next step is an rsemu trace of DIEPTSIZ0/DIEPCTL0 and
  the TX FIFO writes during that request. Until it enumerates the bridge
  drops ckcc's reports (`dropped` in its log line). CatCard's default USB
  mode is its own protocol (`39F2:0401`); the stock protocol for `ckcc`
  needs Settings → Hardware → USB mode → ckcc (CatCard docs/USB.md).
- **What runs now** without stock firmware drawing: everything above about
  the card, the `card` scenario steps, and the ckcc bridge's framing and
  socket (unit tests). The four stock scenarios wait for rsemu#114.

## rsemu work

- STM32L496 and STM32L4S5 machines (RM0351 / RM0432).
- Place `st.firewall` on the L4 boards (the callgate depends on it).
- DS28C36B device: in 0.0.24 (`dev-ds28c36`, built to the #28 spec).
- ATECC608: the stock bootloader's needs (rsemu#76) are fixed on rsemu master,
  not released; wltemu needs a release after 0.0.24.
- USART host end of SE1: `RQR.RXFRQ` on the `f7` variant (rsemu#91, Mk3), and
  a received frame landing at mid stop bit (rsemu#110, Mk4/Mk5/Q).
- STM32L4 system memory and option-byte areas (rsemu#97; stopgap in the Mk3
  board).
- SPI DMA requests (rsemu#114): the Mk3 firmware draws through DMA.
- ST25DV is present; check the -64K variant's memory size.
- PSRAM: `02h` in QPI mode is a quad write (rsemu#95).
- ST7789: drive TE from a frame clock; describe the glass (rsemu#99).
- STM32C011: the ST ROM I²C bootloader, for the Q GPU firmware install (rsemu#103).
- USB OTG FS (`dwc2`, `l4`): CatCard Mk3's long EP0 reply is NAKed (Host I/O above); not filed until the cause is traced to the model or the firmware.

## CatCard

`../coldcard/catcard` builds `out/catcard-{mk3,mk4-mk5,q1}.dfu`; `wltemu inspect`
reads them (one element at the app base, no bootloader element). It is the
bring-up firmware (PLAN §2.1).

**CatCard Mk3 on the stock Mk3 bootloader** (2026-12-05). A CatCard `.dfu`
carries no bootloader, so it runs on the bootloader element (`0x08000000`,
`0x7800` bytes) of a stock Mk3 release: `wallet::open_with(model, catcard,
Some(stock_release))` takes from the second file only the elements that
cover none of the image's bytes. In the CLI:

```sh
WLTEMU_BOOTLOADER=coldcard-mk3-4.1.9.dfu wltemu run coldcard-mk3 catcard-mk3.dfu 40000
```

Neither half is modified. (A DfuSe file holding both elements, CatCard's
application and the stock bootloader, opens with plain `open` too.)

With `out/catcard-mk3.dfu` and the v3.0.6 bootloader, on rsemu master plus
the local #91 fix:

- the bootloader self-provisions SE1 exactly as for stock firmware, wltemu
  replugs it, and the second boot verifies CatCard's header and signature:
  **the stock bootloader accepts the CatCard image**;
- the pairing check passes, the genuine-light check fails (slot 14 unblessed),
  and the bootloader shows its red-light warning screen ("Danger! Caution!",
  with the progress bar) before handing over;
- **CatCard then draws its own UI**: its PIN-prefix entry screen ("PIN
  prefix", with the key hints), about 30 s of virtual time after reset.
  CatCard draws by polling SPI1, so rsemu#114 does not stop it.
- **It is drivable with the keypad**: a `wltemu script` that runs 40 s and
  presses 1, 2, 3, 4 sees the prompt turn into `****` with "✓accept ✗delete"
  (41.8 s of virtual time, ~280 s of host time). The
  screen says "0 of 13 tries left" on this fresh unit, where the stock
  firmware's accounting would give 1024 (rsemu#27's comment §3.3); whether
  that is CatCard's reading or the model's answer to gate 18 is not
  established yet.

On rsemu 0.0.24 it stops at "Replug" like stock firmware (rsemu#91, #76).

## Open questions

- Mk3 SPI NOR part and size (marked `[?]` in the catalog). The Mk4 PSRAM is the ESP-PSRAM64H (hw-reference storage.md).
- The Q's two microSD slots share SDMMC1 through SD_MUX (PC13); the board models slot A only.
