# OneKey

OneKey publishes its firmware source, but **its licence is not yet
established**: the GitHub API reports "Other", and the Classic line derives
from Trezor's GPL-3.0 code. Until someone records the licence finding here,
treat the source as GPL: do not read it (CLAUDE.md). Everything below was
learned black-box: from the published images' headers and vector tables, a
scan of the 32-bit constants they hold (peripheral base addresses, compared
against the ST reference manuals' memory maps), what the firmware does when
it runs in the emulator (which registers and pins it programs, which buses
it drives, what it draws), and, for the Classic's keys, the 1S's
co-processor answer, the Touch bootloader's delay and the Pro bootloader's
board identity and tail, a disassembly of a few
routines of the published image's machine code (marked *from the image's
code* below; no source).

## Status

| model | status | what runs | where it stops |
|---|---|---|---|
| Classic | **scenarios run** (native: onboarding, restore, passphrase, signing) | the stock **bootloader 2.0.0** (from the `classic-boot` updater; `bootloader auto`) hands over to **application 3.12.0**, which talks to its SE (I2C1, PB8/PB9, 0x10) through the `onekey.thd89` model, takes its four keys (`ok` PC2, `up` PC3, `down` PC5, `back` PA1) and speaks the Trezor wire protocol on USB. A new wallet is generated, its words read off the OLED, the device's word quiz answered and a PIN set, all on the device; a phrase is typed in letter by letter; addresses, a passphrase wallet, a message and a transaction are signed over USB and checked independently (*Scenarios*, below) | — (the BLE co-processor is answered only for its version; the SE model's unknown commands, see *Secure element*) |
| Classic 1S | **bootloader and application run** | the stock **bootloader the 3.21.0 application carries**, then (SE state `55`) the 3.21.0 application, which draws its logo, walks the SE handshake (state, version, two `F5` reads), then asks the BLE co-processor for its version, which the model answers; the answer reaches the application's receive ring by DMA | a character of each answer is lost to an overrun (**rsemu#189**: the F4 USART's receive DMA is served once per scheduler round, so a burst from the link overruns), so the application asks six times, 1 s apart, and then draws "Power off..." |
| Pro | **bootloader reaches its UI** | the published **bootloader 2.8.4** on the *boardloader stand-in* (below), on rsemu's **`stm32h747`**, with 4.21.0's tail as `data/fw_p2.bin` on the FAT-formatted eMMC: it restarts the DSI host, configures its GT911, mounts the eMMC, asks its four SEs for their state and draws its **"Update Mode"** screen ("SE 1st 2nd 3rd 4th in boot, please install se firmware", "SafeOS 4.21.0") | its SEs are rsemu's `tmc.thd89` stand-ins, which answer only `GET DATA`, with "in boot" (`00`). Told `55` (wltemu's THD89 model), it goes on to `00 F5 00 05 01 01` and refuses a 64-byte answer ("se 0x10 receive buffer too small"): the Pro's SE protocol is not modelled, so neither the application nor a scenario runs: a secure channel to each of four SEs, whose application (seed, PIN, derivation and signing) runs in the SE (*Pro: the SE protocol*, below) |
| Touch | **bootloader reaches its UI** | the published **bootloader 2.5.2** (from `touch/v4.10.0`) on the *boardloader stand-in*, on rsemu's **`stm32h747`**, 4.12.0's tail in the QUADSPI NOR: it records 32 bytes at 0x081E01E0 (its first boot), draws its red / green / blue colour bars, takes a tap on its **CST3xx** touch controller (I2C1, 0x1A) and runs a **factory touch test** (a 6 x 10 checkerboard whose 30 red squares it waits to be tapped), then reads its **ATECC** on PD13 (bit-banged single wire) and starts provisioning it: writes and locks its configuration, generates slot 0's key | it stops on "FATAL ERROR: atca_lock_data_slot(SLOT_PRIMARY_PRIVATE_KEY) / lock slot0": its `Lock` of slot 0 (`17 02 0000`) is refused by rsemu's model with a CRC miscompare, where the part ignores the Summary CRC in that mode (**rsemu#195**). Past that, with this and the next issue worked around in a scratch copy of rsemu, it runs its factory tests, enters *Factory Mode*, takes a serial number and a certificate over USB (**rsemu#199**: the OTG_HS on its ULPI PHY never attaches) and starts the **4.12.0 application**, which cannot wake its ATECC (**rsemu#201**: its GPIO edges reach the part on a 50 µs grid) (*Touch*, below) |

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
keys, the 1S's logo and walk to its co-processor, the Pro bootloader's
Update Mode screen with no fault, the Touch bootloader's first-boot record,
colour bars and touch test, with `WLTEMU_ONEKEY_CLASSIC1S`,
`WLTEMU_ONEKEY_CLASSIC` + `WLTEMU_ONEKEY_CLASSIC_BOOT`, `WLTEMU_ONEKEY_PRO` +
`WLTEMU_ONEKEY_PRO_BOOT`, `WLTEMU_ONEKEY_TOUCH` + `WLTEMU_ONEKEY_TOUCH_BOOT`).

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

