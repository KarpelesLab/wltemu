# OneKey

OneKey publishes its firmware source **under Trezor's licences, GPL-3.0
for the most part: never read it** (CLAUDE.md; *Licence*, below).
Everything below was
learned black-box: from the published images' headers and vector tables, a
scan of the 32-bit constants they hold (peripheral base addresses, compared
against the ST reference manuals' memory maps), what the firmware does when
it runs in the emulator (which registers and pins it programs, which buses
it drives, what it draws), and, for the Classic's keys, the 1S's
co-processor and SE protocols, the Touch bootloader's delay and the Pro bootloader's
board identity and tail, a disassembly of a few
routines of the published image's machine code (marked *from the image's
code* below; no source).

## Licence

Established 2026-12-10 from the repositories' licence files only (no
source read). `OneKeyHQ/firmware` (Classic, Mini, Touch),
`OneKeyHQ/firmware-pro` and `OneKeyHQ/firmware-classic1s` each carry a
`LICENSE.md` that is Trezor's monorepo text word for word: `core` GPLv3,
`storage` GPLv3, `legacy` LGPLv3, `common` and `python` LGPLv3, `crypto`
mostly MIT, "all other files" GPLv3 (`COPYING`, the GPL-3.0 text). The
GitHub API's "Other" is its classifier giving up on a multi-licence file.
So the firmware is GPL (the Classic line's `legacy` LGPL, which is no
better for an MIT crate): **never read it**, as Trezor's. The BLE
co-processor repositories (`bluetooth-firmware-classic`, `-touch`,
`-pro`) carry no licence file at all: all rights reserved, not readable
either. Running the published images black-box is what this document
does.

## Status

| model | status | what runs | where it stops |
|---|---|---|---|
| Classic | **scenarios run** (native: onboarding, restore, passphrase, signing) | the stock **bootloader 2.0.0** (from the `classic-boot` updater; `bootloader auto`) hands over to **application 3.12.0**, which talks to its SE (I2C1, PB8/PB9, 0x10) through the `onekey.thd89` model, takes its four keys (`ok` PC2, `up` PC3, `down` PC5, `back` PA1) and speaks the Trezor wire protocol on USB. A new wallet is generated, its words read off the OLED, the device's word quiz answered and a PIN set, all on the device; a phrase is typed in letter by letter; addresses, a passphrase wallet, a message and a transaction are signed over USB and checked independently (*Scenarios*, below) | — (the BLE co-processor is answered only for its version; the SE model's unknown commands, see *Secure element*) |
| Classic 1S | **scenarios run** (native: onboarding, restore, passphrase, signing; every loadable release, 3.7.1 to 3.21.0) | the stock **bootloader the 3.21.0 application carries**, then the 3.21.0 application (and each earlier one, with the session of *Before 3.21.0*): its SE handshake, its **BLE co-processor's** check (version, the public key it pins in OTP, its lock, a signature over a challenge, the hardware version: *BLE co-processor*), then its **SE session** (an ECDH key agreement with the SE key it pins in OTP, SHA-256-derived keys, an HMAC confirmation) and every wallet operation through the **encrypted, MAC'd envelope**, answered by `onekey.thd89`'s protocol-level stand-in for OneKey's encrypted applet: settings storage, PIN, mnemonic, the BIP-39 seed (with a passphrase), BIP-32 derivation, ECDSA signing (*Classic 1S: the SE protocol*). The Classic's five scenarios run, adapted to its screens (`scenarios/onekey-classic1s/`) | — (the applet's commands the scenarios do not use, see *Classic 1S: the SE protocol*) |
| Pro | **runs: onboarding, restore, passphrase, signing** | the published **bootloader 2.8.4** on the *boardloader stand-in*, on rsemu's **`stm32h747`**: its first boot pins its four SEs' keys in OTP (`onekey.thd89`, variant `pro`: the 1S's pre-3.21.0 session and envelope, a key minted per SE), then **Factory Mode** on USB (serial number, a stand-in certificate written into the master SE, reboot); rebooted, it checks its **BLE co-processor** on UART4 (version, key pinned, a signed challenge) and starts **application 4.21.0**, which opens its SE sessions, mounts the two FAT volumes of its eMMC with OneKey's resource package and draws **"Language"**; on the device: a PIN, a new wallet's 12 words and the quiz, or "abandon x11 about" typed in; the lock screen, the PIN, the home screen; **USB** up (`1209:53C1`): addresses, an account key, a passphrase entered on the device, a transaction and a message signed (*Pro bootloader 2.8.4* and the sections after it, below; `scenarios/onekey-pro/`) | the application's own factory tests (NFC, fingerprint, flash LED) and burn-in are passed by a declared stand-in (their OTP records and `0:test_res`); no stop-gap since rsemu 0.0.30 (*rsemu issues*); the JPEGs (wallpapers, their thumbnails) decode through rsemu's JPEG codec, MDMA and DMA2D since rsemu 0.0.32 (rsemu#234, #235 fixed; *Pro application 4.21.0*); no fingerprint sensor, NFC or camera image |
| Touch | **scenarios run** (onboarding, restore, passphrase, signing; from a blank board, through the bootloader's factory flow; every release from 4.0.0 to 4.12.0) | the published **bootloader 2.5.2** (from `touch/v4.10.0`) on the *boardloader stand-in*, on rsemu's **`stm32h747`**, 4.12.0's tail in the QUADSPI NOR: it records 32 bytes at 0x081E01E0 (its first boot), draws its red / green / blue colour bars, takes a tap on its **CST3xx** touch controller (I2C1, 0x1A), runs a **factory touch test**, **provisions its ATECC** on PD13 (bit-banged single wire; slot 0's lock goes through since rsemu 0.0.29, rsemu#195), runs its **factory tests** and shows **"Factory Mode" on USB** (the OTG_HS on its ULPI PHY attaches since 0.0.29, rsemu#199), where it takes a serial number and a certificate; rebooted, it starts the **4.12.0 application**, which talks to its ATECC (its edges exact since 0.0.29, rsemu#201), mounts the two FAT volumes of its eMMC, reads its fonts and icons off the first (OneKey's resource package, fetched at run time and laid out as the factory does: *Touch: the eMMC*) and runs its set-up on its touch screen: a new wallet (its words read off the screen, its quiz answered, a PIN) or one restored by typing its words; over USB it speaks the Trezor wire protocol, and the addresses it reports check out; it signs a transaction (reviewed on its screen, "Slide to Sign") and a message, and takes a passphrase typed on its keyboard (*Touch: onboarding*, *Touch: signing and the passphrase*, *Touch: across releases*, below) | no stop-gap since rsemu 0.0.30 (MDMA and the JPEG codec are rsemu's: *Touch: MDMA and JPEG*); 3.4.0, the one release of the first UI, has no fonts in the package OneKey pairs with it (*Touch: across releases*) |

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
trip, SysTick left as programmed, the H7 stand-in and image split; real
releases, which check the Classic application's first SE command and its
keys, the 1S's logo, its co-processor check passed, its SE session opened
and its first commands through the envelope answered, the Pro bootloader's SE keys pinned and its Factory Mode on USB, the Touch
bootloader's first-boot record, colour bars, touch test, factory tests,
Factory Mode `Features` over USB and a serial number set, and with the
resource package the certificate, the reboot and the application's first
screen, with `WLTEMU_ONEKEY_CLASSIC1S`,
`WLTEMU_ONEKEY_CLASSIC` + `WLTEMU_ONEKEY_CLASSIC_BOOT`, `WLTEMU_ONEKEY_PRO` +
`WLTEMU_ONEKEY_PRO_BOOT`, `WLTEMU_ONEKEY_TOUCH` + `WLTEMU_ONEKEY_TOUCH_BOOT`
(+ `WLTEMU_ONEKEY_TOUCH_RES`)). The Pro's SE session and envelope, played
from the MCU's side, are a unit test of `src/wallet/onekey/sepro.rs`, its
co-processor's signature one of `blepro.rs`; its scenarios are in
`scenarios/onekey-pro/`. The eMMC's factory image and its save and
load are unit tests of `src/wallet/onekey/emmc.rs`. The Touch's scenarios
are in `scenarios/onekey-touch/` (*Touch: onboarding*). The 1S's SE
session and envelope, played from the MCU's side, and its BIP-39/32 are
unit tests of `src/wallet/onekey/se1s.rs` and `se1s_keys.rs`; its
scenarios are in `scenarios/onekey-classic1s/`.

## Classic: scenarios

`scenarios/onekey-classic/` (README there): stock application 3.12.0 on its
stock bootloader, driven on its four keys and, over USB, by wltemu's native
Trezor host (the Classic speaks the Trezor wire protocol: wltemu's schema,
learned from a Trezor image, decodes its `Features`, `Address`,
`MessageSignature` and `TxRequest`; its own `Features` fields 504-518, its
SE and bootloader versions and build id among them, show as `#504`...).
Checked with wltemu's own BIP-39/32, script verification and secp256k1,
offline. PASS on 2026-12-06:

| scenario | proves | check |
|---|---|---|
| `onboarding.wlt` | a new wallet made on the device: 12 words generated there, read off its "Recovery Phrase (1-6)" / "(7-12)" pages; the device's quiz ("Check Word #1" … "#12", three choices each) answered from them; PIN 1234 | the words are a valid BIP-39 mnemonic and derive the BIP-44 and BIP-84 addresses the device then reports over USB |
| `restore.wlt` | "abandon x11 about" typed on the device letter by letter, read back off its summary; the BIP-84 and BIP-44 addresses shown on the device with their paths and confirmed | the vector's addresses; the BIP-84 account xpub |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device; passphrase `TREZOR` from the host, shown on the device ("Use this passphrase?") and confirmed | the address of BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx` (P2WPKH, one input, an output and change): "Send to:" with the address, "Amount:", "Total Amount:" and the fee confirmed on the device | the signed transaction verified against the spent output (BIP-143, ECDSA, Core's standard rules), outputs and fee |
| `sign-message.wlt` | `SignMessage`: the address and the message shown and the signing confirmed | the signature, by public-key recovery |

**Across releases** (rsemu 0.0.29, 2026-12-09; each on the stock
bootloader 2.0.0, `bootloader auto`, seed 1). Since the fetcher offers
assets without a GitHub digest (unverified, their first-seen SHA-256
pinned), `wltemu matrix` reaches every published Classic release:

```sh
wltemu matrix --model onekey-classic --jobs 3 \
  --versions 3.12.0,3.11.0,3.10.0,3.9.0,3.8.0,3.7.1,3.6.0,3.4.0,3.3.0,3.2.0,3.1.0,3.0.0 \
  --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
```

passes **60 of 60** in 1212 s of wall time (3 jobs, the prefix cache
filled as it went: onboarding 116-171 s and restore 110-159 s each,
passphrase, sign-btc and sign-message 3-23 s each from the restored
state). 3.11.0 and 3.12.0 are verified against their digest, the others
unverified (byte-identical to OneKey's update host's copies: *SHA-256 of
the releases without a GitHub digest*). **Re-run on rsemu 0.0.30**
(2026-12-10, the same command): **60 of 60** in 1356 s of wall time, a
loaded machine. The glyph font had to be learned again (the old one was
lost); the Model One's templates (`trezor-t1b1.glyphs`) read most of the
Classic's 5 x 7 face unchanged, and the PIN wheel's check mark, which
3.12.0 never needed read (its wheel lands on it), is in it now.
**Re-run on rsemu 0.0.31** (2026-12-10, the same command, the prefix
cache filled as it went): **60 of 60** in 1274 s.

| release | onboarding | restore | passphrase | sign-btc | sign-message |
|---|---|---|---|---|---|
| 3.12.0, 3.11.0, 3.10.0 | pass | pass | pass | pass | pass |
| 3.9.0, 3.8.0, 3.7.1, 3.6.0, 3.4.0, 3.3.0, 3.2.0, 3.1.0, 3.0.0 | pass | pass | pass | pass | pass |
| 2.3.0 - 2.11.0 (9) | — | fail: "Unknown bootloader detected" | — | — | — |

