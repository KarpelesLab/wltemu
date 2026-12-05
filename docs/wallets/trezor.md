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
virtual time each, rsemu 0.0.25 (re-run 2026-12-05; on 0.0.24 the only
difference was 1.8.0 – 1.9.3, blocked by rsemu#107):

| firmware | bootloader | result |
|---|---|---|
| 1.3.6 – 1.4.2 | none carried: direct boot, or 1.4.0 supplied | home screen ("Go to mytrezor.com"); identical picture both ways. USB stays soft-disconnected within 10 s (open question) |
| 1.5.0 – 1.6.0 | direct boot, or 1.4.0 supplied | home screen, USB `534C:0001` enumerates |
| 1.6.1 | 1.4.0 (carried) | home screen, USB enumerates |
| 1.6.2 – 1.7.3 | 1.5.0, 1.5.1, 1.6.0, 1.6.1 (carried) | home screen, USB enumerates |
| 1.8.0 – 1.14.3 | 1.8.0, 1.10.0, 1.11.0, 1.12.1 (carried) | home screen ("Go to trezor.io/start"), USB `1209:53C1` enumerates |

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
- USB: the shared host (`wallet/usb.rs`) enumerates the OTG FS device
  (reset, device descriptor, `SET_ADDRESS`, configuration,
  `SET_CONFIGURATION`) and then moves 64-byte packets on the first IN/OUT
  endpoints through `usb_send`/`usb_take`; `usb_ready` says when it is
  configured. The Trezor wire protocol on top runs end to end: trezorctl
  drives the stock firmware through the UDP bridge (*Scenarios* below).
- The option bytes are rsemu's (`eflash.options`, the factory values, and
  what `OPTCR` programs since). Not modelled: VBUS sensing, the bootloader's write protection as the MPU enforces it
  (rsemu's MPU is used as is, not checked against this firmware).

### Scenarios: real work, end to end

`scenarios/trezor-t1b1/` (README there; plan for every wallet in
docs/scenarios.md). Stock firmware, its stock bootloader, trezorctl 0.20.2
over the UDP bridge (`bridge udp:0`), the buttons pressed by the script, the
OLED read with a learned glyph font, and every result checked by software
that is not Trezor's (embit, a secp256k1 of our own, Bitcoin Core).

On 1.14.3 (2026-12-05, rsemu 0.0.24, `seed 1`):

| scenario | result | virtual time | what was checked |
|---|---|---|---|
| `onboarding.wlt` | **pass** | 17.8 s | `device setup` generated a seed on the device; both passes of the 12 words read off the OLED agree; they are a valid BIP-39 mnemonic and derive the `m/84h/0h/0h/0/0` address the device reports |
| `restore.wlt` | **pass** | 25.3 s | "abandon ×11 about" through the matrix recovery (about 50 grids read and answered); the BIP-84/BIP-44 vector addresses and the BIP-84 account zpub; embit derives the same |
| `passphrase.wlt` | **pass** | 28.7 s | "enable passphrase protection?" confirmed on the device; `TREZOR` typed on the host, the device's "Access hidden wallet?" and its display of `TREZOR` read and confirmed; the address is the BIP-39 vector's `1PEha8dk5Me5J1rZWpgqSt5F4BroTBLS5y` (embit agrees), not the empty passphrase's `1LqBGSKu…` |
| `sign-btc.wlt` | **pass** | 26.5 s | regtest: the payment screen ("1 REGTEST to" and the address) and the fee screen read and confirmed; Bitcoin Core `testmempoolaccept` allowed it and mined it; embit verified the outputs, the fee and the witness signature against the spent key |
| `sign-message.wlt` | **pass** | 26.1 s | the address screen read and confirmed; the compact signature recovers to `1LqBGSKu…` over the message (tools/verify.py) |

Across releases (`wltemu matrix`, `restore.wlt`, 12 jobs):

| firmware | result | why |
|---|---|---|
| 1.9.4 – 1.14.3 (16 releases) | **pass** | the whole restore, vector addresses and zpub |
| 1.8.0 – 1.9.3 | fail on 0.0.24: the device never answers `PINGPING` | the storage failure of rsemu#107 stopped the firmware before USB. Fixed in 0.0.25 (they boot and enumerate, version matrix above); the scenario not re-run yet |
| 1.5.0 – 1.7.3 | fail: no "recover the device?" | the firmware boots, enumerates and answers `Initialize` with `Features` over the bridge, but trezorlib refuses it: "Your Trezor firmware is out of date" (0.20.2, and 0.12.4 too). A host-tool limit, not the emulator |
| 1.3.6 – 1.4.2 | fail: `wait-for-emulator` times out | USB stays soft-disconnected (the open question above) |

What the scenarios found about the emulation: nothing wrong on the Model
One. USB enumeration, the interrupt endpoints, the TRNG, flash storage
(settings, the seed, passphrase protection surviving across commands) and
the OLED all behaved as the firmware and trezorctl expect, through flows of
several hundred USB packets. On rsemu 0.0.25 screen swipes ran about 60×
slower than real time (a scheduler round per SCK half-period, rsemu#124);
since 0.0.26 a wired SPI frame is one event and swipes cost no more than
other screens. The Model One now runs at about ×0.46 (1.13.1, 10 virtual
seconds in 21.9 s), all of it instruction execution, a quarter of that in
the interpreter's MPU check (rsemu#127).

### Workarounds in wltemu

None since rsemu 0.0.25, which has the option bytes (#94), the `gnd` rail
the buttons are wired from (#96), `SET_ADDRESS` taking effect after its
status stage on the `f4` `dwc2` (#98), and the F2 flash stalling an access
during a program (#107).

## Model T (T2T1)

`machines/trezor-t2t1.board` on rsemu's `stm32f427`; `src/wallet/trezor/t2.rs`
(machine builder in `trezor/board.rs`, byte-capable stub in `trezor/direct.rs`).

**Status: runs.** Every release tried reaches its home screen through the
stock bootloader the manifest names (2.1.8 to 2.13.1; 2.0.5 with bootloader
2.1.0) and draws on the RNG. USB enumerates (`1209:53c1`, the shared host in
`trezor/usb.rs`, as on the Model One) and the touch screen drives the UI: on
2.13.1, `Initialize` answers `Features`, `ResetDevice` puts up "Create
wallet" (a `ButtonRequest`), and a tap on CREATE WALLET starts it
("Processing… Done"), a tap on the cancel button answers `Failure`
("Cancelled"); 2.3.6 does the same. `cargo test` boots a synthetic image
through the stub; with `WLTEMU_T2T1_BIN` and `WLTEMU_T2T1_BOOTLOADER` it
checks a release's home screen and that cancel round trip.

For the trezorctl scenarios (onboarding, restore, passphrase, signing), the
board offers what the Model One does: `Wallet::usb_send`/`usb_take` move
64-byte packets on the firmware's first IN/OUT endpoints (the interface
trezorlib's transports frame), and `InputEvent::Touch` in display pixels. A
UDP bridge needs nothing Model-T-specific. Taps must last about 100 ms of
virtual time (the controller reports every 16 ms).

Through the UDP bridge (2.13.1, bootloader 2.1.16, `bootloader auto` in a
scenario): trezorctl 0.20.2 connects and `get-features` answers; `device
setup` runs to the end of wallet creation: after the CREATE WALLET tap the
device shows "Processing… Done" and **does** send `EntropyRequest`, about
10 s of virtual time later; with trezorctl's default entropy check, each
`EntropyCheckReady` round costs another ~35 s of "Processing" (so `-e 0`
in scenarios). "Wallet created successfully / BACK UP" follows, ~50 s after
the tap. Black-box profile of that "Processing" (`WLTEMU_PROFILE=1 wltemu
script`, PC sampled with the `diag` step): 56 of 60 PC samples sit in one
loop that polls GPIOD (1.57 M reads: PD12, the TE stand-in, `wltemu.square`
at 60 Hz), while the FMC sees about two full-screen redraws a second. Open
question: whether the real device spends its "Processing" the same way (it
is far quicker on hardware), i.e. whether TE's timing or the panel's frame
counter is what the firmware waits on too long. Measured with the 60 Hz
stand-in; since rsemu 0.0.25 TE is the ST7789's own (59.3 Hz at its reset
timing, ST7789VW §9.2.18), not re-measured.

### Boot

Two paths, chosen by the bootloader given (`WLTEMU_BOOTLOADER`, or
`wallet::open_with`):

1. **Stock bootloader** (`bootloader-t2t1-<v>.bin`, docs/firmware.md): it
   goes in sector 5 (`0x08020000`, vectors after its 0x400-byte header) and
   checks and starts the firmware itself. The boardloader is not published,
   so sector 0 holds our stub, which leaves the state bootloaders 2.0.2–2.1.16
   were seen to need (`t2::boardloader_handoff`: clocks, FMC pins and NE1,
   the panel awake, the FPU on) and enters the bootloader. Lower fidelity in
   the boardloader only.
2. **Direct boot** (no bootloader given): the stub enters the firmware with
   `t2::HANDOFF`, which adds the RNG and SysTick. No signature check, no
   bootloader screens, and 2.4+ do not survive it (below). `diag` names the
   path on every line.

The OTP must program: the bootloader and firmware keep monotonic version
counters there (the bootloader's in block 2), and an unwritable erased OTP
reads as "Firmware downgrade protection" to the firmware.

### Version matrix (7 s of virtual time each)

Re-run on rsemu 0.0.25 (2026-12-05), same results. With the bootloader,
every firmware row also reaches USB configured. The real TE output needed one
change in the boardloader stand-in: bootloaders 2.1.4 and 2.1.8 wait on TE
without sending `TEON` themselves, so with no pulse (an ST7789 drives TE
only after `TEON`, §9.1.27) they stayed on a black screen. The stand-in now
sends `TEON` (TEM = 0) after `SLPOUT`, as the real boardloader presumably
does [?].

| firmware | bootloader (manifest) | result |
|---|---|---|
| 2.0.5 | 2.1.0 (2.0.0 not published) | home screen |
| 2.0.5 | 2.0.2, 2.0.3 | stays in the bootloader, black screen |
| 2.1.8 | 2.1.0 | home screen |
| 2.3.6, 2.4.3, 2.5.3, 2.6.4, 2.7.0 | 2.1.4 | home screen |
| 2.8.10, 2.9.4 | 2.1.8 | home screen |
| 2.11.1, 2.12.5, 2.13.1 | 2.1.16 | home screen ("NO USB CONNECTION") |
| 2.0.5 – 2.3.6 | direct | home screen |
| 2.4 – 2.7 | direct | "drbg_initialized" fatal from the first SysTick tick |
| 2.6 – 2.13 | direct | "Invalid bootloader header" (sector 5 is erased) |

### Board facts and how each was established

All black-box, from published images running here (MMIO profiles, register
dumps, the PC and fault registers, and what the firmware draws):

| fact | evidence |
|---|---|
| The image goes at `0x08040000` (vendor header), vector table at `+0x1600` | absolute pointers in the code land on strings at the file offset that base implies; the reset vector falls in the code |
| Only the first 768 KiB go there; the rest at `0x08120000` (bank 2, sector 17) | in 2.13.1, 10048 pointers into bank 2 land on a string start with this split, 401 contiguous or with any other gap; without it 2.3.6 dereferences erased flash and 2.9+ take MemManage faults in bank 2 |
| Panel: ST7789V-class on FMC NE1, 8-bit, D/CX on A16 | the firmware's `BCR1` (`MWID` = 8 bit), its writes at `0x60000000`/`0x60010000`; the picture is right |
| Panel TE on **PD12** [?] | the firmware polls GPIOD before each frame; with a 60 Hz pulse on PD12 it draws, on PD3/6/13 it does not. The pulse is now the ST7789's own TE (rsemu 0.0.25) |
| Touch: FT6x06-class at 0x38 on **I2C1** (PB6/PB7, AF4) | the only I2C it sets up; it writes `G_MODE` (0xA4) = 0 (polling) |
| Touch /INT on **PC4** [?] | input with pull-up; with /INT wired there a touch starts the register reads (2.3.6 polls `IDR` in polling mode; 2.13.1 sets trigger mode and takes the rising edges on EXTI4, `EXTICR2` = PC) |
| microSD on SDIO (PC8–PC12, PD2, AF12) | the pins it configures |
| USB on OTG HS (PB14/PB15) | it clears the HS core's FIFO RAM and configures PB14/PB15 |
| DMA2D in use | the bootloader and later firmware draw through it |
| The core runs at 180 MHz on later releases | 2.13.1 programs SysTick's reload for 180 000 cycles a millisecond (rsemu's board runs at 168 MHz) |

### Not working yet

- Direct boot of 2.4+ (above). With a bootloader these boot.
- No backlight model; the FT6x06's reset line and PC5's function are unknown.

### Stop-gaps in wltemu

None since rsemu 0.0.25. The OTP area (programmable), the device signature,
USB OTG HS (bus `usbhs`) and DMA2D are the `stm32f427` machine's (#101,
#102); TE is the ST7789's own output, given its 10 MHz oscillator by an
edit in `t2.rs` (#99); and an edge on the touch /INT reaches EXTI4 through
`gpioc.in4` (#116). The `wltemu.*` stop-gap classes are gone.

## Safe 5 (T3T1) and Safe 3 rev. B (T3B1): first look

Not built. What was established black-box (no `.board` yet):

- Images run from `0x0C050000`, the STM32U5's **secure** flash alias (vector
  table at +0x800 on the Safe 5, +0x600 on the Safe 3 rev. B; initial SP
  `0x30038000`, secure SRAM). So the firmware runs with TrustZone enabled
  (`TZEN = 1`), which rsemu's `stm32u585` does not model (it is `TZEN = 0`,
  secure aliases unmapped).
- With the secure aliases mapped by hand, a `secure-only` core and a stub
  starting the RNG, Safe 5 2.7.2 runs and then touches, unmapped: the OTP at
  `0x0BFA0000`, **GPDMA1** (`0x50020000`), **DMA2D** (`0x5002B000`), the
  **FMC** registers (`0x520D0400`) and **FMC bank 1** (`0x60000000`,
  `0x60010000`): the display is an 8080 panel on the FMC with D/CX on A16, as
  on the Model T.
- Bootloaders are published for both (docs/firmware.md).
- rsemu#117 asked for the TrustZone-enabled U585 with these blocks. rsemu
  0.0.25 has it as `stm32u585-tz`, with GPDMA1, DMA2D, the FSMC, the OTP
  area and GTZC; not tried here yet. A `.board` per model can now follow the
  Model T's.

## rsemu work

- STM32U585 with TrustZone (`stm32u585-tz`, rsemu 0.0.25): try the Safe 5
  and Safe 3 rev. B on it; audit OCTOSPI and the display path.
- Done, in 0.0.25: Model One rsemu#94, #96, #98, #107; Model T #101, #102,
  #99 (TE), #116.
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
- Model T: what its boardloader really hands over (the stand-in's table is
  what bootloaders 2.0.2–2.1.16 were seen to need); why bootloaders 2.0.2 and
  2.0.3 stay on a black screen; what a bootloader leaves in SysTick for
  direct boot of 2.4+; PD12 (TE), PC4 (touch /INT) and PC5 against a
  schematic or teardown; the crystal (8 MHz assumed); the touch panel's
  mounting transform.
- Safe 3 rev. A MCU part.
- Safe 7 MCU part, display resolution, BLE part.

## Wire protocol

wltemu speaks the Trezor wire protocol itself (`wltemu::drive::trezor`,
the `trezor` scenario steps in docs/automation.md); no host tool is needed.
The schema, every message type, field and enum, is learned black-box from
the published Model T 2.13.1 image by `tools/trezor-schema/extract.py`
(layout and evidence: `tools/trezor-schema/FORMAT.md`), and turned into
`src/drive/trezor/schema.rs` by `gen.py`:

```sh
python3 -I tools/trezor-schema/extract.py trezor-t2t1-2.13.1.bin /tmp/s.json
python3 -I tools/trezor-schema/gen.py /tmp/s.json > src/drive/trezor/schema.rs
```

412 messages (274 with wire ids), 1403 fields, 60 enums. The wire ids match
live traffic; tags and types agree with the Model One 1.14.3 image's nanopb
tables wherever both define a field (`t1check.py`). Notes:

- `TxAck` (wire 22) has no definition of its own: `TxAckInput`,
  `TxAckOutput`, `TxAckPrevMeta`, `TxAckPrevInput`, `TxAckPrevOutput` and
  `TxAckPrevExtraData` all travel as 22, and the device reads whichever it
  asked for.
- A few fields exist only in the Model One image (Initialize 2, ResetDevice
  5, SignTx 7, Features 17, ApplySettings 1 and 5, RecoveryDevice 4); their
  names are not in it (nanopb keeps none), so they decode as `#n`.
- `sint32` as zig-zag is inferred by symmetry with `sint64` (Stellar amounts
  on the Model One confirm the latter).
- The extractor finds the frozen enum modules by name only in 2.13.1 so far.

