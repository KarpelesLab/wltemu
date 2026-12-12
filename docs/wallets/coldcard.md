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

**The tap hands on each token's instant (rsemu#225).** On rsemu 0.0.30 the
Mk4 (and any L4S5 Coldcard) stopped five seconds after its first reset on a
blank screen: the bootloader provisions SE1 and keeps sending the transmit
flag while `GenDig` (slot 3) runs; the part, having seen tokens while busy,
starts its next byte only after an idle line (rsemu#214), and it stamped a
token from the UART link with its own last published tick, so inside a flag
it saw gaps of two token frames, resynchronised mid-flag and never answered
again (47 commands in instead of 87). wltemu then held back the tokens the
busy part ignores (a STOP-GAP). rsemu 0.0.31 delivers a link token with the
instant its frame began (`SwiSlave::token_at`), and the tap forwards that
call as it is; the stop-gap is gone. A tap that only implemented `token`
would drop the instant and bring the mute part back (seen on 0.0.31 before
the tap forwarded `token_at`: the same 47 commands and a stopped unit).

**The genuine light** (hw-reference gpio.md, "Indicator LEDs") is SE1's
own GPIO, configured as an authorisation output on slot 14: every board
hangs the part's `gpio` pin on a `genuine` net, and the diagnostics line
says `genuine=green|red|off` from the pin's drive (high is green,
bootloader-callgate-abi.md gate 4; `off` while the pin is still an input).
The LED's own circuit is not in the clean-room material `[?]`. A unit the
emulator provisions is never blessed (slot 14 holds the zeros provisioning
wrote), so it reads red, as the bootloader's own check says.

The factory bootloader's `GenDig` on slot 3 (ReqRandom, ReqAuth) before
the data zone is locked succeeds because the ATECC applies neither before
the lock: DS20005927A §2.2.5, "When the data zone is unlocked, these
restrictions do not apply", which rsemu's model follows (rsemu#126). This
was an open question here; the sheet settles it.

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
  version and build date.
- **v3.0.6 reads a board strap, and a Mk3 answers "membrane"** (2026-12-08,
  from the image's code; MicroPython 1.9.4 frozen bytecode, names from the
  image's qstr pool). v3.0.6 is the last release that also runs on a Mk1,
  and it carries two numpad drivers: `mempad.py` (`MembraneNumpad`) and
  `touchpad.py` (`TouchNumpad`, the STM32L4 touch sensing controller,
  `HAL_TSC_*`). `version.py`'s `probe_system` chooses:
  `Pin('MARK2', Pin.IN, pull=Pin.PULL_UP).value() == 0` sets
  `has_membrane = True` and `hw_label = 'mk2'`, otherwise `False` and
  `'mk1'`; then `ckcc.is_stm32l496()` makes it `'mk3'`. The image's pin
  table puts `MARK2` on **PA10**, which is hw-reference gpio.md's Mk3
  `MARK2=PA10` (a name later firmware no longer reads: 3.2.1's
  `probe_system` has no strap and no touch driver, and only 3.0.6 among
  the Mk3 releases carries one). The Mk3 has the membrane (input.md), and
  Coinkite shipped Mk3 units on 3.0.x, so a real Mk3 holds PA10 low and
  3.0.6 scans its membrane. wltemu's board had left PA10 open, the pull-up
  read 1, and 3.0.6 took the Mk1's touch driver: that is why it needed
  rsemu's `st.tsc` electrodes and 200 ms touches. The board now pulls PA10
  down (`machines/coldcard-mk3.board`; whether the board has a resistor or
  a hard tie is not in the clean-room material `[?]`), the TSC electrode
  map is gone, and 3.0.6 runs the membrane and the Mk3 scenarios. (Until
  rsemu 0.0.29 3.0.6's touch driver bus-faulted on the TSC, rsemu#197;
  that path is now the Mk1's, which wltemu does not model.)
- **How the Mk3's numpad must be pressed** (from the images' code, and
  measured black-box). 3.0.6's `mempad.py`: a column edge (both edges, on
  the three columns) starts a scan only while the driver is idle; TIM7 at
  200 Hz samples the matrix ten times (random row order), a key counts only
  if all ten saw it, and an asyncio callback 60 ms after the scan began
  judges it, reports the key, and scans again while anything is down; only
  a scan that finds the pad empty reports the release and re-arms the edge
  interrupt. So a press must cover a whole scan, and a key pressed before
  the release has been seen raises no interrupt and is lost; the callback
  is late by however long the UI takes to act on the last key. Measured:
  80 ms presses 120 ms apart lose the third key of the self-test's numpad
  step; 80/200, 100/200 and 120/200 take every key. Its PIN entry redraws
  in two steps about 650 ms apart (most of the CPU time in MicroPython's
  garbage collector, `gc_mark_subtree`), and a digit pressed before the
  second is lost even 800 ms after the last. 3.2.1 and later scan at 60 Hz
  over three samples (input.md). The Mk3's key timing is therefore the
  model's, not the scripts' (`Wallet::key_timing`, `MK3_KEY_TIMING`):
  held 100 ms, 200 ms apart, then the screen left to stay still for 800 ms
  before the next key, as a person waits to see a key taken. 4.x takes it
  as well as 80/120 and runs slower; scripts can still set `keytime`.