The scenarios take three wording and order differences of the older
releases (all on the device's own screens, none in what it signs): "**You**
wallet is restored." up to 3.8.0 ("Your" by 3.10.0); the transaction's
"Amount:" **before** "Send to:", then a separate "Fee:" page, then "Total
Amount:" last, up to 3.9.0 (3.10.0 on: "Send to:", "Amount:", "Total
Amount:" with the fee on its second page); "**Signer:**" for "Signed by:",
and the message shown wrapped with no "Message:" title, up to 3.9.0. Each
form is checked where it shows. No 3.5.x Classic asset is published.

**The 2.x line** (2.3.0-2.11.0): their `TRZF` headers carry no model tag
(3.x carry `T1B1`); the board takes them as Classic images. On bootloader
2.0.0, the only Classic bootloader published, each application stops at
its first screen with "Unknown bootloader detected. Unplug your Trezor /
contact our support." (2.9.0 shows "power off ..." by the 30 s mark):
their own check of the bootloader in flash, which 2.0.0 does not pass.
A device on 2.x shipped with an older bootloader, which OneKey has not
published, so the 2.x releases cannot be run as the device would; the
scenarios' restore records it (`wltemu matrix --versions
2.3.0,...,2.11.0 --scenario restore.wlt`, 9 runs, 108 s).

Looked for, 2026-12-10, and not found anywhere OneKey publishes: (1) no
2.x application carries a bootloader (no vector table for code linked at
0x08000000 anywhere in 2.3.0 or 2.11.0, the shape the 1S's carried one
is found by), unlike the 1S's; (2) the only Classic bootloader asset in
`OneKeyHQ/firmware` is `classic-boot.2.0.0` (in `classic/v3.0.0`), and
the tags before it (`legacy/bl1.*`, `onekey/v2.0.*`, `bixin/v1.9.*`) are
source tags with no release or asset; (3) OneKey's update service
(`data.onekey.so/config.json` and `pre-config.json`) names one Classic
bootloader, the same 2.0.0 (`hw/legacy/bootloader/classic/2.0.0/`, a
byte-identical copy), and guessed `1.x` paths beside it answer 404;
(4) `mini-boot.2.0.0` is the Mini's (`MINI` magic). Running 2.x on a
bootloader it accepts would need an unpublished image or a patched
check, neither honest: **2.x stays out of the matrix**.

**On rsemu 0.0.28** (2026-12-07), with its SysTick reference divider and
the button pins' pull-ups the machine's own and every OneKey stop-gap gone:
`wltemu matrix --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
--model onekey-classic --versions all --jobs 4` passes 10 of 10 (3.11.0 and
3.12.0, the releases with a digest), in 317 s.

With `checkpoint restored` at the end of `recover-abandon.inc`
(docs/automation.md, *Prefix states*; 2026-12-06), `wltemu matrix --jobs
4` on 3.11.0 and 3.12.0: 10 of 10 pass with no prefix cache, with an empty
one and with it filled, in 351 s, 132 s and 101 s of wall time (the runs
shared the host with other work, the no-cache ones with more of it, so the
ratios are rough); the onboarding, which shares no prefix, is what is
left.

**The flows** (`classic.3.12.0` on `classic-boot.2.0.0`, from power-on):
"Select Language" (about 9 s in) → "Welcome to OneKey!" ("Press ⏻ key to go
back / Press ○ key to continue") → "Quick Start" → "Set Up": "Create New
Wallet" / "Import Wallet". A new wallet: "Create New Wallet" → "Select Number
of Word" (12/18/24) → "Back Up Recovery Phrase" → "Word #1" … "#12", one per
screen in a large face → "Next, check the written 12 words again" → the
phrase in two pages of six → "Check Recovery Phrase" → "Check Word #N" for
each word, the right one among three → "Awesome! Your backup is complete."
→ "Almost Done!" → "Set PIN" → "Enter New PIN" / "Enter New PIN Again" →
"Processing...", "Updating (n%)" → "PIN is set!" → "Congratulations!" →
"Download OneKey Apps" → "Support" → the home screen ("OneKey Classic").
Restoring: "Import Wallet" → "Restore the wallet you previously used…" →
the word count → "Enter Recovery Phrase" → "Enter word #1" … "#12" → "The
next screen will start display 12 words you just entered." → two pages →
"Awesome! Your wallet is restored." → the PIN, as above (no "PIN is set!").

**PIN entry**: each place starts on a digit the device picks (varies), the
places not yet entered drawn as dashes; `down` steps the digit forward
(0-9, then ✓), `up` back, `ok` takes it; from the fifth place on ✓ is
offered first, and `ok` on it ends the PIN (4 to 9 digits). **Word entry**:
each place offers only the letters that can follow what is typed (a..z for
the first); once few words are left the title becomes the prefix ("ab_")
and the candidates are listed ("1/1").

The words come from the MCU: no SE command is sent while they are generated
and shown.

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
F437/F439 for the 1S (the CRYP/HASH constants are few, so no conclusion).
Touch and Pro: an **H747** (or an H757 whose CRYP and HASH go unused): their
images hold the DSI host's address (DSI exists only on the H747/H757), the
Pro bootloader drives it, and none of the three holds CRYP's (0x48021000) or
HASH's (0x48021400) address. The emulator boards use rsemu's `stm32f427`,
`stm32f205` (with 1 MiB) and `stm32h747`.

**The 1S's crystal is 25 MHz [?]**: its firmware programs the PLL with M = 25,
N = 240, P = 2 from HSE (`RCC_PLLCFGR` = 0x05403C19) for 120 MHz, and
RM0090 §7.3.2 wants 1-2 MHz at the VCO input, which M = 25 gives only from
a 25 MHz HSE. rsemu's `stm32f427` has the Discovery board's 8 MHz, which ran
the 1S at 38.4 MHz once rsemu 0.0.28's clock tree followed RCC (its 500 ms
waits took 3 s); the board sets the crystal to 25 MHz. The Classic programs
M = 8 for 120 MHz: an 8 MHz crystal, as rsemu's `stm32f205` has.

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
  linked at 0x08020000); the boardloader at 0x08000000 is not. The board puts
  a *boardloader stand-in* there (below), which jumps to the bootloader's
  vector table (0x08020400), or to the application's (0x08060C00) when no
  bootloader is given.
- **Direct boot** (the Classic without its bootloader): reset `VTOR` points
  at the application's own vector table.

**Declared stand-in (Classic).** The Classic application, direct-booted,
reads the RNG without enabling it, and spins for ever on a disabled RNG. The
board sets `RCC_AHB2ENR.RNGEN` and `RNG_CR.RNGEN` (bus writes before the first
instruction). This is the emulator doing a step the device's earlier stage
does; it is named in `src/wallet/onekey.rs` (`stand_in`).

### Boardloader stand-in (Touch, Pro)

Nothing about the Touch and Pro boardloader is published, and both later
stages lean on it. `H7_BOARDLOADER` in `src/wallet/onekey.rs` is a stub of
ours (wltemu's direct-boot stub, `src/wallet/trezor/direct.rs`) at
0x08000000 that replays a table of register writes and jumps on. Each entry
is something a published stage was seen to use without setting it up:

| what | why (observed) | value |
|---|---|---|
| clock tree | neither bootloader programs PLL1, and both time their short delays with `DWT_CYCCNT`, SystemCoreClock / 100 000 000 cycles a unit (*from the image's code*: the Touch bootloader's routine at 0x0803CA80): on the 64 MHz HSI every such delay is zero, and the Touch's bit-banged single wire was too fast for its ATECC to wake and read | the LDO supply [?] (`PWR_CR3.LDOEN`, wait `ACTVOSRDY`), VOS1, the 25 MHz HSE, PLL1 (M 5, N 160, P 2: **400 MHz** [?]), two flash wait states, AXI/AHB and every APB /2, SYSCLK on PLL1 (RM0399 §7.4, §8.5, §9) |
| FPU | on PLL1 the Touch bootloader works its clock out in floating point, and it never enables the FPU: a NOCP UsageFault without it | `CPACR` CP10 and CP11 full access |
| RNG clock and block | both stages read `RNG_DR` without enabling it and spin | `RCC_AHB2ENR.RNGEN`, `RNG_CR.RNGEN` |
| FMC SDRAM on SDNE1 | both bootloaders draw into 0xD0000000 and never touch the FMC | `FMCEN`; 9 column / 13 row bits, 16-bit, 4 banks, CAS 3 = 32 MiB [?]; RM0433 §22.9.3's sequence |
| DMA2D clock | the Touch bootloader programs DMA2D (its colour bars are a DMA2D fill) without enabling it | `RCC_AHB3ENR.DMA2DEN` |
| LTDC, layer 1 | the Pro bootloader polls `LTDC_CDSR` before it programs anything (900 000 reads in 300 ms otherwise); the Touch bootloader never writes the LTDC and draws a 480 x 800 **RGB565** picture at **0xD0000000** (decoded from SDRAM) | `LTDCEN`; sync 2/2, porches 40/20 [?]; layer 1 full-panel, RGB565, from 0xD0000000 |
| DSI host | the Pro bootloader stops it and starts it again (`DSI_CR.EN` 1, 0, 1) and never sets up its regulator or PLL; the Touch bootloader never touches it and still shows a picture | `RCC_APB3ENR.DSIEN`; `WRPCR.REGEN`, wait `WISR.RRS`; the D-PHY PLL (NDIV 125, IDF 2, ODF 1) [?], wait `WISR.PLLLS`; `PCTLR` CKE + DEN, two lanes [?]; `DSI_CR.EN`, `DSI_WCR.DSIEN` (RM0399 §34) |
| panel on | neither bootloader sends the panel anything (a few `DSI` writes, no `GHCR`), and a panel left asleep shows nothing (the Pro's screen stayed black) | DCS `SLPOUT` (11h) and `DISPON` (29h) as short writes through `DSI_GHCR`, each after `GPSR.CMDFE` |
| I2C1 clock | the Touch bootloader programs I2C1 and addresses its touch controller without enabling it | `RCC_APB1LENR.I2C1EN` |
| SysTick | the Touch bootloader's delay waits on a millisecond counter in RAM (*from the image's code*: the routine at 0x0802CFFC re-reads the word at 0x20000FD8 until it has moved on by the delay) that advances only once SysTick runs, and it never programs SysTick: without this it waits for ever in its first delay; with SysTick running it goes on | 1 kHz from the 400 MHz core clock, interrupt on; last in the table |

Not done, deliberately: anything the bootloaders do themselves. The core's
rate (400 MHz) and supply, the SDRAM geometry, the panel timings, the DSI
PLL and lane count are ours [?]; which controller the glass has is open (rsemu's
`stm32h747` fits an OTM8009A). A real boardloader also checks and installs
the bootloader; the stand-in does neither.

## Touch and Pro: what runs

**The image's tail in the QUADSPI NOR.** Every Touch and Pro application
holds, in one literal pool, `0x90000000` (QUADSPI's memory-mapped window),
`0xD1C00000` (SDRAM) and `0xD1C00000 + (file length - 0x180000)` (*from the
image's constants*; seen in touch 4.0.0 and 4.12.0, pro 4.21.0). The 32-bit
pointers inside the file past offset 0x180000 resolve at 0xD1C00000 + offset
- 0x180000 (3600 string starts against noise), those before it at
0x08060000. So the release file's first 1.5 MiB goes to the MCU's flash
(0x08060000-0x081DFFFF) and the rest to the external NOR at offset 0, from
where the application copies it to SDRAM. The board programs it that way
(`qspi_split`), as the device's bootloader would have. The applications set
QUADSPI up for a 16 MiB part (`DCR.FSIZE` = 0x17) and read it with `EBh`
(quad I/O fast read, six dummy cycles), memory-mapped: the board fits rsemu's
`flash.spinor` (W25Q-class, 16 MiB) on `qspi` [?].

**The Pro keeps its tail on the eMMC.** The Pro bootloader reads a
board-identity voltage on ADC1 channel 7 (PA7; `ADC_SQR1` = 0x1C0,
`PCSEL` = 0x80), converts it to millivolts (raw x 3300 / 65535) and maps
bands of it to a code, *from the image's code* (the routine at
0x0803A36A): 256-344 mV 300, 897-1212 mV 1055, 1264-1709 mV 1487,
1710-2257 mV 1964, anything else 0. With a code up to 1963 it copies the
tail from the QUADSPI window (`memcpy(0xD1C00000, 0x90000000, …)`), which
its own MPU forbids (region 0, the whole map with no access, has the
0x80000000-0x9FFFFFFF subregion enabled): a MemManage fault, and its
handler wipes RAM and spins. With 1964 it reads `0:data/fw_p2.bin` from
the eMMC's FAT volume instead ("Firmware file P2 size mismatch!", "…
(P2_EMMC_1)" beside it). So the board sits in the 1964 band (2000 mV
[?]), the eMMC is FAT-formatted from the factory [?] (16 MiB here; the
part's size is not known) with the tail as `data/fw_p2.bin`, and no
QUADSPI NOR is fitted [?]. Over a blank eMMC the bootloader stops on
"FATAL ERROR: emmc_fs_mount(true, false)".

**Pro bootloader 2.8.4**, on the stand-in, on `stm32h747` (2026-12-09):
it stops and restarts the DSI host, reads and writes its GT911's
configuration (I2C1, 0x5D), identifies the eMMC and mounts its first FAT
volume, and asks its four SEs (I2C4, 0x10-0x13) for their state (`80 CA
00 00`, `55`). On its first boot it reads each SE's ECDH key (`00 F5 00 05
01 01`), locks it (`… 01 02`) and pins it in flash-OTP blocks 16-23 (two
per SE: X, then Y). With no serial number in OTP block 12 or no
certificate in the master SE (the check at 0x0802D05A), it draws
**"Factory Mode"** and waits on USB (`1209:4f4a`, `Features` vendor
`onekey.so`, 2.8.4, model `factory`), where the factory's messages are
the Touch's: **10001** sets the serial number, **10006** writes the
certificate, here into the master SE (`00 F6 00 01`, *from the image's
code*: the handler at 0x0802E9C8; read back by `00 F5 00 02`), 10004 reads
the SE's attestation key (`00 F5 00 01`), 10012 has the SE sign
(`00 F5 00 03` + a SHA-256), and **30000** reboots (it answers `Success`
and resets at once). Rebooted, it checks its Bluetooth co-processor
(*Pro: the BLE co-processor*, below), pins that key in OTP blocks 24/25
on the first pass, has it sign a challenge, and starts the application.
`scenarios/onekey-pro/factory.inc` does the USB part: serial
`WLTEMU-20240601-0001` (ours), a 300-byte stand-in certificate.

Before 2026-12-09 the SEs were rsemu's `tmc.thd89` stand-ins, which
answer only `GET DATA` (`00`, "in boot"), and the bootloader drew its
"Update Mode" screen ("SE 1st 2nd 3rd 4th in boot / please install se
firmware").

**Pro: the SE protocol** (*from the image's code*, bootloader 2.8.4: the
routines at 0x08043194 (transport), 0x080437F0 (session), 0x080439A4
(nonce), 0x08043ADC (envelope), 0x0804373C (MAC); application 4.21.0
holds the same `se_thd89.c` at 0x08119880-0x0811A40C, checked against
the bootloader's, 2026-12-09). The four SEs are THD89s at I2C4 0x10-0x13
(`THD89_MASTER_ADDRESS`, `_2ND_`, `_3RD_`, `_FINGER_`, in the asserts);
the firmware opens sessions with the master (the wallet) and the
fingerprint SE (its templates) only. The transport is the 1S's (`LEN APDU
XOR`, answered `LEN DATA SW1 SW2 XOR`); the "se 0x10 receive buffer too
small" seen earlier was the receive buffer the caller sizes per command
meeting the old model's answer to another command. The session and the
envelope are, byte for byte, those of the 1S releases before 3.21.0
(*Classic 1S: the SE protocol*, *Before 3.21.0*): `00 84 00 00 02 00 10`
a challenge `cs`; `00 FA 00 00 60` + `ch ‖ AES-128-ECB(K, cs) ‖ Q`, `K`
the first 16 bytes of the ECDH point's X, answered by the SE's ECDSA
signature of SHA-256(`ch`), which the MCU checks against the key it
pinned (secp256k1: the curve table at 0x08049028); then each command is
`A4 84 00 00 02 00 10` (a nonce `n`, AES-ECB under `K`, MAC'd) and `84
INS P1 P2 Lc` AES-128-CBC(`K`, iv `n`, pad(data)) with a 4-byte
AES-CBC-MAC under `K` over the header and ciphertext (none for a command
without data); an answer's MAC covers its ciphertext only. The wallet
behind it sends the 1S applet's instructions (`E3`/`E4` storage, `E5` PIN,
`E2` mnemonic, `E6` sessions, `E7` derivation with the same 176-byte node,
`E8` signing; their wrappers at 0x0811A980 ...), so
`onekey.thd89` (variant `pro`, src/wallet/onekey/sepro.rs) is the 1S's
model with a key minted per SE (from the board's seed and the address),
and what is the Pro's own:

| command | data → answer | the model |
|---|---|---|
| raw `80 CA 00 00 00` | → state | `55` (application) |
| raw `00 F7 00 P2 00` | → `P2` 0 the applet's version, 1 its build id, 2 its hash, 3-5 its boot's (0x080436F0) | "1.1.7" (the applet OneKey ships with 4.21.0, in the update service's file name), the rest ours [?] |
| raw `00 F5 00 05 01 01` / `01 02` | → the ECDH key, X ‖ Y / lock it | minted per SE |
| raw `00 F5 00 01 00` | → the attestation key, 64 bytes | minted, secp256k1 [?] |
| raw `00 F6 00 01 Lc` | the certificate | stored |
| raw `00 F5 00 02 00` | → the certificate (`6A 88` without) | |
| raw `00 F5 00 03 20` | SHA-256 → ECDSA `r ‖ s` by the attestation key | |
| raw `00 84 00 00 02 HH LL` | → that many random bytes (the factory "SE test" asks 32) | |
| raw `00 F8 00 00 00` | → `55` once a seed is stored | the 1S's |
| `E3`/`E4 00 02` | the fingerprint SE's template store: offset and length (BE16 each, or offset BE32, two bytes, length BE16), then the bytes (0x0811D090, 0x0811CF30) | a third area, reading `FF` where unwritten [?], 1 MiB |
| `E5 00 05` | → PIN attempts left, one byte | 5 fresh: the application's `PIN_MAX_ATTEMPTS` (*Pro: onboarding*) |
| `EB 00 00` | → the session seed's SLIP-21 master node, 64 bytes (`se_thd89.slip21_node`, 0x08065474 -> 0x0811CBFC; the Bitcoin keychain asks it before every address) | HMAC-SHA512(`Symmetric key seed`, seed) |

Not modelled: `EF 00 00` (asked at start-up, answered `6D 00`), `EB 00
01` (`slip21_fido_node`), the other
families the application holds wrappers for (`E9`-`EC`, `EF 00 01/02`:
fingerprint matching, FIDO and the like), the SE firmware update
(`80 FC …`, the bootloader's), and `00 F5 00 04 20`, `00 F6 00 02`/`03`.

**Pro: the BLE co-processor** (*from the image's code*: the bootloader's
sender at 0x0803ED54, its receiver at 0x0803E880 and dispatch at
0x0803EF68, the requests at 0x0803F1C8-0x0803F48C). On UART4, by DMA both
ways: requests framed as the Classic's (`5A A5 LEN CMD … XOR`), answers
starting `A5 5A` (the receiver hunts for that pair, then checks `LEN`
(1-252) and the XOR) and taken on the USART's receiver timeout
(`RTOR` = 250 bit times). An answer is a type byte the MCU dispatches on,
then its data:

| request | answer | |
|---|---|---|
| `83 02` | `05` + 5 bytes | the version; below "2.2.3" the bootloader stops on "Please upgrade the Bluetooth." |
| `87 01` | `0E 02` + 64 bytes | the public key (secp256k1, X ‖ Y), pinned in OTP blocks 24/25 on first boot |
| `87 02` | `0E 00` | lock it |
| `87 03` + 16 bytes | `0E 03` + 64 bytes | ECDSA `r ‖ s` of their SHA-256, checked against the pinned key at every start |
| `83 01`, `83 05`-`07`, `81 04` | `01` + the name (at most 16 bytes, unpadded: *Pro: onboarding*), `10` + 8, `11` + 32, `12` + 6, `02 01` | name, build id, hash, MAC address, radio on [?] |
| `82 04`, `82 05` | `09` + percent, `08` + state + source | the battery's level; the charger's state (1, 3, 4: plugged in) and source (1 USB, 2 wireless: 0x0812057C) |

`onekey.ble` (variant `pro`, src/wallet/onekey/blepro.rs) answers these
with a key minted from the board's seed (the battery full, charging over
USB). rsemu's `stm32h747` wires
no USART's DMA requests yet: the board wires UART4's to DMAMUX1 63/64, the
lines the firmware selects (an rsemu gap, below), and runs it under
`timing = "brr"` on its kernel clock (`pclk1`), the only mode in which
rsemu counts the receiver timeout.

**Pro: the factory's tests.** The application, not the bootloader, runs
the Pro's factory tests on its first start (*from the image's code*: the
routine at 0x0811F600): the colour bars and touch checkerboard of the
Touch's bootloader, then "SE test", "EMMC test", "MOTOR test" (*Yes*),
"CAMERA test" (it reads the camera's 0xFB register over I2C4 and wants
0x78, a GalaxyCore **GC2145**'s `I2C_device_ID`: rsemu's `camera.sensor`
model `gc2145` at 0x3C, fitted on the board), "NFC test" (a OneKey Lite
card, `onekey.backup`), "FINGERPRINT test" and "FLASHLED test", and
records "test passed" in OTP block 13 (`FLASH_OTP_FACTORY_TEST`). Then a
burn-in (`device_burnin_test`, 0x0811FAE0: the fingerprint sensor among
others) records "device burn-in test done" in OTP block 7 and its state
in `0:test_res` (`22222222` in its first and third words). Both are
skipped once recorded. The emulator has no NFC reader, card, fingerprint
sensor or LED, so the board writes the three records as the factory
leaves them: a **declared stand-in** for steps the factory passes
(src/wallet/onekey.rs, `factory_otp`, `factory_files`). With the touch
test passed by taps and these tests failing, the application stops on
"NFC test" / "Fingerprint init failed" otherwise.

**Pro: the eMMC** is the Touch's layout (two FAT volumes, "0:Onekey Data"
and "1:User Data": the application's strings name `f_fdisk(0, plist,
work)` and both labels) with OneKey's resource package in `0:res/`, plus
the image's tail as `0:data/fw_p2.bin` and `0:test_res`. OneKey's update
service pairs 4.21.0 with `res-4.19.0.zip` (`pro.firmware-v8[].fullResource`,
`https://web.onekey-asset.com/hardware/pro/resource/`, 83.9 MB, 550 files:
the Geist fonts, PNG icons, GIF animations, JPEG wallpapers), fetched by
`resources auto` (`firmware::sources::onekey_pro_resources`, SHA-256
pinned). Over a single 16 MiB volume (what the board gave it before) the
application's MicroPython main ended at once and the core shut down.