**Across releases** (2026-12-06; each on the stock bootloader 2.0.0, seed
1). `wltemu matrix` ran 3.11.0 and 3.12.0, the only Classic assets with a
GitHub digest (the fetcher lists nothing it cannot check); the older 3.x
assets were fetched from the same release pages by hand (no digest: not
verified) and run with `wltemu script --image`, the scenarios' `bootloader
auto` replaced by the pinned `classic-boot.2.0.0` file:

| release | onboarding | restore | passphrase | sign-btc | sign-message |
|---|---|---|---|---|---|
| 3.12.0, 3.11.0, 3.10.0 | pass | pass | pass | pass | pass |
| 3.9.0, 3.8.0, 3.7.1, 3.6.0, 3.4.0, 3.3.0, 3.2.0, 3.1.0, 3.0.0 | pass | pass | pass | pass | pass |

Sixty runs, all pass, after the scenarios learned three wording and order
differences of the older releases (all on the device's own screens, none in
what it signs): "**You** wallet is restored." up to 3.8.0 ("Your" by
3.10.0); the transaction's "Amount:" **before** "Send to:", then a separate
"Fee:" page, then "Total Amount:" last, up to 3.9.0 (3.10.0 on: "Send to:",
"Amount:", "Total Amount:" with the fee on its second page); "**Signer:**"
for "Signed by:", and the message shown wrapped with no "Message:" title, up
to 3.9.0. The scenarios take either form, each checked where it shows.
Not run: 3.5.x (no Classic asset published) and the 2.x line (2.3.0-2.11.0),
whose `TRZF` headers carry no model tag, so the board refuses them; they
predate bootloader 2.0.0 [?].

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

**Pro bootloader 2.8.4**, on the stand-in, on `stm32h747` (2026-12-07):
it stops and restarts the DSI host, reads and writes its GT911's
configuration (I2C1, 0x5D), identifies the eMMC and mounts its FAT volume,
asks its four SEs (I2C4, 0x10-0x13) for their state, and at 2.0 s draws
its "Update Mode" screen: "SE 1st 2nd 3rd 4th in boot / please install se
firmware", "SafeOS 4.21.0", and a "..." menu, with no fault. The SEs are
rsemu's `tmc.thd89` stand-ins, which answer `GET DATA` with `00` (boot
state) and nothing else. Answered `55` instead (wltemu's THD89 model, tried
2026-12-07), the bootloader goes on to `00 F5 00 05 01 01` and `… 01 02`
(two bytes of data: a key index [?]), refuses the 64-byte point the 1S
takes ("se 0x10 receive buffer too small"), and stops. The Pro's SE
protocol is the blocker for its application: rsemu's notes have the MCU
pin each SE's public key in its OTP at the factory and set up an ECDH
session with it, which a model would have to reproduce.

**Pro: the SE protocol** (*from the image's strings and code*, bootloader
2.8.4, 2026-12-08). The four SEs are THD89s at I2C4 0x10-0x13
(`THD89_MASTER_ADDRESS`, `_2ND_`, `_3RD_`, `_FINGER_`, in the asserts).
On first boot the bootloader reads each one's ECDH public key
(`se_get_ecdh_pubkey`, the `00 F5 00 05 01 01` above), locks it in the SE
(`se_lock_ecdh_pubkey`) and keeps it in two flash-OTP blocks
(`FLASH_OTP_BLOCK_THD89_n_PUBKEY1`/`2`, 32 bytes each). Every later
exchange goes through a session (`_se_sync_session_key`,
`_se_fp_sync_session_key` for the fingerprint SE): answers carry a MAC
and a padded, encrypted body ("se_recv_buffer mac error", "… pad error",
`se_transmit_mac_ex`, `se_random_encrypted_ex`), and the wallet itself
(seed, PIN, derivation, signing) runs in the SEs. The "receive buffer too
small" refusal of the 64-byte answer is the transport's (the routine at
0x08043194: a receive status `0x80` there), so the framing of this answer
differs from the 1S's. A model that lets the application run would have
to be the SE application, at protocol level, behind that channel: much
more than the 1S's or the Classic's handful of commands, and not started.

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
   17 02 0000                 -> 01         Lock slot 0, Summary 0000  <- refused
   ```

   Slot 0 is `SlotConfig` 0x008F, `KeyConfig` 0x01B3: a lockable P-256
   private key. rsemu's model checks `Lock`'s Summary against the slot's
   CRC in slot-lock mode and answers `01` (miscompare); Microchip says the
   part does not: "In this mode of operation, the Summary CRC and Data
   fields are ignored" (ATECC608A-TFLXTLS data sheet, §5.1.3.1 *SlotLock*,
   Table 5-16 gives Summary `00 00`). Filed as **rsemu#195**. The
   bootloader retries twice and stops on "FATAL ERROR:
   atca_lock_data_slot(SLOT_PRIMARY_PRIVATE_KEY) / lock slot0 /
   embed/trezorhal/atca/atca_api.c:202".

   With the core on the 64 MHz HSI (the stand-in before 2026-12-07) its
   delays were zero (*Boardloader stand-in*): the part woke, but no command
   followed, and the bootloader stopped on "atca_read_config_zone … get
   config".