- **rsemu's L4 DMA re-arms a finished channel** (found 2026-12-08 on
  3.0.6, [rsemu#218](https://github.com/rsemu/rsemu/issues/218)). 3.0.6's self-test writes the SPI NOR and
  reads each page back; with 150 ms presses (not the timing the scenarios
  use) it failed "sflash write". On the wire (a local trace of the
  flash's bytes and SPI2/DMA1 registers) the read command went out with
  one extra byte, `0B`, the command buffer's first byte again: the
  5-byte TX DMA on DMA1 channel 5 finished, rsemu cleared `CCR.EN` as the
  F4's streams do, and the HAL's half-transfer handler, delayed by the
  numpad's TIM7 interrupt, then wrote back the `CCR` it had read before
  the end, with `EN` set. rsemu took that as a new enable, reloaded
  `CNDTR` from the programmed 5 and sent the buffer's first byte again;
  the receive then ran one byte late. RM0351 §11.6.3: on the L4's DMA
  `EN` is set and cleared by software only, and a channel whose `CNDTR`
  is zero serves no request. With `EN` left set at the end of a normal
  transfer (a local patch of 0.0.29) the same run passes. With the
  scenarios' timing it hit 4.0.1 and 4.0.2 (below). **Fixed in rsemu
  0.0.30** (rsemu#218 closed: a channel keeps `EN` at the end of a normal
  transfer), and 4.0.1 and 4.0.2 now pass every scenario.
- **From the factory to a wallet, on every fetchable Mk3 release** (first
  on 4.2.0 and 4.1.9 on rsemu 0.0.27/0.0.28, 2026-12-06/07). The eight
  scenarios in `scenarios/coldcard-mk3/` run end to end; their README has
  what each proves and how it is checked. **rsemu 0.0.32, 2026-12-10**,
  `wltemu matrix --model coldcard-mk3 --versions all` (prefix states, 3
  jobs, 9,533 s of host time): **120 of 120**, as on 0.0.31 (9,114 s) and
  0.0.30 (10,428 s), on the fifteen releases that
  can be fetched, 3.0.6 to 4.2.0, 4.0.1 and 4.0.2 included (the other 24
  of the 144 are the three releases the archive does not have):

  | release | onboarding | restore | passphrase | sign-psbt | usb | usb-backup | usb-multisig | restore-backup |
  |---|---|---|---|---|---|---|---|---|
  | 4.1.1 - 4.2.0 (10) | pass | pass | pass | pass | pass | pass | pass | pass |
  | 4.0.1, 4.0.2 | pass | pass | pass | pass | pass | pass | pass | pass |
  | 3.2.1, 3.2.2 | pass | pass | pass | pass | pass | pass | pass | pass |
  | 3.0.6 | pass | pass | pass | pass | pass | pass | pass | pass |
  | 4.1.0, 5.0.1, 5.0.3 | not in the archive (HTTP 404 from TibaneLabs/coldcard-firmware-archive; Coinkite's signed list names them) | | | | | | | |

  On rsemu 0.0.29 (2026-12-08) the same matrix gave 104 of 104 on the
  thirteen releases but 4.0.x, which failed their SPI NOR self-test
  ("Test failed:" with no message) on the DMA re-arm above. The first
  0.0.30 run failed usb, usb-backup and restore-backup on every release
  for three glyphs the font lacked (the address font's `t`/`j`, the
  backup story's title, and lines read without the font's `pitch 13`),
  not for the emulator; learned, all pass.

  (passphrase.wlt first failed on 4.2.0 and 4.1.9 for a glyph: the fingerprint is
  shown in brackets, `[B4E3F5ED]`, and the font had no `[`/`]`; learned,
  both pass.) The steps:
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
- **What it took, in rsemu** (all three fixed in 0.0.28; wltemu's
  STOP-GAP for #162 is gone):
  - **rsemu#160**, `stm32.sdio`: a polled card-to-host transfer latches
    `DBCKEND`/`DATAEND` inside the write that starts it, before the guest has
    read the FIFO. The L4 HAL's SCR read (`ACMD51`) then leaves its loop with
    nothing read, sees no 4-bit support, and the card never mounts: the
    self-test sits at "MicroSD Card: Testing". Fixed in 0.0.28 by pacing the
    transfer by `SDIO_CK`.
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
    scanned nothing). Fixed in 0.0.28 (a reset keeps the level each wired
    line is at); the STOP-GAP wltemu had (`resync_exti`, `SYSCFG_EXTICRx`
    pointed away and back after every reset) is removed.
- **Seen, not explained**: some screens take one OK and ignore it when it
  comes before they are ready (the bag-number story, Choose PIN, the
  anti-phishing words, which appear a moment after their title). The
  scenarios press again after 2.5 s, as a person would. Whether a real unit
  drops the same presses is not established.
- **v4.1.9** behaves as 4.2.0 throughout (the matrix above).
- Entropy meters (rsemu#73): the first boot reads ~1 MB from the STM32 RNG
  (256,192 draws by the end of the verify); SE1 delivers 64 B (two random
  Nonces on the second boot).
- Speed: on rsemu 0.0.27 a scenario's 2-3 minutes of virtual time take
  about as long on the host (rsemu#124/#125 made the SPI and the RNG
  cheap).
- `tests/coldcard_mk3.rs` builds and runs the board on a synthetic image in
  CI. With `WLTEMU_MK3_DFU=<release.dfu>` it checks the stock first screen
  and the whole factory flow to the firmware handover.

**Mk4 and Mk5** (`machines/coldcard-mk4.board`, `src/wallet/coldcard.rs`);
the history below is on rsemu 0.0.27 and master (2026-12-06), the current
state on released 0.0.28 (2026-12-07) at the end:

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
  `-factory` image. Opening a plain release fails with an error that says so,
  unless a factory image of the model ran first in the same page or server:
  its bootloader stays in flash (`wallet::BootMemory`), as an update leaves
  it on a device, and the plain release boots on it. On the web,
  `?model=coldcard-mk4&version=5.6.3` opens `5.6.3 (factory)`, as the list
  steers (`linkVersion` in web/src/firmware/index.js); `version=5.6.3
  (factory)` names it outright.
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
- **On released rsemu 0.0.28 (2026-12-07/08) the Mk4 scenarios pass** on
  the seven factory images 5.4.5 to 5.6.3 (`scenarios/coldcard-mk4/`,
  README there), `wltemu matrix --factory`, 44 of 49 (rerun 2026-12-08):

  | release | onboarding | restore | passphrase | sign-psbt | usb (ckcc v3) | usb-v1 | usb-restore |
  |---|---|---|---|---|---|---|---|
  | 5.6.3 | pass | pass | pass | pass | pass | pass | pass |
  | 5.6.2 | pass | pass | pass | pass | pass | pass | pass |
  | 5.6.1, 5.6.0, 5.5.1, 5.5.0, 5.4.5 | pass | pass | pass | pass | `fram` "bad ncry version" | pass | pass |

  So the version 3 link arrived in 5.6.2 (older releases refuse it and
  speak version 1); the dice-roll entropy step of New Seed Words in 5.6.1;
  Codex32 on the Empty Wallet menu in 5.6.3.

  1. the self-test passes every step, the microSD card included (rsemu#177
     in 0.0.28), so the jig bags the unit over USB (`bagi`, as on the Mk3)
     and `factory.inc` no longer takes "Ship W/O Bag";
  2. a seed is saved (the AES coprocessor, rsemu#179, in 0.0.28) once the
     USB interrupt storm below is stopped, and v5.6 then shows its
     first-seed story once: "Welcome! Your COLDCARD has been configured for
     best security: - USB disabled - NFC disabled - VirtDisk disabled"
     (hw-reference help-and-warning-screens.md), OK, the main menu;
  3. New Seed Words (12, with 50 dice rolls), the quiz, the fingerprint the
     words derive; the restore of "abandon ... about" (73C5DA0A); TREZOR
     in the passphrase editor (B4E3F5ED on applying it and under View
     Identity, which then opens with "BIP-39 passphrase is in effect.");
     `unsigned.psbt` from the card: v5.6.3's review is titled "OK TO
     SEND?" with "Sending" above the amount, and the signed PSBT and final
     transaction (txid `68dffdb4...`, the Mk3's) verify offline;
  4. **ckcc over USB on the version 3 link** (`usb.wlt`): USB is switched
     back on in Settings -> Hardware On/Off -> USB Port -> Default On; `ncry`
     version 3 is answered `mypb` (fingerprint `73c5da0a`, the words' master
     xpub), and every message after it carries an HMAC tag both ways
     (hw-reference usb-ckcc-protocol.md §2.4-§2.6: HKDF-SHA256 over the
     session key and a transcript of `ccncry3`, the version and both public
     keys; AES-256-CTR and HMAC keys per direction; tags over direction,
     sequence number and ciphertext); wltemu checks the device's tags and
     the device checks wltemu's (it drops the session on a bad one).
     `mitm` verifies, `vers` answers `2026-09-30 / 5.6.3 / 3.3.0 /
     260930202659 / mk4`, `blkc` BTC, the BIP-84 account xpub is the
     words', `show` puts BIP-84's first address on the OLED, and
     `unsigned.psbt` is reviewed and signed; the download finalizes to a
     transaction whose input verifies.
- **On rsemu 0.0.32 (2026-12-10)** the same matrix gives the same **85 of
  105** on the Mk4, release by release (9,550 s of host time, 3 jobs), with
  the bootloader kept by `program` on the Mk4-class boards (master
  fcf81d5); the Mk5's six images 38 of 42 (3,216 s), the four others
  5.5.0 - 5.6.1 refusing ckcc's version 3 link, as before.
- **On rsemu 0.0.31 (2026-12-10)** the same matrix gives the same **85 of
  105** on the Mk4, release by release (9,797 s of host time, 3 jobs), and
  the Mk5's six images 38 of 42 (3,331 s), with no SE1 stop-gap: the tap
  forwards each token's instant (rsemu#225, "Watching SE1").
- **On rsemu 0.0.30 (2026-12-10)** the same 85 of 105 and 38 of 42, once
  the SE1 tap held back tokens sent while the part is busy (a STOP-GAP for
  rsemu#225, gone in 0.0.31; without it every unit stopped five seconds
  after its first reset).
- **On rsemu 0.0.29 (2026-12-08), all 23 Mk4 factory images, 5.1.1 to
  5.6.3**, `wltemu matrix --factory` (prefix states; the 5.1.x/5.2.x
  rows rerun after the scenario fixes below): **85 of 105** on the
  fifteen releases that leave the factory, the rest refusals and absences
  that are the releases' own:

  | release | onboarding | restore | passphrase | sign-psbt | usb (ckcc v3) | usb-v1 | usb-restore |
  |---|---|---|---|---|---|---|---|
  | 5.6.3, 5.6.2 | pass | pass | pass | pass | pass | pass | pass |
  | 5.6.1, 5.6.0, 5.5.1, 5.5.0, 5.4.5 | pass | pass | pass | pass | refused: `fram` "bad ncry version" | pass | pass |
  | 5.4.4 | pass | pass | pass | pass | refused | pass | pass |
  | 5.4.3 - 5.3.0 (8) | the factory self-test fails its microSD step (the release's own bug, below): no scenario gets past `factory.inc` | | | | | | |
  | 5.2.2 - 5.1.1 (7) | pass | pass | pass | pass | refused: `err_` "Confused usb.py:65x" | pass | n/a: no `rest` (no "Restore uploaded" in the image) |

- **5.3.0 to 5.4.3 cannot pass their own factory self-test** (2026-12-08,
  from the image's code; MicroPython 1.12 frozen bytecode). Their microSD
  step ends in ">>>> Yikes!! <<<< ... selftest.py:369 test_microsd
  OSError: [Errno 19] ENODEV" (coldcard-emu OPEN-ITEMS.md met the same on
  5.4.3 and left it for a device). The step asks for the card out, in,
  out and in (`ph >= 2` before it tests), then `fn, fname =
  card.pick_filename('test-delme.txt')` (pick_filename returns the full
  path under the mount point, then the bare name) and opens **`fname`**,
  the bare name, relative to a current directory with nothing mounted:
  MicroPython's VFS answers `ENODEV` without touching the bus, exactly as
  the trace shows (the card is mounted and its root directory read). 5.4.4
  opens `fn`, the one change in that function between the two images, and
  passes. So the emulator is not at fault; a real unit running these
  factory images should fail the same way (unless its firmware were
  started with a mounted current directory, which nothing in the image
  does). After the "Yikes" screen no key does anything and a power cycle
  restarts the self-test, so the unit cannot be bagged or shipped: every
  scenario stops in `factory.inc` on these eight releases.
- **5.1.x and 5.2.x** order the self-test differently (the microSD slot
  right after the NFC tap, then the keys and lights), list 24 Words first
  under Import Existing, show the Factory Menu with "DFU Upgrade" on its
  second line, word the 12th nest word like any other (`ab-`, `abo-`,
  `about`), and after the first seed ask "Enable NFC/Tap?" and "Disable USB
  port?" one at a time where later releases tell the "Welcome!" story.
  `factory.inc` now answers each self-test step as it comes (only the light
  questions get an OK: a key pressed while the microSD step waits aborts
  it, "MicroSD test aborted", `ux_poll_key` in the image's code), and the
  menus are picked by name (`menu-pick`).

- **The Mk5 on 0.0.29 (2026-12-08)**: the six `mk` factory images, 5.5.0 to
  5.6.3, run the seven Mk4 scenarios on the Mk5 board, `wltemu matrix
  --model coldcard-mk5 --factory --versions all`: 38 of 42; the four
  others are 5.5.0 to 5.6.1 refusing ckcc's version 3 link, as on the Mk4.
- **A restore over USB (`rest`) runs** (`usb-restore.wlt`, 2026-12-08,
  0.0.28). The wallet's backup is made over USB as on the Mk3, the unit
  is put back to its blank snapshot, and the archive goes up (`upld`).
  `rest` (length, SHA-256, flag byte 0; usb-ckcc-protocol.md §3.5) is
  answered `okay` and the unit asks "Are you SURE ??? Restore uploaded
  backup as a master seed?". The 12-word password goes in through the Seed
  Word Nest Menu, then "Decrypting..." (the busy bar along the bottom). It
  shows "[73C5DA0A] Above is the
  master fingerprint of the seed stored in the backup", then OK, the
  first-seed story, "Success! Everything has been successfully restored.
  We must now reboot", the reboot, the PIN, and View Identity shows
  73C5DA0A, checked against the words. A blank unit has USB on until its
  first seed is saved, so nothing is enabled first. It runs on the version
  1 link so that every release takes it. It passes on all seven factory
  releases (table above), with the password's keys held 150 ms.
- **The 5.6.1/5.6.2 "stall" after the last password word was a dropped
  key, not the emulator** (traced 2026-12-08, black-box and from the
  image's code). Held 80 ms (the driver's default), the last word's OK was
  never seen: the unit sat on the word list, waiting for a key, for
  38 minutes of virtual time. The busy bar of earlier notes was the list's
  own bottom line. What the trace showed:
  1. it was neither the release nor the password: 5.6.3 stalls the same way
     with 5.6.1's archive and words, and restores 5.6.3's archive with
     5.6.1's words (to "Unable to decrypt", as it should). 5.6.1 and 5.6.2
     drew the same backup password from the emulator's deterministic RNG,
     and so pressed keys at the same instants; with 5.6.1's archive and
     5.6.3's own words the 11th word's OK went missing instead;
  2. the CPU is busy but not looping on a part: no MMIO but the USB host's
     polls, 99.7% of PC samples in MicroPython's collector (`gc_collect`,
     then `gc_alloc`'s table scan). The heap is a quarter full (27912 of
     38956 blocks free, the allocation threshold 256 blocks); the VM runs
     uasyncio's `run_until_complete` around a task chain that ends in
     `ux_mk4.py:wait`, the key wait: `while numpad.empty(): ... await
     sleep_ms(1)` (decoded from the frozen bytecode: code states and
     generators walked from a RAM dump, names from the qstr pool). So the
     unit is idle, polling for a key every millisecond, and each poll
     allocates: a collection about every 50 ms, each about 44 ms long;
  3. the numpad idles on a column edge interrupt (EXTI0-2 on PB0-2) whose
     handler is a scheduled Python callback, which starts TIM7's 60 Hz scan
     (hw-reference input.md: three samples to debounce). On the lost OK the
     column fell, and TIM7 started 32 ms later, behind a collection; the
     key, released at 80 ms, was down for two samples and dropped. Over the
     password entry the wake took 1-45 ms; 17 of 254 presses took over
     30 ms. Nothing was wrong in the EXTI, TIM7 or GPIO model, and rsemu's
     ARMv7-M timing (one cycle an instruction, one a data access, two a
     branch) is no slower than the part, so a person's quick tap can be
     lost the same way on the device.
  `usb-restore.wlt` holds the password's keys 150 ms (`keytime 150ms
  120ms`), and goes back to 80 ms after the fingerprint: held 150 ms,
  5.6.1's PIN OK after the reboot landed as the scan went idle (TIM7
  stopped, rows driven low) and was missed until its release, the other
  way this numpad loses a key. No rsemu issue: nothing here is the
  emulator's.
- **USB off after the first seed (rsemu#190, fixed in 0.0.29).** Switching
  USB off after the first seed closes the HID endpoints. The firmware's
  deactivate routine (from the image's code) sets `SNAK` and `EPDIS` on the
  armed OUT endpoint 1 and then masks it in `DAINTMSK`, without asking for
  Global OUT NAK; its OUT-endpoint handler does not acknowledge `EPDISD`.
  rsemu 0.0.28 answered `EPDIS` inside the store, so the interrupt was
  re-entered about 300,000 times a second ("Applying..." forever), and
  wltemu acknowledged such an `EPDISD` between USB frames
  (`Coldcard::drop_early_epdisd`, a STOP-GAP). 0.0.29 completes an OUT
  endpoint disable only once Global OUT NAK is in effect (RM0432), so it
  stays pending here and nothing storms. The STOP-GAP is gone: Mk4 5.6.3
  `restore.wlt`, where the storm was seen, passes without it (2026-12-08).
- The rsemu#158 STOP-GAPs (option bytes at `0x1FFF7800`/`0x1FFFF800`, a
  word read of `FLASHSIZE_BASE`) went with the move to 0.0.28, and so did
  the need for a local rsemu#163 fix (SysTick at HCLK/8: before it, every
  firmware timeout was an eighth of its length and SE1's `Nonce` timed out,
  `fatal_mitm`).
- **The Mk5 board** (same 5.6.3 image). On rsemu 0.0.28 it passed
  factory.inc and pin.inc, and then every frame after the PIN prefix was
  the Mk4's frame **rotated down one row** (RAM row 63 wrapped onto the top
  row), so no scenario could read on. The SSD1306 registers, read out of
  saved states along pin.inc, had `start_line` going 0 → 63 between "Enter
  PIN Prefix" and the anti-phishing words, where the firmware calls into
  the bootloader. The 5.6.3 image's bootloader carries the command list
  `2E, 29 01 07 05 07 01 00 7F, A3 00 00, 2F` (read from the image; the
  Mk4-only 5.4.5 image has only a `26h` list): a `29h` in the **SSD1309**
  layout, seven parameters A to G (SSD1309 Rev 1.1 Table 9-2, §10.24:
  A[0]=1, pages 7..7, offset 1, columns `00`..`7F`). rsemu parsed `29h`
  with the SSD1306's five, so `00` and `7F` ran as commands, and `7F` is
  "start line 63" (**rsemu#200**). rsemu 0.0.29 gives `variant = "ssd1309"`
  its seven-parameter scroll setups (and no `8Dh` charge pump), and the
  Mk5 board now uses it (`param oled-variant`, set by `MK5_PARAMS`). So the
  Mk5's panel controller is taken to be an SSD1309 `[?]`: no charge pump
  and an external +12 V VCC (`V12EN`, display.md; SSD1309 VCC 7-16 V),
  10 MHz SPI (both parts' `tcycle` is 100 ns), and this command list. On
  0.0.29 the Mk5 runs the Mk4 scenarios with the Mk4's font and regions
  unchanged (`scenarios/coldcard-mk4/README.md`).
- `wltemu run` prints `secrets=blank|pending|no-se1-serial|ok|zero|corrupt`
  in its diagnostics. These are the bootloader's own acceptance rules
  (platform.md), read black-box from the flash array.
- Entropy meters in `Model::entropy_sources` order: `rng`, `se1`, `se2`.
- NFC_ED (PC4; PD6 on the Q) is the ST25DV's open-drain GPO, pulled up.
  `Wallet::nfc_tap` (scenario step `nfc tap`) is a phone on rsemu's RF
  reader door (`st25dv-rf`): field, Inventory, Read Multiple Blocks over the
  first 256 bytes of user memory, field off. Since rsemu 0.0.28 (#176)
  each command takes its time on the air and `RF_ACTIVITY` holds GPO from
  the request to the response, so the read alone pulls NFC_ED, as a
  phone's does; the STOP-GAP that wrote block 0 back is removed.
- Not modelled: V12EN (PC1; the SSD1306 model has no supply pin), the SD
  activity LEDs (PC6, PC7), and the genuine light (SE1's GPIO: the part
  drives its `gpio` port, but rsemu has no LED class to hang on it and
  wltemu does not read it out; on these unblessed units it stays red).
- `tests/coldcard_mk4.rs` builds and runs both boards on a synthetic factory
  image in CI, checks that a plain release is refused, and checks a power
  cycle. With `WLTEMU_MK4_FACTORY_DFU=<factory.dfu>` it also runs the stock
  factory flow on both boards to the replug and the second boot's screen
  (`secrets=ok`, `replugs=1`).

**Q** (`machines/coldcard-q1.board`); history on rsemu 0.0.27 and master
(2026-12-06), the state on 0.0.28 (2026-12-07) in "The Q's GPU" and at
the end:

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
- **The GPU co-processor is on the board since 0.0.28** ("The Q's GPU"
  below): an STM32C011 that leaves ST blank, so the main firmware finds
  its ROM bootloader at 0x64 and nothing at 0x65.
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
  (`q1_glass`) until 0.0.28. The panel is mounted landscape and driven
  with `MADCTL 60h`, and the IPS glass needs `INVON`. Since 0.0.28 the
  board says so to the st77xx: `glass = "normally-black"` (rsemu#151) and
  `mount = "anticlockwise"` (#99), and `q1_glass` is gone; the frames are
  pixel-identical (same frame hash).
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
  BLUE?, each confirmed with ENTER. Up to rsemu 0.0.28 the step after the
  colours failed, **"Test failed: selftest.py:60"**: the GPU co-processor
  (absent at first; on 0.0.28 present but taken for dead, rsemu#192, "The
  Q's GPU" below), and the unit could not bag ("Bag Me Now" said "Cannot
  Bag / Not tested yet"). **On 0.0.29 the self-test runs to its end**
  (2026-12-08): "GPU Test okay?" over the GPU's own test pattern (ENTER),
  "NFC light green?" (ENTER, the operator's word), "Tap phone to reader"
  (`nfc tap`: "NFC is working"), "Keyboard Test. Press:" asking for keys
  one at a time in an order that differs between runs (1, W, D, V, G, Y,
  QR, ... seen; a key other than the one asked is ignored; the QR key was
  not taken when pressed straight after another), the lights ("^^--
  Red?", "<-- SD A is ON?" ...), "USB light is on?", and the microSD test:
  slot A (card out, in, out), then "MicroSD Card B: Insert" and slot B the
  same way (in, out, in, out; slot B since 2026-12-08, "Slot B" below):
  **"PASS / Selftest complete"**. The Factory Menu then offers "Bag Me
  Now": "Scan barcode on new bag.", the bag's number held up to the QR
  scanner (`qr 1234567890`), "Put into bag and seal now." with the number,
  and after the power cycle the unit runs the normal firmware: the terms,
  the bag number story (titled 1234567890: "Your new Coldcard should have
  arrived SEALED in a bag with the above number"), Choose PIN (the Q enters both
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
  bar shows **73C5DA0A**, the fingerprint of that seed. On master the save
  then never finished; on 0.0.28 it was the Mk4's USB interrupt storm
  (rsemu#190, the Q also switches USB off after its first seed), and with
  wltemu's STOP-GAP for it the seed was saved. 0.0.29 fixes the storm and
  the STOP-GAP is gone.
- **On rsemu 0.0.28 (2026-12-08) the Q's scenarios run**
  (`scenarios/coldcard-q1/`, read with a learned Q font, README there):
  factory.inc (battery test, colours, then on 0.0.28 the GPU step's
  failure, on 0.0.29 the GPU, NFC, keyboard, lights and both microSD
  slots, PASS, Bag Me Now), pin.inc (the one-screen PIN entry, the anti-phishing words checked
  on the confirm) and `restore-qr.wlt` pass on 1.5.3Q: the 12 words
  scanned, "Applying...", "Welcome! Your COLDCARD has been configured for
  best security" (USB, NFC, VirtDisk disabled), the main menu, and View
  Identity shows 73C5DA0A, checked against the words. `passphrase.wlt`
  passes too: TREZOR typed on the keyboard into "Your BIP-39 Passphrase"
  (SHIFT is a matrix key the firmware reads with the letter, so it is held
  while typing; pressed alone before a letter it does nothing), and the
  story titled "[B4E3F5ED]" ("... adding passphrase to master seed
  [73C5DA0A]"), checked against the derivation, then the main menu headed
  by that fingerprint.
- **On rsemu 0.0.32 (2026-12-10) all five pass on the default 1 ms
  quantum** (wltemu's 20 us STOP-GAP for rsemu#233 is gone), the four
  acceptance scenarios and `reflash-gpu.wlt` (rsemu#237 fixed), each run
  with `wltemu script` and one shared prefix cache
  (`scenarios/coldcard-q1/README.md` has the times; "The Q's GPU" below).
- **On rsemu 0.0.31 (2026-12-10)** the same four pass (`wltemu matrix
  --factory --versions 1.5.3Q`, prefix states, 602 s of host time), with
  no SE1 stop-gap (rsemu#225) and the 20 us quantum (rsemu#233); the
  fifth, `reflash-gpu.wlt`, fails on rsemu#237 ("The Q's GPU").
- **On rsemu 0.0.30 (2026-12-10) the four acceptance scenarios run on the
  Q**, from a blank unit each: `onboarding.wlt` (New Seed Words, 12 words,
  the entropy-source menu and 50 dice rolls, "Record these 12 secret
  words!" in two columns read off the LCD and checked as BIP-39, the quiz,
  the fingerprint under View Identity checked against the words),
  `restore-qr.wlt`, `passphrase.wlt` and `sign-psbt.wlt` (the Mk3's
  `unsigned.psbt` from slot A: "OK TO SEND?", 0.00060000 BTC, fee, change
  0.00039000 BTC, "PSBT Signed"; the signed PSBT and final transaction
  verified offline, txid 68dffdb4..., the one the Mk3 and Mk4 make). The
  GPU's screens are clean with rsemu's own C011 bridge (the PIN boxes, the
  stories, the status bar, the typed passphrase). The onboarding's words
  differ between runs that resume from differently saved states (the
  TRNG's position moves with the history), so the scenario checks
  validity, not particular words. The Q font was re-learned on
  2026-12-10.
- **Slot B** (2026-12-08). storage.md (Q1 [C]): two slots on SDMMC1
  through an analog mux, select SD_MUX (PC13; 0 = slot A, top; 1 = slot B,
  bottom), detects SD_DETECT (PD3) and SD_DETECT2 (PD4), active low. The
  board has two `sd.card` sockets, each in a card slot of its own, and
  `wltemu.coldcard-q-sd-mux` (src/wallet/coldcard/sdmux.rs; the mux part
  is not named in the clean-room material, so it is modelled at the level
  the firmware sees) keeps SDMMC1's slot holding the selected socket's
  card, or none. A card switched away stays powered and keeps its state.
  The net's pull-down while PC13 is an input is an assumption [?]. Slot B
  is card slot 1 (`Wallet::card_slots` is 2; `card slot 1 ...` in a
  script). The factory self-test passes both slots.
- Not modelled: PWR_BTN and TURN_OFF, a battery that charges or drains,
  the backlight and the activity LEDs (SD_ACTIVE PC7, SD_ACTIVE2 PD0).
- `tests/coldcard_q1.rs` builds and runs the board on a synthetic image in
  CI. With `WLTEMU_Q1_FACTORY_DFU` it also runs the stock factory flow to
  the replug and checks the second boot's screen and its colours.

**The Q's GPU** (STM32C011F4, gpu.md): wired on rsemu 0.0.28
(2026-12-07), working as on the bench on 0.0.29 (2026-12-08).

- **Wired** (rsemu#184: two chips, one machine). The Q board instantiates
  rsemu's `stm32c011` chip template (`stm32c011-chip.machine`, shipped
  and served by `catalog::ShippedIncludes` since 0.0.29, rsemu#186) as
  `gpu`, its flash blank (`gpu-firmware`
  slot, empty), so it boots ST's ROM bootloader (`st.sysboot`, AN4221, at
  0x64). An `i2c.bridge` joins the main MCU's bit-banged PB6/PB7 (shared
  with the ST25DV) to the C011's I2C1 bus. The panel's SCK, MOSI, CS and
  D/C are each one net with both chips' pads; the L4S5's SPI1 reaches PA5
  and PA7 through the GPIO alternate function, so the firmware's
  `give_spi()` (pins to inputs) really lets go. G_CTRL (PE5) and G_BUSY
  (PE2) and LCD_TEAR are wired. The C011's own pins are not in the
  clean-room material; they are read **from the GPU image's code** (the
  3,536-byte image the Q firmware carries, zlib-compressed, disassembled):
  PA0 G_CTRL in, PA1 SPI1_SCK and PA2 SPI1_MOSI (AF0, a half-duplex
  transmitter), PA3 D/C, PA4 CS, PA5 TEAR in, PA14 G_BUSY out (BRR at
  start), PB6/PB7 I2C1 AF6 open-drain with own address 0x65 (`OAR1` 0xCA);
  it sets VTOR to its flash, runs a polled main loop (I2C, then a frame
  when G_CTRL is low and TEAR high), and makes PA1-PA4 outputs only while
  it draws.
- **G_RESET** (PE6, open-drain, pulled up, gpu.md) drives the template's
  `rcc.nrst` (0.0.29, rsemu#186; RM0490 §6.1.2): low holds the whole C011
  in reset. On 0.0.28 the template had no reset pad, so wltemu derived
  the template from the catalog machine's text (a STOP-GAP, gone) and
  left G_RESET unwired. Seen on 0.0.29: when `get_version` failed (below,
  before the quantum change) the firmware held G_RESET low from then on.
- **What the stock 1.5.3Q factory image does with it** (bus traffic from
  `WLTEMU_GPU_I2C=1`, a go-between that prints every address, byte and
  acknowledge, stamped with the C011's cycle count): at boot it writes
  0x65 (NACK: blank part), then probes 0x64 with Get: write `00 FF`, read
  the ACK (`79`), read 20 bytes, read one more and expect the final ACK.
  On 0.0.28 rsemu let the 20-byte read run on into the closing ACK
  frame, so the last read was `FF` and the firmware called the GPU "FAIL"
  (**rsemu#192**; the self-test then failed at selftest.py:60, and Reflash
  GPU said "GPU Flash Failed!"). 0.0.29 serves one AN4221 frame per read,
  and the firmware **programs the C011 by itself at boot**: Erase (`44`,
  mass), Write Memory No-Stretch (`32`) in 256-byte blocks with BUSY
  (`76`) polls, block 0 last, then Go (`21`) to `0x08000000`. The C011
  runs the GPU firmware (`gpu=app`), and `v` to 0x65 reads back
  `31 2E 33 2E 33 00` ("1.3.3") then `FF` padding. On 0.0.28 with the
  Get answer patched, every byte the GPU sent read `FF` (rsemu's wired
  target took the byte before honouring the clock stretch, **rsemu#193**);
  0.0.29 loads it when the stretch ends.
- **The scheduler quantum** (wltemu's `GPU_QUANTUM_NS`, gone since rsemu 0.0.32). With rsemu's
  default 1 ms quantum the two chips run in 1 ms turns, and on 0.0.29 the
  boot's first `v` read `FF`, the second "1.3.3", and in the self-test
  three `v`s 7 ms apart all read `FF` with the C011's own state unchanged
  (its command byte, response pointer and `I2C_ISR` as the boot left
  them: it never saw those transactions), so the self-test died in
  `gpu.py:222 get-version, ValueError` and the firmware then held the
  C011 in reset. The C011 serves I2C by polling (from the GPU image's
  code: one routine reads `I2C_ISR` for ADDR, STOPF, RXNE and TXIS in
  turn, executes a command at STOPF, and answers `FF` when it has nothing
  to send) and stretches SCL while it has not got round to it, which a
  1 ms turn makes 1 ms long. With a 20 us quantum on the Q board every
  `v` is answered on the first read, the self-test's GPU step draws the
  GPU's test pattern and asks "GPU Test okay?", and host time is no
  worse. Filed as [rsemu#215](https://github.com/rsemu/rsemu/issues/215) (the bridge cannot
  bring the target chip up to date while a stretch holds the bus), closed
  in 0.0.30. **On rsemu 0.0.31 (2026-12-10) the quantum is still needed**:
  with the default 1 ms and no listener on the bus, the 1.5.3Q factory
  self-test still dies in `gpu.py:222 get-version` (48 s of virtual time
  into `restore-qr.wlt`). Through `WLTEMU_GPU_I2C`, 30 s after reset: 1 ms
  and 250 us read `ff` for every `v`, 100 us and 20 us "1.3.3". The
  C011's cycle stamps show why: at 20 us it runs 1,207 cycles between the
  `v` write and the read that follows the STOP, and serves STOPF; at 1 ms
  only 166, and it has not executed the command when the read arrives.
  Filed as [rsemu#233](https://github.com/rsemu/rsemu/issues/233),
  **closed in 0.0.32: the STOP-GAP quantum is gone** and the Q runs on
  rsemu's default 1 ms. Checked 2026-12-10: the factory self-test passes
  its GPU step, and Reflash GPU reads "We have version: 1.3.3" from the
  GPU; through `WLTEMU_GPU_I2C` the first 40 s after reset carry the same
  125 transactions, the same bytes (`v` answered "1.3.3") at the same
  spacing in C011 cycles at 1 ms as at 20 us. Host time: the whole
  `reflash-gpu.wlt` from a blank unit (292 s of virtual time) took 1,523
  s at 1 ms and 1,659 s at 20 us (the two side by side, under the same
  load): the quantum is not what makes the Q slow, about 5x slower than
  real time either way. One thing the change of timing showed: in
  Advanced/Tools seven `down`s 200 ms apart (80 ms down) lost one at 1 ms
  and none at 20 us; from the same state at 20 us it lost the same one,
  so it is the firmware's phase, not the quantum, that drops a press
  that comes while the menu is still redrawing (as on the Mk3, "Pressing
  keys"). `reflash-gpu.wlt` now leaves 300 ms after each press, as a
  person following the cursor does. Whether a real Q drops such a press
  is an open question.
- **Stray pixels, traced** (2026-12-08). With the GPU running on 0.0.29
  the panel picked up runs of orange and purple stripes (the GPU's colours,
  `0xFD60` and the same bytes swapped) over text the main MCU drew: the
  PIN box, the first-seed story, the status bar, a typed passphrase
  (`passphrase.wlt` read "TRE?OR"). Not the handover (G_CTRL, G_BUSY and
  the pins read as gpu.md describes) and not the quantum (2 us draws the
  same). A probe on the ST7789's pins (a local rsemu build that printed a
  chip select rising mid-byte and every command) showed every GPU
  transaction cut: CS rose 5 bits into the command byte, 7 into the last
  parameter, 6 into the last pixel byte, and the ST7789 rejects a byte a
  CS break cuts short (ST7789VW §8.5), so the GPU's CASET, RASET and RAMWR
  were lost and its pixels (a byte out of step) went into the window the
  main MCU had set last. The cause is in the GPU image's code: its send
  routines wait for the SPI Tx FIFO to read empty (`FTLVL` = 00), not for
  `BSY`, then raise CS and D/C at once, so the last byte is still shifting
  (RM0490's FIFO: a frame leaves the FIFO when it starts). On silicon the
  margin is the core's own time to see `FTLVL` and store to the GPIO port,
  which includes its APB accesses: the C011's peripherals are behind an
  AHB-to-APB bridge (RM0490 §2.1), an APB transfer is two PCLK cycles at
  the least (AMBA APB, ARM IHI 0024 §3), and a Cortex-M0+ has no write
  buffer, so its store to `SPI_DR` waits too. rsemu's `stm32c011`
  template maps every peripheral straight into the core's space (a load of
  `SPI_SR` costs what an SRAM load does). With the template's APB
  peripherals behind rsemu's `amba.apb-bridge` and writes held (a local
  rsemu change) no byte is cut in a whole `passphrase.wlt` and the screens
  are clean; 0.0.29's bridge posts writes (a Cortex-M3/M4 write buffer),
  and posted it needs 4 cycles (3 still cut some). So wltemu derives the
  template with a 4-cycle posted bridge on the APB range
  (0x4000_0000-0x4001_FFFF; RCC, EXTI, flash and CRC are AHB, the GPIO
  ports the IOPORT), `gpu_template` in src/wallet/coldcard.rs, a
  STOP-GAP for rsemu#217. Then the PIN boxes, the stories, the status bar
  and the passphrase were clean, and the GPU's cursor sat where the
  firmware asks (`passphrase.wlt` passed). **rsemu 0.0.30 ships the C011
  behind its own AHB-to-APB bridge, with writes held as on a Cortex-M0+**
  (rsemu#217, closed), and wltemu's derived template is gone
  (`gpu_template` returns the shipped one).
- **Reflash GPU** (`b` + G_RESET back into the ROM bootloader; gpu.md),
  **passes on rsemu 0.0.32** (2026-12-10: "Reflashing...", then
  "Upgraded/reflashed. New version is: 1.3.3", `gpu=app` after; rsemu#237
  closed). First checked 2026-12-10 on rsemu 0.0.31 with `scenarios/coldcard-q1/reflash-gpu.wlt`
  (Advanced/Tools -> I Am Developer. -> Reflash GPU -> "We have version:
  1.3.3 / Continue?"). The firmware sends `b` (answered `OK`) and the
  C011 is reset within 10 ms (its RAM's zero-initialised variables are
  zero again; whether by its own reset request or by the G_RESET pulse,
  10 ms samples do not tell). **It fails**: the C011 comes
  back up in its application, `v` answers "1.3.3" 100 ms later, and the Q
  says "GPU Flash Failed! gpu.py:294". The application arms the ROM by
  setting `FLASH_ACR.EMPTY` (RM0490 Table 9 note 1: EMPTY forces a boot
  from system memory), and RM0490 §3.1.4 and §4.7.1 say a system reset
  leaves the flag alone (only option-byte loading updates it); rsemu's
  flash model reruns the empty check on every reset, so the flag is
  gone before the boot decision: [rsemu#237](https://github.com/rsemu/rsemu/issues/237).
  With a local copy of 0.0.31 that keeps EMPTY across a warm reset (and
  nothing else changed) the same run reports EMPTY set at the reset, the
  C011 boots its ROM, the Q shows "Reflashing..." and then
  "Upgraded/reflashed. New version is: 1.3.3". No stop-gap in wltemu
  was needed (the flag is inside rsemu's flash device); 0.0.32 keeps it. `FLASH_CR`, `FLASH_SR` and `FLASH_OPTR` are
  untouched by `b` (read through `WLTEMU_GPU_PEEK`).
- Diagnostics: `gpu=blank|rom|app gpu-pc=...`; `WLTEMU_GPU_PEEK=<hex>,...`
  reads words of the C011's address space.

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
  storage.md; slot B's SD_DETECT2 is PD4, card slot 1, behind the Q's SD
  mux). A card stays in across a replug. `wltemu::fat` puts files on
  an image and takes them off; the scenario steps are `card insert|eject|
  put|get|expect|save` and the CLI's `wltemu run --card` (docs/automation.md,
  "Cards"). Not modelled: the activity LED (SD_ACTIVE, PC7).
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
  (`scenarios/coldcard-mk3/usb.wlt`; first run on rsemu 0.0.27 plus local
  #160 and #165 fixes, 161 s of virtual time, about 3 min of host time,
  2026-12-06; passes on released 0.0.28 with 4.2.0 and 4.1.9, 2026-12-07). Each result is checked by wltemu's own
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
- **A multisig PSBT signed over USB** (same scenario, step 6; 2026-12-06,
  and on released 0.0.28 with 4.2.0 and 4.1.9, 2026-12-07): `multisig.psbt` (880 bytes, made offline by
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
  (`ckcc restore [FILE] [flag N]`, `drive::ckcc::Op::Restore`), and the
  Mk4 takes it on every factory release from 5.4.5 to 5.6.3
  (`scenarios/coldcard-mk4/usb-restore.wlt`, Mk4 above, restored on all
  seven). What the Mk3 can
  do is restore the same archive from microSD, and that runs:
- **The USB backup restored on a blank unit**
  (`scenarios/coldcard-mk3/restore-backup.wlt`, 2026-12-06; on released
  0.0.28 with 4.2.0 and 4.1.9, 2026-12-07): the blank unit (factory, PIN) is kept as a snapshot; the
  wallet is restored and backed up over USB exactly as in usb-backup.wlt;
  the snapshot is put back (`mypb` reports fingerprint 00000000); the
  archive goes on a card; Import Existing -> Restore Backup shows "Select
  file containing the backup to be restored, and then enter the password",
  the picker lists `backup.7z`, and the password is the twelve words read
  off the screen at backup time, entered in the Seed Word Nest Menu
  ("Word 1".."Word 12" at the top right) by `nest-pick`. Then
  "Decrypting...", "Saving...", "Success! Everything has been
  successfully restored". OK restarts the unit (a reset the firmware asks
  for; the keypad's line levels survive it since rsemu 0.0.28, #162);
  logged in with 12-3456, the main menu. Over USB `mypb` gives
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
- **USB enumerates since rsemu 0.0.31, and CatCard's own protocol
  answers.** On 0.0.30 the host read the device descriptor and set address
  1, then the read of the whole configuration was NAKed until the host's
  5 s timeout, on every try. Traced then (a local build printing endpoint
  zero's register writes and every IN token's verdict): CatCard answers
  its 118-byte configuration in one transfer, `DIEPTSIZ0 = 0x0010_0076`
  (`PKTCNT` 2, `XFRSIZ` 118), 120 bytes in the TX FIFO and `EPENA|CNAK`,
  which RM0351 §47.15.48 allows (`PKTCNT[1:0]`, bits 20:19; only
  `DOEPTSIZ0`'s is one bit, §47.15.53); rsemu masked both with one bit
  ([rsemu#228](https://github.com/rsemu/rsemu/issues/228), fixed in
  0.0.31). On 0.0.31 (2026-12-10), `scenarios/coldcard-mk3-catcard-usb.wlt`
  (CatCard 7.0.0-beta1 on the v3.0.6 bootloader, `image fw:7.0.0-beta1`
  and `bootloader fw:3.0.6`, both from the firmware cache) passes: at 45 s
  of virtual time CatCard shows "No PIN set" and is `39f2:0401
  configured`, and in CatCard's framing (docs/USB.md, "The protocol")
  `Ping` echoes "hello" and `Identify` answers protocol 2, board `mk3`,
  version `7.0.0b1`. **Then its ckcc mode**, driven on the keypad: PIN
  12-3456 chosen and logged in, New → 12 words from the TRNGs, the last
  page checked ("12 bacon") and the quiz answered off the OLED since
  2026-12-10 with `catcard-mk3.glyphs` ("Which is word 1?" and "Which is
  word 12?", three numbered choices each), "Mstr [5DB1E991]"; Settings → Hardware On/Off → USB mode → ckcc ("computers
  will see it as a Coldcard"), and the device re-enumerates as `d13e:cc10`.
  wltemu's own ckcc host then runs `ncry` v1 (`mypb` xfp 5db1e991), `vers`
  ("7.0.0b1 ... mk3"), `ping`, and the BIP-84 account xpub; the
  fingerprint, the master xpub and the account xpub are checked against
  the 12 words (read off the screen once; the seeded TRNGs draw them every
  run). 241 s of virtual time, 345 s of host time (rsemu 0.0.32).
- **The paired channel** (`ncry` v2, CatCard docs/USB.md, "The encrypted
  channel"), 2026-12-10 on rsemu 0.0.32:
  `scenarios/coldcard-mk3-catcard-pair.wlt` passes (122 s of virtual
  time, 168 s of host time). wltemu speaks the host side itself
  (`drive::catcard`: X25519, HKDF-SHA256, ChaCha20-Poly1305, checked
  against CatCard's own known-answer vector, code 398 660). Before the
  PIN, `PairCommit` is `NotNow`. After it the handshake runs, the device
  shows "Pair with this computer?" under the code, the scenario reads the
  code off the OLED (`catcard-mk3.glyphs`, below) and compares it with
  the one the host derived (545 099 on this machine seed) before pressing
  OK; the host's sealed `PairConfirm` is answered `Ok`. Sealed `Ping`,
  `Identify` (protocol 2, board `mk3`, `7.0.0b1`) and `HostInfo` come back
  sealed; a record with one tag bit flipped is answered `BadRequest` in
  the clear and the session is gone (the next sealed request is `NotNow`);
  a second handshake whose code the person refuses with X leaves the
  host's `PairConfirm` `Declined`.
- **The host-wallet commands** (CatCard USB.md, "Host-wallet commands"),
  2026-12-11 on rsemu 0.0.32: `scenarios/coldcard-mk3-catcard-host.wlt`
  passes (290 s of virtual time; 183 s of host time resumed from the
  wallet's prefix state, coldcard-mk3-catcard-wallet.inc, which the USB
  scenario shares). On the paired channel, as a desktop wallet: `HostInfo`
  (ten chains, Bitcoin with addresses, transactions and messages);
  `HostAddresses` answered on the device (the account, the chain
  checklist walked down to "Share these", "Share these? account 0"): a
  4,357-byte result paged out of `HostResult`, whose fingerprint, BIP-44,
  BIP-84 and BIP-86 account keys and first BIP-49/84/86 addresses are the
  12 words' (`btc`); a message by a key under an account not shown this
  session `Refused` ("the key was not shared this session") before any
  screen; `HostAddressAt m/84'/0'/0'/0/3`, then the same with `show`, the
  address read off the OLED (three lines of the 7x14 face) equal to the one
  the host was given; a BIP-137 message reviewed and signed, the signature
  verifying for m/84'/0'/0'/0/0's address; the sign blob for
  `coldcard-mk3-catcard-unsigned.psbt` (1,018-byte chunks, so sealed
  records over several reports) reviewed ("to 0.00060000 BTC") and
  approved: the signed PSBT finalizes, and the network transaction the
  device returns verifies against the output it spends and pays the
  60,000 sat; a second `HostAddresses` refused on the device: `Declined`.
  The steps (`catcard result`, `address`, `message`, `sign`) and the
  result's fields are in docs/automation.md. Not exercised: the other
  chains' addresses and signatures (wltemu has no Ethereum or Solana
  check of its own), typed data (not on the Mk3), "Allow during session".
- **Upgraded over USB** (CatCard USB.md, "The device takes a raw image",
  "Enumeration is not gated by the PIN; upgrades are"), 2026-12-11 on
  rsemu 0.0.32: `scenarios/coldcard-mk3-catcard-upgrade.wlt` passes (202 s
  of virtual time, 257 s of host time). CatCard 7.0.0-alpha5 (fetched like
  beta1) on the v3.0.6 bootloader: `Identify` in the clear says
  "7.0.0a5", state BLANK; an `UpgradeOffer` before the PIN is `NotNow` on
  its first report. After the PIN, `catcard upgrade fw:7.0.0-beta1` sends
  the DfuSe file's one element (850,944 bytes, unwrapped on the host as
  CatCard's tool does) as one message of 13,725 reports; the device stages
  it in the SPI flash, verifies it and answers `Ok` with its description;
  "Install firmware? / 7.0.0b1 2026-11-13 13:39 / dev key (not genuine)";
  OK, and the device reboots into the stock bootloader, which verifies
  ("Verifying"), warns ("Danger! Caution!": not Coinkite-signed) and
  installs; CatCard 7.0.0-beta1 asks for the PIN, `Identify` says
  "7.0.0b1", and the PIN chosen under alpha5 logs in (`Identify`:
  unlocked). Not exercised: `UpgradePacked` (deflated; wltemu has no
  deflate encoder), a downgrade or an anti-downgrade mark, an offer
  declined on the device.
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

Done in 0.0.28 (every Coldcard stop-gap for them removed from wltemu):
OCTOSPI's indirect write (#154), the L4S5's option bytes and
`FLASHSIZE_BASE` (#158), `stm32.sdio`'s polled receive (#160), EXTI levels
across a reset (#162), SysTick at HCLK/8 (#163), SPI DMA through DMAMUX
(#164), the firewall's snoop (#165), the L4/L4+ OTP area (#170), the
ST25DV's RF_ACTIVITY on GPO (#176), `stm32.sdmmc`'s polled receive (#177),
the L4+ AES (#179), the ST7789's glass and mount (#151, #99), and two
chips on one board with the I2C bridge and shared SPI (#184).

Open:

- Speed: since 0.0.26 the wired SPI clocks a frame per scheduler event
  (#124) and the RNG is an event only with `IE` set (#125), so the Mk3 runs
  faster than real time (30 virtual seconds of stock 4.2.0 in about 23 s of
  host time, against about x0.05 before). The v7-M JIT that 0.0.26 offers
  on the L4 boards (`param engine`) reaches the same state but runs at half
  the interpreter's speed on aarch64 hosts (#128), so the boards keep the
  interpreter. The Q with its GPU runs about 1.5x slower than without
  (the C011 polls its I2C and GPIO).
- Closed by rsemu 0.0.29 (2026-12-08): **#186** (the C011 chip template
  ships, with an NRST pad: wltemu uses it and wires G_RESET; the derived
  template STOP-GAP is gone), **#190** (`usb.dwc2` EPDIS after the store:
  `drop_early_epdisd` is gone), **#192** and **#193** (the C011's ROM
  bootloader framing and the I2C transmitter's stretch: the Q programs and
  starts its GPU, "The Q's GPU" above), **#197** (`st.tsc`: Mk3 v3.0.6
  runs its self-test), **#200** (SSD1309 scroll setups: the Mk5 board is
  an `ssd1309`).
- Two chips on one machine (the Q): the C011 polls its I2C and stretches
  SCL until it gets round to it, and with rsemu's 1 ms quantum the main
  firmware's transactions to it were lost; wltemu ran the Q at a 20 us
  quantum (`GPU_QUANTUM_NS`) until 0.0.32. [rsemu#215](https://github.com/rsemu/rsemu/issues/215)
  (closed in 0.0.30) lets a stretching target answer within the round it
  was addressed, but on 0.0.31 the default quantum still loses the read
  that follows a `v`'s STOP, with or without wltemu's `WLTEMU_GPU_I2C`
  go-between: [rsemu#233](https://github.com/rsemu/rsemu/issues/233)
  ("The Q's GPU" above), closed in 0.0.32: the quantum is gone.
- Closed by rsemu 0.0.30 (2026-12-10): **#217** (the C011 behind its
  APB bridge, writes held for an M0+: wltemu's derived template is gone),
  **#218** (the L4 DMA no longer re-arms a finished channel: Mk3 4.0.1 and
  4.0.2 pass their SPI NOR self-test, Mk3 above), **#215** (above, with #233).
- ST25DV: the -64K variant's memory size, settled (2026-12-10): DS13519
  rev 8 §1 gives the ST25DV64KC 8192 bytes of user memory in I2C mode
  (2048 four-byte blocks over RF), which is what rsemu's `st.st25dv`
  models for `density = "64K"`.
- Closed by rsemu 0.0.32 (2026-12-10): **#233** (a polled C011 target
  answers under the default quantum: the Q's 20 us quantum is gone) and
  **#237** (`st.flash` C0 keeps a software-set `FLASH_ACR.EMPTY` across a
  system reset: the Q's Reflash GPU passes). "The Q's GPU" above.
- Closed by rsemu 0.0.31 (2026-12-10): **#225** (`atmel.atecc` stamps a
  UART host's tokens with their frame's instant, `SwiSlave::token_at`: the
  SE1 tap forwards it and its STOP-GAP is gone, "Watching SE1"), **#228**
  (`usb.dwc2` reads `DIEPTSIZ0.PKTCNT` as two bits: CatCard Mk3
  enumerates, "Checked against CatCard Mk3").

## CatCard

`../coldcard/catcard` builds `out/catcard-{mk3,mk4-mk5,q1}.dfu`; `wltemu inspect`
reads them (one element at the app base, no bootloader element). It is the
bring-up firmware (PLAN §2.1).

**Releases.** CatCard publishes its images as GitHub releases of
`TibaneLabs/catcard` (v7.0.0-alpha1 to v7.0.0-beta1, 2026-12-10; four
builds per board: every chain or `-bitcoin`, with or without `-games`),
and wltemu's manifest lists them on every Coldcard model after Coinkite's
own (docs/firmware.md, "CatCard"), each checked against the asset's
digest. `image fw:7.0.0-beta1` is the plain build (every chain, no games);
a flavour is named by its file (`image fw:catcard-mk3-bitcoin-7.0.0-beta1.dfu`
via `--image`). The images carry no bootloader: a scenario takes the
stock one from a Coinkite release with `bootloader fw:3.0.6` (any
release's DfuSe file works: wltemu takes only the elements that cover
none of the image's bytes). A local build (`out/catcard-mk3.dfu`) is
given as a path, `--image`, with `WLTEMU_BOOTLOADER=<stock .dfu>` when
the scenario names no bootloader.

**The font.** `catcard-mk3.glyphs` is made from CatCard's own font tables
(`crates/catcard-ui/src/font/`, read at v7.0.0-beta1: X11 misc-fixed 4x6,
public domain, and zevv-peep 7x14, MIT), every printable ASCII glyph of
both faces cropped to its ink with its rise above the baseline: 186
templates, no two alike. The 35 glyphs learned earlier from emulator
renders of the quiz are all among them, bit for bit, so the tables are
what the OLED shows. Two more, the ✓ and ✗ key hints, were learned from a
render. In the tables `m` (`#.# ### #.# #.#`) and `n` (`##. #.# #.# #.#`)
differ; the earlier note that the 3-pixel face draws them alike is not
borne out by the face. Like the vendor fonts, it lives in
`~/.local/share/wltemu/glyphs/`, not in the repository. The Mk3's menu
reads with regions narrower than the scroll bar (x < 122), which
otherwise joins the lines. `catcard-q1.glyphs` is made the same way from
the Q build's faces (peep 10x20 and 7x14, 186 templates, no two alike) and
reads every glyph of CatCard's first screen on the Q board.

**CatCard on the Q board** (2026-12-10, rsemu 0.0.32, black-box): `image
fw:7.0.0-beta1` with `bootloader fw:1.5.3Q:factory` boots; at 60 s of
virtual time (271 s of host time) it shows "No PIN set / ENTER choose a
PIN" under its status bar ("SHIFT SYM CAPS MASTER"), USB `39f2:0401`
configured, genuine light red (dev-signed), and the GPU still blank
(`gpu=blank`).

The blank GPU is CatCard's behaviour, not the board's: read in its source
(`crates/catcard-fw/src/gpu.rs` at v7.0.0-beta1), CatCard never programs
the STM32C011 ("Its firmware update is not used either"). It only talks
to the co-processor's application at 0x65, to show the activity bar
during a blocking callgate call (`display::scroll_busy_bar`), and it
probes it the first time: G_RESET released, `v` polled 50 times 10 ms
apart; with no answer it logs "gpu: no answer at 0x65; no activity bar"
and draws its own sweep instead (`SWEEP_AT_LOGIN`). On a unit that left
the factory under stock firmware the C011 holds the stock application,
which CatCard would find; the emulated unit boots CatCard on a factory
bootloader with nothing ever written to the C011, so the probe finds
nobody, as it would on a real unit in that state. A CatCard run on a
unit whose C011 stock firmware programmed first (stock firmware, then
CatCard installed over it) is not exercised.

`scenarios/coldcard-q1-catcard.wlt` (2026-12-11) takes the Q further:
PIN 12-3456 chosen ("New PIN prefix", the anti-phishing words "carry
vast", the same words stock 1.5.3Q shows for the prefix 12 on this
machine seed: both come from SE1), confirmed, "Setting PIN", the login
(the words again, then the suffix) and the main menu (New, Scan QR,
Settings, Import, Utils, Help); New wallet, 12 words, "Create wallet?",
the entropy screens (SE1, SE2 and the S32's bytes), "Add your own?"
(device only), "Entropy OK", the 12 words read off the LCD (left of the
noise art, x < 250, scrolled a line a press) and checked as a valid
BIP-39 mnemonic, the quiz ("Which is word 11?", three numbered choices)
answered from them with `nth`, "Wallet created", and the master
fingerprint in the status bar checked against the words (`btc
fingerprint`). Not driven yet on the Q: USB (CatCard's protocol and
pairing as on the Mk3), signing, a card.
`catcard-q1.glyphs` reads every one of those screens since its `space`
went from 5 to 8 (the 7x14 face's word gaps are 8 columns, the 10x20
face's letters sit up to 7 apart: "prefi x" and "Col l ecti ng" before);
what it does not read are pictures (the status bar's USB mark, the menu's
icons).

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
  firmware's accounting would give 1024 (rsemu#27's comment §3.3). Read
  from CatCard's source since (ours; `catcard-pin`, `MAX_ATTEMPTS`): the
  13 is CatCard's own constant (gate18-pin-state-machine.md §8,
  `MAX_TARGET_ATTEMPTS`) and the 0 is `attempts_left` as the stock
  bootloader's gate 18 setup returned it, against the emulated SE1, on a
  blank unit. Whether a real blank unit's bootloader also says 0 needs a
  real unit. (7.0.0-beta1's login screens no longer show the count.)


## Open questions

- Whether a real Mk3 drops an OK pressed just as the bag-number story, the
  Choose PIN story or the anti-phishing words appear (the emulated one does;
  Mk3 above), and whether the first OK on the self-test's "All on?" is
  taken. Both need a real unit: the numpad driver only reports a key from
  a scan that an edge started while it was idle (input.md, "Interrupt
  model"), so a press that lands while the UI is still drawing is lost by
  design, and whether the emulated screens take as long to become ready as
  real ones turns on the emulated core's cycle timing, which nothing in the
  clean-room material measures. The scenarios press again, as a person
  does.

- The genuine light's own circuit (one bicolour LED on SE1's pin, or two
  LEDs; what lights while the pin is still an input): not in the
  clean-room material `[?]`. wltemu reports the pin's drive.
- What the STM32L4S5 returns at `0x1FFF7810`–`0x1FFF7827` and
  `0x1FFFF810`–`0x1FFFF827`. RM0432 rev 9 Figure 3 (memory map for
  STM32L4Rxxx/L4Sxxx) puts option bytes at `0x1FFF7800`–`0x1FFF780F` and
  `0x1FFFF800`–`0x1FFFF80F` and marks what follows "Reserved"; its flash
  tables (Table 6/7) put the option bytes at `0x1FF00000`/`0x1FF01000`, 16
  bytes each. So the first 16 bytes of each range are the option bytes'
  alias, which the boards model (rsemu#158); what silicon returns in the
  reserved 24 bytes after them is not documented. Only the world digest,
  and so the genuine light, depends on it.
- The Mk5 OLED's controller: an SSD1309 by its +12 V VCC, its 10 MHz SPI
  and the seven-parameter `29h` its bootloader sends (rsemu#200; the board
  is `ssd1309` since rsemu 0.0.29), but no BOM or datasheet ties the part
  to the board yet `[?]`. A real Mk5 would show whether the top row ever
  carries a stray line (on an SSD1306 the `7Fh` would set start line 63
  there too).
- How the Mk3 ties MARK2 (PA10) low, a resistor or a hard tie (the board
  pulls it down: 3.0.6 reads it to tell a Mk1 from a Mk2/Mk3, above). A
  real Mk3 on 3.0.6 would also show whether its PIN entry is as slow to
  redraw as the emulated one (two steps ~650 ms apart).
- The Q's SD_MUX (PC13): what holds the select while the pin is an input
  (the board assumes a pull-down [?]), and the mux part.
