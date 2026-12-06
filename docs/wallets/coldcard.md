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
first boot costs about 5.7 s of virtual time on rsemu 0.0.27 (3.1 s when first
measured, on an earlier rsemu): "Replug" is drawn at 5.67 s and checked by
`scenarios/coldcard-mk3-boot.wlt` (text and frame hash).

(B) is the faster start the web build will want, and is not done yet.
rsemu 0.0.25 has what it needs, the ATECC's `eeprom` and `serial`
properties (#76), which can put SE1 in the exact post-provisioning state,
including `SlotLocked = EA FF`. When (B) lands, a test should compare it
against (A) byte for byte.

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
rsemu 0.0.25, as of 2026-12-05:

- The board is rsemu's `stm32l496` (STM32L496RG, firewall enforced, rsemu#62)
  plus our wiring: SSD1306 on SPI1 with software CS/DC/RESET, the numpad
  matrix, the MX25L8006E on SPI2, SE1 on UART4's single-wire link (rsemu#75,
  `timing = "brr"`, kernel clock 80 MHz), the microSD slot. System memory
  and both option-byte areas are the MCU file's own (rsemu#97).
- **The whole factory flow runs on a released rsemu**, from v4.1.9 and
  v4.2.0 alike (v3.0.6 and the CatCard combination below ran it on rsemu
  master before 0.0.25, with #76 and a local #91 fix, both now released):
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
- The world digest hashes ST's system memory (`0x1FFF0000`, 28 KiB) and
  both option-byte areas. rsemu maps the system memory as a fixed `FF`
  fill (no ST ROM), so the digest, and so only the genuine light, differs
  from a real unit's.
- **The stock firmware draws its UI** (rsemu#114: SPI DMA requests).
  v4.2.0 sends its frames to the SSD1306 with **DMA1 channel 3 → SPI1**.
  20 s of virtual time after reset it shows "Coldcard Wallet" with its
  version and build date. v3.0.6 is the one Mk3 build that senses its keypad
  with the TSC (coldcard-emu `OPEN-ITEMS.md`), which rsemu does not model,
  so **use v4.1.9 or v4.2.0** as the Mk3 reference image.
- **From the factory to a wallet, on stock 4.2.0** (2026-12-06; rsemu
  0.0.27 plus local fixes for rsemu#160 and #165, see below). The four
  scenarios in `scenarios/coldcard-mk3/` run end to end; their README has
  what each proves and how it is checked:
  1. **Factory mode.** With the bag number blank and RDP below 2 (coldcard-emu
     `FIRMWARE-STARTUP.md` §2) the firmware starts its self-test, about 10 s
     after reset. It passes as on the bench: All on / All off (the first OK on
     "All on?" is not taken), the microSD card out, in (tested) and out again,
     the twelve keys in the order it asks for them, the genuine-light
     questions (SE1's GPIO is not modelled, so those answers are the
     operator's word), then "Serial Flash", then PASS and the Factory Menu.
  2. **Leaving the factory: bagged over USB, as the jig does it.** One `bagi`
     report (hw-reference `usb-ckcc-protocol.md` §3.1: flag `0x80 | len`,
     `bagi`, the number) on the HID interface wltemu's USB host enumerated;
     the firmware answers `asci` and the number, the bootloader writes the
     bag number into the secrets page and programs **RDP level 2**
     (`FLASH_OPTR` `0x…F8AA` → `0x…F8CC`), and the unit shows the number and
     waits to be unplugged. The scenario's `power cycle` is the unplug. No
     state is written by wltemu: the shipped state is what the bootloader
     made. (`Ship W/O Bag` on the Factory Menu also works, via "Are you SURE",
     "No Bag. DONE" and the same unplug, and then shows "NOT BAGGED"; that is
     the dev-unit path, so the scenarios bag.)
  3. **A shipped unit**: terms, the bag number story, Choose PIN, the warning
     (read to the end, then 6), PIN prefix, the two anti-phishing words (from
     SE1, so the emulator's own), the rest, all again, "Saving..." (about 10 s
     of SE1 work) and the Empty Wallet menu, about 82 s of virtual time after
     reset.
  4. **New Wallet**: "Generating..." and 24 words a valid BIP-39 mnemonic,
     the quiz on all 24, "Applying..." and the main menu. **Import Existing**
     of "abandon … about" through the Seed Word Nest Menu shows fingerprint
     73C5DA0A under View Identity. The passphrase editor takes "TREZOR".
     **Ready To Sign** finds the PSBT on the card, shows amount, destination,
     fee and change, and writes `<name>-signed.psbt` and `<name>-final.txn`.
- **What it took, in rsemu** (filed; the STOP-GAP is in wltemu):
  - **rsemu#160**, `stm32.sdio`: a polled card-to-host transfer latches
    `DBCKEND`/`DATAEND` inside the write that starts it, before the guest has
    read the FIFO. The L4 HAL's SCR read (`ACMD51`) then leaves its loop with
    nothing read, sees no 4-bit support, and the card never mounts: the
    self-test sits at "MicroSD Card: Testing". Fixed locally by latching the
    two flags when the FIFO empties (a probe, not the fix the issue asks
    for: pacing by `SDMMC_CK`).
  - **rsemu#165**, `st.firewall`: once the unit has left the factory
    (bagged, and also shipped without a bag: `SYSCFG_CFGR1.FWDIS` reads 0 on
    both paths, where coldcard-emu `PERIPHERALS.md` §4 says only a bag
    number enables it) the bootloader enables the firewall (CSSA `0x300`, CSL `0x7500`, NVDSSA
    `0x7800`, NVDSL `0x800`), and its call gate runs a routine from its own
    SRAM2 area (`0x1000_6000`). rsemu judged that fetch as leaving the
    protected code with `FPA` clear and reset the machine: a
    Verifying → splash → Verifying loop after the terms. RM0351 §4.3.1 and
    Figure 7 put the firewall in front of the flash and SRAM1 only. Fixed
    locally by judging only fetches in those two.
  - **rsemu#162**, `st.exti` (`l4`): a reset clears EXTI's memory of each
    line's level while SYSCFG keeps it, so after wltemu's replug the first
    press on each keypad column raised no interrupt (the release did, and
    scanned nothing). **STOP-GAP** in `Coldcard::power_cycle`
    (`resync_exti`): `SYSCFG_EXTICRx` pointed away and back before the first
    instruction, so SYSCFG drives every line again while no edge is armed.
- **Seen, not explained**: some screens take one OK and ignore it when it
  comes before they are ready (the bag-number story, Choose PIN, the
  anti-phishing words, which appear a moment after their title). The
  scenarios press again after 2.5 s, as a person would. Whether a real unit
  drops the same presses is not established.
- **v4.1.9** has not been run past the factory flow on these fixes; v3.0.6
  needs the TSC (above).
- Entropy meters (rsemu#73): the first boot reads ~1 MB from the STM32 RNG
  (256,192 draws by the end of the verify); SE1 delivers 64 B (two random
  Nonces on the second boot).
- Speed: on rsemu 0.0.27 a scenario's 2-3 minutes of virtual time take
  about as long on the host (rsemu#124/#125 made the SPI and the RNG
  cheap).
- `tests/coldcard_mk3.rs` builds and runs the board on a synthetic image in
  CI. With `WLTEMU_MK3_DFU=<release.dfu>` it checks the stock first screen
  and the whole factory flow to the firmware handover.

**Mk4 and Mk5** (`machines/coldcard-mk4.board`, `src/wallet/coldcard.rs`), on
rsemu 0.0.27, as of 2026-12-06:

- One board for both. It is rsemu's `stm32l4s5` (STM32L4S5VI, rsemu#63) plus our
  wiring:
  - the SSD1306 on SPI1 (CS PA4, D/C PA8, RESET PA6);
  - the numpad on its Mk4 pins (rows PD8–PD11, columns PB0–PB2);
  - SE1, an ATECC608B, on UART4's single-wire link (`kernel-hz` 120 MHz,
    PCLK1 as the bootloader sets it);
  - SE2, a DS28C36B (`maxim.ds28c36`), blank, on I2C2 (wired link);
  - the ST25DV64KC (`series = "kc"`) on PB6/PB7, which the firmware
    bit-bangs as I2C1;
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
- **The factory flow runs to the second boot on the released rsemu.** The
  stock v5.4.5 (`mk4`) and v5.6.3 (`mk`) factory bootloaders, on both
  boards:
  1. bring up the 120 MHz clock tree, read the MCU RNG, find the secrets page
     blank, and self-provision: SE2 (ROM options, a generated key), then SE1
     (config, config lock, the data slots, `Lock` on slots 0, 2 and 4, the
     data lock: every status `00` since rsemu#126 in 0.0.27). The `GenDig`
     on slot 3 that stopped it before 0.0.27 now passes;
  2. commit the pairing secret and its complement to `0x0801c000`
     (`secrets=ok`) and draw **"Replug"**, about 4 s of virtual time after
     reset. wltemu replugs as on the Mk3 (`replugs=1`);
  3. the second boot draws "Verifying", sets the genuine light red
     (`Info` mode 3), and starts the PSRAM, and **stops there** on 0.0.27:
     the bootloader's HAL configures the `9Fh` read-ID with `FMODE` at
     indirect *write*, and rsemu's OCTOSPI opens a write transaction on that
     `AR` write, so the read that follows never starts (**rsemu#154**,
     RM0432 §19.4.8: a write with a data phase starts on `DR`).
- **Past rsemu#154 (checked with that fix and rsemu#163's applied to a local
  copy of 0.0.27):** PSRAM comes up, the bootloader verifies the firmware
  (progress bar), passes the pairing check, gets `01` from the genuine-light
  check (slot 14 unblessed, as on the Mk3) and hands over. **The stock
  firmware draws "COLDCARD Wallet", its version and build date, then the
  factory self-test, "Selftest / All on?"** (all pixels lit), about 8 s of
  virtual time after reset. This is factory mode (blank bag number, RDP 0;
  coldcard-emu `FIRMWARE-STARTUP.md` §2), the expected screen for a unit
  that has not been through the factory. v5.6.3 on the Mk5 board does the
  same, at the Mk5's lower contrast. Driven with the numpad (`ok` twice) the
  self-test passes "All on?", "All off?" and the PSRAM test (about 65 s of
  virtual time), sets up the NFC tag, and stops on the NFC step's "tap a
  phone" animation, about 85 s after reset (NFC_ED below).
- **On rsemu master (2026-12-06; #154, #158, #163, #164 fixed there), the
  stock v5.6.3 factory image runs the four scenarios' common part**, on the
  Mk4 board and, to the Empty Wallet menu, on the Mk5 board
  (`scenarios/coldcard-mk4/`, README there):
  1. the self-test passes the display, the PSRAM (about 5 s with #163 and
     #164), **the NFC step** (`nfc tap`: a phone's NDEF read finds "NFC is
     working: e0:02:51:..." on the tag), the twelve keys, the light questions
     and USB light, and **fails the microSD step** ("Test failed:
     files.py:292"): the card is initialised twice (`CMD0` to `CMD7`, then
     `ACMD13` and `ACMD51` with their data), but `ACMD6` never follows, so
     the HAL read an SCR with no 4-bit support. The L4+ SDMMC model latches
     `DATAEND` before the HAL's polled loop reads the FIFO (**rsemu#177**,
     the `stm32.sdmmc` twin of #160);
  2. the Factory Menu: a unit that failed cannot be bagged over USB (the
     `bagi` answer is "err_Assertion usb.py:1059"), so it takes **Ship W/O
     Bag**, which locks the part (RDP 2, firewall) with a blank bag number;
     the replug brings the terms, "NOT BAGGED", the PIN (12-3456, the
     anti-phishing words from SE1) and the Empty Wallet menu;
  3. **New Seed Words -> 12 Words** asks for user entropy before it shows a
     seed (hw-reference firmware-features.md §2); 50 dice rolls typed on the
     keypad give it. The 12 words are read off the OLED, are a valid BIP-39
     mnemonic, and the whole quiz is answered from them;
  4. **saving the seed resets the unit**: the bootloader's call gate reads
     the L4+ AES coprocessor at `0x50060000`, which rsemu's `stm32l4s5` does
     not place, and the HardFault vector is then a fetch out of the open
     firewall (**rsemu#179**). The unit comes back on its PIN prompt with no
     seed, so restore, passphrase and signing stop at the same place.
- Two more rsemu gaps on that path, both worked around in wltemu with
  STOP-GAPs that name **rsemu#158**: the bootloader hashes 0x28 bytes of
  option bytes at `0x1FFF7800`/`0x1FFFF800` into its world digest (RM0432's
  memory map puts them there; the MCU file maps them only at `0x1FF00000`),
  which the boards alias with a `map`; and the firmware reads the 16-bit
  `FLASHSIZE_BASE` with a 32-bit load that runs past the MCU file's
  signature block, which an edit of the MCU file in `coldcard.rs` widens.
- **SysTick runs 8x fast in the firmware (rsemu#163).** Both the Mk4 and
  the Q firmware run SysTick off the STM32's HCLK/8 reference (`CLKSOURCE =
  0`, `SYST_RVR = 14999`, 1 kHz on silicon); rsemu counts the core clock for
  it. Every firmware timeout is then an eighth of what it should be. The
  first casualty is SE1: called from the firmware, the bootloader's driver
  gives up on `Nonce` after eight polls about 1.4 ms apart (8 ms on
  silicon) and the unit stops on `-/-` (`fatal_mitm`). With rsemu#163 fixed
  locally the SE1 traffic passes (`Nonce`, `CheckMac`, `GenDig`, `MAC`,
  `Counter`). There is no board-side workaround.
- `wltemu run` prints `secrets=blank|pending|no-se1-serial|ok|zero|corrupt`
  in its diagnostics. These are the bootloader's own acceptance rules
  (platform.md), read black-box from the flash array.
- Entropy meters in `Model::entropy_sources` order: `rng`, `se1`, `se2`.
- NFC_ED (PC4; PD6 on the Q) is the ST25DV's open-drain GPO, pulled up.
  `Wallet::nfc_tap` (scenario step `nfc tap`) is a phone on rsemu's RF
  reader door (`st25dv-rf`): field, Inventory, Read Multiple Blocks over the
  first 256 bytes of user memory, field off, at one virtual instant. The
  firmware enables only `RF_ACTIVITY` and `RF_WRITE` on GPO, and rsemu's
  tag gives `RF_ACTIVITY` no width on the pin (a door command takes no
  time), so the read alone raises no NFC_ED edge (**rsemu#176**). STOP-GAP:
  the tap then writes block 0 back with the bytes it read, which changes
  nothing in the tag and pulses GPO through `RF_WRITE`.
- Not modelled: V12EN (PC1; the SSD1306 model has no supply pin), the SD
  activity LEDs (PC6, PC7), and the genuine light (SE1's GPIO: the part
  drives its `gpio` port, but rsemu has no LED class to hang on it and
  wltemu does not read it out; on these unblessed units it stays red).
- `tests/coldcard_mk4.rs` builds and runs both boards on a synthetic factory
  image in CI, checks that a plain release is refused, and checks a power
  cycle. With `WLTEMU_MK4_FACTORY_DFU=<factory.dfu>` it also runs the stock
  factory flow on both boards to the replug and the second boot's screen
  (`secrets=ok`, `replugs=1`).

**Q** (`machines/coldcard-q1.board`), on rsemu 0.0.27, as of 2026-12-06:

- The board is the Mk4's MCU, SE1, SE2, NFC and PSRAM wiring, plus:
  - the ST7789 (`sitronix.st77xx`, 240×320 glass) on SPI1, with the same
    CS/DC/RESET pins;
  - the 10×6 keyboard matrix: rows PD8–PD12 and PD7, columns PB0, PB1, PB2,
    PB5, PB8, PB9, PB10, PD13–PD15. Keys are named by their base legend, in
    input.md's `kn = row*10 + col` order;
  - straps: REV_D (PC3) low, as on rev D and later; PWR_BTN (PB12)
    released; G_BUSY (PE2) pulled down;
  - the power path: NOT_BATTERY (PE7) pulled up (external power) and a
    switch to ground that pulls it low while external power is off
    (`Wallet::external_power`, the `power usb off|on` step, the server's
    `externalPower`, wasm's `wltemu_external_power`); plugged in at
    power-on. The circuit behind the pin is not in the clean-room material
    [?]; this is what the MCU sees of it;
  - the battery: a fixed 3.3 V [?] on VIN_SENSE (PA1, ADC1_IN6, behind
    power.md's /2 divider, so 1650 mV at the pin), VDDA 3.3 V, as an edit
    of rsemu's `st.adc` (`adc1-mv`, `vdda-mv`; `Q1_EDITS`). No charge or
    discharge.
- Keys arrive as `InputEvent::Key`, with the shared codes: the Unicode
  scalar of a printable legend, or `0x110000` + n for the others. Each code
  is one physical key, and the firmware does its own SHIFT/SYMBOL. POWER is
  PWR_BTN, not a matrix key, and is not wired yet.
- **The GPU co-processor is absent.** Its firmware ships inside the Q's main
  firmware and is installed through the STM32C011's ST ROM I²C bootloader.
  With nothing at 0x64/0x65, stock firmware takes its documented "co-MCU
  absent" path (gpu.md): no cursor and no busy bar, and the main MCU keeps
  the LCD. Wiring it is evaluated below ("The Q's GPU").
- **The stock v1.5.3Q factory bootloader runs the factory flow** as the
  Mk4's does: it provisions SE2 and SE1, commits the pairing secret, and
  powers itself off where the Mk4 asks for a replug (BOOT-SEQUENCE.md §3);
  wltemu's replug stands for the press of POWER that follows. The second
  boot draws the clock icon and "Verifying..." and stops at the PSRAM
  (rsemu#154), as the Mk4 does.
- **The picture is right on 0.0.27.** The icon repeated four times across
  and the false colours seen on 0.0.24 are gone: the "Verifying..." screen
  is the stock amber (`FD60h`, which the model's `EPF = 11` expands to
  `FF AE 04`) on black, one copy, in place. The fix came with rsemu's
  SPI and ST7789 work since 0.0.24; wltemu changed nothing for it.
  `tests/coldcard_q1.rs` now checks that every pixel is in the amber hue.
- **Past rsemu#154 and #163 (local copy):** the bootloader verifies and hands
  over, and the firmware clears the screen, draws its status bar (the grey
  divider and the USB-power plug icon at the right) and starts on the text
  lines, **one 306×22 line every ~3 s of virtual time**. It is not stuck:
  its SPI1 TX DMA goes through DMAMUX, and rsemu serves such a request one
  4-byte FIFO fill per scheduler turn, about 4.5 KB per virtual second
  against 7.5 MB/s on silicon (**rsemu#164**). A whole screen takes ~35 s.
  The Mk4/Mk5 OLED (1 KiB a frame) suffers the same, less visibly: frames
  captured mid-transfer show half-drawn.
- The bootloader polls LCD_TEAR (PB11) before it draws, and the firmware
  clocks its keyboard scan from that interrupt. Since 0.0.25 the ST7789
  drives it from its own scan (rsemu#99; `te = true` on a 10 MHz clock in
  the board).
- The capture is turned to landscape and un-inverted in wltemu
  (`q1_glass`). The panel is mounted landscape and driven with `MADCTL 60h`,
  and the IPS glass needs `INVON`, which the model shows as an inversion.
  rsemu master has `glass = "normally-black"` on the st77xx (rsemu#151),
  which replaces `q1_glass` once it is released (0.0.28).
- **On rsemu master (2026-12-06; #154, #163, #164 fixed there)** the Q's
  screens draw whole within a second, and the stock v1.5.3Q factory image
  goes from the replug to its factory self-test in about 10 s of virtual
  time. The self-test opens on **"Battery Test: Connect 3.3v reference
  cells. Remove USB plug."** and waits.
- **The battery test, read black-box** (2026-12-06, rsemu master with
  #154/#163/#164; the image's own behaviour, no source read): the test
  arms EXTI7 on PE7 (both edges, `SYSCFG_EXTICR2` port E) and waits for
  NOT_BATTERY to go low; `power usb off` does that. It then converts ADC1
  **channel 6** (`SQR1.SQ1` = 6, `SMPR1` gains channel 6's sample time),
  i.e. VIN_SENSE on PA1, as power.md says; before the test only channel 1
  had been set up. The status bar's icon follows the level (red, empty, at
  0 V; the low bucket at 3.3 V). At 0 V the test keeps waiting; at 4.5 V
  (a fresh 3xAAA pack) it shows **"VIN Sense reads: 4.5 volts"** and keeps
  waiting; at 3.2 V and 3.3 V it accepts the reading and moves on. So the
  Q gets past its battery test with the cells at 3.3 V (the board's
  default) and external power pulled.
- **"Test failed: missing" was the QR scanner**, and with the scanner
  modelled (below) the self-test goes on: "All pixels are RED?", GREEN?,
  BLUE?, each confirmed with ENTER. The step after the colours fails,
  **"Test failed: selftest.py:60"**, and "GPU Test okay?" is drawn over it:
  the GPU co-processor, which is absent ("The Q's GPU" below; what rsemu
  needs for it, two machines on one board, is rsemu#184). So the unit
  cannot bag ("Bag Me Now" says "Cannot Bag / Not tested yet"); it leaves
  the factory with "Ship W/O Bag" and a power cycle, and then runs the
  normal firmware: the terms, "NOT BAGGED", Choose PIN (the Q enters both
  halves on one screen, its anti-phishing words under them), and the Empty
  Wallet menu.
- **The QR scanner** (hw-reference qr.md; `src/wallet/coldcard/qr.rs`,
  class `wltemu.coldcard-q-scanner`). The module is an external
  decoded-barcode engine on the FFC J6 whose part number no clean-room
  source names (qr.md §10), and its protocol is not the GM65's: ASCII
  `S_CMD_*` / `T_OUT_*` / `SRDF*` tokens, either bare (answered `90 00`) or
  in a `5A fid len body BCC A5` frame (answered with the framed `OKAY`),
  where the GM65 takes `7E 00` zone writes. So rsemu's `grow.gm65` does not
  fit, and the Q has a **protocol-level wltemu model**, named so in the
  catalog. It sits on end b of a `qr` UART link; USART2 is end a (an edit in
  `Q1_EDITS`, `timing = "brr"` on PCLK1, so characters take their frame
  time). It reads USART2's `BRR`/`OVER8`/`PRESC` each time a byte crosses
  and drops bytes while the two rates differ by more than 3 %, as framing
  errors would; QR_RESET (PE0) holds it in reset, and a reset or power-up
  boots it at 9600 [?]. Asleep it answers only wake and sleep. While
  scanning it hands over each code `Wallet::show_code` holds up (the `qr`
  step), with CR LF once `S_CMD_059A` asked for it. Not modelled: the
  module's boot time, its auto-sleep, the 50 ms same-code re-read (one
  `show_code` is one read), the decode LED, the beeper, QR_TRIG, its USB.
- **What the firmware sends, observed** (v1.5.3Q factory image, rsemu
  master, `WLTEMU_QR=1`, 2026-12-06; read off the wire, no source read):
  qr.md's sequence to the token. On the first boot the module is at 9600,
  so the framed `T_OUT_CVER` at 57600 is lost (`qr-garbled=16`, one frame),
  the one at 9600 answered, then `S_CMD_FFFF`, `S_CMD_H3BR57600`, the
  thirteen settings of qr.md §5 ending in `S_CMD_0000`, and `SRDF0050`
  twice. With the module left at 57600 across the power cycle (a first
  version of the model), the probe's 57600 frame was answered and `H3BR`
  was skipped, as qr.md §5 says it is. A scan (the QR key on the Empty
  Wallet menu: "Scan XPRV/Words/Codex32, or CANCEL") is bare `SRDF0051`,
  framed `SRDF0051`, bare `S_CMD_020E`; after the code, framed `S_CMD_020D`,
  framed `S_CMD_03L0`, bare `SRDF0050` twice: qr.md §6-§7 exactly.
- **A scan reaches the firmware.** `qr abandon abandon ... about` (the 12
  words as text) at that prompt is taken: "Applying...", and the status
  bar shows **73C5DA0A**, the fingerprint of that seed. Saving it then
  does not finish ("Applying..." stays, more than 20 s): the same seed
  save that resets the Mk4 on master (the L4+ AES, rsemu#179) [?].
- Not modelled: PWR_BTN and TURN_OFF, a battery that charges or drains,
  the second SD slot (SD_MUX), the backlight and the activity LEDs.
- `tests/coldcard_q1.rs` builds and runs the board on a synthetic image in
  CI. With `WLTEMU_Q1_FACTORY_DFU` it also runs the stock factory flow to
  the replug and checks the second boot's screen and its colours.

**The Q's GPU** (STM32C011, gpu.md), evaluated 2026-12-06. rsemu 0.0.27 has
the chip as a template (`stm32c011-chip.machine`, a board instantiates it)
and its ST ROM I²C bootloader as a behavioural model (`st.sysboot`, AN4221
at 0x64 on I2C1's *named* bus, rsemu#103). Wiring it onto the Q needs two
things the parts do not offer yet, so it is not done:

1. **The bus.** The main MCU reaches 0x64/0x65 by bit-banging PB6/PB7 (the
   same open-drain pair as the ST25DV), which in rsemu is the *wired* I²C
   link (`bus::i2c::wires`). The C011's I2C1 and `st.sysboot` answer on a
   *transactional* named bus. A wired-to-named bridge (a target that sits on
   the two nets and replays each transaction onto the named bus) would join
   them; nothing in rsemu does that yet.
2. **The LCD.** The GPU draws the cursor and the busy bar on the same ST7789
   while the main MCU lets go of SPI1 (G_CTRL PE5 / G_BUSY PE2 arbitration,
   gpu.md). Two masters on one set of SPI wires, with the idle one tri-stated,
   is not something rsemu's SPI wiring models.

Until both exist the absent-GPU path is the honest model: stock firmware
treats it as a supported state, with no cursor and no busy bar.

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
- **ckcc, natively.** The scenario's `ckcc` steps are wltemu's own host
  side of the protocol (`src/drive/ckcc.rs`, written from hw-reference
  `usb-ckcc-protocol.md` alone; docs/automation.md, "ckcc steps"): the
  64-byte report framing, the encrypted link (`ncry` versions 1 and 2:
  the host's ephemeral secp256k1 key, SHA-256 of the shared point's X‖Y
  as an AES-256-CTR key, one keystream each way from a zero counter),
  `mitm` (the master key's signature over the session key, checked
  against `mypb`'s xpub), and the operations a desktop wallet runs:
  `xpub`, `show`, `smsg`/`smok`, `upld`/`stxn`/`stok`/`dwld`. Version 3
  of the link (HMAC-tagged, per-direction keys; firmware after the Mk3's)
  is not spoken yet.

### ckcc on stock Mk3 v4.2.0

2026-12-06, wltemu's session against stock firmware, nothing else on the
host:

- **On rsemu 0.0.27, no seed needed.** The factory self-test (about 11 s of
  virtual time after reset) already has USB configured, and the firmware
  answers `vers` in the clear (`2026-07-31 / 4.2.0 / 2.0.1 / 260731124828 /
  mk3`: date, version, bootloader, build, hardware), `ncry` v1 with its
  `mypb` (xfp 0, no xpub yet), then `vers` and `blkc` (`BTC`) encrypted
  both ways. That is the session key agreement and the CTR streams
  checked against the device: `tests/coldcard_mk3.rs`,
  `a_stock_mk3_speaks_ckcc_over_an_encrypted_link` (`WLTEMU_MK3_DFU`). A
  short `ncry` is answered `err_buffer too small`.
- **The whole desktop-wallet set, on the "abandon ... about" wallet**
  (`scenarios/coldcard-mk3/usb.wlt`; rsemu 0.0.27 plus the local #160 and
  #165 probe fixes the other Mk3 scenarios need, 161 s of virtual time,
  about 3 min of host time, 2026-12-06). Each result is checked by wltemu's own
  Bitcoin code, not the device's:
  1. `mypb` gives fingerprint `73c5da0a` and the master xpub the words
     derive; `mitm` returns 65 bytes (recovery header, r, s) that verify
     as the master key's ECDSA signature over the 32-byte session key;
  2. `xpub m/84'/0'/0'` is BIP-84's account xpub;
  3. `show` (format `0x07`, P2WPKH) returns BIP-84's first address and
     shows it on the OLED, "Address:" over three lines of a fixed-pitch
     font (read as bands); OK dismisses it;
  4. `smsg` shows "Ok to sign this?", the message and (scrolled to) the
     path; OK, and the next `smok` answers `smrx`: the address and a
     65-byte BIP-137 signature (header `0x1f`, P2WPKH-in-header as Electrum
     signs) that `btc message` verifies;
  5. one `upld` block (364 bytes), `stxn` (flags 0), then the same "OK TO
     SEND?" review the microSD path shows; OK, and `stok` answers `strx`
     (478 bytes); one `dwld` from file 1, whose SHA-256 matches; the signed
     PSBT finalizes to a transaction whose input verifies against the
     output it spends (txid `68dffdb4...`, the one the microSD path makes
     from the same PSBT);
  6. `pass TREZOR` shows "Passphrase / BIP-39 passphrase (6 chars long)
     has ..."; OK, and `pwok` returns the new master xpub, the one BIP-39
     derives with that passphrase.
- **What these firmware answers to while the person reads**: `okay` to
  every poll, so the session polls every 250 ms; a press that lands before
  a story listens is lost, as with the keypad scenarios, so the scenario
  presses again when the screen has not moved.
- **`stxn` with FINALIZE** (flag 1, `usb.wlt` step 6b): the same review
  and OK, and the download is the final transaction itself, which `btc tx`
  verifies input by input and whose outputs are the PSBT's.
- **Backup over USB** (`scenarios/coldcard-mk3/usb-backup.wlt`, same
  rsemu): `back` answers `okay` and the device shows "Record this (12
  word) backup file password:", the words one to a line with the entropy
  art beside them, then "double check your notes. There will be a test!";
  the quiz asks four of the twelve ("Word 12 is?", "Word 10 is?", ...),
  then "Encrypting..."; `bkok` answers `okay` until then and `strx` after
  (1686 bytes on the bare restored wallet). **The file is in staging
  region 0** (`dwld` file number 0): region 1, where a signed PSBT is,
  holds other bytes whose digest is not `strx`'s. The archive is 7-Zip
  0.3, one folder, the AES coder alone (no Copy coder) with a 16-byte salt
  and IV and 2^13 key-derivation rounds, and a plain header with one
  property 7zFormat.txt does not list after the folder (`01 00`, skipped as
  7-Zip's own reader skips it). Its one file (`<word><number>.txt`)
  decrypts under the words as read off the screen joined by single spaces,
  passes its CRC, and is the text backup ("# Coldcard backup file! DO NOT
  CHANGE.", `mnemonic = "..."`, `xprv`, `xpub`, the firmware version and
  the settings). The password differs from run to run of different
  scenarios (it comes from the TRNG at the time of the backup), so it is
  read, never pinned.
- **Multisig over USB** (`scenarios/coldcard-mk3/usb-multisig.wlt`): `msck
  2 3 xor` answers `int1 0`; one `upld` of the 484-byte setup file and
  `enrl` answer `okay`, and the device shows "Create new multisig wallet?
  / Wallet Name: wltemu 2of3"; OK, and `msck` answers `int1 1`. `p2sh`
  (format `0x0e`, 2 of 3, the 105-byte witness script, three 7-word
  fingerprint+path entries in script order) shows the address on the OLED
  and returns `bc1qm43n7nne...r6twa`, the address wltemu derives from the
  three xpubs (`drive::btc::multisig`).
- **A multisig PSBT signed over USB** (same scenario, step 6; rsemu probe
  build, 2026-12-06): `multisig.psbt` (880 bytes, made offline by
  `drive::btc::psbt::multisig_unsigned`: 100,000 sat at the wallet's 0/0,
  60,000 sat to the BIP-173 example address, 39,000 sat of change to its
  1/0, each input and change output with its witness script and the three
  cosigners' BIP-32 derivations) is uploaded and `stxn`; the device shows
  "TO SEND? 0.00060000 BTC" and treats the change as its own; OK, and the
  994-byte download is partially signed: **one partial signature, by the
  key "abandon ... about" derives at m/48'/0'/0'/2'/0/0** (`btc psbt ...
  signer WORDS`). "legal winner ... yellow" then signs offline (`cosign
  WORDS`, outscript's BIP-174 signer), and the PSBT finalizes to a
  transaction whose P2WSH input verifies under Bitcoin Core's standard
  script rules: CHECKMULTISIG accepts the device's signature (txid
  3d99b7dc...c703, fee 1,000 sat, the two outputs as made).
- **`rest` is not in the Mk3's firmware**: on stock 4.2.0 (the last Mk3
  release) the backup uploads (`upld`, two blocks of the 1,686-byte
  archive) and `rest` (length, SHA-256, flag 0) answers **`err_Unknown
  cmd`** (2026-12-06, black-box). usb-ckcc-protocol.md has `rest` from
  later firmware (it is not in ckcc's host packer either). wltemu speaks it
  (`ckcc restore [FILE] [flag N]`, `drive::ckcc::Op::Restore`), for the
  Mk4/Q when they can save a seed (rsemu#179). What the Mk3 can do is
  restore the same archive from microSD, and that runs:
- **The USB backup restored on a blank unit**
  (`scenarios/coldcard-mk3/restore-backup.wlt`, rsemu probe build,
  2026-12-06): the blank unit (factory, PIN) is kept as a snapshot; the
  wallet is restored and backed up over USB exactly as in usb-backup.wlt;
  the snapshot is put back (`mypb` reports fingerprint 00000000); the
  archive goes on a card; Import Existing -> Restore Backup shows "Select
  file containing the backup to be restored, and then enter the password",
  the picker lists `backup.7z`, and the password is the twelve words read
  off the screen at backup time, entered in the Seed Word Nest Menu
  ("Word 1".."Word 12" at the top right) by `nest-pick`. Then
  "Decrypting...", "Saving...", "Success! Everything has been
  successfully restored". OK restarts the unit (a reset the firmware asks
  for, which loses the keypad's line levels as a power cycle does,
  rsemu#162; the STOP-GAP now runs after those too, or the first PIN digits
  are lost); logged in with 12-3456, the main menu. Over USB `mypb` gives
  **73C5DA0A**, and `xpub m/84'/0'/0'` is the words' account key
  (`btc xpub`). PASSED, 264 s of virtual time, 303 s of host time.
- `nest-pick WORD region X Y W H` (docs/automation.md) picks any word in
  that menu: the entries are sorted, a prefix ends in `-`, and the
  selection is a lit bar; the bar is found by its rows, the lines above and
  below are read band by band (one bar height plus a row each: a `g`'s
  descender otherwise touches the next line and an `i`'s dot the line
  above), and the selection moves down while the entry below sorts at or
  before the word. The region leaves out the line the panel cuts off at
  the bottom (`0 0 112 58`).
- Not exercised yet: `hsms` (HSM; Mk4 and later), and the v3 link. ckcc's own
  CLI through `--bridge ckcc` is a separate path, not run here (no host
  tools).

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
- **What runs now**: everything above about the card, the `card` scenario
  steps, and the ckcc bridge's framing and socket (unit tests). On stock
  4.2.0 the card is read and written by the self-test and by Ready To Sign
  (with rsemu#160 fixed), and USB enumerates and carries the factory's
  `bagi` report (the HID interface; stock firmware's configuration
  descriptor is under 127 bytes, so CatCard's long-reply path below is not
  exercised). The four stock scenarios run (Mk3 above).

## rsemu work

Done, and in 0.0.25: the STM32L496 and STM32L4S5 machines (RM0351 /
RM0432), `st.firewall` on the L4 boards, the DS28C36B (`dev-ds28c36`), the
ATECC608's provisioning and login paths and its SWI GPIO (#76), the USART
host end of SE1 (`RQR.RXFRQ` on `f7`, #91; frames landing where the
receiver samples them, #110), the L4 system memory and option bytes (#97),
SPI DMA requests (#114), PSRAM `02h` in QPI mode (#95), the ST7789's TE
output (#99, first part), and the ST25DVxxKC series.

Open:

- Speed: since 0.0.26 the wired SPI clocks a frame per scheduler event
  (#124) and the RNG is an event only with `IE` set (#125), so the Mk3 runs
  faster than real time (30 virtual seconds of stock 4.2.0 in about 23 s of
  host time, against about x0.05 before). The v7-M JIT that 0.0.26 offers
  on the L4 boards (`param engine`) reaches the same state but runs at half
  the interpreter's speed on aarch64 hosts (#128), so the boards keep the
  interpreter.
- OCTOSPI: an `AR` write in indirect-write mode with a data phase opens a
  transaction; RM0432 §19.4.8 starts that one on `DR`. Stops every Mk4/Mk5/Q
  boot at the PSRAM (#154).
- STM32L4S5: the option bytes at `0x1FFF7800`/`0x1FFFF800` (RM0432's memory
  map) and a word read of `FLASHSIZE_BASE` bus-fault (#158; worked around
  in the boards).
- SysTick: `CLKSOURCE = 0` counts the core clock, not the STM32's HCLK/8
  reference, so Mk4/Q firmware time runs 8x fast (#163). (#161, filed first
  as an ATECC timing issue, was this; closed.)
- DMA through `st.dmamux` (every L4+ request): one FIFO fill per scheduler
  turn, so SPI1 TX DMA runs at ~4.5 KB per virtual second (#164).
- ST25DV: check the -64K variant's memory size.
- ST7789: describe the glass. Done on rsemu master (`glass =
  "normally-black"`, #151); `q1_glass` until 0.0.28.
- STM32C011: `st.sysboot` (#103) is in 0.0.25+; the Q's GPU still needs a
  wired-to-named I²C bridge and a shared LCD bus ("The Q's GPU" above).
- USB OTG FS (`dwc2`, `l4`): CatCard Mk3's long EP0 reply is NAKed (Host
  I/O above); not filed until the cause is traced to the model or the
  firmware.
- `stm32.sdio`: a polled receive latches `DBCKEND`/`DATAEND` before the FIFO
  is read (#160; local probe fix).
- `st.exti` (`l4`/`f4`): line levels lost across a reset (#162; STOP-GAP in
  wltemu).
- `st.firewall`: fetches outside flash and SRAM1 judged as leaving the
  protected code (#165; local probe fix).
- `st.flash` (`l4`/`l4plus`): the OTP area is a ROM, so the bootloader's
  firmware-version high-water (callgate 21) is never recorded (#170).
- `st.st25dv`: `RF_ACTIVITY` never reaches GPO (#176; STOP-GAP in
  `nfc_tap`).
- `stm32.sdmmc` (L4+): a polled receive latches `DATAEND` before the FIFO is
  read; the Mk4's SCR reads as zeros and its microSD self-test fails (#177).
- `stm32l4s5`: the AES coprocessor is not placed; the Mk4 bootloader uses it
  to save a seed (#179).
- #154, #158, #160, #162, #163, #164, #165 are fixed on rsemu master, not
  released (0.0.27 is the latest).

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
the local #91 fix (both in 0.0.25 since):

- the bootloader self-provisions SE1 exactly as for stock firmware, wltemu
  replugs it, and the second boot verifies CatCard's header and signature:
  **the stock bootloader accepts the CatCard image**;
- the pairing check passes, the genuine-light check fails (slot 14 unblessed),
  and the bootloader shows its red-light warning screen ("Danger! Caution!",
  with the progress bar) before handing over;
- **CatCard then draws its own UI**: its PIN-prefix entry screen ("PIN
  prefix", with the key hints), about 30 s of virtual time after reset.
  CatCard draws by polling SPI1, so it never needed rsemu#114.
- **It is drivable with the keypad**: a `wltemu script` that runs 40 s and
  presses 1, 2, 3, 4 sees the prompt turn into `****` with "✓accept ✗delete"
  (41.8 s of virtual time, ~280 s of host time). The
  screen says "0 of 13 tries left" on this fresh unit, where the stock
  firmware's accounting would give 1024 (rsemu#27's comment §3.3); whether
  that is CatCard's reading or the model's answer to gate 18 is not
  established yet.


## Open questions

- Whether a real Mk3 drops an OK pressed just as the bag-number story, the
  Choose PIN story or the anti-phishing words appear (the emulated one does;
  Mk3 above).
- The first OK on the self-test's "All on?" is not taken; whether that is
  the test's own design (two confirmations) or an emulation artefact.

- Whether the ATECC608 enforces `KeyConfig` (ReqAuth, ReqRandom) before
  its data zone is locked: the Mk4/Q factory bootloader's `GenDig` on slot
  3 says it does not, and rsemu 0.0.27 follows that (rsemu#126; to be
  confirmed against DS20005927A).
- What the STM32L4S5 returns at `0x1FFF7800`–`0x1FFF7827` and
  `0x1FFFF800`–`0x1FFFF827`: RM0432's memory map says option bytes, its
  flash tables put them at `0x1FF00000`. The boards alias the option-byte
  arrays there (rsemu#158). Only the world digest, and so the genuine light,
  depends on it.
- Mk3 SPI NOR part and size (marked `[?]` in the catalog). The Mk4 PSRAM is the ESP-PSRAM64H (hw-reference storage.md).
- The Q's two microSD slots share SDMMC1 through SD_MUX (PC13); the board models slot A only.