**Pro application 4.21.0** (2026-12-09): after the bootloader's checks it
opens sessions with the master and fingerprint SEs, reads its settings
(`E3`), asks for a PIN (`E5 00 00`), writes a device UUID (`E4`), and at
7.5 s of virtual time (from a blank board, the factory steps included)
draws its first screen, **"Language"**, with the resource package's fonts.
**The full-screen wallpaper** of the lock and home screens draws since
rsemu 0.0.32 (2026-12-10). On 0.0.30 and 0.0.31 it read LVGL's "No data"
on white: rsemu's `st.jpeg` drove its MDMA triggers only while the
STM32F7's `CR.IDMAEN`/`ODMAEN` were set, bits the H7 does not have
(RM0399 Rev 5 §35.5.6; [rsemu#234](https://github.com/rsemu/rsemu/issues/234),
fixed), and `st.dma2d` had no YCbCr input
([rsemu#235](https://github.com/rsemu/rsemu/issues/235), fixed). Both were
found black-box with a scratch probe outside the tree (a save state, the
JPEG codec's, MDMA's and DMA2D's registers read every 200 µs while the
screen draws, buffers read back by debugger reads). The decoding takes
three steps, and all three now run:

1. **The JPEG codec and MDMA** (`HAL_JPEG_Decode_DMA`): `JPEG_CR = 0x61`
   (`JCEN`, `EOCIE`, `HPDIE`), MDMA channel 6 (`DOR` to 0xD0600000 in
   SDRAM, 64 KiB blocks, trigger 19, `jpeg_oft_trg`) and channel 7 (the
   file at 0xD0500000 to `DIR`, trigger 17, `jpeg_ift_trg`); the H7's
   triggers are the FIFO flags themselves (§35.3.2 Table 297, §35.3.3).
   The header is parsed (`CONFR1` 0x0320019A, `CONFR3` 0x01E00000: 800
   lines of 480) and the decode ends with `EOCF` in under 10 ms of virtual
   time (on 0.0.31 each attempt waited out the HAL's 500 ms timeout);
2. **DMA2D, YCbCr to RGB565**: one transfer, `CR = 0x00010001` (M2M_PFC,
   polled), `FGMAR = 0xD0600000`, `FGPFCCR = 0xFF09000B` (YCbCr, `CSS`
   4:2:0, alpha replaced by 0xFF), `OPFCCR = 2`, `NLR` 480 x 800 (RM0399
   §19.3.14, Table 148 the MCU order);
3. LVGL draws the RGB565 buffer as an image (DMA2D blends, `FGPFCCR =
   0x66020002`).

The wallpaper this wallet starts with is `res/wallpaper-7.jpg` (480 x 800,
4:2:0, baseline, 2534 bytes), which is **all black**: the lock screen is
now black under the status bar, "OneKey Pro" and "Tap to unlock", where
it was "No data" on white. Checked against references, from the probe
(2026-12-10): Settings -> General -> Wallpaper -> Lock Screen -> Change
lists the package's wallpapers as 144 x 240 thumbnails
(`zoom-wallpaper-N.jpg`, 4:2:0), each a codec decode (`CONFR1`
0x00F0019A, `CONFR3` 0x00900000) and a DMA2D YCbCr conversion; against
the same files decoded by an independent decoder (Pillow), the drawn
thumbnails differ by a mean of 4.7, 6.9 and 16.7 levels of 255 (the
largest channel error, corners excluded: RGB565, and the DMA2D's chroma
replication where Pillow interpolates, on the most detailed of them),
with no misplaced block or colour. Picking the second shows its
full-size 480 x 800 picture (`wallpaper-2.jpg`, a 4:4:4 file) scaled in a
preview: 13 levels of 255 from Pillow's bilinear scaling of it.

**`wallpaper.wlt` checks it** (since 2026-12-10, with the script's
`region X Y W H colour RRGGBB T`: the region's mean colour within T
levels on every channel). From the restored wallet: swipe up to the app
drawer, Settings -> General -> Wallpaper -> Lock Screen -> Change; the
first row's three thumbnails are checked against `zoom-wallpaper-1..3.jpg`
decoded by Pillow (means 684f67, 8a7189, 171f2e, each region inset 16
pixels from the rounded corners; the screen draws 684f67, 8a7189 and
141d2b), the second is picked and its preview confirmed (the check
mark), and the device is locked over USB (`LockDevice`). **The chosen
wallpaper then shows on the lock screen**: per pixel the screen is
`wallpaper-2.jpg` x 0.632 within 3.4 levels (the application dims it
under "Tap to unlock"; 12 levels off the `-blur` variant), so the check
is wallpaper-2's mean over the region dimmed by that measured factor
(4f4463; the screen 4d4362). What had stopped the earlier attempt: a
restore ends on the home screen, not the app drawer, so the taps that
open Settings landed on nothing; the drawer is a swipe up from the
bottom edge (`swipe 240 760 240 250 600ms`; a short swipe from y 700 is
not taken). A regression in the JPEG codec, MDMA, the DMA2D YCbCr
conversion or the blend fails a colour check (LVGL's "No data" on white,
black, wrong chroma).

**The app drawer's icons are the PNGs**, not the JPEGs (the `[?]` of
round 3 settled, 2026-12-10). The package holds each icon twice,
`app-*.png` (144 x 144, RGBA) and `app-*.jpg` (216 x 216). The drawer's
icons on the screen are 144 pixels wide and match the PNGs composited on
black within RGB565 rounding (`app-scan.png`: mean 3.3 levels, at most
13; `app-connect.png`: 3.4, at most 8); the JPEG scaled to 144 is 65
levels off. And with the codec working, unlocking to the drawer starts
exactly one codec decode, the 480 x 800 wallpaper (`CONFR1`/`CONFR3`
unchanged), and none of 216 x 216. So the icons go through LVGL's PNG
decoder, in software, which is why they drew before rsemu 0.0.32.

On rsemu 0.0.32 (2026-12-10) the six scenarios of `scenarios/onekey-pro/`
pass, **6 of 6** (`wltemu matrix --versions 4.21.0 --jobs 2`, 657 s, the
prefix cache filled as it went); 0.0.31 passed them too. The seventh,
`wallpaper.wlt` (below), passes on 0.0.32 (80 s virtual, 7.3 min with
the restore from power-on).

**Pro: onboarding** (`scenarios/onekey-pro/onboarding.wlt`, 2026-12-09):
English, "Set a PIN" (1234 twice: `E5 00 01` in the master SE), the
fingerprint skipped, "Create New Wallet": 12 words from the SE's random
bytes, read off "Recovery Phrase" (two columns, GeistMono) and checked a
valid BIP-39 mnemonic by wltemu's own code; the quiz asks three of them
("Word #N", one of three choices) and "Verified", "Wallet is Ready"
follow. After the introduction (Download, Connect Wallet) the lock screen
comes up; "Tap to unlock", the PIN (`E5 00 03` in the master and the
fingerprint SE, both answering `01`) and the home screen follow, and USB
is up (*Pro: USB*, below). Until 2026-12-09 five things of ours stopped
it there, each found *from the image's code*:

- **USB never connected**: *Pro: USB*, below.
- **The PIN count**: the PIN pad says nothing above it only when
  `config.get_pin_rem()` (`E5 00 05`, handed up as it is: 0x08064188)
  equals `storage.device.PIN_MAX_ATTEMPTS`, which is **5** in the frozen
  `storage/device.py`; below it, "Incorrect PIN, N attempts left" (2: a
  confirmation first, 1: "this is your last attempt";
  `request_pin_on_device`). The model answered 10, the 1S's, so the pad
  warned before any entry; the Pro's SEs now count 5 (whether the SE
  wipes at the fifth [?]).
- **The Bluetooth name**: the application's push handler
  (`trezor/uart.py`, `_retrieve_ble_name`) takes the whole payload of the
  co-processor's name answer as the name, and `set_homescreen` stores it
  (`store_ble_name`), which `storage.device.set_ble_name` refuses past 16
  bytes (`BLE_NAME_MAXLENGTH`). The model padded it to 17 with NULs (the
  bootloader copies at most 17: 0x0803EFCA): every `set_homescreen` ended
  in that ValueError before the home screen, the lock screen stayed, and
  the default workflow, restarted over and over, filled the MicroPython
  heap (512 KiB at 0x24002F00) until a USB request died in a
  MemoryError. The name is now sent unpadded ("Pro XXXX" [?]).
- **JPEGs**: every JPEG the application draws (the wallpapers and their
  thumbnails; the app drawer's icons are PNGs, *Pro application
  4.21.0*) goes through the JPEG codec and MDMA
  (`HAL_JPEG_Decode_DMA` from its LVGL image decoder: 0x080AB952 ->
  0x08120F88), which rsemu lacked then (rsemu#216; the board mapped both
  as RAM): each draw waited out the HAL's 500 ms timeout, on every
  redraw, so after the unlock the screen never redrew. Until rsemu 0.0.30
  the board left the package's JPEGs off the eMMC (a stop-gap, gone
  since: rsemu models both parts).
- **SLIP-21**: every Bitcoin address asks the SE for the session seed's
  SLIP-21 master node (`EB 00 00`, *Pro: the SE protocol*) after the
  derivation; the model refused it (`6D 00`) and the host got "Firmware
  error".

These were learned by running, with a scratch probe outside the tree: a
`b .` written over `nlr_jump`'s first instruction (0x080B3C40) by a
debugger write stopped the core at each Python exception, whose type and
message it printed with the frozen functions on the stack (each frame's
bytecode, in SDRAM, names its function), and the MicroPython heap's
allocation table (`mp_state_ctx` at 0x200094E0) gave its fill. The frozen
modules are MicroPython 1.18 bytecode (qstrs in a second pool chained to
the flash one at 0xD1E29470), readable with a small disassembler.

**Pro: USB.** The application connects USB (`usb.bus.connect_ctrl(True)`,
which clears `DCTL.SDIS`: 0x08087C10) only from its `handle_usb_state`
task (`trezor/uart.py`), on an `io.USB_STATE` event that says a cable is
in; the C side of that poll (0x08088640) reads the ULPI PHY's **USB
Interrupt Status** register (0x13) through **`OTG_HS_GPVNDCTL`**
(0x40040034: `RegAddr` 0x13 and `NewRegReq`, then waits for `VStsDone`;
0x0811913C) and takes bit 2, **SessValid** (0x08117BF0). rsemu's dwc2 read
0 at 0x34 before 0.0.30 (rsemu#223), so no cable was ever seen and the
device stayed soft-disconnected; wltemu mapped a stop-gap register over
it. Since rsemu 0.0.30 `usb.dwc2` models `GPVNDCTL` and the ULPI PHY behind
it (`usb1-ulpi`, fitted by `stm32h747`, the cable in), and the stop-gap is
gone. The same
task locks the device on a USB event when "USB Lock" is on
(`is_usb_lock_enabled`), which needs a change of state the emulator never
makes. Over USB the device answers as `1209:53C1`.

**Pro: restore, signing and the passphrase** (`scenarios/onekey-pro/`,
2026-12-09; docs/scenarios.md). "Import Wallet", "Recovery Phrase", 12
Words: the keyboard is the Touch's, key for key, and "abandon x11 about"
typed on it gives the vector's addresses and BIP-84 account key over USB.
A P2WPKH transaction is reviewed on the screen ("Send 0.0009 BTC" and its
destination; the fee box; "Confirm Transaction", "Slide to Sign") and its
signature verifies under Bitcoin Core's script rules; a message is shown
("Sign Bitcoin Message") and its signature recovers to the address; a
passphrase turned on over USB and typed on the device's keyboard
(`PassphraseAck on_device`) gives that passphrase's seed. Each address
derives its full path in the master SE (`E7 00 00`), asks the SLIP-21
node (`EB 00 00`); a signature derives the input's path, then the master
node (an empty path, for the keychain's root fingerprint), then signs
(`E8 00 01`) with the input's key: so the model keeps the node it signs
with across a master derivation [?] (the 1S's never asks one there), and
keeps it in a save state. Not read off the screen: an address the device
shows (its regular face kerns, so the matcher would need many cut pairs);
the transaction's outputs and the message's address are checked from
what the device signed instead.

`fw:4.21.0` names the full build: OneKey lists the Bitcoin-only
`pro.4.21.0-Stable-btc-…` first, and `fw::find` took it until
2026-12-09; a version now takes the build without the `btc` note when
there is one.

**Touch bootloader 2.5.2** (the last published; release `touch/v4.10.0`),
on the stand-in, on `stm32h747`, with application 4.12.0 (2026-12-07):

1. programs one 32-byte flash word at **0x081E01E0**, the sector past the
   image, which is erased after an install (a first-boot record; what the
   32 bytes are is open);
2. fills the panel with **red, green and blue thirds** (a DMA2D fill);
3. polls its touch controller on **I2C1 (PB6/PB7, AF4), 7-bit 0x1A**:
   writes `A8` and reads one byte, then writes `D0 00` and reads seven
   bytes, every few ms: a **Hynitron CST3xx-class** controller [?], rsemu's
   `hynitron.cst3xx` since 0.0.28 (rsemu#181), on the wires `stm32h747`
   gives its touch controller (the Pro's GT911 taken out);
4. on a tap, draws a **6 x 10 checkerboard** of 80-pixel squares, red
   where row + column is even: a factory touch test. Each red square
   tapped goes; when all 30 are, it goes on;
5. wakes its **secure element on PD13** (a 60 µs low pulse, the ATECC
   wake, then the single-wire tokens, bit-banged: rsemu#180's GPIO face of
   the ATECC decodes them), reads its configuration zone and, the part
   being blank, **provisions it**. The commands, as the model executes
   them (2026-12-08; `opcode mode param2 data -> answer`):

   ```
   02 80 0000..0018           -> config     Read the configuration zone (4 x 32)
   12 00 0004 00 00 41 00     -> 00         Write config, words 4-7 (I2C/SWI
   12 00 0005 8f 00 8f 8f     -> 00           bytes, SlotConfig 0-5) ...
   12 80 0008 c1 41 0f 41 …   -> 00         ... block 1 (SlotConfig 6-15,
   12 00 0010..0014, 0016, 0017 -> 00         Counter, LastKeyUse, ...),
   12 80 0018 b3 01 7c 00 …   -> 00           block 3 (KeyConfig 0-15)
   17 80 0000                 -> 00         Lock config, CRC skipped
   02 80 0000..0018           -> config     Read it back
   1b 00 0000  (x3)           -> 32 bytes   Random: protect key, init PIN, mix PIN
   40 04 0000                 -> 64 bytes   GenKey, create, slot 0
   17 02 0000                 -> 00         Lock slot 0, Summary 0000
   ```

   Slot 0 is `SlotConfig` 0x008F, `KeyConfig` 0x01B3: a lockable P-256
   private key. Up to rsemu 0.0.28 the model checked `Lock`'s Summary
   against the slot's CRC in slot-lock mode and answered `01`
   (miscompare), where the part ignores it ("In this mode of operation,
   the Summary CRC and Data fields are ignored", ATECC608A-TFLXTLS data
   sheet, §5.1.3.1 *SlotLock*): **rsemu#195**, fixed in 0.0.29. Before
   that the bootloader stopped on "FATAL ERROR:
   atca_lock_data_slot(SLOT_PRIMARY_PRIVATE_KEY) / lock slot0".

   With the core on the 64 MHz HSI (the stand-in before 2026-12-07) its
   delays were zero (*Boardloader stand-in*): the part woke, but no command
   followed, and the bootloader stopped on "atca_read_config_zone … get
   config".

**Past provisioning** (rsemu 0.0.29, 2026-12-08; first seen with a
scratch copy of 0.0.28 carrying the #195 and #199 fixes):

6. the bootloader writes slot 1 (the I/O protection key, the first
   random), locks it (`17 06`), slot 2 (the user PIN slot: the second
   random), slot 3 (a 32-byte value of its own; `17 0E`), slot 4 (the
   counter match, `20 00 00 00 20 00 00 00`), slots 5-8 (zeros), and locks
   the data zone (`17 81`, CRC skipped). The three randoms also go to its
   flash "OTP" (below: blocks named `FLASH_OTP_BLOCK_608_PROTECT_KEY`,
   `_INIT_PIN`, `_MIX_PIN` in its asserts);
7. runs its **factory tests**, each line added as it passes: "SE test
   done", "SPI-FLASH test done", "EMMC test done", then "BEEP test" and
   "MOTOR test", each waiting for a tap on *Yes* (384, 672) or *No*;
8. restarts and, with no serial number recorded, shows **"Factory
   Mode"** and waits on USB. The OTG_HS comes up on its external ULPI PHY
   (`GUSBCFG.PHYSEL` clear), which rsemu's `usb.dwc2` attaches since
   0.0.29 (rsemu#199; `stm32h747`'s `usb1-ulpi`, on by default): the host
   sees `1209:4f4a` configured.

**The flash "OTP".** The Touch bootloader's `flash_otp_*` routines work
on the flash sector at **0x081E0000** (*from the image's code*: the
routines at 0x08038EB8 (read), 0x08038F0C (write) and 0x08038FF4
(is-locked) address `base + 32 x (block + 1)`, `base` from 0x2000001C): a
block is 32 bytes, "locked" means not all `FF`, and locking is a no-op.
Block 14 (0x081E01E0) is the first-boot record (32 random bytes, written
when blank); block 12 (0x081E01A0) holds the **serial number** (printable
ASCII, up to 31 characters); blocks 13 and 15 are read at start-up too.

**Factory Mode** (*from the image's code*: the dispatch at 0x08028E14 and
the nanopb descriptors it decodes with; wire framing as the Classic's).
It answers `Initialize` (0) and `GetFeatures` (55) with `Features`
(vendor `onekey.so`, 2.5.2, field 21 `factory`), and:

| type | handler | what it does |
|---|---|---|
| 10001 | 0x0802AD84 | field 1 (string, ≤ 32): **set the serial number** into OTP block 12 if blank; `Success` "Set applied" |
| 10002 | 0x0802AE08 | answers 10003 with the serial number |
| 10004 | 0x0802AE8C | answers 10005 with 64 bytes: an SE public key [?] ("Get SE pubkey Failed") |
| 10006 | 0x0802AF34 | field 1 (bytes, ≤ 416): **write the certificate**: into ATECC slot 8 as a 4-byte length and the bytes, then locks slot 8 (`17 22`); `Success` "Write certificate success" |
| 10007 | 0x0802AFB0 | answers 10008 with the certificate |
| 10012 | 0x0802B070 | answers 10013 with a 64-byte signature by the SE ("SE sign failed") |
| 30000 | 0x0802A198 | reboot; field 1 the type (0 normal, 1 boardloader, 2 bootloader) |

At start-up the bootloader goes to Factory Mode unless OTP block 12 holds
a serial number *and* ATECC slot 8 is locked with a length ≤ 412 in its
first word (the routine at 0x0803F02C): what a device leaving the factory
has. With serial `WLTEMU0000000001` and a 300-byte stand-in certificate
sent this way, and a `30000` reboot, the bootloader mounts the **eMMC**
(the Touch has one too: over a blank part it stops on "FATAL ERROR:
emmc_fs_mount(true, false) … ff_ret=d", FatFs's no-filesystem; the board
now gives it the Pro's 16 MiB FAT volume [?]) and starts **application
4.12.0**. A device out of the box has all of this done, so a run that
starts from one needs the factory's serial number and certificate (the
certificate is OneKey's, signed by their CA [?]; an emulator-minted one
would be a named stand-in).

**Touch application 4.12.0** (rsemu 0.0.29, 2026-12-08). It drives PD13
with the same delay routine as the bootloader (*from the image's code*:
0x08119720, `SystemCoreClock / 100000000 x n / 10` `DWT_CYCCNT` cycles).
On 0.0.28 its edges reached the part on a 50 µs grid (an enabled DMA
stream took the core's live view of the crystal) and it stopped on
"FATAL ERROR: atca_read_config_zone … get config": **rsemu#201**, fixed
in 0.0.29 (edges stamped where the writer stands). Now, 1.5 s after the
bootloader hands over, it reads the configuration zone, then, twice,
`Info` (`30 02`), `Nonce` (`16 00`) and `CheckMac` on slot 1 (`28 01
0001`, the I/O protection key: matched, `00`), reads slot 7 (`02 82
0038`) and runs a `MAC` on slot 7 (`08 41 0007`): every command
answered, no error (logged from a local build of rsemu that prints each
command; not committed).

Over a single FAT volume (what the board gave it until 2026-12-08) its
MicroPython main ended about 1.1 s later on `boot.py", line 17, in clear`
/ `NotMounted: 258` (the `fatfs` module's exception), "CORE: Main script
finished, cleaning up", and a black screen: it mounts **two** volumes,
and the second was not there (*Touch: the eMMC*, below). With the
factory's layout and OneKey's resource package on it, it mounts both,
initialises its JPEG codec (*Touch: MDMA and JPEG*, below) and draws its
first screen, **"Language"**, 5 s after the bootloader hands over, with
its fonts (Latin and CJK) and its icons read off the eMMC; USB enumerates
as `1209:53c1`.

To get there a run needs the factory steps above: four taps on *Yes*, then
over USB a serial number (10001), a certificate (10006; a 300-byte
stand-in, so if the application checks it against OneKey's CA it will
refuse it; 4.12.0 is not seen to) and a reboot (30000, field 1 = 0);
`scenarios/onekey-touch/factory.inc` does all of it.

**The serial number tells the board revision.** At start-up the
application compares characters 7 to 14 of the serial number (OTP block
12) with `"20220910"` (*from the image's code*: 0x080B2354-0x080B236C, the
string at 0x0819A890): from that date on its touch controller is on
**I2C1** (PB6/PB7), before it on **I2C2** (PB10/PB11) (the routine at
0x0811DFC8 picks the I2C instance on that flag, then writes `A8` to 0x1A,
as the bootloader does). The bootloader keeps the same flag (0x0802915A),
and on its normal start compares the date with `"20230201"` too (the
routine at 0x0804104C): a board made from that date on runs a **burn-in
test** before the application, cycling the wallpapers `res/wallpaper-1.jpg`
to `-3.jpg` through the JPEG codec ("device burn-in test done", recorded
in OTP block `FLASH_OTP_BLOCK_BURNIN_TEST`; "EXIT TEST?"). Without a codec
(*Touch: MDMA and JPEG*) it waits for ever on the first decode
(0x08044FDE). So a serial number is 7 characters and a date of
manufacture, YYYYMMDD; the board's is `WLTEMU-20221201-0001` (ours, not
OneKey's numbering [?]): the current hardware revision, from before the
burn-in test. With `WLTEMU0000000001` the application drove I2C2, where
nothing answers, and took no tap; with a 2024 date the bootloader stopped
in its burn-in test.

The earlier Touch bootloaders do the same with their own releases' images
up to the touch controller (2.5.1 with 4.9.1, 2.4.8 with 4.3.0, 2.3.6 with
4.1.0: colour bars, then the touch controller; checked 2026-12-06 on the
H743 board, before the CST3xx).

Also seen: UART4 (PA0 TX / PA1 RX, AF8, 115200 Bd, receive interrupt on;
nothing sent while it waits: a co-processor [?]), TIM1 channel 1 as a PWM
(the backlight [?]), PC1 and PK0 driven high (function open).

### Touch: the eMMC

Both images run FatFs with **two logical drives on one physical drive**
and `VolToPart` = `{0, 1}, {0, 2}`: drive `0:` is the first MBR partition,
`1:` the second (read off both at run time: the bootloader's table at
0x200000EC, the application's at 0x200004C8; *from the image's code*,
the volume lookup at 0x08042AAC / 0x08089B8C reads the partition entry
the table names). The bootloader mounts `0:` only
(`emmc_fs_mount(true, false)`, its routine at 0x08046DAC); the
application's `fatfs.mount` mounts the default drive (`""`) and then
`"1:"` (0x08088FF8), and raises its own exception on `FR_NO_FILESYSTEM`
from either.

What is on them, *from the images' strings*: the bootloader carries the
messages of a formatting routine that is not linked into the published
2.5.2 (no reference to them): `f_fdisk(0, plist, work)`,
`f_mkfs("0:")`, `f_setlabel("0:Onekey Data")`, `f_mkdir("0:res")`, an
empty `0:res/.ONEKEY_RESOURCE` opened with `FA_CREATE_ALWAYS`,
`f_mkdir("0:boot")`, then `f_mkfs("1:")` and `f_setlabel("1:User
Data")`: the factory's layout. The application reads its fonts and
pictures from the first (`/res/lv_font_scs_*.bin`, `A:/res/*.png`: LVGL's
drive `A` on FatFs's default drive) and the user's wallpapers and NFTs
from the second (`1:/res/wallpapers`, `1:/res/nfts`). The bootloader's
USB service writes files where the host says (`EmmcFileWrite`,
`EmmcDirMake`, `EmmcFixPermission`: `f_chmod` clearing read-only,
hidden, system and archive on a tree), which is how OneKey's app installs
a resource update.

**The resource package.** OneKey's update service names one per Touch
release in its `config.json` (`touch.firmware-v8[].fullResource`:
`https://web.onekey-asset.com/hardware/touch/resource/res-4.12.0.zip`,
59.9 MB, 339 files, 183 MB inflated; not on GitHub). A flat zip:
`.ONEKEY_RESOURCE` (39 bytes: "very important! don't delete this
file!"), the `lv_font_*.bin` fonts (the CJK ones 13-93 MB each),
`PlusJakartaSans-Bold-72.bin`, the PNG icons and the wallpapers (PNG and
JPEG). wltemu fetches it at run time (`resources auto` in a scenario,
`WLTEMU_RESOURCES=<zip>` for `wltemu run`; SHA-256 pinned for 4.12.0,
`firmware::sources::onekey_touch_resources`), caches it with the images
and never commits it.

**What the board builds** (`src/wallet/onekey/emmc.rs`), a **stand-in
for the factory's programming**: an 8 GiB [?] user area, an MBR with two
FAT32 partitions (type `0x0C`), "ONEKEY DATA" from sector 2048, 1 GiB
[?], and "USER DATA" over the rest (FatFs's `f_setlabel` stores labels in
upper case); on the first, `boot/` and `res/` holding the package's
files. The real `plist` (the split), the part's capacity and the file
attributes the factory leaves are not in the published code. Without a
package the volumes are made all the same, with an empty
`.ONEKEY_RESOURCE`: the application then mounts them and has no fonts.

It is a sparse medium (4 KiB pages; what is not written reads as zero):
the factory image is a base built once per board, what the firmware
writes goes to an overlay. rsemu's eMMC (`mmc.emmc`) takes it as a drive
medium with the `Reference` snapshot policy, so a machine snapshot does
not copy 8 GiB; the board's save state carries the overlay
(`onekey/4`), and its identity names the package (a state saved with one
package does not load over another).

### Touch: MDMA and JPEG

Building its LVGL image decoders, the application initialises the
**hardware JPEG codec** and **MDMA** channels 7 and 6 for its input and
output FIFOs (*from the image's code*: the routine at 0x080A8964 enables
`JPGDECEN` and `MDMAEN` in `RCC_AHB3ENR`, IRQs 121 and 122, and runs the
HAL's MDMA init on 0x52000200 and 0x520001C0, requests 17 and 19; then
the codec's own init at 0x52003000). rsemu's `stm32h747` has neither (an
access is a BusFault): the first write, to `MDMA_C7CR` (0x5200020C), ended
in its HardFault handler's "System problem detected. Internal error
(HF)" screen. Until rsemu 0.0.30 the board mapped both register blocks as
plain RAM, a stop-gap that let the init through and decoded nothing
([rsemu#216](https://github.com/rsemu/rsemu/issues/216)). rsemu 0.0.30
models both (`st.mdma`, `st.jpeg`: baseline decoding, the codec's FIFO
requests served by the MDMA), and the stop-gap is gone from both H7
boards. The Touch's home screen shows its wallpaper (4.12.0). That was
first taken as a JPEG decoded through the two parts. It cannot be, on
0.0.30 or 0.0.31: `st.jpeg` drove its MDMA triggers only on two control
bits the H7 does not have
([rsemu#234](https://github.com/rsemu/rsemu/issues/234), fixed in 0.0.32,
*Pro application 4.21.0*), so no decode through the MDMA finished. Its package holds
`wallpaper-1` as both a PNG and a JPEG of the same picture, and the
application names both (`A:/res/wallpaper-1.png`, `.jpg`). **What is
drawn is the PNG**, settled on rsemu 0.0.32 (2026-12-10), where the codec
works (the Pro's wallpapers decode through it, *Pro application 4.21.0*):
in 4.2.0's `touch-restored` state, with the wallpaper on the screen, the
codec has never parsed a header since power-on (`JPEG_CONFR3` still 0,
`CONFR1` 0x100, `CR` only `JCEN`, `SR` idle), nothing starts it in 3 s
of the home screen, and the DMA2D only blends (`FGPFCCR` never YCbCr).
The screen is the picture under a dimming layer (each channel about 0.92
times the file's, less 3 to 7): fitted so, it is 2.9 / 1.3 / 2.7 levels
of 255 from `wallpaper-1.png` and 3.0 / 1.6 / 2.9 from the JPEG (a
smooth picture, so the two files are close; the PNG is closer in every
channel). So the Touch draws its wallpaper through LVGL's PNG decoder,
in software, as it did when no codec decode could finish.

### Touch: onboarding

(4.12.0, rsemu 0.0.29, 2026-12-08; `scenarios/onekey-touch/`.) The
application's set-up, driven by taps on its CST3xx, every page drawn with
its own fonts and icons off the eMMC:

1. **Language** (English, 简体中文, 繁體中文, 日本語, 한국어, ...);
2. **Quick Start**: *Create New Wallet* / *Import Wallet*;
3. creating: "Create New Wallet" (Cancel / Continue), **Ready to Create**
   (12 / 18 / 24 Words), **Enable PIN Protection** (two acknowledgements),
   **Enter New PIN** and **Enter PIN Again** on a PIN pad in order (1 2 3
   on top; not scrambled), a spinner while it generates, **Wallet is
   Ready**, **Ready to Back Up** (three acknowledgements), **Recovery
   Phrase** (the 12 words in two numbered columns, monospaced), **Almost
   Done!**, then a quiz of 12 pages, **Word #1** to **#12**, each with three
   of the phrase's words to choose from, **Verified**, **Back Up with
   KeyTag** (Backup / Not Now), **Skip Backup**, **Wallet is Ready**, two
   pages of introduction (Download, with a QR code; Connect Wallet), and
   the home screen ("OneKey Touch", a wallpaper: a PNG, so no JPEG decoding
   on the way);
4. importing: "Import Wallet" (Cancel / Continue), the PIN pages first,
   **Ready to Import** (12 / 18 / 24 Words), **Enter Recovery Phrase**, then
   **Enter Word #N** on a QWERTY keyboard that greys out the letters that
   cannot come next and offers the matching word.

Over USB the application enumerates as `1209:53c1` and speaks the Trezor
wire protocol: `Initialize`, `GetAddress` and `GetPublicKey` answered (the
scenarios check the addresses with wltemu's own BIP-32).

A tap that lands while a page is still being drawn in is not taken (the
*Skip* of "Skip Backup" needed a second one); the scenarios wait for the
screen to settle first.

Results (2026-12-08, rsemu 0.0.29, `wltemu script` with a prefix cache):
`onboarding.wlt` passes (76 s of virtual time; the words generated with
the default machine seed read back as a valid mnemonic, and the device's
BIP-84 and BIP-44 addresses are that mnemonic's), `restore.wlt` passes
(86 s; "abandon x11 about" gives `bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu`,
`1LqBGSKuX5yYUonjxT5qGfpUsXKYYWeabA` and the vector's BIP-84 account key),
`first-screen.wlt` passes. The factory flow up to `checkpoint
touch-language` is 33.6 s of virtual time and about three minutes of host
time; from the cached state (8.7 MiB) onboarding takes 3.5 minutes,
restore 4. Not tried yet: the settings (signing, the passphrase and the
other releases: below).

### Touch: signing and the passphrase

(4.12.0, rsemu 0.0.29, 2026-12-08; `scenarios/onekey-touch/`.) The
vector's import (`recover-abandon.inc`) ends with `checkpoint
touch-restored` (52 s of virtual time after the first screen; the state
is 13 MiB), from which each of these takes 15-35 s of host time.

- **A transaction** (`sign-btc.wlt`, `trezor sign-tx`: one P2WPKH input
  of 100000 sat, 90000 to another address, 9000 of change, a 1000 sat
  fee). The device asks for the input and the first output, then shows
  **View Transaction**: "SEND 0.0009 BTC TO" and the address, Reject /
  Continue. Continued, it streams the previous transaction and shows
  **Sign Bitcoin Transaction**: *Amount* 0.0009 BTC, *Fee* 0.00001 BTC,
  *Total Amount* 0.00091 BTC, Reject / Continue. Continued, it asks for
  the rest of the transaction, serialising it as it goes, and shows
  **Confirm Transaction** ("Do you want to sign this Bitcoin
  transaction?") over a **Slide to Sign** slider; a swipe along it (a
  touch drawn from its left end to its right, 600 ms) signs, and
  `TXFINISHED` carries the signature. The change output is not shown.
  The signed transaction verifies against the spent output under Bitcoin
  Core's script rules (outscript: BIP-143 sighash, ECDSA).
- **A message** (`sign-message.wlt`): **Sign Bitcoin Message**, *Address*
  and *Message* on one page, Cancel / Sign; the signature recovers to the
  address.
- **The passphrase** (`passphrase.wlt`): `ApplySettings use_passphrase`
  puts up **Enable Passphrase** ("Do you want to enable passphrase
  encryption?", Cancel / Confirm). Asked for an address, the device sends
  `PassphraseRequest` and shows "Processing..." over its home screen
  until the host answers; `PassphraseAck on_device=true` (what a wallet
  app sends when the user picks the device) brings up **Enter
  Passphrase**: a QWERTY keyboard whose *ABC* key switches to capitals
  until *abc* switches back, *123* to digits, a field counting "6/50"; a
  text cursor blinks in it, so the page never settles. `TREZOR` typed and
  the tick: **Use This Passphrase?** shows it back ("Remember your
  passphrase: Irrecoverable if lost."), Confirm; the address is the one
  BIP-39's seed for `TREZOR` derives
  (`bc1qv5rmq0kt9yz3pm36wvzct7p3x6mtgehjul0feu` at m/84'/0'/0'/0/0).
  `Features` reports `passphrase_always_on_device: false` and the
  `PassphraseEntry` capability.

The wire messages are the Trezor protocol's (the device reports itself as
vendor "trezor.io", version 2.99.99, model "T", plus OneKey's own fields
from 500 up: the serial number, the bootloader's and the application's
versions).

### Touch: across releases

(rsemu 0.0.29, 2026-12-09.) Every published Touch application, 3.4.0 to
4.12.0, on the stock bootloader 2.5.2 (`bootloader auto`: the last
published, which OneKey's update service pairs with the current
releases), each with the resource package OneKey's update service pairs
with it (docs/firmware.md, *Touch bootloader and resources*; 4.1.0-4.3.0
and 4.5.x, which it names none for, with the one before them [?]). The
releases before 4.11.0 carry no GitHub digest, so they run
**unverified** (their first-seen SHA-256 pinned). `wltemu matrix --versions
all` in two passes (`first-screen`, `restore`, `onboarding`; then
`sign-btc`, `sign-message`, `passphrase`, resuming from `touch-restored`),
3 jobs, one build and one glyph font throughout: **84 of 84** pass on the
fourteen releases from 4.0.0 on; 3.4.0 stops at its first screen.

| release | resources | first-screen | onboarding | restore | sign-btc | sign-message | passphrase |
|---|---|---|---|---|---|---|---|
| 4.12.0 | res-4.12.0 | pass | pass | pass | pass | pass | pass |
| 4.11.0 | res-4.11.0 | pass | pass | pass | pass | pass | pass |
| 4.10.0 | res-4.10.0 | pass | pass | pass | pass | pass | pass |
| 4.9.1 | res-4.9.1 | pass | pass | pass | pass | pass | pass |
| 4.9.0 | res-4.9.0 | pass | pass | pass | pass | pass | pass |
| 4.7.0 | res-4.7.0 | pass | pass | pass | pass | pass | pass |
| 4.6.0 | res-4.6.0 | pass | pass | pass | pass | pass | pass |
| 4.5.1 | res-4.4.0 [?] | pass | pass | pass | pass | pass | pass |
| 4.5.0 | res-4.4.0 [?] | pass | pass | pass | pass | pass | pass |
| 4.4.0 | res-4.4.0 | pass | pass | pass | pass | pass | pass |
| 4.3.0 | res-v1.1.0 [?] | pass | pass | pass | pass | pass | pass |
| 4.2.0 | res-v1.1.0 [?] | pass | pass | pass | pass | pass | pass |
| 4.1.0 | res-v1.1.0 [?] | pass | pass | pass | pass | pass | pass |
| 4.0.0 | res-v1.1.0 | pass | pass | pass | pass | pass | pass |
| 3.4.0 | res-v1.0.0-without-font | fail | fail | fail | — | — | — |

**Re-run on rsemu 0.0.30** (2026-12-10, no stop-gap: MDMA and the JPEG
codec are rsemu's, so the wallpapers decode), the same two passes, `--jobs
3`, a loaded machine: **84 of 84** again on 4.0.0 - 4.12.0 (the first pass
42 of 42 in 78 minutes; the second 37 of 42 in 16 minutes, then 4.2.0 -
4.5.1's sign-btc, whose address wraps a character earlier, 5 of 5 once
the font knew the `s` that wrap leaves alone on the second line); 3.4.0
stops at its first screen as before. The glyph font was learned again
(the old one was lost), from the emulator's renders.

**Re-run on rsemu 0.0.31** (2026-12-10, the same two passes, `--jobs 3`,
a loaded machine): **84 of 84** on 4.0.0 - 4.12.0 (the first pass 42 of
42 in 72 minutes, the second 42 of 42 in 9.4 minutes); 3.4.0 stops at its
first screen as before.

**Re-run on rsemu 0.0.32** (2026-12-10, the six scenarios in one matrix,
`--versions all --jobs 3`, 107 minutes on a loaded shared host): **84 of
84** on 4.0.0 - 4.12.0; 3.4.0 stops at its first screen as before. The
JPEG codec works on this release (rsemu#234, #235), and nothing changed
for the Touch: its wallpapers are PNGs (*Touch: MDMA and JPEG*).

Host time per run (the prefix states cached as the matrix goes): the
factory flow and first screen 2.6 minutes, onboarding 3.1 and restore 3.7
from `touch-language`, sign-btc 30 s, sign-message 16-19 s, passphrase
35-39 s from `touch-restored`. The first pass took 48 minutes, the
second 7.

What differs between releases, as the scenarios see it:

- **Before 4.6.0** the review pages put each field in a grey box with a
  colon ("Amount:", "Fee:", "Total Amount:", "Address:", "Message:"),
  the address on "View Transaction" is set in from the edge (and on
  4.2.0-4.5.1 wrapped a character earlier), and that page's right-hand
  button reads
  **View** (Continue from 4.6.0). The flow is the same; the scenarios
  read the values (amounts, the address, the message), which both
  layouts carry, on the whole screen.
- **3.4.0** is a release of the first UI: its language list ("English",
  "简体中文", "Français", "Deutsch", "Italiano", ...) comes up after
  the factory flow, but its title and its green button draw only
  missing-glyph boxes. The package OneKey pairs with it is the only one
  without fonts (`res-v1.0.0-without-font.zip`: wallpapers and icons,
  no `lv_font_*.bin`): an update for devices whose factory image already
  had them [?]. Given 4.0.0's package instead (`resources` naming the
  file), 3.4.0 draws its page whole: an icon, **Select Language**, the
  list, a green **Continue**.

  What 3.4.0 expects (2026-12-10, from the file paths the image holds as
  strings, compared with the packages' member lists): its CJK-capable
  LVGL fonts on the first volume, `/res/lv_font_scs_bold_26.bin`,
  `_bold_38`, `_bold_72` and `_reg_26` (the title, the buttons, the
  language names). `res-v1.0.0-without-font.zip` (209 PNGs and the other
  pictures, no `.bin`) has none of them; `res-v1.1.0.zip`, 4.0.0's, has
  all four (and the `_30` sizes 4.0.0 added), which is why 3.4.0 draws
  whole on it. The image also names `A:/res/PlusJakartaSans-*.bin`,
  `JetBrainsMono-*.bin` and `LANG-MIX*.bin`, which no published package
  holds and which 4.0.0 names too while drawing whole without them:
  not what stops it [?]. So 3.4.0 was paired with a package that leaves
  the fonts already on the device alone: an update for devices whose
  factory image had the four `lv_font_scs` files. No package with them
  under 3.4.0's name is published (`res-v1.0.0.zip` and the like answer
  404 on OneKey's asset host); `resources auto` keeps the package OneKey
  pairs with it, and 3.4.0 stays out of the matrix: running it on 4.0.0's
  fonts would be our pairing, not OneKey's, and the scenarios, written
  for 4.x's set-up, do not drive its first UI.


**Touch application, direct-booted** (no bootloader): it waits in `WFI` with
only the QUADSPI interrupt enabled after setting QUADSPI to memory-mapped
mode, before copying its tail; cause open (it may expect its bootloader's
hand-off).

## Board wiring (observed)

From the GPIO mode/AF registers the bootloaders program, and the buses they
drive. Classic and Classic 1S bootloaders program the same pins:

| function | pins | evidence |
|---|---|---|
| OLED 128x64 | SPI1: SCK PA5, MOSI PA7 (AF5); D/C PB0; RESET PB1; CS PA4 on the Classic (output), none configured on the 1S, so its CS is tied to ground [?] | ~1 KiB per frame over SPI1; the Classic's picture is right through rsemu's SSD1306. Left unwired, the 1S panel's CS reads deselected since rsemu 0.0.28 and it takes nothing |
| secure element | 7-bit address **0x10**: Classic 1S I2C1 on PB6/PB7 (AF4), Classic I2C1 on PB8/PB9 (AF4, the application only) | the 1S bootloader's first transfer after the display; the Classic application's first I2C transfer |
| second I2C | I2C2 PB10/PB11 (AF4) | initialised by both bootloaders, not addressed during boot |
| BLE co-processor | USART2 PA2/PA3 (AF7) | the Classic bootloader sends `5A A5 00 04 cc 01 01 ss` frames (cc = 04, 06, 05; ss = a checksum) and gets no answer |
| USB | OTG FS PA11/PA12 (AF10) | enumeration set-up |
| outputs | PA0, PB13, PC4, PC9 | function unknown |
| buttons | PC2, PC3, PC5 (internal pull-ups), switches to ground | below |
| pull-down input | PC11 | function unknown |

**Buttons.** All four, on the Classic application:

| button | pin | evidence |
|---|---|---|
| `ok` | PC2, internal pull-up | each press moves on a screen; from the image's code: bit 2 of `GPIOC_IDR`, reported as `O` |
| `up` | PC3, internal pull-up | from the image's code: bit 3 of `GPIOC_IDR`, reported as `U`; steps a PIN digit or a letter back |
| `down` | PC5, internal pull-up | from the image's code: bit 5 of `GPIOC_IDR`, reported as `D`; moves a menu's selection down (the "Create New Wallet / Import Wallet" menu, the word quiz), steps the PIN digit and the letter forward |
| `back` | PA1, no internal pull (an external pull-up [?]) | goes back a screen; from the image's code: bit 1 of `GPIOA_IDR`, reported as `C`. The screens call it the power key ("Press ⏻ key to go back"), and it is the only one with an EXTI line (EXTI1, both edges) |

The application's key routine reads exactly those four bits (one function
ORs `GPIOC_IDR & 0x2C` with `GPIOA_IDR & 0x02`), every 5 ms while it waits
for a key; a key counts once it has been seen held at least four times and
then released. A second routine, on a 200 ms timer, marks `up` or `down`
held for more than two of its ticks as a long press, and the release that
follows is then not reported. Earlier attempts found neither key because of
that: rsemu 0.0.27's SysTick ran the firmware's millisecond 8x fast
(rsemu#163, fixed in 0.0.28), so the timer swallowed every press.

PC2, PC3 and PC5 are the only inputs the firmware gives an internal pull-up.
Before rsemu 0.0.28 an unwired pin ignored its pull-up (rsemu#159), so they
read low: on the Classic, its bootloader then never left its own screen (the
"stays in its bootloader" of earlier notes). Held one at a time at power-on, only PC5
keeps the bootloader there. The boards wire each pin's `p{n}` into the
keypad net with `pull = "none"`, so the pad's own pull-up holds it high and
a press pulls it low. The application reads GPIOC at about 600 Hz and GPIOA at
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
| `00 F5 00 05 00` | 1S application | 64 bytes: the SE's ECDH public key (secp256k1, X ‖ Y), minted from the board's seed | `6D 00`: "FATAL ERROR, Expr: se_get_ecdh_pubke…". 65 bytes (with the `04` prefix) are refused ("i2c recv error"). The application pins it in its OTP blocks 12 and 13 on first boot and opens its session with it (*Classic 1S: the SE protocol*) |
| `00 F5 00 06 00` | 1S application, next | `90 00` (the key locked) | any answer with data (1, 16, 32, 33, 64 bytes tried) is refused as too long |
| `00 F8 00 00 00` | 1S application | `55` once a mnemonic is stored, else `00` [?] | *from the image's code* (0x0803AF04): only `55` counts, and the answer is cached |
| `00 84 00 00 02 00 10`, `00 FA 01 00 60`, `A4 84 …`, `84 …` | 1S application | the session and its envelope | *Classic 1S: the SE protocol*, below |

The SE's challenge generator is splitmix64 seeded per device (`seed`,
minted by the emulator), so a run replays bit for bit.

**Not modelled**: the SE's processing time (it answers at once), what it does
while busy (a real part presumably NACKs), whatever secure channel the
Classic's `E1`/`FA` exchange sets up, and every command not in the table.

`OneKey::se_log` returns the traffic; `Thd89::script_answer` lets a bring-up
tool answer the next command by hand, which is how the table was learned;
`Thd89::take_trace` gives the 1S's application commands in the clear, as
the model saw them inside the envelope.

## BLE co-processor

Both F4 boards send frames to a second chip over USART2 (PA2/PA3, AF7,
115200 Bd: `BRR` = 0x104 at 30 MHz). Its firmware is not run, so
`onekey.ble` (src/wallet/onekey/ble.rs) is a protocol-level model on an
rsemu UART link (`link = "ble"`), in the board in place of the host port.

**Framing** (observed): `5A A5 LEN_HI LEN_LO CMD SUBLEN DATA… XOR`, `LEN`
counting from `CMD` to `XOR`, `XOR` the exclusive-or of every byte before it
(sync included). The Classic bootloader and application send `04 01 01`,
`06 01 01` and `05 01 01` in turn, for ever, and go on without an answer.
The 1S application sends `06 01 01` six times, 500 ms apart, and then stops
on "FATAL ERROR, Expr: ble_get_version…": it needs an answer.

**The answer** (from the image's code: the 1S application's frame parser):
a frame of the same shape, `LEN` + 4 bytes long (at most 127), checked by
its `XOR`; byte 4 is the command (1 to 15), byte 5 the length of the data
that follows. Command 6 with up to 14 bytes of data is the version string,
copied and flagged as received, which is what `ble_get_version` waits for.
The model answers `06 01 01` with `06 05 "1.5.3"` [?] (the image holds
"1.5.1" and "1.5.3" beside "Please update BLE"; the co-processor's real
version is not known). The other commands the parser takes are not
modelled.

The 1S application receives USART2 by DMA (DMA1 stream 5, channel 4,
circular into a 256-byte ring, byte-wide). On rsemu 0.0.28 one character
of each answer was lost to an overrun (the stream served the USART once a
scheduler round: **rsemu#189**); since 0.0.29 the answer arrives whole and
the application takes the version.

**The co-processor check** (1S application 3.21.0, *from the image's
code*: the routine at 0x0801D080, the senders at 0x0808BA54-0x0808BC00 and
the frame parser at 0x0808BD54). After the version (which must be at
least "1.5.1", else "Please update BLE"):

| request | answer | what the application does |
|---|---|---|
| `0B 00` | `0B 40` + 64 bytes | the co-processor's public key (X ‖ Y); on first boot (flash OTP blocks 14 and 15 blank) it writes it there and locks them |
| `0B 01` | `0B 01` + a status byte, `00` for done | the key's lock (`ble_lock_pubkey`); retried, then fatal, on anything else |
| `0C` + 16 random bytes | `0C 40` + r ‖ s | `ble_sign_msg`: it verifies the signature with secp256k1 ECDSA over the SHA-256 of the 16 bytes against the key in OTP (the curve is the image's secp256k1 table, the digest its SHA-256), every boot |
| `0F 01 01` (version 1.5.3 on) | `0F 02` + u16 LE | `ble_get_hw_version`: only 984, 2072 or 3300 are taken; 984 selects other assets in a few places |

Answers to command 11 (`0B`) and 12 (`0C`) share a handler: a one-byte
body is a status, a 64-byte one the data. `onekey.ble` answers all four:
its key is a secp256k1 key **minted by the emulator** from the board's
`seed` (`Ble::public_key`; the real co-processor's key is per device and
pinned at the factory [?]), its hardware version 3300 [?]. The parser
also takes commands 1-5, 7, 13 and 14 (power, battery and the like,
unmodelled; none is asked for before the SE session).

## rsemu issues

In rsemu 0.0.25, and the boards' stand-ins for them removed: #104 (`st.i2c`
generates a STOP requested while `ADDR` is pending), #105 (`stm32f427`
SPI1-6, I2C2/3, GPIOF-K, USARTs), #101 (`stm32f427` OTG FS/HS, OTP), #94
(F2/F4 option bytes at 0x1FFFC000, the factory values), #102 (DMA2D, on
`stm32h743` too), #106 (`stm32h743` LTDC and FMC SDRAM) and #96 (the `gnd`
rail). The H7 boards set the MCU file's `lcd-height` to 800 for the
catalog's 480 x 800 panel.

In rsemu 0.0.28, and the boards' stop-gaps for them removed: **#153** (the
F4 clock tree follows RCC and an APB read costs its transfer: the 1S's I2C1
clock edit went), **#163** (SysTick's STM32 reference divider: the reload
scaling went, the save section became `onekey/3`), **#159** (an unwired
input reads its pull: the button wiring stays, as the honest wiring of a
switch to ground), **#168** (the F4 USART takes byte accesses), **#174**
(`stm32h747`/`stm32h757` with the DSI host: the Touch and Pro boards moved
to it), **#180** (the ATECC's single wire on a GPIO) and **#181**
(`hynitron.cst3xx`). What 0.0.28 changed that the boards had to follow: the
1S's crystal (the clock tree now follows RCC, *Identifying the MCUs*) and
its panel's chip select (an unwired CS reads deselected).

In rsemu 0.0.29 (2026-12-08), all filed from this bring-up; the boards
needed no stop-gap for them, so nothing was removed, and every one works
for us: **#189** (an F4 USART's RX DMA served on demand: the 1S's
co-processor answer arrives whole), **#195** (`Lock` of a single slot
ignores the Summary CRC: the Touch bootloader provisions its ATECC),
**#199** (the H7 OTG_HS attaches on its ULPI PHY: the Touch's Factory
Mode on USB) and **#201** (GPIO edges reach a lazy ATECC where the core
wrote them: the Touch application talks to its ATECC).

In rsemu 0.0.30 (2026-12-10), and the boards' stop-gaps for them removed:
**[#216](https://github.com/rsemu/rsemu/issues/216)** (`st.mdma` and
`st.jpeg` on the H7s: the Touch's and Pro's RAM stand-ins for both went,
and the Pro's JPEGs, left off its eMMC until then, are back, *Touch: MDMA
and JPEG*; its wallpaper still does not draw, see below),
**[#222](https://github.com/rsemu/rsemu/issues/222)** (the H7 USARTs' DMA
requests wired to DMAMUX1 and their kernel clocks, `usart234578clk` for
UART4: the Pro board's own `uart4.dma-*` wires went) and
**[#223](https://github.com/rsemu/rsemu/issues/223)** (`OTG_HS_GPVNDCTL`
and the ULPI PHY behind it in `usb.dwc2`, `usb1-ulpi` fitted by default:
wltemu's `wltemu.ulpi-vndctl` class went, *Pro: USB*). No OneKey board
carries a stop-gap any more; what stops anything (the 1S's SE session,
the Pro's SEs) is wltemu's own modelling.

In rsemu 0.0.32 (2026-12-10), filed from the Pro's wallpaper (*Pro
application 4.21.0*), never a stop-gap in the boards:
**[#234](https://github.com/rsemu/rsemu/issues/234)** (`st.jpeg` gated
its MDMA triggers on `CR.IDMAEN`/`ODMAEN`, the F7's bits, which are
reserved on the H7: no codec decode through the MDMA finished on either H7
board) and **[#235](https://github.com/rsemu/rsemu/issues/235)**
(`st.dma2d` had no YCbCr foreground input, which the application uses to
turn the decoded MCUs into RGB565). The Pro's wallpapers draw since.

The H7 boards fit a 32 MiB SDRAM on SDNE1 [?] (the frame buffers are at
0xD000xxxx and the image's tail is linked up to 0xD1FFFFFF), initialised by
the boardloader stand-in.

## Image format

- Classic / Classic 1S / Mini: `TRZF`, 1024-byte header, code length at +12,
  model tag at +24 (`T1B1` on the Classic, the Trezor One's; `C2B2` on the 1S).
  The Mini uses `MINI` as its magic. The 1S header's word at +4 is the
  application's reset vector.
- Touch: `OKTV` vendor header (length at +4, 0x600) then `OKTF`. Pro: `OKTV`
  then `TC2F`. Bootloaders: `TC2B` (Pro) / `OKTB` (Touch), 0x400 bytes. The
  first 0x180000 bytes of a Touch/Pro application go to the MCU's flash at
  0x08060000, the rest to the QUADSPI NOR at offset 0, linked at 0xD1C00000
  in SDRAM (*Touch and Pro: what runs*).
- Header version reads `2.99.99` in every application seen; the release version
  is in the asset name.
- Assets carry a GitHub `digest` from mid-2025 on; older ones (classic-boot
  2.0.0, bootloader 2.5.2, mini, the Touch's applications before 4.11.0)
  have none: `wltemu fw list` and the matrix offer them **unverified**
  (their first-seen SHA-256 pinned, as Trezor's), and the web UI does not
  list an asset it cannot check.
  Tags with a slash (`classic/v3.12.0`) are served by the
  `gh-release.tibane.net` mirror both raw and URL-encoded (checked
  2026-12-05).

## Classic 1S: the SE protocol

The 1S keeps its wallet in its SE, behind an encrypted session: the MCU
makes a new mnemonic from the SE's random bytes and shows it, then stores
it there; the PIN is checked there; the BIP-39 seed (with any passphrase),
BIP-32 derivation and every signature are computed there, and only public
nodes come back. OneKey's applet is published only encrypted
(`thd89_app_PROD_*_1.3.2_*.enc.signed.bin` beside each 1S release), so it
cannot run: `onekey.thd89` answers it at protocol level
(src/wallet/onekey/se1s.rs, se1s_app.rs, se1s_keys.rs), a declared
stand-in. Everything below was learned *from the image's code* (the 1S
application 3.21.0, routines named by address) and checked by the
application itself: it verifies every MAC and the session's confirmation,
so an answer it takes is one it computes the same way.

**Factory provisioning, stood in.** On first boot (OTP blocks 12 and 13
blank) the application reads the SE's ECDH public key (`00 F5 00 05 00`,
X ‖ Y, secp256k1), locks it in the SE (`00 F5 00 06 00`) and writes and
locks it in its flash OTP blocks 12 and 13; from then on that key is the
SE's identity. The model's key is **minted** from the board's `seed`
(SHA-256 of a label and the seed), never a real device's.

**Session** (`se_sync_session_key`, 0x0803A5AC; keys 0x0803D544,
confirmation 0x0803D5E0):

1. `00 84 00 00 02 00 10`: a 16-byte challenge `cs` from the SE.
2. The MCU draws a 16-byte challenge `ch` and an ephemeral secp256k1 key
   (the curve is the image's secp256k1 table, 0x08170CA0), and takes the
   ECDH point `S` (X ‖ Y) with the SE's key from OTP.
3. `ENC` = SHA-256(`S` ‖ `cs` ‖ `ch` ‖ "THD89 SESSION ENC")[0..16],
   `MAC` likewise with "THD89 SESSION MAC" [0..16], `CONFIRM` with "THD89
   SESSION CONFIRM" (32 bytes).
4. `00 FA 01 00 60` + `ch` ‖ AES-128-ECB(`ENC`, `cs`) ‖ the ephemeral
   public key (X ‖ Y): 96 bytes. The SE answers 32 bytes, which must equal
   HMAC-SHA256(`CONFIRM`, "THD89 SESSION RESPONSE V2" ‖ `00 FA 01 00 60` ‖
   `cs` ‖ the 96 bytes), else "se_sync_session_key()" is fatal.

**Envelope** (0x08039F10): every application command takes two
exchanges. `A4 84 00 00 02 00 10` asks a fresh nonce `n`, answered as
AES-128-ECB(`ENC`, pad(`n`)) (32 bytes) and a MAC. The command follows as
`84 INS P1 P2 Lc` (`84 INS P1 P2 00 Lc Lc` past 255), AES-128-CBC(`ENC`,
iv `n`, pad(data)), then a 4-byte MAC: the first four bytes of an AES-CBC-MAC
under `MAC` over `n` ‖ header ‖ ciphertext, padded (0x0803D64C); `Lc`
counts the ciphertext only. An answer is AES-128-CBC(`ENC`, iv `n`,
pad(data)) (or nothing), a 4-byte MAC, and the status words; the MAC is
over "THD89-RSP-MAC-V1" ‖ `n` (zeros for the nonce's own answer) ‖ `CLA
INS P1 P2` ‖ the ciphertext's length (BE16) ‖ `80` (one block) ‖ the
ciphertext ‖ `SW1 SW2 80` (one block) (0x0803D724). `pad` is ISO/IEC 9797-1
method 2. A data length that is not a multiple of 16 plus 4 is refused
(0x0803D904); an empty answer with `6C xx` asks the MCU to poll `80 CA 00 08`
for a long operation's progress (the model always answers at once). `66 01`
and `6F 01` raise "Secure element authentication failed" / "SE
configuration error".

**Before 3.21.0** (every earlier 1S release, 3.7.1 to 3.20.0; *from the
image's code*, 3.20.0's session 0x0802E27C, envelope 0x0802DFDC, MAC
0x0802DE30): the same shape, simpler keys. The SE's key is read with
`00 F5 00 05 01 01` and locked with `00 F5 00 05 01 02` (3.21.0: `00 F5 00
05 00`, `00 F5 00 06 00`). The session opens with `00 FA 00 00 60` and the
same 96 bytes (`ch` ‖ AES-128-ECB(`K`, `cs`) ‖ the ephemeral key), where
`K` is the first 16 bytes of `S`'s X, the one key for encryption and
MACs; the SE answers 64 bytes, its ECDSA signature (`r` ‖ `s`, with its
static key) of SHA-256(`ch`), which the MCU checks with the key in its
OTP. Every MAC is the first four bytes of AES-CBC-MAC(`K`, pad(x)) over
`x` alone: the nonce's ciphertext; a command's header and ciphertext (no
nonce); an answer's ciphertext (no header, no status words). A command with
no data is `84 INS P1 P2 00` with no MAC; an answer with none is its
status words alone. The nonce exchange (`A4 84 ...`) and the encryption
(AES-128-CBC, iv `n`) are 3.21.0's. The model speaks whichever the MCU
opens with (`P1` of `00 FA`); whether the real applet takes both, or each
release comes with its own (each ships a `thd89_app_*.enc`), is not known
[?].

**Commands** (inside the envelope unless marked raw), what the
application sends them for, and what the model does. The names in quotes
are the Pro image's function names for what look like the same calls
(`se_hasPin`, ...), for orientation only [?].

| command | data → answer | the model |
|---|---|---|
| raw `00 F8 00 00 00` | → `55` once a seed is stored | from its mnemonic |
| `84 00 00` | count (BE16) → that many random bytes (0x0803A528) | a new wallet's entropy comes from here ("Create New Wallet" asks 32); the model's are splitmix64's, seeded per device |
| `E3 00 P2` | offset, length (BE16 each) → bytes | two 2 KiB storage areas (`P2` 0, 1), blank (zeros [?]); the application keeps its settings there (language at 0x20, flags, a UUID at 0x11 ...) |
| `E4 00 P2` | offset, length, bytes | written there |
| `E5 00 00` | → `55` if a PIN is set ("se_hasPin") | |
| `E5 00 01` | `len PIN` | sets the PIN |
| `E5 00 02` | `len old len new` ("se_changePin") | |
| `E5 00 03` | `len PIN mode` → which PIN (`1` the user's) ("se_verifyPin") | a wrong PIN answers `69 85` [?]; ten in a row wipe [?] |
| `E5 00 04` | → `55` if the PIN was verified | |
| `E5 00 05` | → attempts left ("se_getRetryTimes") [?] | |
| `E5 00 06` | lock ("se_clearSecsta") [?] | forgets the verification |
| `E2 00 00` | the mnemonic, words and spaces ("se_import_mnemonic") | stored |
| `E2 00 01` | a mnemonic → `55` if it is the stored one | |
| `E2 00 03`, `04` | set (one byte), read the seed's "needs backup" flag, `1` yes (3.7.1's 0x08034112, 0x0803413C: "Seed already backed up" otherwise) | kept; blank 0 [?]; 3.7.1 asks it at every `Features`, 3.9.0-3.12.0 hold the same wrapper |
| `E5 00 07` | → `55` if a wipe code is set (3.21.0's 0x0803B708, before "disable wipe code" / "set a new wipe code?") | no (setting one is not modelled) |
| `E5 00 0C` | → one byte about the hidden-wallet PINs ("Attach to PIN", "3 PINs max"; 0x0803D2CC: above 29 none, 27 or less the limit hit) | none: 30 [?] |
| `E6 00 07` | → `55` if the session open is a hidden wallet's [?] (0x0803BA7A, asked once the PIN is verified, before a session is opened) | no |
| `E6 00 00` | → a new 32-byte session id | |
| `E6 00 01` | id → id: open that session | |
| `E6 00 02`, `03` | end the session | |
| `E6 00 04` | → the session's state, bit 7 its seed computed [?] | |
| `E6 00 05` | passphrase → (BIP-39 seed computed, "Generate master seed...") | PBKDF2-HMAC-SHA512, 2048 rounds |
| `E7 00 00` | `len curve` ‖ path (u32 LE each) → parent fingerprint ‖ node | BIP-32 from the session's seed; the node is the MCU's `HDNode` less its curve pointer, its private key left zero [?] |
| `E8 00 01` | curve (1 secp256k1, 0 nist256p1), canonical (1 when the MCU wants one), 32-byte digest → recovery id ‖ r ‖ s | ECDSA (RFC 6979, low s) with the node derived last |

Everything else is answered `6D 00` (instruction not supported) inside the
envelope, MAC'd, so it shows up on the firmware's own error path; none is
asked during the scenarios on any release (the three 3.21.0 asks, `E5 00
07`, `E5 00 0C`, `E6 00 07`, and the older releases' `E2 00 04` were, and
are answered now). The SE's own state survives a power cycle
(storage, PIN and attempts, mnemonic); the session, the PIN's
verification, the sessions' seeds and the last node do not. Not
modelled: the SE's timing and its progress polling, the passphrase-PIN
("attach to PIN") and wipe-code results of `E5 00 03`, the Cardano seed
(`E6 00 06`), the other families the image holds wrappers for (`E2 00 01`
aside: `E7 xx 09` chunked, `E8 00 02`-`09`, `E9`-`EE`, `F9 00 xx`; ed25519,
SLIP-21, FIDO and the like), and the applet's own storage layout.

**Scenarios** (`scenarios/onekey-classic1s/`, README there): the
Classic's five, adapted to the 1S's screens: onboarding (the 12 words made
from the SE's random bytes, read off the OLED, the quiz, PIN 1234, then the
BIP-44 and BIP-84 addresses), restore (typed on the letter wheel; the
vector's addresses and BIP-84 xpub), passphrase (`TREZOR`, the seed
computed in the SE), sign-btc (a P2WPKH spend verified under Core's rules)
and sign-message (by public-key recovery), each checked by the `btc` steps
(outscript's BIP-39/32 and script interpreter; the model has its own
BIP-39/32, on the same purecrypto primitives).

**Across releases** (rsemu 0.0.29, 2026-12-09): `wltemu matrix --model
onekey-classic1s --versions all --jobs 3` runs every published 1S
application, the Bitcoin-only build (`-btc-`) beside the full one where
both are published: seventeen images of thirteen releases. The sixteen
that load (twelve releases) pass **80 of 80**; 3.14.0's five runs do not
start (below). 1042 s of wall time for the 85, the prefix cache filled
as it went.
3.7.1, 3.9.0 and 3.11.0 have no GitHub digest and run unverified (their
first-seen SHA-256 pinned); the others are verified.

**Re-run on rsemu 0.0.30** (2026-12-10, `--versions all --jobs 3`, the
same five scenarios): the listing now offers **twenty images** of sixteen
releases, 3.14.0 and 3.10.0-3.10.2 from their assets with the SE app
appended (below), and **100 of 100** pass, 2125 s of wall time on a loaded
machine. 3.10.x run unverified (no digest; byte-identical to OneKey's
update host's copies). **Re-run on rsemu 0.0.31** (2026-12-10, the same
command): **100 of 100** again, in 1598 s.

| release | build | onboarding | restore | passphrase | sign-btc | sign-message |
|---|---|---|---|---|---|---|
| 3.21.0, 3.20.0, 3.19.0, 3.17.0 | full, btc | pass | pass | pass | pass | pass |
| 3.18.0, 3.16.0, 3.15.0, 3.14.0, 3.12.1, 3.12.0 | full | pass | pass | pass | pass | pass |
| 3.11.0, 3.10.2, 3.10.1, 3.10.0, 3.9.0, 3.7.1 | full | pass | pass | pass | pass | pass |

The table above is rsemu 0.0.29's (2026-12-09).

| release | build | onboarding | restore | passphrase | sign-btc | sign-message |
|---|---|---|---|---|---|---|
| 3.21.0, 3.20.0, 3.19.0, 3.17.0 | full, btc | pass | pass | pass | pass | pass |
| 3.18.0, 3.16.0, 3.15.0, 3.12.1, 3.12.0 | full | pass | pass | pass | pass | pass |
| 3.11.0, 3.9.0, 3.7.1 | full | pass | pass | pass | pass | pass |
| 3.14.0 | full | — | — | — | — | — |

**3.14.0**'s bare `.signed.bin` (digest-verified, so the file GitHub
serves) is 1,491,287 bytes, one short of what its `TRZF` header
declares, and the byte is missing inside it, not at the end: a zero at
offset 0x3BA, in the header's padding, is gone, so everything after it,
the bootloader it carries included (at 549,823, not on a word boundary as
in every other release), sits one byte early. Confirmed 2026-12-10 against
the same release's other asset, the image with the SE's app appended
(`classic1s.3.14.0-Stable-01d2929_thd89_app_PROD_20250813_…signed.bin`,
digest-verified too): its first 1,491,288 bytes are the bare file with
that byte in place, and the rest is the release's SE app, byte for byte.
Every other release with both assets has bare + SE app = combined
exactly. So the listing offers the combined asset for 3.14.0
(`firmware::sources::mcu_assets`, the web page the same rule), and the
image parser takes a `TRZF` image followed by an SE app (`TF89`): the
header bounds what is loaded. The same rule reaches **3.10.0, 3.10.1
and 3.10.2**, published only with the SE app appended (their MCU images
byte-identical on OneKey's update host). On these, the board tests' real
image checks pass (`a_stock_classic1s_*`: the logo, the co-processor's
check, the SE session; 3.14.0 and 3.10.2, 2026-12-10).

What the releases before 3.21.0 change, as the model and the scenarios
see it: the SE session and envelope (*Before 3.21.0*, above); `E2 00 04`
asked at every `Features` (3.7.1); the wording "recovery phrase", "Your
backup is complete", "wallet is restored" with no full stop and "display
12 words" for "displaying" (3.7.1-3.11.0), "Use This Passphrase?" for
"Confirm Passphrase" (3.7.1), and, for a message, 3.7.1 and 3.9.0's last
question "Do you want to sign this Bitcoin transaction?" under a "Sign
Message" title. No SE command any scenario sends on any release is left
answered "not supported", and the Classic's glyph font, copied as the
1S's, reads every screen the scenarios read on every release: no glyph
had to be learned.

## OneKey Mini

A catalog entry, `onekey-mini`, status *planned*: no board, because one
cannot be composed honestly from what is known (2026-12-10, black-box
from `mini.3.10.0`, `mini.2.11.0` and `mini-boot.2.0.0`, all in
`OneKeyHQ/firmware`; the 3.x images byte-identical to OneKey's update
host's copies):

- **MCU**: `MINI` header magic, the Classic's 1 KiB `TRZF`-style header
  otherwise; code linked at 0x08010000 (the bootloader at 0x08000000),
  stack 0x2001FFF8 (128 KiB SRAM), a vector table of **16 + 81** entries:
  the STM32F2's (RM0033 Table 25), as the Classic's. A vendor comparison
  page says STM32F405RGT6, whose table has 82 IRQs (the FPU's at 81): not
  what the images carry, so F2-class [?].
- **Peripherals** (the 32-bit constants of 3.10.0, against RM0033's memory
  map): SPI1, SPI2, SPI3, USART1, TIM2/TIM3, GPIOA-C, OTG FS and HS, the
  CRYP/HASH block, the FSMC; **no I2C**. So the SE is not on I2C as the
  Classic's THD89 is, but on SPI or a USART [?]; its strings ask for an
  ECDH session and the SE's public key, as the 1S's do, but its protocol
  is not known.
- **Screen**: a 1.44-inch 128 x 128 IPS TFT per a review and a comparison
  page [?], on SPI [?]; the controller is not known.
- **No Bluetooth** (USB-C only, per the same pages).

What a board needs before it can run: the display controller and its
wiring, the SE's part, bus and protocol (an encrypted applet like the
1S's would need a protocol-level stand-in learned from the images), and
the buttons. Its 2.x images (2.3.0-2.11.0) would meet the same missing
older bootloader as the Classic's 2.x.

## SHA-256 of the releases without a GitHub digest

GitHub shows a digest only for assets uploaded from mid-2025 on, so the
older OneKey releases are listed **unverified** and pinned at their
first download. On 2026-12-10 each was compared with the copy OneKey's
own update hosts serve (`web.onekey-asset.com/hardware/<model>/firmware/
v<version>/`, `common.onekey-asset.com/hw/...`, the paths its
`config.json` uses): every one found there is **byte-identical** to the
GitHub asset. That is a second, independent vendor copy, not a signature
check (the images' own signatures are the bootloaders' to check, and
they do, on every run).

| model | releases, byte-identical on OneKey's host | no copy found there |
|---|---|---|
| Classic | 3.10.0, 3.9.0, 3.8.0, 3.7.1, 3.6.0, 3.4.0, 3.3.0, 3.2.0, 3.1.0, 3.0.0; 2.11.0, 2.10.0, 2.9.0, 2.8.0, 2.7.0, 2.6.0, 2.5.0, 2.4.0; `classic-boot.2.0.0` (also its pinned SHA-256) | 2.3.0 |
| Touch | 4.10.0, 4.9.1, 4.9.0, 4.7.0, 4.6.0, 4.5.1, 4.5.0, 4.4.0, 4.3.0, 4.2.0, 4.1.0, 4.0.0, 3.4.0; bootloaders 2.5.2 (also its pinned SHA-256) and 2.4.9 | bootloaders 2.5.1, 2.4.8, 2.3.6 |
| Classic 1S | 3.11.0 (bare and with the SE app), 3.10.2, 3.10.1, 3.10.0 (published only with the SE app), 3.9.0, 3.7.1 | — |
| Mini | 3.10.0, 3.9.0, 3.7.1, 3.6.0, 3.4.0, 3.3.0, 3.2.0, 3.1.0, 3.0.0, 2.11.0, 2.10.1, 2.10.0, 2.8.0, 2.7.0, 2.6.0, 2.5.0, 2.4.0; `mini-boot.2.0.0` | 2.3.0 |

wltemu still lists them unverified (the listing knows only GitHub's
digest); this table is the record that each first-seen SHA-256 is the
file OneKey itself serves.

## Open questions

- The power-sense pin, the pull-down input PC11, the outputs PA0/PB13/PC4/PC9.
- The SE: what the Classic's `80 E1` / `00 FA` / `00 F8` exchange is (a
  pairing or a secure channel: if the firmware later checks a MAC or
  signature made with what it sent, the model has to reproduce it); the
  SE's real version and state byte. The 1S applet: what a blank storage
  area holds (zeros here); the status word of a wrong PIN (`69 85` here)
  and the retry limit (ten here); what `E5 00 07`, `E5 00 0C` and
  `E6 00 07` ask (answered `6D 00`, which the application takes as no);
  the bytes 8..44 of the node `E7` returns, and whether the real SE gives
  the private key out (the model does not); the SE's busy and progress
  behaviour (`6C xx`, `80 CA 00 08`); its other command families
  (*Classic 1S: the SE protocol*).
- The BLE co-processor (USART2 frames `5A A5 …`): its version, key,
  signature and hardware version are answered; its real version, key
  provisioning and hardware version are not known; the Classic's
  `04`/`05` requests are never answered.
- The Touch and Pro boardloader: unpublished. What the stand-in does is what
  was seen to be needed; the clock tree it leaves, the SDRAM's geometry,
  the panel's timings, its DSI set-up and its controller are not known.
- The Pro: its SEs' real versions, boot versions, build ids and hashes
  (`00 F7`), its attestation key's curve and OneKey's certificate over it,
  what a blank fingerprint store reads (`FF` here), `EF 00 00` and the
  fingerprint, FIDO and SE-update commands; its co-processor's name, MAC,
  battery and charger answers (ours) and its real version (2.2.3 here, the
  lowest accepted; OneKey ships 2.3.x); what the factory's NFC, fingerprint
  and LED tests and the burn-in really record beyond what the application
  checks; the serial number's real form; its board-identity voltage (2000
  mV here, in the band the bootloader needs); whether it has a QUADSPI NOR;
  the eMMC's size and `plist`; which ULPI PHY it fits (a USB3300's IDs
  here); whether its SE wipes at the fifth wrong PIN, what `EB 00 01`
  (FIDO's SLIP-21 node) derives from; the co-processor's real name form
  ("Pro XXXX" here, unpadded).
- The Pro's wallpaper once rsemu#234 and #235 are fixed: whether the
  application draws the converted buffer as the device does (step 3 in
  *Pro application 4.21.0*), and how the Pro's icons are decoded (in
  software, from the traces [?]).
- The Touch's factory state: the serial number's prefix (7 characters
  before the date of manufacture) and what follows the date, OneKey's
  certificate in ATECC slot 8 (and whether the application checks it),
  its eMMC's capacity and partition split (`plist`) and the file
  attributes the factory leaves, which `lv_font_scs_*` fonts a factory
  put beside 3.4.0 (*Touch: across releases*) and whether
  4.1.0-4.3.0 and 4.5.x shipped their own, what OTP blocks 13 and 15 hold; what its
  factory touch test's pass records; the Touch's real core clock.
- The exact MCU part numbers (H747 vs H757); the H7 boards' displays and
  touch controllers (the Touch's: CST3xx-class at 0x1A [?]); the QUADSPI
  NOR's make and size; the Touch's secure element (ATECC608-class on a
  single wire, PD13 [?]); the 1S's crystal (25 MHz [?]). The FCC filings
  have internal photos that would show the markings: the Pro is FCC ID
  2BB8VP1 ("Crypto Hardware Wallet", Model P1, ONEKEY LIMITED; exhibit
  7719069, public since 2024-10-08), the Touch 2BB8VT1 (Model T1, granted
  2023-09-10; exhibit 6789744). Their schematics and block diagrams are
  confidential. Nobody has read the photos yet: fccid.io and fcc.report
  refuse automated fetches (2026-12-10), so a person has to open them.
- The Touch and Pro SDRAM's size (32 MiB fits what the images address).
- The 32 bytes the Touch bootloader writes at 0x081E01E0 on its first boot;
  what its colour bars wait for (a touch [?]).
- Why the direct-booted Touch application waits in `WFI` with only the
  QUADSPI interrupt enabled.
- What is on the Touch's UART4 (PA0/PA1), and PC1 / PK0.
- The OneKey Mini (*OneKey Mini*): its MCU part, screen, SE and its
  protocol, buttons; no board until they are known.
- The Classic's bootloaders before 2.0.0, which its 2.x releases check for
  (on 2.0.0 they show "Unknown bootloader detected"): not published
  anywhere OneKey publishes (*Classic: scenarios*, *The 2.x line*).