**Past provisioning** (seen 2026-12-08 with a *scratch copy* of rsemu
0.0.28 that skips the slot-lock CRC check, rsemu#195, and attaches the
OTG_HS on its ULPI PHY, rsemu#199; nothing of it committed, nothing of
it modelled here yet):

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
   Mode"** and waits on USB.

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

**Touch application 4.12.0** then stops on "FATAL ERROR:
atca_read_config_zone((uint8_t *)&atca_configuration) / get config /
embed/trezorhal/atca/atca_api.c:278 / atca_config_check". It drives PD13
with the same delay routine as the bootloader (*from the image's code*:
0x08119720, `SystemCoreClock / 100000000 x n / 10` `DWT_CYCCNT` cycles;
`SystemCoreClock` is 400 000 000 in its RAM) and the same 60 µs wake,
but at the part its edges land on a 50 µs grid, several on one tick
(wake measured 36 µs, then 50 µs "pulses"), so the part never wakes;
during the bootloader they land where they are written. Filed as
**rsemu#201**.

The earlier Touch bootloaders do the same with their own releases' images
up to the touch controller (2.5.1 with 4.9.1, 2.4.8 with 4.3.0, 2.3.6 with
4.1.0: colour bars, then the touch controller; checked 2026-12-06 on the
H743 board, before the CST3xx).

