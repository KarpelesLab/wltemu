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
| T2B1 | Safe 3 rev. A | STM32F42x/F43x-class (F427 [?]), the Model T's layout | OPTIGA Trust M [?] (0x30 on I2C2) | 128×64 OLED on SPI4, SSD1306-class [?] | 2 buttons |
| T3B1 | Safe 3 rev. B | STM32U5 with the crypto blocks (U585 [?]), TrustZone on | OPTIGA Trust M [?] (0x30 on I2C1) | 128×64 OLED on SPI1, SSD1306-class [?] | 2 buttons |
| T3T1 | Safe 5 | as the T3B1 | OPTIGA Trust M [?] (0x30 on I2C3) | 240×240 TFT, ST7789V-class [?], 8080 via FSMC | touch (FT6x06-class [?], 0x38 on I2C1), haptic |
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
| USB OTG FS on PA11/PA12 (AF10), PA10 (ID) pulled up | `GPIOA_AFRH = 0x000A_AA00`; the device enumerates as `1209:53C1` (1.7.1 on) or `534C:0001` (1.3.6 to 1.6.3) | high |
| VBUS sensed on PA9 | 1.5.0 and later set `GCCFG = 0x0009_0000` (`PWRDWN`, `VBUSBSEN`, no `NOVBUSSENS`), so on the silicon their D+ pull-up connects only once VBUS is valid on PA9 (RM0033 §29.5.2, *Powered state*); they work on the device, so VBUS reaches PA9. Not modelled: rsemu's OTG FS takes the B-session as always valid (a cable always in) | medium `[?]`: inferred, no schematic |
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
difference was 1.8.0 – 1.9.3, blocked by rsemu#107). On 0.0.27 every
release also runs every scenario it supports (*Scenarios* below), 1.8.0 –
1.9.3 included:

| firmware | bootloader | result |
|---|---|---|
| 1.3.6 – 1.4.2 | none carried: direct boot, or 1.4.0 supplied | home screen ("Go to mytrezor.com"); identical picture both ways. USB `534C:0001` enumerates (rsemu 0.0.28: `DCTL` resets clear on the F2/F4, rsemu#157) |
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
docs/scenarios.md). Stock firmware and its stock bootloader, with wltemu as
the host: the wire protocol spoken natively (`trezor` steps, *Wire
protocol* below), the buttons pressed by the script, the OLED read with a
learned glyph font, and every result checked by code that is not Trezor's:
the `btc` steps (BIP-39/32, addresses, script verification and secp256k1,
from the outscript crate), offline. No host tool is installed.

On 1.14.3 (2026-12-06, rsemu 0.0.26, `seed 1`; the same on 0.0.27):

