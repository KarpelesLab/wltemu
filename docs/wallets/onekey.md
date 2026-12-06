# OneKey

OneKey publishes its firmware source, but **its licence is not yet
established**: the GitHub API reports "Other", and the Classic line derives
from Trezor's GPL-3.0 code. Until someone records the licence finding here,
treat the source as GPL: do not read it (CLAUDE.md). Everything below was
learned black-box: from the published images' headers and vector tables, a
scan of the 32-bit constants they hold (peripheral base addresses, compared
against the ST reference manuals' memory maps; no code was decoded), and
what the firmware does when it runs in the emulator (which registers and pins
it programs, which buses it drives, what it draws).

## Status

| model | status | what runs | where it stops |
|---|---|---|---|
| Classic | **onboarding, to the recovery phrase** | the stock **bootloader 2.0.0** (from the `classic-boot` updater) hands over to **application 3.12.0**, which talks to its SE (I2C1, PB8/PB9, 0x10) through the `onekey.thd89` model and draws its first onboarding screen, the language choice ("English" / "简体中文"), about 12 s in; `ok` (PC2) then walks the onboarding to a freshly generated 12-word recovery phrase, one word per screen (a valid BIP-39 mnemonic), and `back` (PA1) goes back | `up` and `down` (not found yet), which the word check after the recovery phrase needs. Before rsemu#159 was worked around, the floating buttons read as held and kept it in its bootloader |
| Classic 1S | **bootloader and application run** | the stock **bootloader the 3.21.0 application carries**, then (SE state `55`) the 3.21.0 application, which draws its logo and walks the SE handshake (state, version, two `F5` reads), then asks the BLE co-processor for its version | the co-processor's answer (its format is open): "FATAL ERROR, Expr: ble_get_version…". Before the rsemu#153 stop-gap the bootloader never reached the SE and the OLED stayed blank |
| Pro | boots | the published **bootloader 2.8.4** (direct-booted: no boardloader is published) | it reads `RCC_CR`, `CFGR`, `D1CFGR`, writes nothing, and then polls `LTDC_CDSR` (0x50001048) for ever (traced: ~900 000 reads in 300 ms) with the LTDC's clock off: it relies on the unpublished boardloader to have set up the clocks, the display pipeline and (presumably) SDRAM. The direct-booted 4.21.0 application does the same |
| Touch | boots | the published **bootloader 2.5.2**: clocks, a USART, a timer | it settles at one PC with no peripheral access (cause open). The direct-booted 4.12.0 application touches QUADSPI (20 reads, 12 writes) and then stops at one PC as well: an external flash is probably expected [?] |

The Classic's language screen (`OneKey::open_with_bootloader("onekey-classic",
classic.3.12.0…, classic-boot.2.0.0…)`, 16 s; 128 x 64, two pixel rows per
line):

```
| ▄▄██████████████████████████████████████████████████████████████████████████████████████████████████████████████████████████▄▄ |
|▄████████████████████████▀▄▄▄▄███████▄ ██████████████ █████ ███████████████████████████████████████████████████████████████████▄|
|█████████████████████████▄▀▀▀██▀▄▄▄▀██ ██▀▄▄▄▀█▀▄▄▄█▄ ▄▄███ █████▄▄▄ █ ▄▄▀█▀▄▄▄ █ ██ ██▄▄▄ █▀▄▄▄ █▀▄▄▄▀█████████████████████████|
|█████████████████████████████ █ ▄▄▄▄██ ██ ▄▄▄▄█ █████ █████ ████▀▄▄▄ █ ██ █▄▀▀▀ █ ██ █▀▄▄▄ █▄▀▀▀ █ ▄▄▄▄█████████████████████████|
| ████████████████████████▄▄▄▄███▄▄▄▄██▄▄██▄▄▄▄██▄▄▄███▄▄███▄▄▄▄██▄▄▄▄█▄██▄██▀▀▀▄██▄▄▄██▄▄▄▄██▀▀▀▄██▄▄▄▄████████████████████████ |
|   ▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀▀   |
|                                            ▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄▄                                            |
|                                            ███▀▀▀▀▀████████████▀▀███▀███████▀██████                                            |
|                                            ███ █████▀▀▀███▀▀▀▀██ ██▀▀██▀▀▀▀█ █▀████                                            |
|                                            ███ ▄▄▄██ ██ █ ███ ██ ███ █▄▀▀▀██ ▄█ ███                                            |
|                                            ███ ▀▀▀▀█ ██ ██▄▄▄ ██ ▀██ █▀▀▀▀▄█ ██ ███                                            |
|                                            ███████████████▄▄▄██████████████████████                                            |
|                                            ▄▀▀█▀▄▀█▀   █  █        █        ▀▄                                                 |
|                                             ▀ ▄███▀█ ▄█ ▀██▀▀▀ █▀▀▀█▀▀▀█ ▀▀█▀▀▀█▀▀                                             |
|                                             █ █▄▄█ █  █ ▄▀█▀▄  █▄▄▄█▄▄▄█   ▀▄ ▄▀                                               |
|                                             █ █▄▄█ █  █▀ ▀█▀ ▀     █        ▄▀▄                                                |
|                                             ▀     ▀▀  ▀   ▀        ▀     ▀▀▀   ▀▀▀                                             |
|                                                                                                                   ▄▄▄▄▄▄▄▄▄▄   |
|                                                                                                                   █████▀▀█████ |
|                                                                                                                   ██████▄ ▀████|
|                                                                                                                   ██▄▄▄▄▄  ▄███|
|                                                                                                                   █████▀ ▄████▀|
|                                                                                                                   ██████████▀▀ |
```

Tests: `tests/onekey_boards.rs` (synthetic images in CI, a save/load round
trip; real releases, which check the Classic application's first SE command
and the 1S's walk to its co-processor, with
`WLTEMU_ONEKEY_CLASSIC1S`, `WLTEMU_ONEKEY_CLASSIC` + `WLTEMU_ONEKEY_CLASSIC_BOOT`,
`WLTEMU_ONEKEY_PRO` + `WLTEMU_ONEKEY_PRO_BOOT`).

## Classic onboarding (observed)

With the SE model answering and `ok` (PC2) pressed for each step
(`classic.3.12.0` on `classic-boot.2.0.0`; times are emulated, from
power-on):

| when | screen |
|---|---|
| ~12 s | "Select language": "English" (selected), "简体中文"; a → at the bottom right |
| `ok` (held 1 s) | "Press … key to go back / Press … key to continue" |
| `ok` | "New to OneKey? Follow these steps to set up your wallet. …" |
| `ok` | a menu: "Create new wallet" (selected), "Import wallet", a ∨ below (`back` returns from here) |
| `ok` | "Create new wallet: generating a new … recovery phrase" |
| `ok` | "12 words" / "24 words" choice, 12 selected |
| `ok` | "The next screen will display 12 words. Write down …" |
| `ok` ×12 | "Word #1" … "Word #12", one word per screen in a large font |
| `ok` | "Next, check the 12 words again" |
| `ok` | the words as a scrolling list ("1. canvas … 4. adapt", a scroll bar) |

The words come from the MCU: no SE command is sent while they are generated
and shown. One run's twelve, read off the screen (`canvas problem relax adapt
drip monster learn scan payment purity resource steak`), are a valid BIP-39
mnemonic: the checksum of their 128-bit entropy (`21b56ed4…cade6a`) matches
(checked with the English word list). The list screen needs `down` to
scroll, which is not found yet, so the flow stops there.

## Identifying the MCUs

| image | header | linked at | initial SP | vectors | MCU |
|---|---|---|---|---|---|
| `classic.3.12.0`, `classic-boot.2.0.0`, `mini.*` | `TRZF`, tag `T1B1` (`MINI` magic for the Mini) | 0x08010000 | 0x2001FFF8 (128 KiB) | 16 + **81** | STM32F2 (F205-class: 81 IRQs is the F2's table, RM0033 Table 25). 772 KiB of code from 0x08010000: a **1 MiB** part (F205RG/VG) |
| `classic1s.3.21.0` | `TRZF`, tag `C2B2` | 0x08010000 | 0x2002FFF8 (**192 KiB**) | 16 + **91** | STM32F42x/F43x: 91 IRQs ends at DMA2D (RM0090 Table 62), 192 KiB contiguous SRAM is SRAM1+2+3, and 1.5 MiB of code from 0x08010000 needs the 2 MiB part. A Cortex-M4F, not the M3 the catalog first assumed |
| `touch.4.12.0` | `OKTV` (0x600) + `OKTF` | 0x08060000 | 0x20020000 (DTCM top) | 16 + **150** | STM32H7 (RM0433 Table 145's 150 vectors). The code holds GPIOK, DSI, LTDC, DMA2D, MDMA, QUADSPI, FMC/SDRAM, DCMI and JPEG constants |
| `pro.4.21.0` | `OKTV` (0x600) + `TC2F` | 0x08060000 | 0x20020000 | 16 + **150** | STM32H7, as the Touch; the image is 3.9 MiB, more than the 1.6 MiB of flash above 0x08060000, and its pointers stop at 0x081C0000: the rest (translations, fonts: no absolute pointers into it) is placed elsewhere by a mechanism not yet seen |
| `pro.bootloader.2.8.4` / `bootloader.2.5.2` (Touch) | `TC2B` / `OKTB`, 0x400 | 0x08020000 | 0x20020000 | 16 + 150 | STM32H7 |

How: the link address is the base at which the most 32-bit words point at
the starts of strings in the image (e.g. 8381 hits at 0x08060000 for the Pro,
4918 at 0x08010000 for the Classic 1S). The vector count is the run of
odd code addresses after the initial SP. The H7 images keep a 47-entry table
at +0xA00 and the full one at +0xC00 (1 KiB aligned, which a 166-entry VTOR
needs).

**Exact part numbers are still open** (`[?]` in the catalog): F427 vs F429 vs
F437/F439 for the 1S (the CRYP/HASH constants are few, so no conclusion),
H743 vs H747/H757 for Touch and Pro (DSI constants are present; DSI exists only
on H747/H757). The emulator boards use rsemu's `stm32f427`, `stm32f205` (with
1 MiB) and `stm32h743`.

## Boot chains, and what each board does

- **Classic 1S**: no bootloader asset is published, but the application
  carries the 64 KiB bootloader it installs at 0x08000000 (a vector table for
  0x08000000 at file offset 0x8D174, zero-padded to exactly 64 KiB, just after
  a "Bootloader update" string). The board programs it and the real chain runs
  from reset.
- **Classic**: the bootloader is published only inside `classic-boot.2.0.0`,
  an updater application (`TRZF`/`T1B1`) that carries it after its own code.
  `OneKey::open_with_bootloader` takes it from there (from its vector table to
  the end of the file: where it ends is not marked). Through `wallet::open`
  (one image) the application is direct-booted instead (below).
- **Touch / Pro**: the bootloader is published (`TC2B`/`OKTB`, 1 KiB header,
  linked at 0x08020000); the boardloader at 0x08000000 is not. The board boots
  the bootloader through its own vector table (reset `VTOR` = 0x08020400).
- **Direct boot** (Classic without its bootloader, Touch/Pro without theirs):
  reset `VTOR` points at the application's own vector table.

**Declared stand-in.** Code that runs first without its real predecessor
reads the RNG without enabling it, and spins for ever on a disabled RNG. The
board sets `RCC_AHB2ENR.RNGEN` and `RNG_CR.RNGEN` (bus writes before the first
instruction) on the Classic when direct-booted and on Touch/Pro always. This
is the emulator doing a step the device's earlier stage does; it is named in
`src/wallet/onekey.rs` (`stand_in`). Nothing else is pre-initialised.

## Board wiring (observed)

From the GPIO mode/AF registers the bootloaders program, and the buses they
drive. Classic and Classic 1S bootloaders program the same pins:

| function | pins | evidence |
|---|---|---|
| OLED 128x64 | SPI1: SCK PA5, MOSI PA7 (AF5); D/C PB0; RESET PB1; CS PA4 on the Classic (output), none configured on the 1S | ~1 KiB per frame over SPI1; the Classic's picture is right through rsemu's SSD1306 |
| secure element | 7-bit address **0x10**: Classic 1S I2C1 on PB6/PB7 (AF4), Classic I2C1 on PB8/PB9 (AF4, the application only) | the 1S bootloader's first transfer after the display; the Classic application's first I2C transfer |
| second I2C | I2C2 PB10/PB11 (AF4) | initialised by both bootloaders, not addressed during boot |
| BLE co-processor | USART2 PA2/PA3 (AF7) | the Classic bootloader sends `5A A5 00 04 cc 01 01 ss` frames (cc = 04, 06, 05; ss = a checksum) and gets no answer |
| USB | OTG FS PA11/PA12 (AF10) | enumeration set-up |
| outputs | PA0, PB13, PC4, PC9 | function unknown |
| buttons | PC2, PC3, PC5 (internal pull-ups), switches to ground | below |
| pull-down input | PC11 | function unknown |

**Buttons.** Two of the four are found, on the Classic application's
onboarding (from a checkpoint at its language screen, one candidate per run):

| button | pin | evidence |
|---|---|---|
| `ok` | PC2, internal pull-up | each press moves on a screen (language → … → the recovery words, one per press) |
| `back` | PA1, no internal pull (an external pull-up [?]) | on the "Create new wallet / Import wallet" menu, goes back to the screen before |
| `up`, `down` | not found | on that menu, nothing else moves the selection: not PC3, PC5, PA6, PA8, PA9, PC0, PC1, PC6-PC8, PC10, PC12 (pulled low one at a time). Left: PC11 (the firmware gives it a pull-down: an active-high switch [?]; one experiment with it tied to `vcc` stopped the flow after one `ok`, inconclusive), PC13-PC15 |

PC2, PC3 and PC5 are the only inputs the firmware gives an internal pull-up.
rsemu ignores a pull-up on an unwired pin (**rsemu#159**), so they read low:
on the Classic, its bootloader then never left its own screen (the "stays in
its bootloader" of earlier notes). Held one at a time at power-on, only PC5
keeps the bootloader there. The boards wire each pin's `p{n}` into the
keypad net with `pull = "none"`, so the pad's own pull-up holds it high and
a press pulls it low; PC3 and PC5 are labelled `c3` and `c5` until their
function is known. The application reads GPIOC at about 600 Hz and GPIOA at
about 160 Hz (MMIO counts on the language screen), and not GPIOB. A press is
not taken at every moment: a 300 ms `ok` at 14.0 s on the language screen
did nothing where one at 13.0 s worked [?]. The Classic 1S configures the
same pins and gets the same wiring [?].

The firmware also polls inputs it gives no pull (PA1, PA4 on the 1S, PA6,
PA8, PA9, PC0, PC1, PC6-PC8, PC10, PC12). Left floating they read low and the
1S bootloader waits on them for ever, so the boards pull them up [?]. With the
pull-ups the Classic bootloader draws a battery icon instead of a USB plug:
one of the GPIOC pins senses power [?].

## Secure element

Releases include the SE application (`thd89_app_*.enc*.bin`), encrypted. It
cannot run as code in the emulator, so `onekey.thd89`
(src/wallet/onekey/thd89.rs) is a **protocol-level model**, learned from what
the firmware sends and how it reacts to answers. THD89 is a vendor-specific
part (no public datasheet found), so it stays in wltemu; no rsemu issue. Both
the Classic (application, I2C1 on PB8/PB9) and the Classic 1S (bootloader and
application, I2C1 on PB6/PB7) address it at 7-bit **0x10**, with one framing.

**Framing** (both directions; `XOR` is the exclusive-or of every byte before
it):

```
MCU -> SE (one I2C write)   LEN_HI LEN_LO  APDU[LEN]          XOR
SE -> MCU (one I2C read)    LEN_HI LEN_LO  DATA SW1 SW2       XOR   (LEN counts SW1 SW2)
```

Evidence: the 1S bootloader's first command is `00 05 80 ca 00 00 00 4f`
(`80 CA 00 00 00`, length 5, `4f` the XOR of the six bytes before it); the
firmware reads three bytes of an answer, then `LEN - 1` more and the
checksum, and abandons a frame whose `LEN` is larger than the answer it
expects (seen with lengths 4-6 to a command that wants 3, and 0x43 to one
that wants 0x42). The APDUs are ISO 7816-4 shaped and `90 00` is success.

**Commands** seen so far, and what the model answers. Everything the model
does not know is answered `6D 00` (instruction not supported) so it shows up
in the log and on the firmware's own error path, never as a made-up success.

| APDU | who sends it | answer | how it was learned |
|---|---|---|---|
| `80 CA 00 00 00` | 1S bootloader, first; 1S application | one state byte, `55` | `00`: the bootloader shows "SE in boot state" and stays; `33` or `55`: it boots the firmware; anything else (01-0F, 5A, A5, AA, FF tried): "FATAL ERROR, Expr: sectrue == se_get_st…". `55` rather than `33` [?] |
| `00 F7 00 00 00` | 1S application | ASCII version, `1.3.2` | "1.0.0" or an empty answer: "SE firmware error … Version: 1.3.2"; "1.3.2" and "1.9.9" pass. The SE's real version [?] |
| `00 F7 00 00 02` | Classic application, first | the same version as two bytes | no SE: "Get SE version failed" |
| `00 84 00 00 Le` | Classic application | `Le` bytes from the model's generator | ISO 7816-4 GET CHALLENGE |
| `80 E1 P1 01 20` + 32 bytes | Classic application, `P1` = 80 then 81, each after a challenge | stored; `90 00` [?] | the application goes on |
| `00 FA 00 00 00`; `00 FA 01 00 50` + 80 bytes | Classic application | `90 00` [?] | the application goes on |
| `00 F8 04 00 01` | Classic application | `90 00` [?] | the application goes on, to its language screen |
| `00 F5 00 05 00` | 1S application | 64 bytes: the secp256k1 generator (the public key of private key 1) [?] | `6D 00`: "FATAL ERROR, Expr: se_get_ecdh_pubke…". A 64-byte answer (X ‖ Y of a point) is taken; 65 bytes (with the `04` prefix) are refused ("i2c recv error"). Which curve, and whether the firmware checks it later, is open |
| `00 F5 00 06 00` | 1S application, next | `90 00` | any answer with data (1, 16, 32, 33, 64 bytes tried) is refused as too long; a bare `90 00` is taken and the application goes on to the co-processor (below) |

The SE's challenge generator is splitmix64 seeded per device (`seed`,
minted by the emulator), so a run replays bit for bit.

**Not modelled**: the SE's processing time (it answers at once), what it does
while busy (a real part presumably NACKs), whatever secure channel the
Classic's `E1`/`FA` exchange sets up, and every command not in the table.

`OneKey::se_log` returns the traffic; `Thd89::script_answer` lets a bring-up
tool answer the next command by hand, which is how the table was learned.

## BLE co-processor

Both F4 boards send frames to a second chip over USART2 (PA2/PA3, AF7,
115200 Bd: `BRR` = 0x104 at 30 MHz). Its firmware is not run, so
`onekey.ble` (src/wallet/onekey/ble.rs) is a protocol-level model on an
rsemu UART link (`link = "ble"`), in the board in place of the host port.

**Framing** (observed): `5A A5 LEN_HI LEN_LO CMD ARG… XOR`, `LEN` counting
from `CMD` to `XOR`, `XOR` the exclusive-or of every byte before it (sync
included). The Classic bootloader and application send `04 01 01`,
`06 01 01` and `05 01 01` in turn, for ever, and go on without an answer.
The 1S application sends `06 01 01` six times and then stops on "FATAL
ERROR, Expr: ble_get_version…": it needs an answer.

The 1S reads whatever comes back (traced: `SR` = `F0`, eight `DR` reads for
an eight-byte frame) and retries at once when it does not like it. Refused so
far, each framed as above: an echo of its own frame; `06 01 01` followed by
nothing, `00`, `01`, `01 00`, `01 00 00`, `0A "1.0.0"`, `00 "1.0.0"` or
`"10.0.0"`; `06 01` alone, with `"1.0.0"` or with `05 "1.0.0"`; `06`,
`06 00`, `06 "1.0.0"`, `06 02 "1.0.0"`; `86 01 01 "1.0.0"`. **The answer's format is
open**, and with it the 1S application past its SE handshake.

## rsemu issues

In rsemu 0.0.25, and the boards' stand-ins for them removed: #104 (`st.i2c`
generates a STOP requested while `ADDR` is pending), #105 (`stm32f427`
SPI1-6, I2C2/3, GPIOF-K, USARTs), #101 (`stm32f427` OTG FS/HS, OTP), #94
(F2/F4 option bytes at 0x1FFFC000, the factory values), #102 (DMA2D, on
`stm32h743` too), #106 (`stm32h743` LTDC and FMC SDRAM) and #96 (the `gnd`
rail). The H7 boards set the MCU file's `lcd-height` to 800 for the
catalog's 480 x 800 panel.

Open, filed from this bring-up:

- **#153**: `stm32f427` keeps the core at 168 MHz and I2C1 at 42 MHz whatever
  RCC is programmed to (the 1S runs 120 MHz / APB1 30 MHz: `RCC_PLLCFGR` =
  0x05403C19, `RCC_CFGR` = 0x940A), and an APB access costs the core one
  cycle. The 1S bootloader bounds its wait for `ADDR` to ~1000 `SR1` reads
  (traced: 218 reads to `SB`, then 1001 reads of 0, then STOP), which the
  part's slower APB reads outlast and the emulator's do not: the SE was never
  reached, and the bootloader retried for ever with a blank screen. **Stop-gap**
  (`CLASSIC1S` in src/wallet/onekey.rs): I2C1 clocked at twice the machine's
  APB1 rate. The threshold is between 4/3 (passes) and 1 (fails).
- **#159**: `st.gpio` ignores an unwired input pin's `PUPDR` pull-up (it reads
  0). The Classic's buttons (PC2, PC3, PC5, internal pull-ups) all read as
  held, which is why its bootloader never handed over to the application.
  Worked around by wiring each button pin's `p{n}` into the keypad net with
  `pull = "none"`, so the pad's own resistor decides (machines/onekey-*.board);
  that is also the honest wiring for a switch to ground.

DSI: the H743 has none (rsemu is right), and the Touch/Pro images hold DSI
constants, so their part is an H747/H757 [?]; rsemu 0.0.27's DSI host is on
`stm32f469` only. Not filed yet: neither image reaches the display (below), so
nothing yet says which DSI programming it needs.

## Image format

- Classic / Classic 1S / Mini: `TRZF`, 1024-byte header, code length at +12,
  model tag at +24 (`T1B1` on the Classic, the Trezor One's; `C2B2` on the 1S).
  The Mini uses `MINI` as its magic. The 1S header's word at +4 is the
  application's reset vector.
- Touch: `OKTV` vendor header (length at +4, 0x600) then `OKTF`. Pro: `OKTV`
  then `TC2F`. Bootloaders: `TC2B` (Pro) / `OKTB` (Touch), 0x400 bytes.
- Header version reads `2.99.99` in every application seen; the release version
  is in the asset name.
- Assets carry a GitHub `digest` from mid-2025 on; older ones (classic-boot
  2.0.0, bootloader 2.5.2, mini) have none, and the web UI does not list an
  asset it cannot check.
  Tags with a slash (`classic/v3.12.0`) are served by the
  `gh-release.tibane.net` mirror both raw and URL-encoded (checked
  2026-12-05).

## Open questions

- Licence.
- The Classic's `up` and `down` buttons (PC11 and PC13-PC15 are left, see
  *Buttons*; an active-high switch needs a model rsemu's keypad does not
  have), and what PC3 and PC5 are.
- The power-sense pin, the pull-down input PC11, the outputs PA0/PB13/PC4/PC9.
- The SE: the 1S's `00 F5 00 06 00` and everything after it; what the
  Classic's `80 E1` / `00 FA` / `00 F8` exchange is (a pairing or a secure
  channel: if the firmware later checks a MAC or signature made with what it
  sent, the model has to reproduce it); the SE's real version and state byte.
- The BLE co-processor (USART2 frames `5A A5 …`): never answered here.
- Where the Pro's image beyond 2 MiB lives on the device.
- The Touch and Pro boardloader: unpublished, and both later stages rely on
  it for clocks, the display (LTDC, DSI on an H747/H757 [?]) and probably
  SDRAM. Without it they need a declared stand-in that sets all of that up.
- The exact MCU part numbers; the H7 boards' displays and touch controllers.
- The Touch and Pro SDRAM: whether fitted, on which bank, and its size.
- What the Touch bootloader and application stop on (QUADSPI flash [?]).
- The OneKey Mini (`mini.*`, STM32F2-class like the Classic) has no catalog
  entry.