Also seen: UART4 (PA0 TX / PA1 RX, AF8, 115200 Bd, receive interrupt on;
nothing sent while it waits: a co-processor [?]), TIM1 channel 1 as a PWM
(the backlight [?]), PC1 and PK0 driven high (function open).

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
circular into a 256-byte ring, byte-wide). Since rsemu 0.0.28 (rsemu#168)
the stream takes the bytes, but one character of each 12-byte answer is
lost to an overrun (`5A A5 00 08 06 05 31 2E 35 33 C3`: a `2E` gone; which
one varies): characters land at the scheduler's ~200 µs rounds, two in a
round at times, and the stream serves the USART once a round
(**rsemu#189**). The application asks six times, 1 s apart, and then draws
"Power off...". Sending the answer a byte per round from the model does
not help (tried: still one lost), and the stream is the firmware's, so
there is no board-level workaround.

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

Open, filed from this bring-up:

- **#189**: the F4 USART's receive DMA is served once per scheduler round,
  so a burst from a link overruns and a character is lost: the 1S's
  co-processor answer (*BLE co-processor*). Fixed on rsemu's master
  (2bc04e6c) but not released: 0.0.28 is still the latest on crates.io
  (checked 2026-12-08), so the 1S stays where it stops.
- **#195**: `Lock` in slot-lock mode checks the Summary CRC, which the
  ATECC608 ignores: the Touch bootloader's provisioning stops at slot 0.
- **#199**: the H7 OTG_HS on its external ULPI PHY (`GUSBCFG.PHYSEL`
  clear) is never attached; `PWRDWN` and the FS PHY's V<sub>BUS</sub>
  sensing gate it. The Touch bootloader's USB.
- **#201**: in the Touch application the GPIO edges reach the ATECC's
  single wire on a 50 µs grid, so it never wakes.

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
  2.0.0, bootloader 2.5.2, mini) have none, and the web UI does not list an
  asset it cannot check.
  Tags with a slash (`classic/v3.12.0`) are served by the
  `gh-release.tibane.net` mirror both raw and URL-encoded (checked
  2026-12-05).

## Open questions

- Licence.
- The power-sense pin, the pull-down input PC11, the outputs PA0/PB13/PC4/PC9.
- The SE: the 1S's `00 F5 00 06 00` and everything after it; what the
  Classic's `80 E1` / `00 FA` / `00 F8` exchange is (a pairing or a secure
  channel: if the firmware later checks a MAC or signature made with what it
  sent, the model has to reproduce it); the SE's real version and state byte.
- The BLE co-processor (USART2 frames `5A A5 …`): only its version is
  answered, and its real version is not known; the Classic's `04`/`05`
  requests are never answered.
- The Touch and Pro boardloader: unpublished. What the stand-in does is what
  was seen to be needed; the clock tree it leaves, the SDRAM's geometry,
  the panel's timings, its DSI set-up and its controller are not known.
- The Pro's SE protocol past `GET DATA` (`00 F5 00 05 01 01` …), and the
  ECDH session with keys pinned in OTP; its board-identity voltage (2000 mV
  here, in the band the bootloader needs); whether it has a QUADSPI NOR;
  the eMMC's size and factory layout.
- The Touch's factory state: the serial number's format, OneKey's
  certificate in ATECC slot 8 (and whether the application checks it),
  what OTP blocks 13 and 15 hold; what its factory touch test's pass
  records; the Touch's real core clock.
- The exact MCU part numbers (H747 vs H757); the H7 boards' displays and
  touch controllers (the Touch's: CST3xx-class at 0x1A [?]); the QUADSPI
  NOR's make and size; the Touch's secure element (ATECC608-class on a
  single wire, PD13 [?]); the 1S's crystal (25 MHz [?]).
- The Touch and Pro SDRAM's size (32 MiB fits what the images address).
- The 32 bytes the Touch bootloader writes at 0x081E01E0 on its first boot;
  what its colour bars wait for (a touch [?]).
- Why the direct-booted Touch application waits in `WFI` with only the
  QUADSPI interrupt enabled.
- What is on the Touch's UART4 (PA0/PA1), and PC1 / PK0.
- The OneKey Mini (`mini.*`, STM32F2-class like the Classic) has no catalog
  entry.