| scenario | result | what was checked |
|---|---|---|
| `onboarding.wlt` | **pass** | `ResetDevice` generated a seed on the device; both passes of the 12 words read off the OLED agree; a valid BIP-39 mnemonic deriving the `m/44h/0h/0h/0/0` address the device reports |
| `restore.wlt` | **pass** | "abandon ×11 about" through the matrix recovery (`trezor matrix`, each grid read and answered); the BIP-84/BIP-44 vector addresses shown and confirmed on the OLED; the zpub derived again |
| `passphrase.wlt` | **pass** | "enable passphrase protection?" confirmed on the device; `TREZOR` sent on `PassphraseRequest`; the address is the one BIP-39's seed for it derives |
| `sign-btc.wlt` | **pass** | a P2WPKH spend from a made-up previous transaction (never broadcast); the output address and amount, the total and the fee read on the OLED and confirmed; the input verified against the spent output (Bitcoin Core's script rules, BIP-143, ECDSA), the outputs compared |
| `sign-message.wlt` | **pass** | the signature verified by public-key recovery against the address |

Across all 38 releases (`wltemu matrix --versions all`, rsemu 0.0.28,
2026-12-07, `--jobs 4`, 2079 s of wall time with the prefix cache; each
release on the bootloader it carries, 1.3.6–1.6.0 by direct boot; the
same table as on 0.0.27):

| scenario | passes | fails, and why |
|---|---|---|
| `sign-message.wlt` | **all 38** (1.3.6 – 1.14.3) | — |
| `onboarding.wlt` | **all 38** (1.3.6 – 1.14.3) | — |
| `restore.wlt` | 1.6.0 – 1.14.3 (31) | 1.3.6 – 1.5.2: no native segwit. 1.5.x never shows the BIP-84 address; 1.3.6 – 1.4.2 show the P2PKH address of the `m/84h/0h/0h/0/0` key (with its QR code) |
| `passphrase.wlt` | 1.6.0 – 1.14.3 (31) | 1.5.x: `Failure: Can't encode address` (BIP-84); 1.3.6 – 1.4.2 answer the P2PKH address of the key, which wltemu's BIP-84 derivation rejects |
| `sign-btc.wlt` | 1.6.0 – 1.14.3 (31) | 1.5.x: `Can't encode address` for the P2WPKH input's address; 1.3.6 – 1.4.2 take the P2WPKH `SignTx` and stay on "Signing transaction" |

**Re-run on rsemu 0.0.30** (2026-12-10, `--jobs 6`, the prefix cache on,
1919 s of wall time on a heavily loaded host). The manifest now lists 39
releases: 1.15.0 is new. **174 of 195 pass**:

- `onboarding.wlt` and `sign-message.wlt`: all 39;
- `restore.wlt`, `passphrase.wlt` and `sign-btc.wlt`: 1.6.0 – 1.15.0
  (32 each);
- the 21 failures are the 1.3.6 – 1.5.2 rows of the table above, for the
  same reasons.

1.15.0 needed nothing new. The font needed no new glyph.

**Re-run on rsemu 0.0.31** (2026-12-10, `--versions all --jobs 3`, the
prefix cache on, 2501 s of wall time): **174 of 195 pass**, the same 21
failures (1.3.6 – 1.5.2's restore, passphrase and sign-btc, for the
reasons in the table above). No glyph was missing.

Every failure is the release's own lack of native segwit (BIP-84
addresses, P2WPKH spends), a device behaviour, not the emulator's. On
0.0.28 1.3.6 – 1.4.2 connect with no help from wltemu (rsemu#157, below).
Five runs first failed on glyphs only (the 1.3.6 – 1.4.2 onboarding's
large capitals `M` and `P`, 1.6.0's address `K` and `Y`: the font had
lost them again, *glyph font* below) and pass with them learned.
(0.0.26 to 0.0.27: 1.3.6 – 1.4.2 began to run everything they can, and
1.6.0's restore passed.)

Screens that differ between releases are handled in the scenarios: the
recovery's "recover the device?" (1.6.1+), "create a new wallet?" (1.7+),
the fee screen's wording (1.12+), the backup word drawn on a bar (1.10+),
large on the panel (1.6 – 1.9) or in capitals (1.3.6 – 1.5.x), and the
scrambled-words recovery of 1.3.6 – 1.4.2, which have no matrix recovery:
the device names each word to type, a decoy ("Please enter the word victory
on your computer") or a real one by its place ("the 12th word of your
mnemonic"), and `trezor matrix` types it.

The glyph font these runs used (`~/.local/share/wltemu/glyphs/
trezor-t1b1.glyphs`, 192 templates on 2026-12-07) was rebuilt on 2026-12-06: the one the
previous matrix was learned into lived in a deleted worktree, and the copy
left lacked the address font's `0 8 9 g q j K Y` and the large faces of
1.3.6 – 1.9. A font is not in the repository (CLAUDE.md); the README says
how to learn one.

What the scenarios found about the emulation: nothing wrong on the Model
One. USB enumeration, the interrupt endpoints, the TRNG, flash storage
(settings, the seed, passphrase protection surviving across commands) and
the OLED all behaved as the firmware and the host expect, through flows of
several hundred USB packets. On rsemu 0.0.25 screen swipes ran about 60×
slower than real time (a scheduler round per SCK half-period, rsemu#124);
since 0.0.26 a wired SPI frame is one event and swipes cost no more than
other screens. The Model One now runs at about ×0.46 (1.13.1, 10 virtual
seconds in 21.9 s), all of it instruction execution, a quarter of that in
the interpreter's MPU check (rsemu#127).

### Workarounds in wltemu

None since rsemu 0.0.28. Until then a STOP-GAP stood in for **rsemu#157**:
rsemu's `dwc2` brought `DCTL` out of reset with `SDIS` set, where RM0033
Rev 10 (`OTG_FS_DCTL`, p. 1001) and RM0090 Rev 23 give it the reset value
`0x0000_0000`: on an F2/F4 the device is soft-connected as soon as it is in
device mode. Firmware 1.5.0 and later clear `SDIS` themselves; 1.3.6 to
1.4.2 never do (they leave `GUSBCFG = 0x4000_3E40`, `GCCFG = 0` and
`DCTL = 0x2` after their USB init), and so never connected; the board
cleared the bit once. rsemu 0.0.28's `f4` variant resets it clear, and
1.3.6 enumerates with nothing done here (checked 2026-12-07).

Everything else is rsemu's since 0.0.25: the option bytes (#94), the `gnd`
rail the buttons are wired from (#96), `SET_ADDRESS` taking effect after
its status stage on the `f4` `dwc2` (#98), and the F2 flash stalling an
access during a program (#107).

## Model T (T2T1)

`machines/trezor-t2t1.board` on rsemu's `stm32f427`; `src/wallet/trezor/t2.rs`
(machine builder in `trezor/board.rs`, byte-capable stub in `trezor/direct.rs`).

**Status: runs.** Every release tried reaches its home screen through the
stock bootloader the manifest names (2.0.10 to 2.13.1; 2.0.5 with bootloader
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
script`, PC sampled with the `diag` step): 56 of 60 PC samples sat in one
loop that polls GPIOD (1.57 M reads: PD12, the TE stand-in, `wltemu.square`
at 60 Hz), while the FMC saw about two full-screen redraws a second.

**Re-measured on rsemu 0.0.27** (2.13.1, bootloader 2.1.16, `seed 1`,
wltemu's own `trezor` steps, 2026-12-06): it is gone. The CREATE WALLET tap
to `EntropyRequest` takes **3.6 s** of virtual time (was ~10 s), an
`EntropyAck` to `EntropyCheckReady` **2.9 s** (was ~35 s; each
`GetPublicKey` of the check 90 ms), and "Wallet created successfully"
is up within 2 s of the last `EntropyAck`: ~5.6 s from the tap with no
entropy check, ~9.6 s with one round (was ~50 s). 36 PC samples over the
first 3.6 s spread over a dozen blocks, a third of them in one, no longer
one GPIOD poll. What changed between the two measurements is the TE line:
the 60 Hz `wltemu.square` stand-in then, the ST7789's own TE (59.3 Hz at its
reset timing, ST7789VW §9.2.18) since rsemu 0.0.25; so the slow
"Processing" was most likely the stand-in's, not the firmware's (whether
the device's own "Processing" takes as long is not measured). These were
7 % slow against the device: the firmware programs 180 MHz and the core
ran at 168 MHz until rsemu 0.0.28 (*Board facts*, rsemu#153); not
re-measured since.

### Model T scenarios

`scenarios/trezor-t2t1/` (README there). Native, as the Model One's: wltemu
is the host (`trezor` steps), the stock bootloader each release names
(`bootloader auto`; for 2.1.1–2.5.3, which name none, the one 2.6.0 names,
2.1.0; for 2.8.1 and 2.0.5–2.0.9, which name the unpublished 2.1.6 and
2.0.0, 2.7.2's 2.1.4 and 2.0.10's 2.0.2), the touch screen tapped, swiped and held, the TFT read with a
learned font, and every result checked by code that is not Trezor's
(`btc` steps: BIP-39/32, addresses, Bitcoin Core's script rules with the
BIP-143 sighash, and secp256k1, from the outscript crate; offline).

On 2.13.1 (2026-12-06, rsemu 0.0.26, `seed 1`):

| scenario | result | virtual time | what was checked |
|---|---|---|---|
| `onboarding.wlt` | **pass** | 27.0 s | `ResetDevice`; the 12 words read off three swiped pages; HOLD TO CONFIRM; the three backup-check questions read and answered; the words are a valid BIP-39 mnemonic deriving the `m/84h/0h/0h/0/0` address the device reports |
| `restore.wlt` | **pass** | 74.5 s | "abandon ×11 about" typed on the device's multi-tap keyboard; the BIP-84/BIP-44 vector addresses and the BIP-84 account key, derived again by wltemu |
| `passphrase.wlt` | **pass** | 76.8 s | "Turn on passphrase protection?" confirmed by touch; `TREZOR` sent from the host; "PASSPHRASE WALLET: The next screen shows your passphrase", then "CONFIRM PASSPHRASE: TREZOR" read and confirmed; the address is BIP-39's for that passphrase (`bc1qv5rmq0kt9yz3pm36wvzct7p3x6mtgehjul0feu`) |
| `sign-message.wlt` | **pass** | 77.9 s | "SIGNING ADDRESS" with `1LqBGSKu…` and "CONFIRM MESSAGE" with the message read; HOLD TO CONFIRM; the signature recovers to the address |
| `sign-btc.wlt` | **pass** | 84.6 s | "RECIPIENT #1" (the address), "AMOUNT #1: 0.0009 BTC", "SUMMARY: Total amount 0.00091 BTC, Including fee 0.00001 BTC" read; HOLD TO CONFIRM; the session answered every `TxRequest`; the input verifies against the spent output (Bitcoin Core's script rules, BIP-143), the outputs match |

Across releases (`wltemu matrix --versions all --jobs 4`, every scenario
on each release with its own bootloader; rsemu 0.0.28, all 50 releases in
the manifest, the prefix cache on; last run in full 2026-12-08, after the
boardloader stand-in started leaving SysTick running):

| firmware | bootloader | onboarding | restore | passphrase | sign-message | sign-btc |
|---|---|---|---|---|---|---|
| 2.8.7 – 2.13.1 (17 releases) | 2.1.8 / 2.1.16 | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.6.3 – 2.7.2 (4) | 2.1.4 | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.6.0 | 2.1.0 | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.1.4 – 2.5.3 (19) | 2.1.0 (2.6.0's) | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.1.1 | 2.1.0 (2.6.0's) | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.0.10, 2.1.0 | 2.0.2, 2.0.3 | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.8.1 | 2.1.4 (2.7.2's; 2.1.6 is not published) | **pass** | **pass** | **pass** | **pass** | **pass** |
| 2.0.5 – 2.0.9 | 2.0.2 (2.0.10's; 2.0.0 is not published) | **pass** | **pass** | **pass** | **pass** | **pass** |

**Re-run on rsemu 0.0.30** (2026-12-10, `wltemu matrix --versions all`,
`--jobs 7`, the prefix cache on, 3465 s of wall time on a loaded host).
**206 of the 250 pass** in that run. All 44 failures were glyphs the font
could not read:

- the font in `~/.local/share/wltemu/glyphs` was a copy from 2026-12-06
  and lacked what the 2026-12-08 runs had learned;
- the older UI's "1." markers, "Select word N" digits and answer words,
  "Where do you want to" and 2.6.0's renderings were among them.

With those learned (from each run's `final.png`, 43 glyphs) every failing
run was re-run and passed:

- onboarding on 2.0.5 – 2.5.3 (27 releases);
- passphrase on 2.0.5 – 2.1.8 (12);
- all five on 2.6.0.

So **all five pass on all 50 releases** on 0.0.30, with the 2.0.2 / 2.0.3
bootloaders and the borrowed ones as before. One change to the font's
`space`, 6 rather than 5 (README, *Learning the font*): the older UI's
word face leaves 5 columns after a `j`, which read "just" as "j ust". No
failure pointed at the emulation.

**Re-run on rsemu 0.0.31** (2026-12-10, `--versions all --jobs 3`, the
prefix cache on, 5747 s of wall time on a shared host): **250 of 250
pass** in one matrix run, every scenario on every release, the font
untouched since 0.0.30.

**Re-run on rsemu 0.0.32** (2026-12-10, the boardloader stand-in now
entering the bootloader with `FAULTMASK` set, *Direct boot of 2.4+*;
`--versions all --jobs 3`, an empty prefix cache, 5496 s of wall time):
**250 of 250 pass** in one matrix run.

**2026-12-09** (rsemu 0.0.29, `bootloader auto` now borrowing for the
unpublished 2.0.0 and 2.1.6, docs/firmware.md): 2.8.1, 5 of 5; 2.0.5 –
2.0.9, 13 of 25, the onboarding passing on all five and everything on
2.0.8 and 2.0.9. 2.8.1 left 2.1.4 in place (*Firmware that installs its
own bootloader*).

**2.0.5 – 2.0.7** (2026-12-09, black-box): their "13th word" was the
scenario's doing. They put up no "Recover wallet?" confirmation:
`RecoveryDevice` goes straight to "Device recovery / Number of words?"
(12, 18, 24; `ButtonRequest` `MnemonicWordCount`), whatever
`word_count` says, and the restore's tap on the confirm button's place
landed on "24". The restore now taps the confirmation only when the word
count is not already up, then "12". Their transaction summary reads
"Total amount: 0.0009 BTC / including fee: 0.00001 BTC": the amount sent
without the fee where 2.0.8 and later show 0.00091 BTC (the change, 0.00009
BTC, is left out in both); `sign-btc.wlt` accepts either and checks the
fee, and the signed transaction verifies. With both: 2.0.5 – 2.0.7, 12 of
12 (restore, passphrase, sign-message, sign-btc; `--jobs 3`, rsemu
0.0.29), and the restore and sign-btc re-run on 2.0.8, 2.1.1, 2.4.3, 2.6.4
and 2.13.1, 10 of 10 (the onboarding, which the change does not touch,
passed on them before).

**220 of the 220 runs on the 44 runnable releases pass** in one run of
all 250 (2026-12-08, 2997 s of wall time on a shared host, `--jobs 4`;
the 30 others are the six releases whose bootloader is not published):
the SysTick change moved nothing. The first full run (2026-12-07, before
2.0.10, 2.1.0 and 2.1.1 ran) passed 205 of 205 on 41 releases. Before
passing, some needed the scenarios or the font, not the emulation:

- **2.1.4, 2.1.5** (never run before): the backup is "Recovery seed", four
  words a page over three pages with Hold To Confirm on the third, and the
  passphrase question reads "Where to enter your passphrase?"; both now
  followed. 2.1.1 shows the words straight after BACK UP (followed too).
- **2.0.10, 2.1.0, 2.1.1** (2026-12-08; 2.0.10 and 2.1.0 first ran once
  the stand-in left SysTick running, *Version matrix*): the word count
  comes up at once under "Device recovery" and the keyboard straight after
  it ("Type the 1st word:", no "Enter recovery seed"); the backup check is
  two words typed on that keyboard ("Type the Nth word:"), each completed
  into a green box and taken by a second tap; on 2.0.10 the passphrase
  setting's screen stays up a while after `Success`. All followed: 15 of 15
  pass, and a re-run of 2.1.1, 2.1.8, 2.3.6, 2.6.4, 2.8.10, 2.9.4 and 2.11.1
  (35 of 35) and of onboarding and passphrase on 2.1.4, 2.5.3 and 2.13.1
  checked the older releases did not move.
- **2.3.0, 2.3.1, 2.6.0**: digits and bold-face titles ("Type word N of
  12", whose `Ty` touch) the font lacked; learned.
- **2.9.4's sign-btc** stopped on "INTERNAL ERROR / UF @ 0x081A9C2C": a
  UsageFault (`CFSR.UNDEFINSTR`) on a `udf #254`, when the CONFIRM on the
  amount landed 300 ms after that screen settled (not 50, 150, 300, 500 or
  700 ms later). **An emulator fault, not the firmware's** (2026-12-08,
  from the image's code): the `udf` is the trap of the check at
  `0x081a9ba8` (`s0 < 0` or `s0 > 45.0`; a NaN passes it), whose only
  caller is the arc rasteriser at `0x081a9910` (eight octants of 45°, the
  angles normalised by `fmodf(fmodf(x, 360) + 360, 360)`). Every value it
  checks is 0, 45, or an angle minus the octant's start that compares
  (`vcmp`, `vmrs`, branch) have put strictly inside the octant, so no
  input reaches the `udf` on a real FPU: the core handed that code
  compare flags it did not compute, with USB interrupts arriving (the tap
  starts "Loading transaction" while the host's `TxAck`s come in).
  [rsemu#206](https://github.com/rsemu/rsemu/issues/206), fixed in rsemu
  0.0.29 (d1018399): on exception entry with `FPCCR.ASPEN` set the v7-M
  core loaded `FPSCR` from `FPDSCR` at once, where the architecture loads
  it at the handler's first FP instruction, after the lazy push (DDI 0403E
  B1.5.7). With lazy stacking an ISR that used no FP (the USB one) returned
  to the interrupted code with `FPDSCR`'s `FPSCR`, NZCV `0000`, between its
  `vcmp` and its `vmrs`; `bls` taken, the trap reached. The scenario's
  100 ms wait before that tap is gone with it. On 0.0.29, 2026-12-08:
  `sign-btc.wlt` on 2.9.4 as it stands and with the tap moved 0 to 400 ms
  after the settle in 10 ms steps (the original instant, 0 ms, among them),
  **42 of 42 pass** (`wltemu matrix --versions 2.9.4`, the prefix cache
  on). The instant had already moved with the stand-in's SysTick (a 41-run
  sweep on 0.0.28 never trapped either), so the sweep shows nothing
  regressed rather than reproducing the old fault; the fix itself is
  checked by rsemu's own conformance program, which takes an interrupt
  exactly between a `vcmp` and its `vmrs`.

Earlier, on rsemu 0.0.27: re-run 2026-12-06 (later the same day) on 2.1.8, 2.3.6, 2.4.3, 2.5.3, 2.6.4,
2.8.10 and 2.13.1: all five scenarios pass on all seven, onboarding before
2.6 included. The glyph font had stopped reading most 2.6+ screens (the
TFT's text is anti-aliased, so a letter is a slightly different bitmap from
one screen to the next, and the exact-match reader only knows the screens
it was taught on); the missing screens were learned again.

Re-run 2026-12-06 with `checkpoint restored` at the end of
`recover-abandon.inc` (docs/automation.md, *Prefix states*): all five on
the twelve releases of the table, `wltemu matrix --jobs 4`, 60 of 60 pass
with no prefix cache, with an empty one and with it filled. Wall time 1615
s, 895 s and 459 s (the runs shared the host with other work, the no-cache
ones with more of it, so the ratios are rough); filled, the onboarding
(which shares no prefix) is most of what is left.

2.5.3 joins 2.4.3 since rsemu 0.0.27 (`RAMCTRL.ENDIAN`, below).
The passphrase scenario's pre-2.3 branch now keys on "Where do you want"
(2.6.4 – 2.8.10 show "Please enter your passphrase." while they wait for
the host, which the old condition took for the pre-2.3 question). On
2.13.1 the virtual times are those of the 0.0.26 table above, except the
passphrase's 77.6 s (was 76.8 s).

What differs, and how the scenarios follow it (each a `repeat 1` /
`break if not <screen>` block, an if):

- **2.6 and 2.7** draw the same screens as 2.8+ in other renderings of the
  fonts (learned separately) and have one backup-intro screen fewer.
- **Before 2.6** (the older UI): recovery asks "Select number of words"
  with a Select button before the choice, "Enter recovery seed" before the
  keyboard, and a tapped suggestion completes the word in a green box
  that takes a second tap; the passphrase is shown as "Hidden wallet: Use
  this passphrase? TREZOR"; a message is shown as "Sign BTC message" (2.4.3
  shows "Confirm address:", then "Confirm message:"; 2.3 and 2.1 show
  only the message);
  "Confirm sending: 0.0009 BTC to" and the address on one screen, then
  "Confirm transaction" with the total and the fee (Hold to confirm).
- **Before 2.3** the device asks "Where do you want to enter your
  passphrase?" (Device / Host). After a host `PassphraseAck` it sends a
  message the 2.13.1 schema lacks, wire id 77 with 64 bytes, and waits
  until the host answers wire id 78 (sent empty: `trezor send "#78"`, by
  analogy with the request/ack pairs 41/42 and 26/27); then the address.
- **Onboarding before 2.6**: "New wallet created successfully!" (Skip /
  Back up), a "Never make a digital copy" caution, then the 12 words on
  four swiped pages (2, 4, 4, 2 words) under an animated "Swipe" hint that
  never settles: the scenario waits for each page's first number instead
  of `settle`; the last page holds "I wrote down all 12 words in order"
  and its Hold to confirm. The check is "Check seed: Select word N of 12"
  with three answers on grey buttons, then "Your backup is done".
- **2.5.3** drew every screen with its colours wrong on rsemu 0.0.26,
  consistently with RGB565 pixels byte-swapped (the red cancel button
  blue, the green confirm button dark red: `0xF800` read as `0x00F8`,
  `0x0560` as `0x6005`), from the first recovery screen on. The cause was
  the ST7789's `RAMCTRL` (`B0h`) `ENDIAN` bit, "Little Endian (LSB first)"
  on the 8-bit 65K interface (ST7789VW §9.2.1): 2.5 sets it and sends its
  pixels low byte first, and rsemu recorded `B0h` as inert. rsemu 0.0.27
  applies it (rsemu#150): 2.5.3's "Recovery mode" screen now has the
  layout and the red and green buttons of 2.4.3's (checked 2026-12-06).

### Boot

Two paths, chosen by the bootloader given (`WLTEMU_BOOTLOADER`, or
`wallet::open_with`):

1. **Stock bootloader** (`bootloader-t2t1-<v>.bin`, docs/firmware.md): it
   goes in sector 5 (`0x08020000`, vectors after its 0x400-byte header) and
   checks and starts the firmware itself. The boardloader is not published,
   so sector 0 holds our stub, which leaves the state bootloaders 2.0.2–2.1.16
   were seen to need (`t2::boardloader_handoff`: clocks, FMC pins and NE1,
   the panel awake, the FPU on, SysTick running) and enters the bootloader
   with `FAULTMASK` set, as the bootloader enters the firmware (*Direct
   boot of 2.4+*, below). Lower fidelity in the boardloader only.
2. **Direct boot** (no bootloader given): the stub enters the firmware with
   `t2::HANDOFF`, the same table, and `FAULTMASK` set. No signature check,
   no bootloader screens; 2.0.5 – 2.5.3 reach their home screens, 2.6+
   stop on "Invalid bootloader header" (they check the bootloader, and
   sector 5 is erased). `diag` names the path on every line.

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
| 2.0.5 | 2.0.2, 2.0.3 | stayed in the bootloader, black screen, until the stand-in left SysTick running (below); now the home screen, as 2.0.10 on 2.0.2 and 2.1.0 on 2.0.3 |
| 2.1.8 | 2.1.0 | home screen |
| 2.3.6, 2.4.3, 2.5.3, 2.6.4, 2.7.0 | 2.1.4 | home screen |
| 2.8.10, 2.9.4 | 2.1.8 | home screen |
| 2.11.1, 2.12.5, 2.13.1 | 2.1.16 | home screen ("NO USB CONNECTION") |
| 2.0.5 – 2.5.3 | direct | home screen (2.4 – 2.5 since 2026-12-10: "drbg_initialized" fatal from the first SysTick tick before the stub left `FAULTMASK` set, below) |
| 2.6 – 2.13 | direct | "Invalid bootloader header" (sector 5 is erased) |

**Bootloaders 2.0.2 and 2.0.3: SysTick** (found 2026-12-08, rsemu 0.0.28).
With the clock tree as the stand-in leaves it, a PC profile of 2.0.3 put
all samples in two blocks (`0x0802afc0`, `0x0802b000`) touching no
peripheral at all: from the image's code, a delay that reads a tick count
in CCM RAM (`0x100009f4`) until it has moved on by the delay, and the one
code that increments it is the handler in the vector table's SysTick slot.
Neither 2.0.2 nor 2.0.3 holds a literal in `0xe000e010`–`0xe000e01f`, so
neither programs SysTick: the boardloader must leave it running [?]
(2.1.0 holds none either, but did not wait on the tick before starting
the firmware), as the Safe 3 rev. A's bootloader 2.1.4 was found to need
(`t2b1::handoff`). The stand-in now leaves it at 1 ms of the 168 MHz core
(the last step, so no tick lands in the stub), and both bootloaders draw
their screen, check the firmware and start it. Bootloaders that program
SysTick themselves overwrite it.

Re-checked on rsemu 0.0.30 (2026-12-10): 2.0.10 on 2.0.2 and 2.1.0 on
2.0.3 leave the bootloader and run the firmware within 6 s (PC profile in
`0x0806xxxx`–`0x0807xxxx`, the USB core programmed). The black screen,
with its loop polling RCC, PWR and the flash interface, is the state
before the stand-in left SysTick running. The matrix below has them pass.

**Direct boot of 2.4+** (2026-12-10). SysTick does not explain
"drbg_initialized". With `WLTEMU_EXC=1` the diagnostics show SysTick's
CSR and reload and PRIMASK. Bootloader 2.1.4 hands 2.4.3 a SysTick that
is running with its interrupt on (`CSR` = `0x7`, reload 179 999) and
PRIMASK clear, and 2.4.3 runs on it. The stub hands over the same apart
from the reload (167 999), and 2.4.3 stops on "FATAL ERROR: expr:
drbg_initialized, file: embed/trezorhal/random_delays.c:82, func:
drbg_generate". With SysTick left off (tried, not kept), 2.4.3 runs no
fatal but waits for good on a black screen in its first delay. So the
bootloader leaves something else the firmware relies on, not found
[?]. Direct boot is a fallback; with a bootloader these releases boot.

Narrowed on rsemu 0.0.31 (2026-12-10), black-box:

- **It is a start-up race with the first SysTick interrupt.** With the
  stub's first SysTick period stretched to `0xFFFFFF` (about 100 ms;
  tried, not kept: the firmware never reprograms SysTick, so its ticks
  then stay 100 ms long) 2.4.3 shows no fatal and runs on into its delays.
  With SysTick configured but off (`CSR` = 0) it waits in its first delay
  for good (`CSR` stays 0: the firmware never enables SysTick itself).
- **The bootloader reprograms SysTick for the firmware.** Bootloader
  2.1.4 runs with a reload of 179 999 (its 180 MHz) and the firmware's
  reset handler starts with 167 999 already there (`WLTEMU_EXC` at 1850 ms
  of `bootloader-t2t1-2.1.4.bin` + 2.4.3), the value the stub leaves; so
  the bootloader rewrites it before the jump, and its first tick lands
  late enough.
- **Not RAM contents:** CCM (`0x10000000`, 64 KiB) or SRAM (`0x20000000`,
  192 KiB) filled with `0xFF` before the run (a debugger's write; tried,
  not kept) gives the same fatal, so the firmware does not depend on
  something the bootloader leaves in memory.

- **The jump itself** (`WLTEMU_STEP` from 1840 ms with
  `WLTEMU_STEP_PC=08077eac`, the firmware's reset handler, which prints
  the last 64 instructions before the PC gets there): bootloader 2.1.4
  zeroes SRAM up to `0x20030000` word by word, clears the registers, loads
  the firmware's SP, writes `VTOR` and branches. At that instant SysTick
  runs with its interrupt on (`CSR` = `0x10007`, reload 167 999), PRIMASK
  and BASEPRI are clear, the SysTick priority is 0: what the stub leaves,
  but for `CONTROL.FPCA` (set, from the bootloader's own FP use) and the
  PLL's dividers (`PLLCFGR` = `0x27402A04`, M = 4, N = 168, the same
  168 MHz as the stub's M = 8, N = 336) and SYSCFG's clock
  (`RCC_APB2ENR` = `0x4000`). The stub with the bootloader's `PLLCFGR`, or
  with SYSCFG clocked (each tried, not kept), still stops on the fatal.

**Found (2026-12-10, rsemu 0.0.32): `FAULTMASK`.** From the image's code
and black-box. `WLTEMU_STEP=0 WLTEMU_STEP_PC=08093f9c` (the fatal-error
function of 2.4.3) on direct boot shows where the race is: the first
SysTick interrupt lands while the firmware's reset handler (`0x08077EAC`)
is still zeroing SRAM (at `0x2000B568`), before it copies `.data`. The
SysTick handler (`0x08095500`) calls the random-delay routine
(`0x08095394`), which reads a flag at `0x20000030`: `0xAAAAAAAA` in the
image's initialised data (delays off), but still 0 then, so it draws a
random delay, and the DRBG is not initialised yet: the fatal. The reset
handler ends its RAM set-up with `cpsie f` (`0x08077ED6`), and bootloader
2.1.4 runs `cpsid f` first thing on its way to the firmware
(`0x0802D8AE`, then the SRAM clear, the registers, SP, `VTOR` and the
branch at `0x0802D8FC`; its other two exits, `0x0802D900` and
`0x0802D95E`, start the same way). So the firmware starts with
`FAULTMASK` = 1, which raises the execution priority to -1 and keeps
every exception with a configurable priority (SysTick's included)
pending (ARMv7-M ARM DDI 0403E §B1.4.3, PM0214 §2.1.3) until that
`cpsie f`, when `.data` is in place; the tick then taken finds delays off.
The step trace's 64 instructions before the jump started after the
`cpsid f`, and `WLTEMU_EXC` shows PRIMASK and BASEPRI, not `FAULTMASK`,
which is why round 3 saw no difference. Every Model T and Safe 3
bootloader seen ends its own reset handler with `cpsie f` too (2.0.2 –
2.1.16, the Safe 3's 2.1.10 – 2.1.18), and the Safe 5's 2.1.9, so the
boardloader enters them the same way [?]. The stub now does too
(`direct::image_masked`: `cpsid f` before the jump): 2.4.3 and 2.5.3
reach their home screens on direct boot (2.5.3 enumerates on USB), and
the stub is that much closer to what the bootloader hands over. Not a
fudge: no timing changed, and SysTick is as the bootloader leaves it.
Still different from the bootloader's hand-over: `CONTROL.FPCA` (set by
the bootloader's own FP use; the firmware's first FP instruction sets
it anyway) and the PLL's dividers (same 168 MHz).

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
| The core runs at 180 MHz on later releases | 2.13.1 programs SysTick's reload for 180 000 cycles a millisecond and `RCC_PLLCFGR = 0x2F41_5A04` (HSE, M = 4, N = 360, P = 4, Q = 15). since rsemu 0.0.28 the `stm32f427` machine's RCC re-rates the core to what the firmware programs (rsemu#153; before, it stayed at 168 MHz and the firmware's time ran 7 % slow) |
| An 8 MHz HSE crystal | that `PLLCFGR` gives SYSCLK = HSE × 22.5 and the 48 MHz clock (USB, SDIO, RNG: RM0090 §7.2) = HSE × 6 only with HSE = 8 MHz, and 180 MHz is the part's maximum |

### Bootloader mode, and installing firmware

Checked 2026-12-08 on rsemu 0.0.29, every model on its stock bootloader.
Bootloader mode, and a firmware update through it as Trezor Suite does it,
work on all four boards; scenarios `bootloader-update.wlt` in
`scenarios/trezor-t2t1/`, `-t3t1/`, `-t3b1/` and `-t1b1/`.

**The bootloader starts its USB only when asked to.** Entered with a touch
held through power-on, or by `RebootToBootloader` (which 2.13.1 confirms
on its screen, RESTART, then answers `Success "Rebooting"`), the Model T's
bootloader 2.1.16 comes up on its menu, "BOOTLOADER 2.1.16.0 / Firmware
version 2.13.1.0 / INSTALL FIRMWARE", and on that menu its USB is off: no
`Initialize` is answered. Tapping INSTALL FIRMWARE brings up "Waiting for
host..." and only then does it initialize USB OTG HS; the host enumerates
it as `1209:53c0` and `Initialize` answers `Features {bootloader_mode:
true, major_version: 2, minor_version: 1, patch_version: 16, fw_major: 2,
...}`. That is the device's behaviour, not an emulation gap. From the
image's code (bootloader 2.1.16, loaded at `0x08020000`): with a valid
firmware and no command from it, its main function (`0x08026710`) takes
the menu path (`0x080273D0`), whose loop draws the menu (`0x080263D8`)
and calls the USB start (`0x08027656`, which enables `AHB1ENR.OTGHSEN`
and programs the core) only on the INSTALL FIRMWARE choice; the path
that starts USB at once (`0x08027514`) is taken for another boot command
than the one `RebootToBootloader` with no arguments leaves at
`0x10004740` (`0x0FC35A96`, which keeps the menu; the other value main compares
there, `0xFA4A5C8D`, leads to it, presumably what `RebootToBootloader`
with an install command leaves: not tried).
Black-box: on the menu, `RCC_AHB1ENR = 0x0090001F` (OTG HS unclocked) and
the OTG HS registers read zero; after the tap, the host enumerates it. The
Safe 5's bootloader 2.1.16 behaves the same (INSTALL FIRMWARE, then
`1209:53c0`); the Safe 3's starts USB on INSTALL FW (left button, 2.1.16)
or CONNECT (right button, 2.1.18); the Model One's 1.12.1, entered with
both buttons held through power-on, has its USB up at once.

So the earlier finding here ("the bootloader then answers no
`Initialize`") was the menu, not a fault: the previous attempts (a full
machine reset, a host that notices a brief disconnect) could not have
helped. What *is* an emulation gap is what the host sees on the menu
after a `RebootToBootloader` (*Not working yet*: the firmware's USB left
configured by rsemu's core-only reset).

**The upload** (`trezor upload FILE` in a scenario, `Session::start_upload`
in `wltemu::drive::trezor`; the module is `drive::trezor::update`). The
bootloader's messages have wire ids in the firmware's `MessageType`
(`FirmwareErase` 6, `FirmwareUpload` 7, `FirmwareRequest` 8) but no
fields in its schema. Their fields, from the image's code: the nanopb
descriptors of bootloader 2.1.16 at `0x0803A300` (one optional uint32),
`0x0803A2D8` (two required uint32s, the descriptor the bootloader sends
wire type 8 with) and `0x0803A2A8` (a required bytes field read through a
callback, then an optional bytes field of at most 32 bytes); the names
(`length`; `offset`, `length`; `payload`, `hash`) are ours. The
exchange, black-box:

| model (bootloader) | after `FirmwareErase {length}` | then |
|---|---|---|
| Model T (2.1.16), Safe 5 (2.1.16), Safe 3 (2.1.16) | `FirmwareRequest {offset: 0, length: 16384}` at once | each request answered with `FirmwareUpload {payload}` of those bytes: 16384 at 0, 114688 at 16384, then 128 KiB pieces, the last one short (14 for the Model T's 2.13.1, 1634304 bytes). After the first piece (the headers) it shows "UPDATE FIRMWARE / Firmware version 2.13.1.0 / CANCEL / INSTALL" (the Safe 3: X / INSTALL / a fingerprint page, INSTALL the middle choice, both buttons); INSTALL lets it write. `Success` at the end, then it restarts into the new firmware |
| Model One (1.12.1) | "Install new firmware? Never do this without your recovery card!" (Abort / Continue); on Continue, the erase, then `Success` | the whole image in one `FirmwareUpload {payload}` ("INSTALLING ... Please wait"), `Success`, and it starts it |

The session answers both by itself and logs each piece by size
(`FirmwareUpload {payload: "<131072 bytes at 262144>"} (auto)`); the
bootloader's final `Success` or `Failure` reaches the scenario. Results
(2026-12-08): Model T 2.13.0 updated to 2.13.1 (`RebootToBootloader`
path), Safe 5 2.13.0 to 2.13.1, Safe 3 rev. B 2.12.5 to 2.13.0 and Model
One 1.14.2 to 1.14.3 (power-on paths), each then reporting the new version
in `Features`. 2026-12-09: Safe 3 rev. A and rev. B 2.12.5 (bootloader
2.1.16) to 2.13.1, which names 2.1.18 and installs it itself at its first
start (below); `bootloader-update.wlt` in `scenarios/trezor-t2b1/` and
`-t3b1/`.

#### Firmware that installs its own bootloader

Found 2026-12-09, from the image's code (Safe 3 rev. B 2.13.1, loaded at
`0x0C050000`; the same strings and reader in every Safe 3, Safe 5 and
Model T firmware from 2.6; the decompression messages from 2.9.0)
and black-box. A firmware carries the bootloader it names. At its first
start (in a syscall from the app, `0x0C055E50`) it compares the carried
one with the one in flash and, when they differ:

1. decompresses the carried header and checks it ("Bootloader header
   decompression failed", "Invalid embedded bootloader"), its signature
   ("Invalid embedded bootloader signature") and the hash of its contents
   ("Invalid bootloader contents"), and the installed one's header
   ("Invalid bootloader header", "Incompatible bootloader found");
2. refuses a downgrade: a lower byte at +29 of the header than the
   installed one's ("Bootloader downgrade rejected"; 2 in every Safe 3 rev.
   B bootloader published, 2 in rev. A's 2.1.4 and 3 in its 2.1.16 and
   2.1.18). An older bootloader with the same byte is installed;
3. checks the board's model against the one the carried bootloader is for
   ("Incompatible embedded bootloader");
4. erases the bootloader's area and writes it, then goes on.

The model in step 3 is the **boardloader's board-capabilities block**
(`0x0C055638`): `TRZC` in the last 256 bytes of the boardloader's area
(`0x0C00FF00` on the U5 boards, `0x0800BF00` on the F4 ones), then
entries of a tag byte, a length byte and the value up to tag 0; tag 2 (4
bytes) the model, tag 3 (4 bytes) the boardloader's version. With no
block the firmware takes the board for a Model T (it compares with `T2T1`).
Our boardloader stand-in left none, so a firmware that had a bootloader to
install stopped on "Incompatible embedded bootloader": the Safe 3's 2.13.1
on 2.1.16, the rev. A's 2.8.7–2.10.0 and the Safe 5's 2.10.0 on 2.1.16.
The stand-in now leaves one (`boot::capabilities`: the model's tag, and
version 1.0.0.0 for itself [?], which no firmware seen does more with than
keep a copy).

Past that the firmware starts the OPTIGA a second time, and resets the
part first by pulsing a GPIO low for 10 ms (PE13 on the rev. B, PD9 on the
rev. A, PB1 on the Safe 5; from the image's code, the part's reset or its
supply [?]). rsemu 0.0.29's OPTIGA has no such input, kept the link state
of the first session, answered the second `OpenApplication` with a bare
acknowledge, and the firmware stopped on "Cannot initialize optiga /
optiga_init.c:62"; a stop-gap gives it the reset (*Stop-gaps in wltemu*,
below; the issue for rsemu is in *rsemu work*). rsemu 0.0.30 gave the
model its `rst` and `vcc` pins (rsemu#221), but a board wire from the GPIO
did not reset the part (2026-12-10, below), so the stop-gap stays.

With both, checked 2026-12-09:

| board | firmware | on bootloader | result |
|---|---|---|---|
| Safe 3 rev. B | 2.13.1 | 2.1.16 at power-on, or installed through it | 2.1.18 in flash from about 0.5 s (`0x0C010010`), then the lock screen and `Features` 2.13.1 |
| Safe 3 rev. A | 2.13.1 | 2.1.16, the same two ways | sector 5 erased and 2.1.18 written in about 2 s (`0x08020010`), then `Features` 2.13.1 |
| Safe 3 rev. A | 2.8.7 – 2.10.0 | 2.1.4 (2.8.0's) | each runs (`Features`; the five scenarios, *Safe 3 rev. A, What runs*); 2.8.7 and 2.10.0 seen writing their 2.1.8 (`0x08020010`) |
| Safe 3 rev. B | 2.8.9 | 2.1.10 (2.8.10's) | writes its 2.1.8 (same byte at +29) and runs |
| Safe 3 rev. B | 2.8.7 | 2.1.10 | writes its 2.1.8 and runs (the five scenarios), since the stand-in leaves the clock at 160 MHz (below) |
| Safe 3 rev. B | 2.8.3 | 2.1.10 | writes its 2.1.8 (done by 0.45 s) and runs (the five scenarios), since the stand-in leaves the SRAM unprivileged (below) |
| Safe 5 | 2.8.9 – 2.10.0 | 2.1.16 (2.11.0's) | each runs (`Features`; the five scenarios, *Safe 5, What runs*); 2.8.9 and 2.10.0 seen writing their 2.1.10 (`0x0C010010`) |
| Safe 5 | 2.7.2 – 2.8.3 | 2.1.16 | never start their SysTick and wait on it (below) |
| Model T | 2.8.1 | 2.1.4 (2.7.2's) | runs (the five scenarios, *Model T scenarios*); 2.1.4 left in place after 15 s, where 2.8.7 on 2.1.4 writes its 2.1.8 (`0x08020010`) within 6 s. Not looked into |

So a release naming an unpublished bootloader runs as it does on a device
that was updated to it from an earlier release: on that release's
bootloader, replaced at the first start by the one it carries. `bootloader
auto` does exactly that for every unpublished bootloader a manifest names
(docs/firmware.md, *Model T, Safe 5 and Safe 3 rev. B bootloaders*): the
nearest earlier release's bootloader (Safe 3 rev. A: 2.8.0's 2.1.4; Model
T 2.8.1: 2.7.2's 2.1.4), or with none, the nearest later one's (Model
T 2.0.5 – 2.0.9, which name 2.0.0 and carry no bootloader: 2.0.10's
2.0.2, kept). The Safe 5's 2.1.6 – 2.1.10 and the rev. B's 2.1.8 (until
2026-12-10 and 2026-12-11, taken from 2.11.0's 2.1.16 and 2.8.10's
2.1.10) are made by wltemu instead (*`bootloader auto` produces them*,
below).

**Safe 5 2.7.2 – 2.8.3 on 2.1.16: SysTick.** From the image's code
(2026-12-09): bootloader 2.1.16 writes 0 to `SYST_CSR` before it starts the
firmware (`0x0C01D40A`), and these releases never start SysTick again
before they first wait on it: 2.7.2 (and 2.8.0, the same blank screen) in
`HAL_Delay`-like code (`0x0C082F98`: `WFI` until the tick counter at
`0x30009AFC`, which only the SysTick handler increments, has moved on),
called for the 10 ms low pulse on PB1 at `0x0C0AD1E4`; 2.8.1 (and 2.8.3,
the same lock screen) in a microsecond delay built from the tick and
SysTick's current value (`0x0C0A0712`). Both leave the screen as it is,
USB never enumerates. The firmware seems to count on the bootloader
leaving SysTick running, as the 2.1.6 – 2.1.9 these releases name
presumably did [?]; 2.8.7 and later start it themselves. So these
releases are not runnable without the bootloader they name, which is
not published; this is the stock pair's behaviour, not the emulator's.
A device on 2.1.16 refuses 2.7.2 – 2.8.1 outright and takes 2.8.3 only to
stop on it (settled 2026-12-10, *2.7.2 – 2.8.1 and bootloader 2.1.6*,
below).

**Trying them on a bootloader a later release installs** (2026-12-10,
rsemu 0.0.30, black-box). A release that installs its own bootloader
leaves it in flash, so the emulator itself produces the unpublished
bootloaders: 2.8.9 on 2.1.16 writes its 2.1.10 to `0x0C010000` by 750 ms
(`TRZB`, `T3T1`, 2.1.10, 0x400 + 0x1E000 bytes), 2.8.7 its 2.1.9. A
device downgraded from 2.8.9 to 2.8.3 sits on exactly that 2.1.10. Read
out of the emulated flash (never kept in the repository), and put back as
the bootloader:

- **2.1.10 needs more of the boardloader** than 2.1.16 does. It sets up
  no clock (as the Safe 3's 2.1.10), never clocks GPIOD nor configures the
  FSMC's pins (`RCC_AHB2ENR1` = `0x00060032`, `GPIOD_MODER` = 0 at 1 s),
  and then waits for good on a black screen, polling the panel's TE. With
  the stand-in leaving the Safe 3's clock (`t3::CLOCK_T3B1`), the SRAM
  unprivileged, the FSMC's pins and the panel awake with TE on
  (`t3::HANDOFF_T3T1`, the values bootloader 2.1.16 leaves), 2.1.10 starts
  the firmware: **2.8.9 on its own 2.1.10** reaches its lock screen and
  enumerates at 4 s, as a Safe 5 does at every power-on after its first
  start. Firmware on 2.1.16 is unaffected (2.1.16 programs all of it
  over the stand-in's values).
- **2.8.3 on 2.1.10** then writes its 2.1.8 (`0x0C010010` = 2.1.8 by
  1 s) and, at 909 ms, stops on a MemManage fault (`CFSR` = `0x82`,
  `MMFAR` = `0x10`): a NULL-based read of 16 bytes, in code that allocates
  from the heap in SRAM3 just after the OPTIGA's `OpenApplication` (which
  succeeds). The screen shows only fragments. **2.7.2** stops the same way
  (`MMFAR` = `0x10`) without installing its 2.1.6.
  **Found and fixed on 2026-12-10** (rsemu 0.0.31): the stand-in's fault.
  `WLTEMU_EXC` showed the firmware dropping to unprivileged thread mode
  (`CONTROL` = 1) just before the fault, with its heap pointers at
  `0x3007E5D0` and `0x30080000`, in SRAM3. SRAM3 is 512 KiB, 32
  super-blocks of MPCBB3 (RM0456 Rev 7 §5.4, Table 33; rsemu's `st.gtzc`
  has the same 32), and `t3::sram_unprivileged` cleared only the first 16
  `PRIVCFGR` words, so the upper 256 KiB stayed privileged and every
  unprivileged access there read zero (the silent fail of §5.4.2): a NULL
  from the allocator. With all 32 cleared, **2.7.2, 2.8.0, 2.8.1 and 2.8.3
  on that 2.1.10 reach their lock screens and enumerate**
  (`1209:53c1` configured within 8 s). Releases on 2.1.16, and the
  Safe 3 rev. B's 2.8.3 on its 2.1.10, are unaffected (checked).
  Their screen still showed only fragments (the lock screen's rings, a
  few vertical strokes, no text) and the UI never moved on to
  `ResetDevice`'s screens. **Also the stand-in:** these releases and
  that 2.1.10 never program GTZC1's TZSC (`SECCFGR1`–`3`, `PRIVCFGR1`–`3`
  all read zero, where 2.1.16 and firmware 2.8.7 – 2.13.1 leave
  `SECCFGR` = `0x000FFFFF` / `0x000001FF` / `0x007FFFFF`), and they draw
  through the DMA2D (two million DMA2D register reads in 2 s): with
  `SECCFGR3.DMA2DSEC` clear the DMA2D is a Non-secure master (RM0456 Rev
  7 §5.4, Table 4), so its writes into the Secure frame buffer were
  dropped. The stand-in now leaves the DMA2D a Secure master
  (`SECCFGR3.DMA2DSEC`, `t3::TZSC_SECURE`, the Safe 5 only) [?], and
  2.7.2 – 2.8.3 draw their UI and run the scenarios (below). Only that
  bit: what else the boardloader leaves in the TZSC is in *The TZSC the
  boardloader leaves*, below.
- **2.1.9** (from 2.8.7) did not start any firmware on the stand-in: it
  polled RCC and three GPIO ports every 100 µs for good. **Found
  2026-12-10** (from the image's code and black-box): that is its
  `HAL_Delay`-like wait (`0x0C019180`), which reads a tick count at
  `0x30000680` that only its SysTick handler (`0x0C01CE2C`) increments,
  and `WLTEMU_EXC` showed SysTick off (`syst=0x0/0`). 2.1.9 never programs
  SysTick (no SysTick register in its image; 2.1.10 and 2.1.16 program it,
  2.1.10 to a reload of 159 999), and its reset handler ends with `cpsie
  f`, as every Trezor stage's does. So the boardloader leaves SysTick
  running [?], as on the Model T (bootloaders 2.0.2 and 2.0.3), and enters
  the bootloader with `FAULTMASK` set. The stand-in now does both on the
  Safe 5 (`t3::SYSTICK_T3T1`: 1 ms of the 160 MHz core, reload 159 999,
  `CSR` = 7, the last step; `direct::image_masked` on both U5 boards), and
  2.1.9 starts 2.8.7 (and 2.8.3), which enumerate. The other bootloaders
  are unaffected: 2.1.10 and 2.1.16 program SysTick over it, 2.1.16 stops
  it before its jump.

**`bootloader auto` produces them** (2026-12-10). A firmware that
installs its own bootloader leaves it in flash, so the emulator itself
can make the unpublished ones: `t3::installed_bootloader` runs the
release on a bootloader, waits until another bootloader is in flash, and
reads it back twice, 200 ms apart (`TRZB` header, the model's tag, the
header's lengths at +4 and +12). `sources::TREZOR_DERIVED_BOOTLOADERS`
names how each is made, and `bootloader auto` (the CLI, `wltemu matrix`,
`wltemu serve`) takes them as if published, running the install once and
keeping the result in the firmware cache (`files/trezor/derived/`, with
its first-seen SHA-256 beside it; never in the repository):

| bootloader | installed by | over | bytes | then runs |
|---|---|---|---|---|
| 2.1.6 | carried by 2.7.2 (the same in 2.8.0 and 2.8.1), inflated | | 109 568 | 2.7.2 – 2.8.1 |
| 2.1.9 | 2.8.7 | 2.1.16 (published) | 115 712 | 2.8.7 |
| 2.1.8 | 2.8.3 | that 2.1.9 | 115 712 | 2.8.3 |
| 2.1.10 | 2.8.9 | 2.1.16 | 123 904 | 2.8.9 – 2.10.0 |
| Safe 3 rev. B 2.1.8 | carried by 2.8.3 (the same in 2.8.7 and 2.8.9), inflated | | 96 768 | 2.8.3 – 2.8.9 (since 2026-12-11) |

So every Safe 5 release runs on the bootloader it names, as on a device
updated to it (or, for 2.7.2 – 2.8.1, as one that never left them).
`wltemu fw installed-bootloader <model> <version> <bootloader file>
<out>` makes one by hand. **The browser build makes them too** (since
2026-12-10): `bootloader auto` answers the page `{derived: {file,
version, installer, on}}` for one of them, and the page fetches the
release (and the bootloader it goes over, made the same way first if it
is one of these), runs `wltemu_derive_bootloader` (`src/wasm.rs`: the
same `t3::derived_bootloader` the CLI calls) in a worker of its own, and
keeps the result in the browser's Cache Storage with its SHA-256
(`web/src/firmware/index.js`, `derivedBootloader`). The 2.1.9 the page
makes is the CLI's byte for byte (`web/e2e/run.mjs`, "Safe 5 2.8.7: the
bootloader Trezor does not publish, made in the page", which runs on
cached images and skips without them; 2.1.9 in about 3 s in headless
Chrome). Over `wltemu serve` the server makes them, as `wltemu fw` does
(`firmwareFetch` with the bootloader); a page on a server that fetches no
firmware, which fetches the files itself, has the server make it from
them (`deriveBootloader`, since 2026-12-11: the same
`t3::derived_bootloader_named` as `wltemu_derive_bootloader`;
`tests/serve.rs`). The page's copies of `TREZOR_DERIVED_BOOTLOADERS`
and `TREZOR_UNPUBLISHED_BOOTLOADERS` (`web/src/firmware/index.js`, which
it needs before any wasm is loaded) are checked against the library's by
`tests/trezor_web_lists.rs`.

**2.7.2 – 2.8.1 and bootloader 2.1.6** (settled 2026-12-10, from the
images and by running them). Until then these three ran on 2.8.3's 2.1.8,
taken for a device downgraded from 2.8.3, because none of them was seen
to install the 2.1.6 they name over 2.1.8 – 2.1.10. Why, and that no such
device can exist:

- **The carried bootloader.** A Safe 5 release keeps the bootloader it
  carries as a raw DEFLATE stream (RFC 1951) in its image, with the
  stream's address as a literal (2.7.2: the stream at `0x0C1D29C0`, the
  literal at `0x0C082EDC`; from the image's code). 2.8.3's inflates to
  the 2.1.8 it writes into flash, byte for byte; 2.7.2's, 2.8.0's and
  2.8.1's to one and the same 2.1.6 (`TRZB`, `T3T1`, 2.1.6, 109 568
  bytes).
- **Monotonic versions.** The byte at +29 of a bootloader's header is 1 in
  that 2.1.6 and 2 in 2.1.8, 2.1.9, 2.1.10 and 2.1.16; the same byte of a
  firmware's `TRZF` header is 1 in 2.7.2, 2.8.0 and 2.8.1 and 2 from 2.8.3
  on. A release does not install a bootloader whose byte is lower than the
  installed one's (*step 2* above): so 2.7.2 – 2.8.1 never install 2.1.6
  over 2.1.8 or later. (2.8.3 does install its 2.1.8 over 2.1.9: the same
  byte, an older version.)
- **The bootloaders refuse those releases.** Run, through bootloader mode
  and `trezor upload` (the `bootloader-update.wlt` steps): on 2.1.16 (with
  2.11.0 or 2.13.1 installed) 2.7.2 is refused at its first chunk,
  `Failure "Firmware downgrade protection"`; on 2.1.8 (with 2.8.3
  installed) `Failure "Cannot downgrade to this version"`. On 2.1.16, 2.8.3
  (byte 2) is accepted and written (`Success`) and then never starts (the
  SysTick 2.1.16 stops, above), while 2.8.9 and 2.10.0 are accepted and
  run. So **a device on 2.1.16 takes none of 2.7.2 – 2.8.3 in a usable
  way**: it refuses 2.7.2 – 2.8.1 and is left stuck by 2.8.3.

A device that runs 2.7.2 – 2.8.1 is therefore on the 2.1.6 they carry,
as it left the factory. `bootloader auto` now gives them that one
(`TREZOR_DERIVED_BOOTLOADERS`: inflated from 2.7.2's image by
`t3::carried_bootloader`, no run needed), and 2.7.2 on it reaches its lock
screen and enumerates at about 5 s, and passes `onboarding.wlt`.

**Bootloader 2.1.9 and an uploaded 2.8.3** (settled 2026-12-11,
black-box). A run of the `bootloader-update.wlt` steps on 2.8.7 / 2.1.9
with `trezor upload fw:2.8.3` sat on "Waiting for host..." after the
first piece and timed out waiting for `Success`. Not the emulation, and
not the tap's position: the scenario's timing. 2.1.9 takes the first
piece (16 384 bytes, the headers) and keeps "Waiting for host..." up for
about 0.7 s while it checks it, so `settle 500ms` returned before the
confirmation came up and the INSTALL tap landed on the old screen. The
confirmation is **"DOWNGRADE FW / Firmware version 2.8.3 by Trezor"**
(CANCEL / INSTALL; 2.8.9 instead gets "UPDATE FIRMWARE"), and once it is
up 2.1.9 lets taps pass for a while: INSTALL or CANCEL tapped 1 s or 2 s
after it changed nothing, 4 s after it was taken [?: why, not looked
into; 2.1.16's screen takes a tap 1 s after]. Awaited as a change of
screen and tapped 4 s later, **2.1.9 accepts 2.8.3**: it asks for the
other twelve pieces, writes them ("Installing firmware"), answers
`Success` and restarts into 2.8.3, which answers `Features` 2.8.3 and
writes its 2.1.8 over 2.1.9 (`0x0C010010` = 2.1.8 by 56 s): the same
byte at +29, an older version, as above. `bootloader-downgrade.wlt`
(`scenarios/trezor-t3t1/`) runs it.

**The TZSC the boardloader leaves** (2026-12-10, rsemu 0.0.32,
RM0456 Rev 7 §5 and black-box). GTZC1's TZSC resets every `SECCFGRx` and
`PRIVCFGRx` to 0 (§5.6.2, §5.6.5: every securable peripheral Non-secure
and unprivileged); TZEN = 1 makes only the MPCBBs reset Secure and
privileged (§5.4.6). `WLTEMU_PEEK` of `TZSC_CR`, `SECCFGR1`–`3` and
`PRIVCFGR1`–`3` once each stage runs:

| stage | `SECCFGR1`–`3` | `PRIVCFGR1`–`3` | `TZSC_CR.LCK` |
|---|---|---|---|
| bootloader 2.1.16 + firmware 2.13.1 | `000FFFFF` `000001FF` `007FFFFF` | the same | 0 |
| firmware 2.8.7 (on 2.1.9), 2.8.9 (on 2.1.10 or 2.1.16) | the same | the same but `PRIVCFGR3` = `007FFFDF` (the DMA2D unprivileged) | 0 |
| bootloaders 2.1.8 – 2.1.10, firmware 2.7.2 – 2.8.3 | never written: what the stage before left | the same | 0 |

So only the older stages see the boardloader's values, and what they show:

- **`PRIVCFGR1`–`3` clear.** With all three set as the later stages set
  them (tried, not kept), 2.7.2 and 2.8.3 on 2.1.8 never enumerate on USB:
  their thread mode runs unprivileged, and an unprivileged access to a
  privileged peripheral reads zero and is ignored (§5.4.2). On a device
  they enumerate, so the boardloader leaves them clear (their reset
  value).
- **`SECCFGR3.DMA2DSEC` set** (above): with it clear the DMA2D, a Non-secure
  master then, cannot write the Secure frame buffer.
- **The other `SECCFGR` bits: not observable from these stages.** A
  peripheral's bit only refuses Non-secure transactions (§5.4.2: a Secure
  access to a Non-secure peripheral passes); every stage runs Secure, and
  the bus masters they drive besides the core are the DMA2D and the
  GPDMA, whose channels carry their own security (§17.4.14). With all
  three words as 2.1.16 sets them (tried, not kept), 2.7.2, 2.8.1 and
  2.8.3 boot and enumerate as before and 2.8.3 passes `restore.wlt`.
  Round 3's "2.8.9 on 2.1.16 lost the word-count tap" with them was not
  the TZSC: with the DMA2D bit alone, seeds 2 – 4 of the same build lost
  it too. `WLTEMU_TOUCH_I2C=1` showed why: the scenario tapped "Tap to
  continue" while the lock screen still held still before the terms came
  up, the firmware read only that tap's lift-up, and every later tap
  landed a screen early. The Safe 5's `recover-abandon.inc` and
  `onboarding.wlt` now take the device's `ButtonRequest` (the terms are up)
  before they tap.

The stand-in keeps the one bit the evidence needs (`t3::TZSC_SECURE`); the
rest is the reset value, which no stage seen can tell from the later
stages' values [?].

**Safe 3 rev. B 2.8.3 and 2.8.7 on 2.1.10: the clock.** (2026-12-09, from
the image's code and black-box.) They stopped on "Cannot initialize
optiga." after about 23 s of virtual time. `WLTEMU_PEEK` of `RCC_CR` and
`RCC_CFGR1` showed the whole boot on the 4 MHz MSIS the part resets to
(`CR` = `0x35`, `CFGR1` = 0): bootloader 2.1.10 sets up no clock (its own
start took 4.8 s), and neither do 2.8.3 and 2.8.7, where 2.8.9 does
(its clock set-up ends at `0x0C0613F4`: PLL1 from HSI16 to 160 MHz, four
wait states, `SystemCoreClock` = 160 000 000) and bootloaders 2.1.16 and
2.1.18 leave the same registers. 2.8.7 nevertheless starts with
`SystemCoreClock` = 160 000 000 in its initialised data (`0x0C07EA2C`),
so it counts on an earlier stage having set the PLL: the boardloader
[?]. At 4 MHz its interrupt-driven I2C (I2C1 handled at IRQ 55/56)
lost the race with its own timeout: the OPTIGA tap (`WLTEMU_OPTIGA=1`)
showed the `OpenApplication` frame cut after 14 of its 27 bytes, ten
times, then the error. The boardloader stand-in now leaves the clock as
2.8.9 sets it (`t3::CLOCK_T3B1`): 2.1.10 starts the firmware in 0.15 s,
2.8.7 writes its 2.1.8, enumerates at 3.5 s and passes all five scenarios
(`wltemu matrix`, rsemu 0.0.29, 5 of 5), and the releases that set the
clock themselves did not move (2.8.9, 2.8.10, 2.10.0, 2.13.1: 20 of 20,
an empty prefix cache, `--jobs 2`). No second boot or power cycle is
involved.

**Safe 3 rev. B 2.8.3 on 2.1.10: the SRAM's privilege.** (2026-12-09,
from the image's code and black-box.) With the clock fixed, 2.8.3 wrote
its 2.1.8 (done by 0.45 s), opened the OPTIGA's application and, about
40 ms later (492.5 ms of virtual time, seeds 1 to 4 alike), stopped on
"INTERNAL ERROR (UF)": a UsageFault with `CFSR.INVSTATE`. Sampling every
2 µs never caught the stacked frame, because there was none to catch.
`WLTEMU_STEP=<µs>` (below) single-steps the core and prints the last 64
instructions before a fault status bit rises; from 492 515 µs it shows:

- `0x0C0A0E40` (called from `0x0C0826C2`, after the OPTIGA start-up):
  `MOVS r3, #1; MSR CONTROL, r3; ISB`: thread mode drops to unprivileged;
- the next function (`0x0C080810`, a stack-protected one) pushes
  `{r0, r1, r2, lr}` and loads the stack canary from `0x30001E90`: the
  load returns 0 and none of the pushed words reaches the stack (a debug
  read still shows the old contents), and the `LDR PC, [SP], #4` at
  `0x0C08084C` loads 0 into the PC, Thumb bit clear: the INVSTATE fault.
  Its exception frame is lost the same way, so the handler finds garbage.

So every unprivileged data access to SRAM1 and SRAM2 read zero and was
ignored. That is the GTZC behaving as RM0456 Rev 7 says: with TZEN = 1
every `MPCBBz_SECCFGRx` and `PRIVCFGRx` resets to `0xFFFFFFFF`, "making
these internal memories block secure and privileged by default" (§5.4.6),
and an unprivileged access to a privileged block "follows a silent-fail
behavior, returning all zero data for read and ignoring any write", no
bus error (§5.4.2). rsemu's `st.gtzc` models both. Neither 2.8.3 nor the
2.1.8 it carries nor bootloader 2.1.10 holds a GTZC address anywhere in
its image; 2.8.7, 2.8.9 and bootloader 2.1.16 do and program the MPCBBs
themselves (`WLTEMU_PEEK` of `PRIVCFGR`: all of SRAM1–3 unprivileged but
SRAM1's last block and the start of SRAM2; 2.8.7 at about 560 ms, 2.1.16
at about 200 ms). So on a device the stage before 2.8.3, the boardloader,
must leave the SRAM unprivileged [?]. The stand-in now does
(`t3::sram_unprivileged`: every `PRIVCFGR` of MPCBB1–3 cleared, the
blocks still Secure), and 2.8.3 writes its 2.1.8, reaches its lock
screen, enumerates at about 3.2 s and passes all five scenarios (below).
The releases that program the GTZC themselves did not move (2.8.7,
2.8.10, 2.13.1: 15 of 15, `--jobs 3`, an empty prefix cache). Not an
emulation fault: no rsemu issue.

On bootloader 2.1.16 or 2.1.18 instead 2.8.3 waits forever in a
`HAL_Delay`-like `WFI` loop at `0x0C082544` on a tick SysTick never moves
(both stop SysTick before the jump, as the Safe 5 2.7.2 – 2.8.3 case
above); `bootloader auto` does not use them for it.

**Safe 3 rev. B 2.8.3 – 2.8.9 on their own 2.1.8** (2026-12-11, from the
images and black-box). Until then they ran on 2.8.10's 2.1.10, as on a
device downgraded from 2.8.10, and wrote their 2.1.8 over it at the first
start. A device that left the factory with one of them never saw 2.1.10:
2.8.3 is the rev. B's first release (the manifest's `min_firmware_version`
for every later one), and all three releases carry **one and the same
2.1.8** (inflated by `t3::carried_bootloader`: SHA-256 `7d18d81e…`,
96 768 bytes, monotonic byte 2), which 2.8.3 writes over 2.1.10 byte for
byte (`wltemu fw installed-bootloader`). The method is sound: 2.8.10's
carried 2.1.10 is the published `bootloader-t3b1-2.1.10.bin` byte for
byte. Whatever the factory wrote first (the manifests' `min_bootloader_version`
is 2.1.7, never published [?]), a unit running 2.8.3 – 2.8.9 is on that
2.1.8 from its first start on. So `bootloader auto` now inflates it from
2.8.3 (`TREZOR_DERIVED_BOOTLOADERS`) and they boot on it directly.

On it they first sat on the bootloader's boot screen (the padlock and
"Trezor Safe 3") with USB down: `WLTEMU_EXC` showed the core in 2.1.8
(`VTOR` = `0x0C010400`) at `0x0C0191B0`, re-reading a word at
`0x3000066C`, SysTick off (`syst=0x0/0`): the same wait the Safe 5's
2.1.9 makes on a tick only its SysTick handler moves. The rev. B's
stand-in now leaves SysTick running too (`t3::SYSTICK`, as on the Safe 5,
last in the hand-off); 2.1.8 starts 2.8.3, which enumerates by 5.5 s.
Bootloaders 2.1.10, 2.1.16 and 2.1.18 program SysTick (or stop it)
themselves, over it.

**"INTERNAL ERROR / SO @ 0x0C06AA74"** (Safe 3 rev. B, 2.13.1 installed
through 2.1.16, `bootloader-update.wlt` with seeds 1 and 7 of 1–7): a
stack-limit UsageFault (`CFSR.STKOF`) at the `SUB SP, #204` of the
function at `0x0C06AA70`. It is the firmware's own stack running out, not
an emulation fault. From the image's code and black-box:

- the update in step 1–4 runs in the SVCall handler (priority 0xF0), on
  the 8 KiB kernel stack (`0x30030000`–`0x30032000`, `MSPLIM` =
  `0x30030080`, set by the reset handler); its frame is 3472 bytes, and the
  ed25519 check of the carried signature (`0x0C06DEF0`) goes below
  `0x30030300`;
- SysTick (priority 0x80) preempts it; its timer dispatch (`0x0C066D18`)
  runs a random-delay callback (`0x0C059274`) that takes a byte from a
  64-byte pool and, when the pool is spent, refills it with a ChaCha DRBG
  (`0x0C06B6DC`, whose block function is `0x0C06AA70`): 496 bytes more,
  the 8-word exception frame included (`EXC_RETURN` `0xFFFFFFF1`, no FP
  context);
- the fault needs that refill to land while the verification is at its
  deepest (it preempted at `SP` = `0x30030298`). In a run where it
  preempted at `0x30030350` instead, the stack bottomed out at `0x30030118`,
  inside the limit.

The exception frame, the stack-limit check and the priorities (read back:
SVCall 0xF0, SysTick 0x80, `PRIGROUP` 3) are as the firmware programs and
RM0456/ARMv8-M define them, so whether a device hits it depends on its
timing alone, which the emulator does not reproduce cycle for cycle. On
the device a replug would start the update again. The T3B1 scenario uses
seed 2.

### Not working yet

- Direct boot of 2.6+: "Invalid bootloader header" (the firmware checks
  the bootloader; direct boot has none). With a bootloader these boot.
- No backlight model; the FT6x06's reset line and PC5's function are unknown.
- After a software reset (`RebootToBootloader`, or the bootloader starting
  a freshly installed firmware) the USB stays as the code before the reset
  left it until the next stage re-initializes it: rsemu 0.0.29 resets the
  core alone on `SYSRESETREQ`, the peripherals keep their state, where the
  part resets them all (RM0090 §6.1.2). So the host still sees the
  firmware's device (`1209:53c1`, configured) while the bootloader sits on
  its menu with its USB off; on the device it would see none. A message
  sent then is lost. Nothing depends on it (the bootloader's own USB
  initialization re-enumerates, *Bootloader mode*). rsemu#210 is fixed in
  0.0.30 (58586d1a: `SYSRESETREQ` resets the whole F4 or U5 part).
  `bootloader-update.wlt` still passes on the Model T, the Safe 5, the
  Safe 3 rev. B and the Model One on it (2026-12-10); the Safe 3 rev. A's
  needs the OPTIGA stop-gap (*Stop-gaps in wltemu*). Not re-checked: what
  the host sees on the menu now.

### Stop-gaps in wltemu

None since rsemu 0.0.25. The OTP area (programmable), the device signature,
USB OTG HS (bus `usbhs`) and DMA2D are the `stm32f427` machine's (#101,
#102); TE is the ST7789's own output, given its 10 MHz oscillator by an
edit in `t2.rs` (#99); and an edge on the touch /INT reaches EXTI4 through
`gpioc.in4` (#116). The `wltemu.*` stop-gap classes are gone.

## Safe 5 (T3T1) and Safe 3 rev. B (T3B1)

`machines/trezor-t3t1.board`, `machines/trezor-t3b1.board`,
`src/wallet/trezor/t3.rs`, `tests/trezor_t3.rs`. Status in the catalog:
**Runs** (both): on their stock bootloaders they reach their lock screens,
enumerate on USB and speak the wire protocol (below). Learned from firmware
2.13.1 (both), bootloaders 2.1.16 (Safe 5) and 2.1.16/2.1.18 (Safe 3), on
2026-12-06.

### Boot

Both models run every stage **Secure** on rsemu's `stm32u585-tz` (TZEN = 1):
the vector tables point into the flash's Secure alias and their initial SP
into Secure SRAM (`0x30032000` for the firmware).

- **Firmware** at `0x0C050000` (vendor header 0x400 bytes on the Safe 5,
  0x200 on the Safe 3, vector table after the 1024-byte `TRZF` header:
  `0x0C050800` / `0x0C050600`), contiguous. 1416 pointers land on string
  starts at that base in Safe 5 2.13.1, at most 143 at any other
  (docs/firmware.md).
- **Bootloader** at `0x0C010000` (`TRZB` header 0x400, model tag `T3T1` /
  `T3B1` at +24, vectors at `0x0C010400`): 125 (Safe 3 2.1.18) and 174 (Safe
  5 2.1.16) pointers land on string starts with that base, at most 6 with
  any other tried (0x0C00F000 – 0x0C020000).
- **Secret area**: the first two 8 KiB sectors, `0x0C000000`–`0x0C003FFF`,
  left **erased**, as a factory leaves them (below).
- **Boardloader**: not published. Our direct-boot stub (`direct.rs`) sits
  right after the secret area, at `0x0C004000`, and the core resets there
  (SECBOOTADD0, an edit of the MCU file's `boot`). Its hand-off table is
  short: the RNG running, the FPU on, the clock at 160 MHz and the SRAM
  unprivileged (*Firmware that installs its own bootloader*), and on the
  Safe 3 the OLED up (below), on the Safe 5 the FSMC's pins and the panel
  awake with TE on (since 2026-12-10: bootloader 2.1.10, which 2.8.9 –
  2.10.0 install, needs all of it; 2.1.16 and the firmware it starts set
  the same values themselves, so their screens did not change). In the last 256 bytes before the bootloader
  (`0x0C00FF00`) it leaves the board-capabilities block the firmware reads
  the model from (*Firmware that installs its own bootloader*, above).

`WLTEMU_BOOTLOADER=<file>` (or `bootloader auto` in a scenario) runs a stock
bootloader behind the stub, as on the Model T; without one the stub enters
the firmware (direct boot, which stops on the firmware's "Invalid bootloader
header" screen: as on the Model T from 2.6, the firmware checks the
bootloader).

#### The secret area, and "version_check.c:29"

The bootloader stopped on **"Internal error / version_check.c:29"** while
our stub sat at the start of flash. Found black-box (the bootloader 2.1.16
image read as data and disassembled around the one place that names
`version_check.c`; no source):

- The bootloader carries a table of flash areas, each a list of (first 8 KiB
  sector, count): (0, 2) is the one its monotonic counters live in, (8, 16)
  the bootloader, (24, 8) and (32, 8) the two storage areas, (40, 208) the
  firmware, (248, 8) the area after it [?].
- A monotonic counter is a run of 16-byte blocks: its value is the number of
  blocks written before the first erased one, and any written block after
  that is an error. The bootloader's counter is at +0x30 of the area, the
  firmware's at +0x430, 0x400 bytes each.
- `version_check.c:29` is the bootloader setting its own counter (to 2 for
  2.1.16) and failing to read it back: our stub's code and its table at
  +0x100 made a written block after an erased one.
- The same area holds a `TRZS` header at +0 and, at +0x10, 32 bytes the
  bootloader copies into TAMP's backup registers (`0x56007D00`: SAES's boot
  hardware key) when the header is there ("Failed regenerating BHK", "secret
  erase failed" are its messages). Erased, the bootloader goes on without;
  the firmware then keeps its storage keys through the OPTIGA (below).

So the stub moved out of the area; nothing is minted into it (the device
starts as a factory-fresh one, and what the boot chain writes there, it
writes itself).

### What runs (rsemu 0.0.28, 2026-12-07)

| model | bootloader | firmware | screen | USB |
|---|---|---|---|---|
| Safe 5 | 2.1.16 | 2.13.1 | its lock screen (green rings, padlock), then the onboarding | 1209:53c1, the wire protocol: `Initialize` → `Features` (model "Safe 5", internal_model T3T1) |
| Safe 3 | 2.1.18 | 2.13.1 | "Trezor Safe 3" lock screen, then the onboarding | the same (model "Safe 3", internal_model T3B1) |

#### Scenarios

`scenarios/trezor-t3t1/`, `scenarios/trezor-t3b1/` (READMEs there): the
Model T's five, native, each on its stock bootloader (`bootloader auto`).
`wltemu matrix --versions all --jobs 4`, rsemu 0.0.28, 2026-12-07, every
release in the manifest, the prefix cache on (host time per run; the host
was shared with other work):

| model | firmware | bootloader | onboarding | restore | passphrase | sign-message | sign-btc |
|---|---|---|---|---|---|---|---|
| Safe 5 | 2.11.0 – 2.13.1 (10 releases) | 2.1.16 | **pass** (up to 3.5 min) | **pass** (about 4 min) | **pass** | **pass** | **pass** |
| Safe 5 | 2.8.9 – 2.10.0 but 2.9.0 (5) | 2.1.16 (2.11.0's; 2.1.10 is not published), replaced by its own 2.1.10 | **pass** (2–2.5 min) | **pass** (2.5–3 min) | **pass** | **pass** | **pass** |
| Safe 5 | 2.9.0 | the same | stops on first boot, as the Safe 3's (below) | | | | |
| Safe 5 | 2.8.7 | 2.1.16 (2.1.9 is not published) | **pass** (the older UI: "Swipe up") | **pass** | **pass** | **pass** | **pass** |
| Safe 5 | 2.7.2 – 2.8.3 (4) | 2.1.16 (`bootloader auto`; 2.1.6, 2.1.8 are not published) | wait on a SysTick the bootloader stopped (*Firmware that installs its own bootloader*) | | | | |
| Safe 5 | 2.7.2 – 2.8.3 (4) | the 2.1.10 2.8.9 installs, read out of the emulated flash and supplied (rsemu 0.0.31, since 2026-12-10) | **pass** | **pass** | **pass** | **pass** | **pass** |
| Safe 5 | 2.7.2 – 2.10.0 but 2.9.0 (8) | `bootloader auto`: the one each names, made in the emulator (2.1.8 for 2.7.2 – 2.8.3, 2.1.9 for 2.8.7, 2.1.10 for 2.8.9 – 2.10.0; rsemu 0.0.32, since 2026-12-10, later) | **pass** | **pass** | **pass** | **pass** | **pass** |
| Safe 3 | 2.11.0 – 2.13.1 (10) | 2.1.16, 2.1.18 | **pass** (1–2 min) | **pass** (6.5–9.5 min) | **pass** | **pass** | **pass** |
| Safe 3 | 2.8.10, 2.9.1, 2.9.4, 2.10.0 | 2.1.10 | **pass** (1–1.5 min) | **pass** (6.5–8 min) | **pass** | **pass** | **pass** |
| Safe 3 | 2.9.0 | 2.1.10 | stops on first boot (below) | | | | |
| Safe 3 | 2.8.9 | 2.1.8, the one it carries (not published; `bootloader auto` inflates it from 2.8.3, since 2026-12-11; before, 2.8.10's 2.1.10, replaced by it) | **pass** | **pass** | **pass** | **pass** | **pass** |
| Safe 3 | 2.8.7 | the same | **pass** | **pass** | **pass** | **pass** | **pass** |
| Safe 3 | 2.8.3 | the same | **pass** | **pass** | **pass** | **pass** | **pass** |

**Re-run on rsemu 0.0.32** (2026-12-10, after the OPTIGA reset by its
pin landed): `wltemu matrix --versions all --jobs 3`, an empty prefix
cache, 3952 s of wall time: **100 of 105**, with no file supplied by
hand: every release on `bootloader auto` (2.7.2 – 2.10.0 on the
bootloader the emulator makes, *Firmware that installs its own
bootloader*), the stand-in leaving SysTick running and `FAULTMASK` set,
and the restore and onboarding tapping only after the device's
`ButtonRequest`. The five others are 2.9.0's first-boot crash. So every
release but 2.9.0 passes all five.

**Every release, 2.9.0 included** (2026-12-10, later; rsemu 0.0.32,
`--versions all --jobs 3`, an empty prefix cache for the new build, 4181 s
of wall time): **104 of 105** in one matrix run, with 2.7.2 – 2.8.1 on the
2.1.6 they carry (*2.7.2 – 2.8.1 and bootloader 2.1.6*) and 2.9.0
replugged once after its first-boot crash (`first-boot.inc`, *2.9.0's
first-boot crash*). The one failure was 2.9.0's onboarding reading `x`
in "express" in a face the font had not met; learned, the run passes. So
**105 of 105**: all five scenarios on all 21 releases.

**The font relearned on rsemu 0.0.31** (2026-12-10). `trezor-t3t1.glyphs`
was learned again from scratch, screen by screen, from the emulator's own
renders (the Safe 3 and Model T fonts did not help: other typefaces), and
is now kept in the glyph repository's history (`~/.local/share/wltemu/
glyphs`, a local git repository, never published). On 2.13.1 all five
scenarios pass with it; then 2.10.0, 2.8.9 and 2.8.7 (each draws its own
variant of most glyphs: 2.8.9 and 2.8.7 a pixel apart, 2.10.0 asks
"Select word N of 12:" with a colon) were learned and pass too. The
recovery's "Word N of 12" is learned run by run, the words coming in
order (a script that reruns the restore and labels the title with the
next number).

`wltemu matrix --versions all --jobs 3` (rsemu 0.0.31, the prefix cache
on, 3576 s of wall time, 2026-12-10): **70 of 105**. The 35 others: the
five scenarios of 2.9.0 (its first-boot crash, below) and of 2.7.2 –
2.8.3 on `bootloader auto`'s 2.1.16 (they wait on SysTick), 25; and ten
glyphs the font had not met (the onboarding's words on 2.9.1, the check's
`v` on 2.11.0 – 2.12.4, two passphrase screens on 2.8.7 / 2.8.9). All ten
pass once learned and re-run. Then 2.7.2 – 2.8.3 on the emulator-made
2.1.10 (copies of the scenarios with `bootloader <file>`, after the two
stand-in fixes below): 14 of 20 in one matrix, the six others glyphs
(2.7.2 draws its word page lower, which `onboarding.wlt` now reads too),
all passing once learned. So **every release but 2.9.0 passes all five**:
75 runs on `bootloader auto`, 20 on the supplied 2.1.10. The early
releases' matrix ran the final build; the 70 and the ten re-runs ran
before the DMA2D hand-off (`t3::TZSC_SECURE`), which bootloader 2.1.16
overwrites (2.8.9's set and 2.9.1's onboarding re-run on the final build:
pass).

**On rsemu 0.0.30 (2026-12-10): the Safe 5's scenarios were not re-run.**
Its glyph font (`trezor-t3t1.glyphs`) is gone: it lived outside the
repository, as every font does (CLAUDE.md), and no copy of it was left.
The Safe 3's was down to a few dozen glyphs, and the rev. A's was missing
too. A TFT font has to be learned again screen by screen and release by
release (the text is anti-aliased, and 2.8.9 draws nearly every glyph a
pixel apart from 2.8.10). That was not done here.

What was checked on the Safe 5, with the stand-in's new hand-off
(*Firmware that installs its own bootloader*):

- `bootloader-update.wlt` passes, with a 1 s wait added before its
  INSTALL tap (the screen now settles about 0.5 s sooner);
- 2.13.1, 2.8.9 and 2.8.7 boot on `bootloader auto` and answer
  `Features`;
- 2.8.9 also runs on the 2.1.10 it installs.

The Safe 3 rev. B and rev. A fonts were rebuilt (*Safe 3 rev. A*, and
below).

**Safe 3 rev. B on rsemu 0.0.30** (2026-12-10). The font was first
rebuilt on 2.13.1: all five scenarios pass there, with the restore's
"WORD N OF 12" digits learned run by run (the words come in order). Then
`wltemu matrix --versions all --jobs 3` (the prefix cache on, 3704 s):
**64 of 90**. The 26 failures:

- the five on 2.9.0, its first-boot crash, as before;
- the onboarding on 2.8.3 – 2.9.1 (5 releases): word-face letters (`y`,
  `w`, `x`) the new font had not met;
- `sign-btc.wlt` on 2.8.3 – 2.13.0 (16 releases): the fee screen's "Fee
  rate:" and "sat/vB".

With those learned, all 21 failures that were not 2.9.0 were re-run and
passed (16 of 16 `sign-btc`, 5 of 5 onboarding; one boxed carousel `y`
learned along the way). So **85 of the 85 runnable runs pass**, every
release from 2.8.3 to 2.13.1 but 2.9.0. `bootloader-update.wlt` passes
too. Nothing pointed at the emulation.

**Re-run on rsemu 0.0.31** (2026-12-10, `--versions all --jobs 3`, the
prefix cache on, 2686 s of wall time, the final build with all 32 of
SRAM3's MPCBB words cleared by the stand-in): **85 of 90** in one matrix
run, every runnable run; the five others are 2.9.0's first-boot crash.
No glyph was missing.

**Every release, 2.9.0 included** (2026-12-10, rsemu 0.0.32, the
masked hand-over, `--versions all --jobs 3`, an empty prefix cache for the
new build, 2862 s): **90 of 90** in one matrix run, 2.9.0 replugged once
after its first-boot crash (`first-boot.inc`, *2.9.0's first-boot
crash*).

**2.8.3 – 2.8.9 on their own 2.1.8** (2026-12-11, rsemu 0.0.32, the
stand-in leaving SysTick running, `--versions all --jobs 3`, an empty
prefix cache for the new build, 2937 s): **90 of 90** in one matrix run,
2.8.3 – 2.8.9 booting straight on the 2.1.8 they carry (*Firmware that
installs its own bootloader*), every other release as before.

Safe 5: 50 of the 50 runnable runs pass (1897 s of wall time); the
2.8.9 – 2.10.0 rows are of 2026-12-09 (rsemu 0.0.29, `--jobs 3`, the
prefix cache on: 25 of 25, 2.8.10 – 2.10.0 in 723 s of wall time), once
the font had learned what these releases draw differently (2.8.9 draws
nearly every glyph a pixel apart from 2.8.10's). A full run of all 21 releases then
(`--versions all --jobs 2`, the prefix cache on, 3752 s of wall time on a
shared host): 75 of 75 on the 15 runnable ones, the 30 others the six
releases above that stop. Safe 3: 74
of 75 (2275 s of wall time); 2.8.10's onboarding first failed on an `x` the font lacked (its
words included "express") and passes with it learned. The scenarios
passing from a prefix state took 1–2 min each. The Safe 3's 2.8.x rows
are of 2026-12-09 (rsemu 0.0.29; *Firmware that installs its own
bootloader*): 2.8.9 and 2.13.1, 10 of 10, `--jobs 2`, an empty prefix
cache, 372 s of wall time; 2.8.3, 5 of 5, `--jobs 3`, an empty prefix
cache, 222 s.

**2.9.0** (Safe 3 rev. B and Safe 5) stops at its first boot on a
MemManage fault: the release's own bug, and a replug gets past it
(*2.9.0's first-boot crash*, below).

Earlier, on rsemu 0.0.27 (2026-12-06, the Safe 5 on 2.11.1, 2.12.5,
2.13.1, the Safe 3 on 2.8.10, 2.10.0, 2.12.5, 2.13.1, with the stop-gaps
now gone), re-run with `checkpoint restored` at the end of each
`recover-abandon.inc` (docs/automation.md, *Prefix states*), `wltemu
matrix --jobs 4`: the same passes with no
prefix cache, with an empty one and with it filled (Safe 5, 15 of 15: 865
s, 391 s, 249 s of wall time; Safe 3, 20 of 20: 1443 s, 491 s, 106 s) (the
runs shared the host with other work, the no-cache ones with more of it,
so the ratios are rough).

What differs between releases: 2.12 shows page dots beside the Safe 3's
first word line and titles its check "SELECT WORD N OF 12:"; its total
screen confirms with both buttons ("CONFIRM" in the middle, the fee rate
on the right) where 2.13 holds the right one; the Safe 5's 2.11 asks
"Select word N of 12:" with a colon. The Safe 3's "CONFIRM" of a message
takes a hold, not a press.

Older releases:

- **Safe 5 before 2.11** name bootloaders 2.1.6–2.1.10, none published
  (404). On 2.1.16 instead, 2.8.10 and 2.10.0 stopped on "Internal error /
  Incompatible embedded bootloader": our stand-in left no
  board-capabilities block. With one (2026-12-09) they install the 2.1.10
  they carry over 2.1.16 (*Firmware that installs its own bootloader*),
  and `bootloader auto` runs them on 2.11.0's 2.1.16: all five scenarios
  pass on 2.8.9, 2.8.10, 2.9.1, 2.9.4 and 2.10.0. 2.9.0 stops on
  "INTERNAL ERROR / MM @ 0x0C05F924", the Safe 3 2.9.0's fault (from the
  image's code: the same flash-status poll through the Non-secure alias),
  taken as the release's own first-boot crash. 2.8.7 runs, on the older
  UI: its screens say "Swipe up" where 2.8.9 and later say "Tap to
  continue", and a tap there does nothing; the rest of what the scenarios
  touch (the word count, the keyboard and its suggestion, the word pages,
  the backup check, the circle tapped or held) is where 2.8.9 has it. The
  scenarios move on through `next.inc` (tap; swipe up if the screen still
  says "Swipe up"), and all five pass on 2.8.7 (2026-12-09, rsemu 0.0.29,
  `--jobs 3`, an empty prefix cache: 5 of 5, and 10 of 10 on 2.8.9 and
  2.13.1 with the same scenarios). The older UI's strings ("Swipe up",
  no "Tap to continue") are in every Safe 5 image before 2.8.9 (2.7.2 –
  2.8.7); 2.8.9 is the first with the newer one. 2.7.2 – 2.8.3 wait on a SysTick bootloader 2.1.16 stopped (*Firmware
  that installs its own bootloader*): not runnable on it; on the 2.1.10
  that 2.8.9 installs they run all five (since 2026-12-10). Since
  2026-12-10 (later) `bootloader auto` no longer borrows 2.1.16 for any
  of them: it makes 2.1.8, 2.1.9 and 2.1.10 itself, and each release runs
  on the bootloader it names (2.7.2 – 2.8.1 on 2.1.8).
- **Safe 3 2.8.10–2.10.0** run on their bootloader 2.1.10, which reads the
  RNG first thing without setting it up (it spins on `RNG_SR.DRDY` at
  `0x520C0804`): the boardloader must leave it clocked and enabled, and our
  stand-in does [?]. Past that, 2.1.10 verifies and starts the firmware,
  and the firmware never sets up the display either (below, *The display
  hand-off*). With both in the stand-in, all five scenarios pass on 2.8.10,
  2.9.1, 2.9.4 and 2.10.0 (2.9.0: its first-boot crash, above).
  2.8.3–2.8.9 name bootloader 2.1.8, not published, and carry it (one and
  the same in all three): `bootloader auto` inflates it from 2.8.3 and
  runs them on it (since 2026-12-11; before, on 2.8.10's 2.1.10, over
  which they installed it). 2.8.9, 2.8.7 and 2.8.3 run, 2.8.3 once the
  stand-in leaves the SRAM unprivileged, all three on 2.1.8 once it
  leaves SysTick running (*Firmware that installs its own bootloader*).

#### 2.9.0's first-boot crash

**Settled 2026-12-10: the release's own bug, not the emulator's.** Safe 3
rev. B and Safe 5 2.9.0 stop at their first boot on "INTERNAL ERROR / MM @
0x0C05F5E4" (Safe 5: `0x0C05F924`), a MemManage fault with `mmfar =
0x40022020`. From the image's code (Safe 3 rev. B 2.9.0, loaded at
`0x0C050000`) and black-box (`WLTEMU_STEP` up to the fault, with the
Secure MPU's eight regions read out of the core):

1. At its first boot the firmware finds OTP block 3 (`0x0BFA0060`, 32
   bytes) erased (`0x0C067EC0`: every byte `0xFF`), draws 32 random bytes
   and writes them there (`0x0C063178` → `0x0C067E10`), with the MPU in
   its OTP mode (mode 5 of the reconfiguration at `0x0C064208`: region 6
   the OTP and UID area, region 7 the peripherals through **both** aliases,
   `0x40000000`–`0x60FFFFFF`). The quad-word program is the Non-secure
   kind (`0x80000001`, as ST's HAL types an OTP write; the OTP sits in the
   Non-secure flash space, RM0456 Rev 7 §7.3.4), and the HAL-style program
   routine (`0x0C05F65C`) leaves that type in its state word
   (`0x30032018`) when it is done.
2. Later in the same boot the firmware erases a storage page with the MPU
   in its storage mode (mode 6: region 6 the storage area `0x0C030000`–
   `0x0C04FFFF`, region 7 the peripherals' **Secure** alias only,
   `0x50000000`–`0x60FFFFFF`). The erase routine (`0x0C05F83C`) first waits
   for the last operation (`0x0C05F5C0`), which picks the status register
   by the state word's top bit, still set from the OTP write:
   `FLASH_NSSR` through `0x40022020`, which no region of mode 6 covers and
   `PRIVDEFENA` is clear (`MPU_CTRL` = 3), so the read faults (ARMv8-M ARM
   DDI 0553, `MPUCheck`). The trace shows exactly that: `r4` = `0x40022020`
   picked at `0x0C05F5DC` from the state word `0x80000001`, the regions
   as above, `CONTROL` = 0 (privileged).
3. What changed: 2.9.0's default peripheral region (the literal at
   `0x0C0643B0`) starts at `0x50000000`; 2.8.10, 2.9.1 and 2.9.4 have
   `0x40000000` there (both aliases), so the same stale poll reads the
   Non-secure alias and passes. The Safe 5's 2.9.0 has the same change
   (`0x0C06421C`) against its 2.8.10 and 2.9.1. Safe 3 2.9.1's changelog
   reads "Fix crash on first boot".

Nothing in it depends on timing or on a peripheral model: the order of the
two flash operations, the MPU regions and the HAL's state are the
firmware's, and the MPU's behaviour is the architecture's. Earlier checks
(rsemu 0.0.30) ruled out the bootloader (the same fault on 2.1.10 and
2.1.16) and the flash's TrustZone watermarks (a factory part's,
`SECWM1R1` = `SECWM2R1` = `0x007F0000`). The Safe 3 rev. A's 2.9.0, on the
F4 (no TrustZone, no Non-secure alias), runs.

**On a device it is a first boot only.** The OTP write completed before
the fault (block 3 reads its 32 bytes afterwards, `WLTEMU_PEEK`), so at
the next power-on the block is written, the firmware skips step 1, and the
erase polls the Secure register. The Trezor boards now take a power cycle
(`Wallet::power_cycle`: rsemu's cold reset; the flash with its OTP area
and the OPTIGA keep their contents; the stand-in runs again): replugged
after the crash, 2.9.0 reaches its lock screen and enumerates (Safe 3 rev.
B on 2.1.10, 2026-12-10). The scenarios do what a person does: after the
first `run 3s` they include `first-boot.inc`, which power-cycles the
device when the screen is that crash screen (by its hash) and does nothing
otherwise. With it, Safe 3 rev. B 2.9.0 passes `onboarding.wlt` and
`sign-message.wlt` (rsemu 0.0.32, `--no-prefix-state`).

#### The display hand-off (Safe 3 rev. B, 2.8.10–2.10.0)

Found black-box on 2026-12-06 by comparing what 2.12.5/2.13.1 and 2.10.0
leave in the registers (`WLTEMU_PEEK`) and send to the panel (an SPI tap,
`WLTEMU_SPI=spi1`, which prints every burst on the bus's chip select 0):

- 2.10.0 writes SPI1 41 times and then reads it 3.4 million times in 8 s:
  SPI1 is not clocked (`RCC_APB2ENR` = 0), so its writes are lost and the
  status it polls never changes. It sets `PWR_SVMCR.IO2SV` itself, but
  never configures PG2/PG4 (SCK, MOSI), PG5, PG8 or PC8 (D/C): port G and
  PC8 stay at their reset values.
- 2.12.5 and 2.13.1 clock SPI1, configure those pins (PG2/PG4 on AF5,
  PG5/PG8 outputs driven high, PC8 an output), leave `SPI1_CFG1` =
  `0x30070007` and `CFG2` = `0x20420000`, and send the panel, before their
  first frame, 25 command bytes: `AE D5 80 A8 3F D3 00 40 8D 14 20 00 A1 C8
  DA 12 81 CF D9 F1 DB 40 A4 A6 AF` (display off; clock; multiplex 64;
  offset 0; start line 0; charge pump on; **horizontal addressing**;
  **segment remap and COM scan remapped**; COM pins; contrast; pre-charge;
  VCOMH; display on: SSD1306 rev 1.1 §9–§10). Each frame is then `00 10 40`
  and 8 × 128 bytes.
- 2.10.0 sends only `00 10 40` and the 1024 bytes. With SPI1 merely clocked
  the panel stays off; with display-on alone it draws in page mode, one
  page; with horizontal addressing too, the picture is turned 180°; with
  the remaps as well, it is right. So it relies on all 25 bytes having been
  sent before it.

The stand-in (`t3::HANDOFF_T3B1`, `t3::OLED_INIT`) leaves exactly that:
the clocks, the pins, SPI1's configuration, and the 25 bytes sent with D/C
low. That the real boardloader sends the same sequence is an inference
[?] (it is what the same vendor's later firmware sends), not an
observation. 2.12 and later redo it themselves.

Bring-up knobs used here (native builds): `WLTEMU_PEEK=<hex>,...` adds
the 32-bit words at those addresses to every diagnostics line (a debugger's
read: no side effects), and `WLTEMU_SPI=<bus>` prints every burst on that
transactional SPI bus's chip select 0 (`trezor/tap.rs`, `SpiLog`), both on
every Trezor board. `WLTEMU_STEP=<µs>` (`board::Board::step_trace`)
single-steps the core from that instant of virtual time and, when `CFSR`
or `HFSR` turns non-zero (or the PC reaches `WLTEMU_STEP_PC=<hex>`),
prints the last 64 instructions (PC, xPSR, SP, LR, r0–r3 and the four
words at SP, read as a debugger reads them) and exits: the instruction a
fault comes from, before its handler runs. `WLTEMU_EXC=1` adds SysTick,
PRIMASK, BASEPRI, CONTROL, r0–r7, the SVC/PendSV/SysTick priorities,
PRIGROUP, CCR and the NVIC enables to every diagnostics line. Not
timing-faithful: the rest of the machine runs only a nanosecond every 256
instructions or while the core sleeps, so start it just before the fault
(from a `WLTEMU_TRACE=1` run).

**No THP**: 2.13.1 on both answers a plain `Initialize` (wire id 0, `?##`
framing on 64-byte reports) with `Features`, as the Model T does; nothing
in the exchange asks for a Trezor Host Protocol handshake. Whether later
releases (or the Safe 7) need one is not established here.

**The OPTIGA, as the firmware provisions it.** On first boot 2.13.1 talks
to the part in the clear (no Shielded Connection, so the Platform Binding
Secret in `0xE140` is not used): it reads and rewrites the metadata of
`0xF1D0`, `0xF1D4`, `0xF1D8` (AUTOREF / PRESSEC objects, `Auto` access
conditions), the counters `0xE120`–`0xE122`, the key `0xE0F3` and the
symmetric key `0xE200`, writes a 32-byte secret to `0xF1D0` and then
authorizes against it (`GetRandom` into a session, `DecryptSym` in HMAC-SHA256
mode). The rsemu model mints a factory-fresh part from the machine seed;
nothing has to be paired in advance. rsemu 0.0.27 MACed the authorization's
challenge twice (rsemu#155), so the firmware stopped on **"derive_kek_set
failed / storage.c:861"** until a tap in front of the part fixed the
command up; 0.0.28 MACs it once and the tap (`src/wallet/trezor/tap.rs`)
is a trace only: `WLTEMU_OPTIGA=1` prints every I2C frame to and from the
part.

**Colours.** The Safe 5's panel is IPS glass, normally black [?], so the
`INVON` the firmware sends gives true colours on the device; the ST7789
model of 0.0.27 complemented them (the red error screen showed cyan).
Since rsemu 0.0.28 the board file says so (`glass = "normally-black"`,
rsemu#151) and the capture is the panel's.

### Board facts and how each was established

Black-box, from the published images running here: the registers they leave
programmed (read with `SafeU5::peek32`), the interrupts their vector tables
handle (a handler other than the default), the addresses they fault on
(`WLTEMU_FAULTS=1`), and what they draw. Addresses, enables and interrupt
numbers are RM0456 Rev 7's and `stm32u585xx.h`'s.

Common to both:

| fact | evidence |
|---|---|
| An STM32U5 **with the crypto blocks**, TrustZone on, 2 MiB of flash | the images use HASH and SAES (the U575 has neither), run Secure, and place code up to 0x0C1D0000; U585 vs. U5A5 etc. not settled [?] |
| TAMP in use | the firmware writes `TAMP_CR2` first thing; IRQ 4 (TAMP) is handled |
| USB on OTG_FS | IRQ 73 is handled by every image |
| GPDMA1 channel 12 feeds HASH at request 89 | Safe 5 bootloader: `C12TR2 = 0x459` (REQSEL 89, destination request), `HASH_CR = 0x62028` (SHA-256, DMAE, MDMAT); IRQ 84 (channel 12) handled by every image |
| SRAM1–3 unprivileged at the firmware's start [?] | firmware 2.8.3 runs its thread mode unprivileged on SRAM1/SRAM2 and, as its bootloader 2.1.8 and 2.1.10, never programs the GTZC, whose MPCBBs reset privileged with TZEN = 1 (RM0456 §5.4.6); later stages program them themselves. Our stand-in clears every `MPCBBz_PRIVCFGRx` (`t3::sram_unprivileged`; all 32 of SRAM3's since 2026-12-10) |
| Safe 5: the DMA2D a Secure master at the firmware's start [?] | 2.7.2 – 2.8.3 and bootloader 2.1.10 never program the TZSC, yet draw through the DMA2D into Secure SRAM; 2.1.16 and 2.8.7+ leave `SECCFGR1`–`3` = `0x000FFFFF`/`0x000001FF`/`0x007FFFFF`. Our stand-in sets `SECCFGR3.DMA2DSEC` only (`t3::TZSC_SECURE`) |
| Clock: SYSCLK = PLL1 at 160 MHz, from **HSI16** (M = 1, N = 10, R = 1) | `RCC_CR = 0x0300F505` (HSI16, HSI48, SHSI, PLL1 on; HSE off), `CFGR1 = 0xF`, `PLL1CFGR = 0x0004000E` (`PLL1SRC` = 10: HSI16, RM0456 §11.8), `PLL1DIVR = 0x00000809`; `SystemCoreClock` = 160 000 000 in the firmware. Bootloaders 2.1.16/2.1.18 and firmware 2.8.9+ set it up; bootloader 2.1.10 and firmware 2.8.3/2.8.7 do not, so the boardloader leaves it so [?], and our stand-in does (`t3::CLOCK_T3B1`) |

Safe 5 (T3T1):

| fact | evidence |
|---|---|
| Display: an **ST7789-class** controller [?] on FSMC NE1, 8-bit, D/CX on A16 | `FMC_BCR1 = 0x80001081`; commands at `0x60000000`, data at `0x60010000`; the set-up at `0x0C052D24` of 2.13.1 writes TEON 00, MADCTL 00, COLMOD 05, CASET/RASET 0–239, PORCTRL 0C 0C 00 33 33 |
| The FSMC pins are the Model T's | GPIOD AFRL/AFRH = `c0cc00cc`/`cc00c000`, GPIOE AFRH = `00000ccc` (AF12) |
| Panel TE on **PD12** | EXTICR4 = 3 (line 12 from port D), RTSR1 bit 12, EXTI12 (IRQ 23) handled; with no edges the firmware never draws |
| Touch: an FT6x06-class part [?] at **0x38 on I2C1** (PB6/PB7, AF4, open drain) | the bootloader's `I2C1_CR2.SADD = 0x70`; with nothing there it stops on "Touch screen panel was not loaded properly"; with rsemu's FT6x06 it goes on |
| Touch /INT on **PC4** [?] | input with pull-up, EXTICR2 = 2 (line 4 from port C), rising edge, as on the Model T; IRQ 15 (EXTI4) is *not* handled, so it is polled |
| OPTIGA at **0x30 on I2C3** (PC0/PC1, AF4, open drain) | `I2C3_CR2.SADD = 0x60`; with nothing there the firmware stops on "Cannot initialize optiga" (`optiga_init`); with rsemu's model it goes on |
| OPTIGA reset (or supply) on **PB1** [?], PF13 (open drain) held low with it | from the image's code (2.13.1, `0x0C05C45C`): as on the Safe 3 rev. B, with PB1 in PE13's place |
| I2C2 (PB13/PB14, AF4) is set up | it is enabled and its pins configured; no transfer seen before the firmware stops. The haptic driver is the likeliest part [?] |
| Backlight PWM on **PE1** [?] | PE1 on AF14 with TIM17 clocked (APB2ENR bit 18) |
| PC5, PC14: outputs held high | function unknown [?] |
| SDMMC1 | IRQ 78 has a handler; nothing configured was seen. The Safe 5 has no card slot that we know of [?] |

Safe 3 rev. B (T3B1):

| fact | evidence |
|---|---|
| Display on **SPI1**: PG2 (SCK), PG4 (MOSI), AF5; master, 8-bit, 128-byte transfers | `SPI1_CFG1 = 0x30000007`, `CFG2 = 0x20420000`, `CR2.TSIZE = 128` (a page of a 128×64 OLED: SSD1306-class [?]); no SPI interrupt is handled, so it is polled |
| The select is the SPI's own NSS | `CFG2 = 0x20420000`: SSOE, MASTER, COMM = 01 (simplex transmit); on rsemu's transactional bus, chip select 0 |
| OLED **D/C on PC8** | of the outputs the firmware drives around its transfers (PG5, PG8, PC8, PE13, PF13), PC8 is the one that gives a picture: every screen reads with the SSD1306 command set and the default mounting. PG8 (high) is the OLED's reset or supply line [?], not wired |
| OPTIGA reset (or supply) on **PE13** [?], PF13 (open drain) held low with it | from the image's code (2.13.1, `0x0C0590DC`): the OPTIGA's start-up makes PF13 an open-drain output and drives it low, then PE13 low for 10 ms and high, and waits 20 ms. Wired to the part by a stop-gap (*Stop-gaps in wltemu*) |
| OPTIGA at **0x30 on I2C1**: PG13 (SDA), PG14 (SCL) [?], AF4, open drain | `I2C1_CR2.SADD = 0x60`; GPIOG AFRH = `04400000`, OTYPER bits 13/14; I2C1 is the only I2C either image handles |
| Buttons on **PC11** (left) and **PD10** (right), to ground [?] | inputs with pull-ups; left floating, both bootloaders stay in their menu ("BOOTLOADER 2.1.18 … CONNECT", as with a button held at power-on); pulled up, they start the firmware. Which is left and which right: right moves on in every screen of the scenarios, and both together select |
| PA5 on AF1 with TIM2 clocked | a PWM, function unknown [?] |

### Stop-gaps in wltemu

- **The OPTIGA's reset pin** (`board::ResetPin`, since 2026-12-09; PE13
  on the Safe 3 rev. B, PB1 on the Safe 5, PD9 on the rev. A): rsemu
  0.0.29's `infineon.optiga` has no reset or supply input. Between slices
  of at most a millisecond the board reads the pin as a debugger would
  (`MODER` an output, `ODR` low) and, while it is low, gives the part a
  warm reset through its `SOFT_RESET` register (0x88), which the model
  documents as the same reset as the pin's. Needed by a firmware that
  starts the OPTIGA twice (after installing its bootloader, above); the
  firmware drives the pin low for 10 ms, so a millisecond's look does not
  miss it. Goes when the model takes a reset input (*rsemu work*).
  **Still needed on rsemu 0.0.30** (2026-12-10). 0.0.30's model has an
  active-low `rst` and a `vcc` input (rsemu#221). Wired in the board files
  instead (`wire gpiod.p9 -> optiga.rst`, with and without
  `pull = "up"`, with and without the tap), the Safe 3 rev. A's 2.13.1 on
  2.1.16 still stopped on "Cannot initialize optiga":
  - debug reads every 200 µs show PD9 driven low (`ODR` = `IDR` bit 9 = 0)
    from 4794.6 to 4804.6 ms, before the second start;
  - the second frame-0 `OpenApplication` is still answered as a repeat
    (`80 00 00 0c ec`).

  With the stop-gap it is answered. Reported on rsemu#221. On the U5
  boards a wire could not be told from no wire: the Safe 3 rev. B's
  2.13.1 on 2.1.16 has its second `OpenApplication` answered even with
  neither the wire nor the stop-gap (why is not established). So the stop-gap stays on all
  three boards.

  **Why, found on rsemu 0.0.31** (2026-12-10; 0.0.31's OPTIGA model is
  0.0.30's, byte for byte): the wire never reaches the part. A built
  `stm32f427` with `wire gpiod.p9 -> optiga.rst`, PD9 made an output and
  driven low by ordinary bus writes (`IDR` reads it low), leaves
  `Optiga::held_in_reset()` false. The model's `Device::sink` builds the
  `rst`/`vcc` sink on the fly, and rsemu's realizer keeps only a weak
  reference to a sink (its own comment says such a sink is dead at once).
  Filed as [rsemu#232](https://github.com/rsemu/rsemu/issues/232); the
  same on rsemu's master. The Safe 3 rev. A's `bootloader-update.wlt` with
  the wire and without the stop-gap still fails (the updated 2.13.1 never
  answers `Features`), so the stop-gap stays on all three boards until
  #232 lands.

  **Fixed in rsemu 0.0.32** (2026-12-10): the stop-gap is gone. The three
  board files wire the pin to the part (`wire gpiod.p9 -> optiga.rst`
  on the Safe 3 rev. A, PE13 on the rev. B, PB1 on the Safe 5, each
  pulled up until the firmware drives it [?]). A built Safe 3 rev. A board
  with PD9 made an output and driven low has `Optiga::held_in_reset()`
  true, and false again once PD9 goes high (the unit test
  `t2b1::tests::pd9_low_holds_the_optiga_in_reset`). With it, the
  `bootloader-update.wlt` of the Safe 3 rev. A and B and of the Safe 5
  pass (2.13.1 starts on the OPTIGA after its own bootloader install),
  and the five-scenario matrices are unchanged: Safe 3 rev. A 105 of 105
  on 21 releases, rev. B 85 of 90 (the five others 2.9.0's own crash).

Before that, none since rsemu 0.0.28. rsemu 0.0.27 placed the U5's I2C1–4, SPI1–3,
OTG_FS, GPDMA1's request lines (HASH at request 89), TAMP and SAES
(rsemu#149); 0.0.28 fixed the last three this board worked around: the
OPTIGA's HMAC authorization (rsemu#155, re-framed by `tap.rs` before), the
U5's CRS (rsemu#156, placed by the board files before) and the IPS glass
(rsemu#151, the capture complemented before). Each fix was checked in the
0.0.28 source before its stop-gap went.

The OPTIGA is rsemu's model, minted from the machine seed; the firmware
provisions what it needs on it at first boot (above).

## Safe 3 rev. A (T2B1)

`machines/trezor-t2b1.board` on rsemu's `stm32f427`; `src/wallet/trezor/t2b1.rs`
(the Model T's flash layout from `t2.rs`, the shared OLED initialisation from
`t3.rs`), `tests/trezor_t2t1.rs`. Status in the catalog: **Runs**. Learned
black-box from firmware 2.13.1 and bootloaders 2.1.18 and 2.1.4 on
2026-12-06.

### Boot

As the Model T's (*Model T, Boot*): the bootloader (`TRZB`, tag `T2B1`,
header 0x400) in sector 5 at `0x08020000`, the firmware's vendor header
(0x200 bytes) at `0x08040000`, its vector table at `0x08040600` after the
`TRZF` header, the image past 768 KiB at `0x08120000`; our boardloader
stand-in in sector 0. The bootloader's reset vector (`0x0802F5F1` in
2.1.18) and the firmware's (`0x08051655` in 2.13.1) fall in their code
with these bases, and 2.1.18 verifies and starts 2.13.1 placed so.

The stand-in leaves (`t2b1::handoff`): the Model T's clock tree, the
GPIO, CCM and RNG clocks, the RNG running, the FPU on; the OLED's pins and
SPI4 as 2.13.1 leaves them, and the 25-byte panel initialisation the Safe
3 rev. B's firmware sends (2.13.1 here sends the same bytes: `WLTEMU_SPI`
with SPI4 made transactional for the observation), with D/C low and the
select down; then SysTick at 1 ms. Bootloader 2.1.18 needs none of the
display part. **Bootloader 2.1.4** (named by 2.6.3–2.8.0) needs both:

- it never sets up the display (SPI4 unclocked, its pins at reset) and
  polls SPI4 for good (9 million reads in 3 s); with the OLED left up it
  draws;
- it then waits in a loop touching no peripheral for good; with SysTick
  left running (1 ms) it goes on and starts the firmware. So the
  boardloader presumably leaves SysTick running [?].

Since 2026-12-10 the stand-in enters the next stage (the bootloader, or on
direct boot the firmware) with `FAULTMASK` set (`direct::image_masked`),
as the real chain hands over. From the image's code: the jump of
bootloaders 2.1.4 (`0x0802D646`), 2.1.16 (`0x0802C218`) and 2.1.18
(`0x0802F2C8`) runs `cpsid f` first (2.1.16 and 2.1.18 also stop SysTick,
`SYST_CSR` = 0), and the reset handlers of all three (`0x0802F67A` in
2.1.18) and of firmware 2.6.3, 2.8.7 and 2.13.1 (`0x080516CC`) end their
RAM set-up with `cpsie f`. With SysTick left running and the entry
unmasked, the first tick could land while a reset handler still zeroes
RAM, the Model T's race (*Direct boot of 2.4+*). That the boardloader
itself sets `FAULTMASK` stays an inference [?]: no boardloader is
published (*Open questions*).

### Board facts and how each was established

Black-box, from the published images running here: the registers they
leave programmed (`WLTEMU_PEEK`), what they draw, and what stops them when
a part is missing. Addresses and alternate functions are RM0090's and the
STM32F427 datasheet's.

| fact | evidence |
|---|---|
| An STM32 **F42x/F43x** (F427 here [?]) | the initial SP in CCM RAM (`0x10002800`); SPI4 and OTG HS in use; 2.13.1 programs `RCC_PLLCFGR = 0x2F415A04`, the Model T's 180 MHz (from an 8 MHz HSE, as there); an F401/F411 has SPI4 but no CCM or OTG HS, an F405/F407 no SPI4 |
| Display on **SPI4**: PE2 (SCK), PE6 (MOSI), AF5; master, PCLK/16 | GPIOE `MODER = 0x2120`, `AFRL = 0x05000500`; `SPI4_CR1 = 0x15C`, `CR2 = 0x4` |
| OLED select on **PE4**, D/C on **PD0**, RESET on **PD1** [?] | PE4, PD0, PD1 are the outputs the firmware drives around its transfers (`ODR`: PE4 high, PD1 high between them); with D/C on PD0 every screen reads with the SSD1306 command set |
| The OLED: SSD1306-class [?], 128×64, mounted turned (A1, C8) | the command set fits, the 25-byte initialisation above; the part is not read off a board |
| OPTIGA at **0x30 on I2C2**: PB10 (SCL), PB11 (SDA), AF4, open drain | GPIOB `AFRH = 0x00004400`, `OTYPER` bits 10/11; I2C2 the only I2C clocked; with nothing there the firmware stops on "Cannot initialize optiga" |
| PD9: the OPTIGA's reset or supply [?] | from the image's code (2.13.1, `0x08048F50`): the OPTIGA's start-up drives it low for 10 ms, then high, and waits 20 ms. Wired to the part by a stop-gap (*Safe 5 and Safe 3 rev. B, Stop-gaps in wltemu*) |
| Buttons on **PC10** (left) and **PE15** (right), to ground [?] | inputs with pull-ups (`PUPDR`); floating, the bootloader stays in its menu ("CONNECT"); right moves on in every scenario screen, both together select |
| USB on **OTG HS** (`1209:53C1`) | the shared host on the machine's `usbhs` enumerates it; `Features` says model "Safe 3", internal_model `T2B1` |
| PC6 on AF3 with TIM8 clocked | a PWM (TIM8_CH1), function unknown [?] |

The I2C link is the MCU file's `transactional` one here (an edit of
`i2clink`), so the board's OPTIGA tap (`trezor/tap.rs`, a trace since
rsemu 0.0.28) sits on the named bus `i2c2`.

### What runs (rsemu 0.0.28, 2026-12-07)

| firmware | bootloader | result |
|---|---|---|
| 2.11.0 – 2.13.1 | 2.1.16, 2.1.18 | lock screen ("Trezor Safe 3"), USB configured, the wire protocol |
| 2.8.7 – 2.10.0 | 2.1.8 named, not published (404); `bootloader auto` gives 2.8.0's 2.1.4 | each installs the 2.1.8 it carries at its first start, then lock screen, USB, the wire protocol (since 2026-12-09: before, our stand-in left no board-capabilities block and they stopped on "Incompatible embedded bootloader"; *Firmware that installs its own bootloader*) |
| 2.6.3 – 2.8.0 | 2.1.4 | lock screen, USB, the wire protocol: since rsemu 0.0.28 (#182, below) |

Scenarios (`scenarios/trezor-t2b1/`: the rev. B's five, the model and
font renamed; the font started as a copy of `trezor-t3b1.glyphs`, the
OLED's pictures being the same bitmaps). `wltemu matrix --versions all
--jobs 4`, rsemu 0.0.28, 2026-12-07, every release in the manifest, the
prefix cache on (2647 s of wall time; host time per run, the host shared
with other work):

| firmware | bootloader | onboarding | restore | passphrase | sign-message | sign-btc |
|---|---|---|---|---|---|---|
| 2.11.0 – 2.13.1 (10 releases) | 2.1.16 / 2.1.18 | **pass** (1.5–3 min) | **pass** (7–10.5 min) | **pass** | **pass** | **pass** |
| 2.6.3, 2.6.4, 2.7.0, 2.7.2, 2.8.0 | 2.1.4 | **pass** (1.5–2.5 min) | **pass** (7–10.5 min) | **pass** | **pass** | **pass** |
| 2.8.7 – 2.10.0 (7) | 2.1.4 (2.8.0's; 2.1.8 is not published), replaced by their own 2.1.8 at first start | **pass** (1–1.5 min) | **pass** (5–6 min) | **pass** | **pass** | **pass** |

**Re-run on rsemu 0.0.30** (2026-12-10, `--versions all --jobs 3`, the
prefix cache on, 4189 s). The font is a copy of the rebuilt rev. B font,
as before. The manifest lists 21 releases, 2.6.3 – 2.13.1; 2.9.0 runs
here, since its first-boot crash is in the U5 boards' flash code.
**98 of 105** pass in that run. The 7 failures were the onboarding on
2.6.3 – 2.9.1: word-face `q` and `z`, and a boxed `q`, which the font
had not met. With those learned, all 7 were re-run and passed. So
**105 of 105**. **Re-run on rsemu 0.0.31** (2026-12-10, `--versions all
--jobs 3`, the prefix cache on, 3652 s): **105 of 105** in one matrix
run, the font untouched. **Re-run with the stand-in entering the
bootloader with `FAULTMASK` set** (rsemu 0.0.32, 2026-12-10, `--jobs 3`,
an empty prefix cache for the new build, 3705 s): **105 of 105**.
`bootloader-update.wlt` passes too, with the OPTIGA
reset stop-gap (*Stop-gaps in wltemu*).

70 of the 70 runnable runs pass. The 2.8.7 – 2.10.0 row is of 2026-12-09
(rsemu 0.0.29, `bootloader auto` borrowing 2.8.0's bootloader, *Firmware
that installs its own bootloader*): with 2.13.1 again, 40 of 40, `--jobs
2`, an empty prefix cache, 1748 s of wall time. `bootloader-update.wlt`
(2.12.5 on 2.1.16 to 2.13.1, which installs its 2.1.18) passes too. Three first failed on the scenarios or
the font, not the emulation, and pass since:

- 2.6.x let a right press on "RECOVER WALLET" 2/2 pass unseen now and then,
  so `recover-abandon.inc`'s three fixed presses reached the word-count
  carousel and moved it off 12; it now presses on until the title reads
  "NUMBER OF WORDS" (and, after the count, until "WORD 1 OF 12").
- 2.6.x title the backup check "SELECT 2ND WORD": the font lacked the
  title face's `N`; 2.6.3's words wanted an `x`.
- 2.13.0's check offered "project": the carousel's bold face draws `j` as
  two blobs, its stem and a one-pixel hook; the stem is learned as `j` and
  the hook as a space, which the text match ignores. (The rev. B's font
  has the same three glyphs.)

What the scenarios found about the emulation: nothing. The OPTIGA (rsemu's
model, the tap a trace only), USB on OTG HS, flash storage and the OLED
behaved as the firmware and the host expect, on the 2.1.4 bootloader's
releases too.

Earlier, on rsemu 0.0.27 with the rsemu#155 stop-gap (2026-12-06), 2.11.1,
2.12.5 and 2.13.1 passed all five, with `checkpoint restored`
(docs/automation.md, *Prefix states*) with no prefix cache, with an empty
one and with it filled, in 1152 s, 474 s and 159 s of wall time.

**rsemu#182** (filed 2026-12-06, fixed in 0.0.28): on the transactional
I2C link, rsemu 0.0.27's
`st.i2c` (v1) ignores `CR1.POS`, so RM0090's two-byte receive (POS and
ACK, address, clear ADDR, clear ACK, wait for BTF, STOP, read DR twice)
ends after one byte and `BTF` never sets. Found with the OPTIGA tap: on
2.13.1 every read of the part's `DATA_REG_LEN` (register 0x81, 2 bytes)
returns one byte, 11 times over, before the firmware goes on without it;
2.6.3–2.8.0 give up. Reproduced by driving I2C2 from the host (the issue
has the sequence); on the `wired` link the same firmware reads both bytes
and goes on, to stop on "derive_key_set failed", the rsemu#155 that the
tap cannot fix up on that link. 0.0.28 honours `POS` (checked in its
`st.i2c` source) and MACs the authorization once (#155): 2.6.3–2.8.0 run
everything, above.

## rsemu work

- Safe 3 rev. A and B, Safe 5: `infineon.optiga` had no reset (or supply)
  input, so a firmware that resets the part by its pin keeps talking to a
  part with a stale link layer (*Firmware that installs its own
  bootloader*): [rsemu#221](https://github.com/rsemu/rsemu/issues/221),
  in 0.0.30 (`rst`, `vcc`). A board wire to `rst` does not reach the part:
  the model builds its `rst`/`vcc` sinks on the fly and the wire keeps a
  weak reference, dead at once
  ([rsemu#232](https://github.com/rsemu/rsemu/issues/232)), fixed in
  0.0.32: the boards wire the pin, and the stop-gap `board::ResetPin` is
  gone.
- Safe 5: `st.gpdma`'s burst counters (`u8`) overflow on a linear
  channel's 256th beat, a panic in a build with overflow checks (a debug
  `wltemu`, `cargo test`): firmware 2.8.9 hits it within its first second
  ([rsemu#242](https://github.com/rsemu/rsemu/issues/242), filed
  2026-12-10). Release builds only wrap a counter nothing reads there.
- Safe 7: [rsemu#229](https://github.com/rsemu/rsemu/issues/229), an
  STM32U5G9-class machine, in 0.0.31 (`stm32u5g9-tz`);
  [rsemu#236](https://github.com/rsemu/rsemu/issues/236): the U5's
  LPTIM1/3/4, the 4 MiB part's flash registers past `+0xFC` and RAMCFG,
  in 0.0.32 (the board's RAM stop-gaps are gone);
  [rsemu#238](https://github.com/rsemu/rsemu/issues/238) (filed
  2026-12-10): the HSE crystal is not a machine parameter, and `st.rcc`
  rates the tree against its `hse` parameter, so the board's 32 MHz
  crystal takes ten edits of the MCU file (stop-gap in `t3w1.rs`);
  [rsemu#239](https://github.com/rsemu/rsemu/issues/239) (filed
  2026-12-10): the nPM1300 PMIC, where the bootloader now stops;
  [rsemu#240](https://github.com/rsemu/rsemu/issues/240) (filed
  2026-12-10): SYSCFG and GPIOJ are not mapped (stop-gaps in the board
  file).
- Safe 5 and Safe 3 rev. B: rsemu#147 (ST7789 `COLMOD`), #148 (HASH under
  DMA) and #149's U5 I2C, SPI, OTG_FS, GPDMA requests, TAMP and SAES are in
  0.0.27; #151 (ST7789 glass polarity), #155 (OPTIGA HMAC authorization)
  and #156 (U5 CRS) in 0.0.28, their stop-gaps removed.
- Model One: rsemu#157 (`dwc2` `DCTL` reset value on the F2/F4), in 0.0.28,
  its stop-gap removed.
- Model T 2.5.x colours: rsemu#150 (`RAMCTRL.ENDIAN`), in 0.0.27.
- Safe 3 rev. A: rsemu#182 (`st.i2c` v1 ignores `POS` on the
  transactional link; 2.6.3–2.8.0 were blocked), in 0.0.28. Model T and
  Safe 3 rev. A: rsemu#153 (the F427's core re-rated to the 180 MHz the
  firmware programs), in 0.0.28.
- Model T 2.9.4: rsemu#206 (the v7-M core loaded `FPSCR` from `FPDSCR` on
  exception entry, not at the handler's first FP instruction), in 0.0.29;
  `sign-btc.wlt`'s wait before CONFIRM removed.
- Done, in 0.0.25: Model One rsemu#94, #96, #98, #107; Model T #101, #102,
  #99 (TE), #116; the TrustZone-enabled U585 #117.
- OPTIGA Trust M (Infineon's public protocol and command docs), TROPIC01
  (Tropic Square's public docs), FT6x06-class touch.

## Open questions

- Every `[?]` above, and the Model One's MCU marking from a board photo.
- Model One 1.3.6–1.4.2 leave `GCCFG = 0` (`PWRDWN` clear: "Power down
  active", RM0033) after their USB init, yet work on the device: whether
  they write `GCCFG` before their core reset and it survives one on the
  silicon, or the F2's transceiver works without `PWRDWN`, is not
  established (it matters only if rsemu starts acting on `PWRDWN` for the
  F2/F4; noted on rsemu#157).
- Model One releases before 1.6.1 carry no bootloader, and the bootloaders
  they shipped with (1.2.x/1.3.x) are not published; 1.4.0 (carried by 1.6.1)
  is the oldest one available.
- Model T: what its boardloader really hands over (the stand-in's table is
  what bootloaders 2.0.2–2.1.16 were seen to need; that it leaves SysTick
  running, and at what rate, is inferred from bootloaders 2.0.2 and 2.0.3
  waiting on a tick they never start, *Version matrix*), and that it
  enters the bootloader with `FAULTMASK` set as the bootloader enters the
  firmware (inferred from every bootloader's reset handler ending in
  `cpsie f`); PD12 (TE), PC4
  (touch /INT) and PC5 against a schematic or teardown; the touch panel's
  mounting transform.
- **No boardloader image to settle the stand-in's hand-over from**
  (checked 2026-12-10): Trezor's data tree (`trezor/data`, every path
  listed through GitHub's API) has bootloaders and firmware only, no
  boardloader for any model, and no published firmware or bootloader
  image names one (no `boardloader` string in 2.13.1 of the Model T, the
  Safe 3 rev. A and B, the Safe 5 and the Safe 7, nor in their latest
  bootloaders). So what the stand-in leaves stays inferred from what the
  stages after it need, and keeps its `[?]`: SysTick running at the
  boardloader's hand-over (the Model T's bootloaders 2.0.2 / 2.0.3, the
  rev. A's 2.1.4, the Safe 5's 2.1.9 and the rev. B's 2.1.8 wait on a tick they never start),
  `FAULTMASK` set at it (every bootloader's and firmware's reset handler
  ends with `cpsie f`, and every bootloader's own jump runs `cpsid f`,
  the same hand-over one stage on), and of GTZC1's TZSC only
  `SECCFGR3.DMA2DSEC` (the one bit a stage was seen to need; the others
  are invisible to every stage that runs Secure, *The TZSC the boardloader
  leaves*).
- Safe 5 and Safe 3 rev. B: the exact MCU part and its crystal; what the
  boardloader leaves (GTZC, SAU, option bytes) and what a factory writes
  into the secret area and the OPTIGA beyond what the firmware provisions
  itself (an erased area and a fresh part are enough for 2.13.1); the Safe
  5's I2C2 part (haptic driver?), backlight, PC5/PC14 and whether SDMMC1 is
  fitted (Features says `sd_card_present: true`); the Safe 3's OLED
  controller part and its reset/supply pins; whether releases after 2.13.1
  need THP. Every `[?]` in their board files.
- Safe 3 rev. A and B, Safe 5: what the boardloader's board-capabilities
  block holds besides the model and its version (the firmware skips tags it
  does not know), the entries' order, and the boardloader's real version;
  whether PD9 / PE13 / PB1 are the OPTIGA's reset or its supply switch, and
  PF13's part in it; that the boardloader leaves the clock at 160 MHz (the
  rev. B's 2.8.3/2.8.7 and bootloader 2.1.10 rely on it, *Firmware that
  installs its own bootloader*); where the rev. B 2.8.3's UsageFault
  (INVSTATE) after its OPTIGA start comes from.
- Safe 3 rev. A: the exact MCU part (an F42x/F43x), the OLED controller,
  PE4/PD0/PD1 and the buttons against a board, PC6's function,
  whether the boardloader leaves SysTick running (bootloader 2.1.4 needs
  it, *Safe 3 rev. A, Boot*) and sends the panel the same 25 bytes as the
  firmware.
- Safe 7 MCU part (STM32U5G9-class [?]), display resolution and panel,
  BLE part (an nRF52-class part running a Zephyr image [?]) and its link,
  the TROPIC01's and OPTIGA's buses and pins; what the boardloader leaves;
  the board-capabilities block's place (`0x0C00BF00` [?]); the `TRZQ`
  header's fields at +0x20 and +0x28. The HSE (32 MHz, inferred from the
  PLL set-up and the 160 MHz SysTick [?]); whether the boardloader sets
  up the RTC clock or the backup domain keeps it from the factory; which
  parts sit on I2C2-I2C5 and which buses carry the display, touch, BLE,
  OPTIGA and TROPIC01; whether PE5 is the side button. Everything past
  the PMIC (rsemu#239).
- Safe 5 and Safe 3 rev. B: that the boardloader leaves SysTick running
  at 1 ms (the Safe 5's bootloader 2.1.9 and the rev. B's 2.1.8 wait on
  it; 2.1.6, 2.1.8 and 2.1.9 hold no SysTick
  register address, *Firmware that installs its own bootloader*). (Whether a device on 2.1.16 accepts 2.7.2 – 2.8.3, and why
  2.7.2 – 2.8.1 install no 2.1.6 over a later bootloader, are settled
  there: their monotonic version.)
- On the U5 boards the second `OpenApplication` succeeded even with no
  OPTIGA reset at all (before rsemu#232 was fixed); why is not
  established.
- The glyph fonts live outside the repository and can be lost (the Safe 5's
  was, 2026-12-10): a way to keep them reproducibly (re-learnable from a
  scripted tour) would make the matrices repeatable on another machine.

## Safe 7 (T3W1): inventory (2026-12-06)

No board yet. What the published 2.13.1 image shows, read as data (the
Safe 3 rev. A's column, from the same day, before its board was built):

| | Safe 3 rev. A (T2B1) | Safe 7 (T3W1) |
|---|---|---|
| image | `TRZV` + `TRZF` (code at +0x600), model tag `T2B1`, 1.5 MiB | `TRZV` + `TRZF`, then at +0x800 a `TSEC` image tagged `T3W1` (a secure monitor [?]); the later `TRZV`/`TRZF` hits (+0x3094, +0x9DBEC) are those magics inside code, not headers (2026-12-10); 2.3 MiB |
| MCU | an **STM32F4 with CCM RAM** (initial SP `0x10002800`; RCC `0x40023800` and the flash interface `0x40023C00` among its literals; reset vector `0x08051655`, so the firmware runs from `0x0804xxxx` as on the Model T); F427/F429 like the Model T [?] | an **STM32U5-class** part: RCC at `0x46020C00` and its Secure alias `0x56020C00` among the most used literals, both Non-secure (`0x4xxxxxxx`) and Secure (`0x5xxxxxxx`) peripheral aliases; which U5 (the U5G with its larger SRAM and display blocks?) is not settled [?] |
| bootloader | published: `bootloader-t2b1-2.1.16.bin`, `-2.1.18.bin` answer at data.trezor.io | `bootloader-t3w1-2.1.17.bin` (what the manifest names): 404, not published |
| can it boot here | yes: built the same day (*Safe 3 rev. A (T2B1)* above): the F4 machine, the OLED on SPI4, the OPTIGA on I2C2 | not without a bootloader: direct boot would also have to stand in for the secure monitor's hand-off. TROPIC01 and BLE parts on top |

**Re-evaluated on rsemu 0.0.30 (2026-12-10).** Still no board, and none is
honest yet: the MCU is not one rsemu has.

- **Bootloader 2.1.16 is published** (`bootloader-t3w1-2.1.16.bin`,
  256 KiB, HTTP 200; 2.1.14, 2.1.15, 2.1.17 and 2.1.18 answer 404). It is
  what 2.11.0 and 2.11.1 name. Later releases name 2.1.17 and would run
  on it as the other models' do. Its header is a new format: `TRZQ`, the
  tag `T3W1` at +4, version 2.1.16 at +12, `0x4000` at +0x1C, `0x3C000`
  at +0x24, and `0x0C3C0000` at +0x28. That last value is a Secure flash
  address only a 4 MiB part has.
- **The MCU is a larger STM32U5 than the U585** (RM0456 Rev 7 memory map):
  - the secure monitor's initial SP is `0x300D71D8`, past the U585's last
    SRAM byte (`0x300C0000`);
  - the Non-secure image's SP is `0x20263000`, and some forty vector-table-like
    blocks point at `0x201A0200`, the start of SRAM5 on the U59x/5Ax/5Fx/5Gx;
  - the bootloader references the LTDC, the DSI host, GFXMMU and the GTZC's
    MPCBB5 and MPCBB6 blocks (literal counts, a hint only); the firmware
    references the same and JPEG.

  MPCBB6, GFXMMU and JPEG point at an **STM32U5G9-class** part [?].
  `stm32u585-tz` would have to be edited out of shape to stand in for it
  (memory map, SRAM, display path), which would not be the device. Filed
  as [rsemu#229](https://github.com/rsemu/rsemu/issues/229).
- **TROPIC01**: in rsemu 0.0.30 (`dev-tropic01`, rsemu#69). The firmware
  names it (`tropic_ping`, `tropic_certificates`, `tropic_pin_stretch`,
  ...). Which SPI and pins carry it is not established [?].
- **BLE**: the image carries a Zephyr build for the radio
  (`zephyr/subsys/bluetooth/host/hci_core.c`, `nrf_get_version`), so an
  nRF52-class part [?]. rsemu 0.0.30 has `nrf52832` and `nrf52840`
  machines; which part it is and its link to the U5 (a UART, from the
  LPUART1/USART literals [?]) are not established.
- Also named in the image: a fuel gauge, haptics, NFC. Not looked into.

### Bring-up on rsemu 0.0.31 (2026-12-10)

rsemu#229 landed in 0.0.31 as `stm32u5g9-tz`. A bring-up board is in:
`src/wallet/trezor/t3w1.rs`, `machines/trezor-t3w1.board`, catalog
status still **Planned** (no screen).

**Flash layout**, black-box (strings and pointers read as data, the
vector tables, and running the images):

| what | where | evidence |
|---|---|---|
| secret area | `0x0C000000`–`0x0C003FFF`, left erased | as on the U585 boards [?] |
| boardloader (our stand-in) | `0x0C004000`; SECBOOTADD0 edited to it | the bootloader holds `0x0C004000` as a literal (4 times) |
| board-capabilities block | `0x0C00BF00` [?] | a literal 9 times in bootloader 2.1.16, 11 in firmware 2.11.1; the place, not the format, is the inference |
| bootloader (`TRZQ`) | `0x0C01E000`, header `0x4000` (its length at +0x1C), vectors at `0x0C022000` | 187 pointers land on string starts with that base, at most 4 with any other page; the reset vector `0x0C033161` falls in its code. Its size, `0x3C000` at +0x24, ends it at the firmware |
| firmware | `0x0C05E000` (Secure) / `0x0805E000` (Non-secure) | 211 (Secure) and 10 357 (Non-secure) pointers of 2.11.1 land on string starts with that base, at most 24 / 1104 elsewhere. `TRZV` (0x400), `TRZF` (0x400), then a `TSEC` header at +0x800 and the secure monitor's vectors at +0xC00 (2.11.1: SP `0x300C3000`, reset `0x0C071759`); the Non-secure firmware's vectors at +0x28000 in 2.11.1 (SP `0x20263000`, reset `0x0808E5B9`), +0x38000 in 2.13.1 |

The `TRZQ` header: `TRZQ`, the tag `T3W1` at +4, the version at +12
(`02 01 10`: 2.1.16), the header length at +0x1C, the code length at
+0x24; what `0x218` at +0x20 and `0x0C3C0000` at +0x28 are is not
established. Firmware 2.11.1 carries 2.1.16 verbatim (at `0x1E9050`) and
2.13.1 carries **2.1.17** (at `0x2024E4`), the version 2.12.0 – 2.13.1
name and that is not published; 2.9.3 – 2.10.0 name 2.1.14 and 2.1.15,
not published either (2026-12-10).

**What the bootloader does on it** (2.1.16 with firmware 2.11.1):

1. Runs, Secure, from `0x0C033161`; clocks GPIOA–E, the RNG, the FSMC,
   RAMCFG, GTZC1/2 and the backup SRAM.
2. At 79 ms it bus-faults on `FLASH + 0x100` (`PRIVBB2R5`: the 4 MiB
   part's flash registers run to `+0x10C`, rsemu maps `0x100` bytes),
   then on RAMCFG (`0x50026100`, not in the machine) and on LPTIM1
   (`0x56004410`, not modelled). All three are filed as **rsemu#236**;
   the board maps plain RAM over them (stop-gaps naming the issue).
3. With RAM there it programs LPTIM1 and LPTIM3 (`CR` = 5, `CCR1` =
   16000, on HSI16 by `RCC_CCIPR3` = `0xA00` [?]: a 1 ms period), polls
   each timer's `ISR` bit 8 until a software timeout (about 1.1 s each),
   and then spins for good reading both timers' registers: a timebase
   built on them, by the look of it. RAM does not count, so it never
   leaves. Nothing outside the MCU has been touched by then: no panel,
   no I2C or SPI transfer, USB off.

So the Safe 7 waits on rsemu#236 (the U5 LPTIM). After that, in order:
the display (LTDC + DSI; the panel is not identified [?], rsemu's DSI
panels are the OTM8009A and NT35510, which would be a declared
stand-in), the touch controller, the OPTIGA's and the TROPIC01's buses
(rsemu has both parts), the BLE co-processor (an nRF52-class part [?]
on a UART [?]; rsemu has `nrf52832`/`nrf52840` machines, or a declared
protocol-level stand-in), and the power parts. `WLTEMU_T3W1_BOARD=<file>`
reads the board file at run time, so wiring can be tried without a
rebuild.

### On rsemu 0.0.32 (2026-12-10)

rsemu#236 landed: the board's RAM stop-gaps over LPTIM1/3, the flash
registers and RAMCFG are gone, and the bootloader runs on rsemu's own
models. What it needed next, and what it stops on now (bootloader 2.1.16
with firmware 2.11.1 or 2.13.1; the same on both):

1. **The RTC clock.** Bootloader 2.1.16 initialises the RTC
   (`RTC_ICSR.INIT`, then a 1000-tick wait on `INITF`) without selecting
   its clock (its `HAL_RTC_MspInit` is empty, from the image's code), so
   the stage before it, or the backup domain kept from an earlier boot,
   leaves `RCC_BDCR` with the LSE on, `RTCSEL` = LSE and `RTCEN`, and the
   RTC's register clock (`RCC_APB3ENR.RTCAPBEN`) on. Without them it
   failed `INITF` and restarted 3 s later, for good. The boardloader
   stand-in now leaves them (`t3w1::HANDOFF`); that it is the LSE is the
   bootloader's own choice (its RTC clock routine, run on another path,
   writes `RTCSEL` = 01) [?].
2. **The crystal.** The bootloader runs PLL1 on the HSE with M = 2,
   N = 10, R = 1 and counts 160 000 cycles a millisecond (its SysTick
   reload and its own cycles-per-ms variable, read with `WLTEMU_PEEK`): a
   160 MHz core on a **32 MHz HSE** [?]. On the machine's 16 MHz it ran at
   80 MHz and SysTick at 500 Hz, every timeout twice as long. The board
   edits the crystal and re-divides every fixed domain the MCU file
   derives from it (stop-gap, rsemu#238).
3. **The power button**, PE5, read with the MCU's pull-up, low = pressed
   (from the image's code); wired as a 1x1 keypad `power`, and in the
   catalog.
4. **The I2C buses** (the bootloader's bus table, from the image's code):
   I2C1 on PG13/PG14, I2C2 on PF0/PF1, I2C3 on PC0/PC1, I2C4 on
   PD12/PD13, I2C5 on PD0/PD1 [?] (pin order not settled). The PMIC is on
   I2C1 at 0x6B, its interrupt on PH13 [?].

**Where it stops: the nPM1300 PMIC** (Nordic; "npm1300 I2C error" in the
image). At a cold start (no boot command left at `0x30000000` by a
previous stage) the bootloader starts its power manager, whose first act
is to talk to the PMIC; with nothing at 0x6B its init fails, the power
manager reports nothing, and the bootloader takes the start as one it
should not power on for: it blinks (`LPTIM`-driven), and 3 s later
restarts with a boot command (`0x2_4EEE8828`) into its off path, which
waits 5 s for the BLE part's status ("Could not read BLE status"), 1 s
more, and restarts the same way, for good. No screen is drawn and USB
stays off. Holding the power button changes the path (a 2 s hold loop)
but not the outcome. rsemu has no nPM1300: filed as
[rsemu#239](https://github.com/rsemu/rsemu/issues/239).

**Direct boot** (no bootloader) now enters the firmware's secure monitor
at `+0xC00` past its `TSEC` header (the stand-in jumped to the header
before). 2.11.1's monitor wrote SYSCFG and GPIOJ, which the machine does
not map ([rsemu#240](https://github.com/rsemu/rsemu/issues/240); stop-gaps
in the board file: GPIOJ a real `st.gpio`, SYSCFG plain RAM), then runs,
talks on I2C4, and restarts every ~150 ms; not looked into further (the
PMIC is the likely cause [?]).

**`FAULTMASK` at the hand-over** (2026-12-10). The stand-in now enters the
next stage with `FAULTMASK` set (`direct::image_masked`), as the other
boards' does. From the image's code: bootloader 2.1.16's jump
(`0x0C024C68`) runs `cpsid f` first and stops SysTick (`SYST_CSR` = 0), and
its reset handler (`0x0C0331EE`) and the secure monitors' of 2.11.1
(`0x0C0717D6`) and 2.13.1 (`0x0C07369E`) end their RAM set-up with `cpsie
f`. The stand-in leaves no SysTick running here, so no tick could land
early; nothing seen changed (2.1.16 with 2.13.1, and 2.11.1 on direct boot,
as described above, re-run on the new build).

Next, in order: the nPM1300 (rsemu#239, or a declared stop-gap), then
whatever the bootloader asks for on its way to a screen: the haptic
driver and the STWLC32 wireless-charging receiver (both named in its
error strings), the BLE part (an nRF52-class part [?] answering a status
query), the display (LTDC + DSI, panel not identified [?]) and touch.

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

