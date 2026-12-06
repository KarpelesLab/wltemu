# wltemu — plan

wltemu emulates cryptocurrency hardware wallets at the hardware level, on
[rsemu](https://github.com/KarpelesLab/rsemu), so that **every current and past
firmware version of each wallet runs unmodified**, the way it runs on the
device, for evaluation.

## 1. Goals

1. **Accurate emulation.** The real MCU core and peripherals, the secure
   element(s), the display controller, the buttons/keypad/touch panel, USB, NFC,
   storage and power, each modelled from its datasheet. Vendor firmware runs as
   machine code — bootloader included where we can obtain it — never as a
   high-level simulation of the wallet's logic.
2. **On the web and on the computer, same emulator.** Native (`wltemu` CLI,
   optionally a native window), a **local server** (`wltemu serve`: HTTP +
   WebSocket) that the web UI connects to, and the **browser** (wasm, on GitHub
   Pages). One `Wallet` code path, deterministic, so a session recorded in one
   replays bit-identically in the other.
3. **Automated driving and testing of firmware versions.** A scripted driver
   presses keys, taps, types, reads the screen and speaks USB; a matrix runner
   runs a scenario against every published version of a model and reports
   what changed.

Non-goals: emulating wallets whose firmware cannot be obtained; shipping vendor
firmware; making a wallet that holds real funds.

## 2. Targets

| family | models | MCU | source of firmware | notes |
|---|---|---|---|---|
| **Coldcard** | Mk3, Mk4, Mk5, Q | STM32L496, STM32L4S5 | [TibaneLabs/coldcard-firmware-archive](https://github.com/TibaneLabs/coldcard-firmware-archive) (139 signed `.dfu`, v3.0.6 →) | release `.dfu` carries the **real bootloader**; best-documented target (`../coldcard/hw-reference`). Also runs **CatCard** (§2.1) |
| **Trezor** | Model One, Model T, Safe 3 (A/B), Safe 5, Safe 7 | STM32F205, F427, F4/U585, U5 | `data.trezor.io/firmware/<slug>/releases.json` (t1b1: 38 versions from 1.3.6; t2t1: 50 from 2.0.5; ...) | update images carry **no bootloader** (§5.2). Firmware is GPL-3.0: black-box only |
| **OneKey** | Classic, Classic 1S, Touch, Pro | STM32F2-class, STM32H7-class [?] | GitHub releases of `OneKeyHQ/firmware`, `firmware-classic1s`, `firmware-pro` | open source, licence to be established (treated as GPL meanwhile). SE application ships encrypted → protocol-level SE model |

`src/catalog.rs` is the authoritative per-model table (chips, display, input,
firmware source, status).

### 2.1 CatCard

`../coldcard/catcard` is our own MIT firmware for Coldcard hardware. It builds
`.dfu` images in the same DfuSe layout as Coinkite's (`out/catcard-mk3.dfu`,
`catcard-mk4-mk5.dfu`, `catcard-q1.dfu`; `wltemu inspect` already reads them), so
it runs on the same boards through the same path. Two consequences:

- wltemu becomes **CatCard's CI**: its drivers (SPI, SSD1306, keypad, SPI-NOR,
  USB) have never run on a device; on wltemu they run on every commit. Its
  `docs/VALIDATION.md` checklist is a ready-made scenario list.
- CatCard is the **first firmware we can debug with source** on these boards,
  so it is the natural bring-up vehicle: when a peripheral model is wrong,
  CatCard tells us where, symbolically, before the stock firmware does.

### 2.2 Further targets (every open-source wallet)

Researched 2026-12-05 from vendor pages, BOMs, FCC filings and datasheets
(no firmware source read); hardware not yet confirmed carries `[?]`. What
each needs from rsemu is filed there; the rest is board glue here.

| wallet | hardware | firmware (licence) | rsemu needs |
|---|---|---|---|
| KeepKey | STM32F205RG, 256x64 OLED (SSD1322 on a GPIO 8080 bus [?]), one button | LGPL-3.0: never read | [#130](https://github.com/KarpelesLab/rsemu/issues/130) SSD1322, [#131](https://github.com/KarpelesLab/rsemu/issues/131) GPIO 8080 front end |
| Specter DIY / Shield | STM32F469I-DISCO: DSI 480x800 (OTM8009A or NT35510), touch, QSPI NOR, SDRAM; GM65 QR scanner; Shield smartcard | MIT; release includes its bootloader | [#132](https://github.com/KarpelesLab/rsemu/issues/132) F469 + DSI + QUADSPI, [#133](https://github.com/KarpelesLab/rsemu/issues/133) DSI panels, [#134](https://github.com/KarpelesLab/rsemu/issues/134) QR scanner |
| Foundation Passport | STM32H753, ATECC608A (SWI), Sharp memory LCD [?], ADP5587 keypad, OVM7690 camera | MIT + GPL parts, derived from Coldcard: never read | [#135](https://github.com/KarpelesLab/rsemu/issues/135) H7 SPI/QSPI/ADC/USB + H753, [#136](https://github.com/KarpelesLab/rsemu/issues/136) DCMI, [#137](https://github.com/KarpelesLab/rsemu/issues/137) camera sensors, [#138](https://github.com/KarpelesLab/rsemu/issues/138) Sharp LCD, [#139](https://github.com/KarpelesLab/rsemu/issues/139) ADP5587 |
| BitBox02 / Nova | ATSAMD51J20A, ATECC608B (Nova: OPTIGA Trust M), 128x64 OLED (controller open), touch sliders (PTC); Nova: DA14531 BLE | Apache-2.0 | [#140](https://github.com/KarpelesLab/rsemu/issues/140) SAMD51 (the PTC is the hard part) |
| Krux | Kendryte K210 boards (M5StickV, Maix Amigo, ...): ST7789/ILI948x, cameras, AXP192/173 | MIT or Apache-2.0 | [#141](https://github.com/KarpelesLab/rsemu/issues/141) K210, [#142](https://github.com/KarpelesLab/rsemu/issues/142) AXP192, #137 |
| Blockstream Jade / Jade Plus | ESP32 (Plus: ESP32-S3 + STM32G030 co-processor), ST7789, camera, BLE | MIT; app-only images | [#143](https://github.com/KarpelesLab/rsemu/issues/143) Xtensa, [#144](https://github.com/KarpelesLab/rsemu/issues/144) ESP32, [#145](https://github.com/KarpelesLab/rsemu/issues/145) ESP32-S3, #137 |
| SeedSigner | Raspberry Pi Zero (BCM2835), ST7789 HAT, OV5647 | MIT; whole SD images | [#146](https://github.com/KarpelesLab/rsemu/issues/146) BCM2835 (camera: a named high-level boundary) |
| Trezor Safe 3B / 5 / 7 | STM32U585 (TrustZone), OPTIGA Trust M; Safe 7: TROPIC01, nRF52840 | GPL-3.0: never read | [#147](https://github.com/KarpelesLab/rsemu/issues/147) ST7789 COLMOD, [#148](https://github.com/KarpelesLab/rsemu/issues/148) HASH under DMA, [#149](https://github.com/KarpelesLab/rsemu/issues/149) U5 I2C/SPI/OTG/DMA requests, TAMP, SAES (all in 0.0.27) |

Deferred: Keystone 3 (MH1903S [?], DS28S60 under NDA [?], MAX32520), Passport
Prime (SAMA5D2 [?]), Bitkey, Cypherock X1, Portal, Frostsnap. Out of scope:
closed firmware (Ledger, Tangem, Ellipal). Open: the BitBox02 OLED
controller, the Passport Batch 2 display, the Jade v1 PMIC and camera.

## 3. Architecture

```
            ┌────────────────────── front ends ───────────────────────┐
            │  CLI / native window   wltemu serve (HTTP+WS)   browser │
            │        │                       │                 wasm.rs│
            │        └──────────── automation driver ──────────┘      │
            └────────────────────────── │ ──────────────────────────────┘
                                 wallet::Wallet           (src/wallet)
                    run_for(ns) · frame() · input() · usb_take/send
            ┌──────────────────────────────────────────────────────────┐
            │ board glue (wltemu): machines/*.machine, straps, keypad   │
            │ matrix, device face, wallet-only parts (Q1 GPU, THD89)    │
            ├──────────────────────────────────────────────────────────┤
            │ rsemu: Cortex-M cores, STM32 peripherals, SSD1306/ST77xx, │
            │ ATECC608, ST25DV, USB, scheduler, snapshots, record/replay│
            └──────────────────────────────────────────────────────────┘
```

- **Boards are rsemu machines.** Each wallet board is a `.machine` description
  in `machines/` built on an rsemu MCU machine, plus device classes registered
  through rsemu's `Bindings` / `ClassTable` for the wallet-only parts.
- **Generic chips go upstream** (CLAUDE.md). Most of what we need is already in
  rsemu; §5.1 is the gap list.
- **Firmware loading**: `firmware::identify` turns an image into flash contents
  (DfuSe elements; Trezor/OneKey header + code at the vendor's base address).
  Per-device secrets are minted by the emulator and written consistently into
  flash and the SE models (the approach `../coldcard/coldcard-emu` specifies).
- **Determinism**: rsemu's virtual time; TRNG/SE randomness from a seeded
  `rsemu::core::rand` stream; every external input stamped through
  record/replay. A run is a pure function of (model, image, seed, input log).

## 4. Front ends

### 4.1 Browser (GitHub Pages)

Vue 3 + Vite app in `web/`, wltemu compiled to `wasm32-unknown-unknown`
(non-threaded: Pages cannot send COOP/COEP) behind a hand-written C ABI
(`src/wasm.rs`), as rsemu's own demo does. It:

- lists models from the catalog, draws a **device face** (screen + keys/touch
  area) per model;
- fetches firmware the way catcard-mgr does (docs/firmware.md): Coinkite's
  PGP-signed list, GitHub release digests, assets through the
  `gh-release.tibane.net` CORS proxy, every file SHA-256-checked; or takes a
  local file;
- runs the machine in a requestAnimationFrame loop, paced to real time, with
  snapshot/restore and a session recorder (download the input log; replay it);
- shows an **entropy indicator per TRNG** on the board (the MCU's RNG, each
  secure element, any co-processor with one): a green LED that flashes when
  that generator is consumed. A solid flash means bytes were delivered to the
  firmware; a ring flash means the chip used randomness internally (key
  generation, a signing nonce). Running byte and draw counts sit beside each
  LED. The data is `Wallet::entropy()`, read from each device's rsemu
  entropy meter ([rsemu#73](https://github.com/KarpelesLab/rsemu/issues/73)).

### 4.2 Local server — `wltemu serve`

The **same web UI**, served by the native binary, with the emulator running
natively (full speed, the JIT when rsemu's ARM lift lands, disk access to
`fw/`, no CORS limits — the server fetches for the page). The page picks its
transport at start-up: the wasm module, or a WebSocket to the server. Both speak
one protocol — the `wasm.rs` calls, one-for-one, as JSON messages, plus binary
frames for screen updates (dirty rectangles) and USB traffic.

**Status: serving.** `wltemu serve [--listen 127.0.0.1:8080] [--web-dir
web/dist] [--allow-origin ORIGIN]...` (`src/serve/`, standard library only:
HTTP/1.1 and RFC 6455 by hand, SHA-1 and base64 included) hosts the built page
and injects `window.WLTEMU_SERVER` into `index.html`. Each WebSocket is a
session with its own wallet. **The server owns the run loop**: the emulator
runs on the session's thread in 1 ms slices, paced to the wall clock (or flat
out with `speed {factor: 0}`), and pushes the screen as binary dirty
rectangles when the frame generation changes (≤ 60 Hz), and the speed and
entropy counters five times a second. The page sends inputs and `open`,
`close`, `pause`, `speed`; `run {us}` steps explicitly for scripts. The wire
format is documented in `src/serve/session.rs`; `tests/serve.rs` drives it
end to end. Security: localhost by default, `Host` must be `localhost` or an
IP literal (DNS rebinding), and a WebSocket `Origin` must be the served origin
or an `--allow-origin`. Not done yet: fetching firmware for the page (the page
still downloads from CORS-enabled sources itself; the server would need an
HTTPS client), USB traffic, and the host bridges below.

It is also the integration point for **real host software**: expose the
emulated USB device to the host (rsemu's USB stack → a USB/IP server, or a
UHID / HID bridge on Linux) so Trezor Suite, Sparrow, Electrum, the OneKey app
or `ckcc` talk to the emulated wallet as to a real one. A socket bridge
(Trezor's `trezord`-style UDP/HTTP transport, Coldcard's simulator socket) is
the cheaper first step.

### 4.3 Native

`wltemu run` with rsemu's `window` feature (minifb) for a quick look; headless
by default. rsemu's `gdb` stub and `monitor` attach to any session.

## 5. Emulation work

### 5.1 rsemu gaps (land upstream)

Each missing chip is an issue on KarpelesLab/rsemu. Already in rsemu and used
as is: the Cortex-M0+/M3/M4F/M33 cores, STM32U585, ATECC508A/608 (I²C and
SWI), SSD1306/SSD1309/SH1106, ST7789/ST7735 over SPI, ST25DV, QSPI PSRAM, the
STM32L4 firewall class, the keypad matrix, and the DfuSe loader.

| issue | chip | for |
|---|---|---|
| [#62](https://github.com/KarpelesLab/rsemu/issues/62) | STM32L496 machine | Coldcard Mk3 |
| [#63](https://github.com/KarpelesLab/rsemu/issues/63) | STM32L4S5 (L4+) machine, firewall placed, OCTOSPIM | Coldcard Mk4, Mk5, Q |
| [#75](https://github.com/KarpelesLab/rsemu/issues/75) | USART as the host end of the SWI bus | every Coldcard (SE1 on UART4) |
| [#76](https://github.com/KarpelesLab/rsemu/issues/76) | ATECC608 model gaps a stock bootloader hits (spec on [#27](https://github.com/KarpelesLab/rsemu/issues/27)) | every Coldcard (SE1) |
| [#28](https://github.com/KarpelesLab/rsemu/issues/28) | DS28C36B (spec in its comments) | Coldcard SE2 |
| [#74](https://github.com/KarpelesLab/rsemu/issues/74) | STM32C011 machine | Coldcard Q display co-processor |
| [#64](https://github.com/KarpelesLab/rsemu/issues/64) | STM32F205 machine | Trezor Model One, OneKey Classic line |
| [#94](https://github.com/KarpelesLab/rsemu/issues/94), [#96](https://github.com/KarpelesLab/rsemu/issues/96), [#98](https://github.com/KarpelesLab/rsemu/issues/98), [#107](https://github.com/KarpelesLab/rsemu/issues/107) | F2/F4 option bytes; a ground net for buttons; `dwc2` `SET_ADDRESS`; flash stall while `BSY` | Trezor Model One (worked around in wltemu; #107 blocks 1.8.0–1.9.3) |
| [#65](https://github.com/KarpelesLab/rsemu/issues/65) | STM32F427/F429 machine, FMC LCD bank | Trezor Model T |
| [#71](https://github.com/KarpelesLab/rsemu/issues/71) | ST77xx 8080 parallel interface | Trezor Model T |
| [#70](https://github.com/KarpelesLab/rsemu/issues/70) | FT6x06-class touch controller | Trezor T/5/7, OneKey Touch/Pro |
| [#68](https://github.com/KarpelesLab/rsemu/issues/68) | Infineon OPTIGA Trust M | Trezor Safe 3/5/7 |
| [#69](https://github.com/KarpelesLab/rsemu/issues/69) | Tropic Square TROPIC01 | Trezor Safe 7 |
| [#147](https://github.com/KarpelesLab/rsemu/issues/147), [#148](https://github.com/KarpelesLab/rsemu/issues/148), [#149](https://github.com/KarpelesLab/rsemu/issues/149) | ST7789 `COLMOD = 05h`; HASH's DMA request at 16 words; the U5's I2C, OTG_FS, GPDMA requests, SPI, TAMP, SAES (in 0.0.27; wltemu's stop-gaps removed) | Trezor Safe 5 and Safe 3 rev. B |
| [#66](https://github.com/KarpelesLab/rsemu/issues/66) | STM32H7 + Cortex-M7 caches/TCM | OneKey Touch/Pro |
| [#72](https://github.com/KarpelesLab/rsemu/issues/72) | nRF52832/52840 | BLE co-processors (Safe 7, OneKey) |
| [#73](https://github.com/KarpelesLab/rsemu/issues/73) | per-device entropy meter on every RNG/SE | the entropy indicators and audit |
| [#87](https://github.com/KarpelesLab/rsemu/issues/87) | speed: the Mk3 bootloader runs at x0.05 (interpreter, status polls, firewall filter) | usable UI and the version matrix |

Not filed: the parts not yet identified (Safe 3 rev. A MCU, Safe 7 MCU, the
Safe 5 haptic driver) and the wallet-specific parts that stay in wltemu
(OneKey's THD89 protocol model, the Coldcard Q QR-scanner module). Speed (an
ARMv7-M IR lift / JIT) is rsemu's own roadmap.

### 5.2 Per-family boot

- **Coldcard**: program the bootloader and application (Mk3: both in the
  release `.dfu`; Mk4+: the bootloader from the `-factory` image); mint the pairing secret into the
  bootloader's secret page and the SE1/SE2 models; reset. The real bootloader
  verifies the signature, sets up the firewall and clocks, jumps to the app.
- **Trezor**: update images contain only the firmware. Options, in order of
  preference: (a) a user-supplied boardloader + bootloader dump of their own
  device; (b) a published bootloader image if one can be found from a
  first-party source (open question); (c) a **direct-boot mode** that enters the
  firmware in the state the bootloader leaves (documented as lower fidelity,
  marked in every report it produces).
  **Model One: decided** (docs/wallets/trezor.md): (b) exists — releases from
  1.6.1 carry their stock bootloader and 1.8.0+ bootloaders are also
  published (docs/firmware.md); (c) is the fallback for 1.3.6–1.6.0.
- **OneKey**: as Trezor, plus the SE: its application is distributed encrypted
  (`thd89_app_*.enc.bin`), so the THD89 is a protocol-level model whose
  behaviour is established black-box.

### 5.3 Per-wallet bring-up order

1. **Coldcard Mk4** — the richest spec, the real bootloader in every `.dfu`,
   CatCard to debug with. Milestones: bootloader runs → firmware reaches the
   PIN/onboarding screen → keypad drives it → USB enumerates → NFC/microSD.
2. Coldcard Mk3, Mk5 (strap), Q (LCD, keyboard, GPU co-processor, QR module).
3. **Trezor Safe 5 / Safe 3 rev. B** on the existing U585 machine; then Model
   One (F205, simplest board), Model T (F427, TFT, touch), Safe 3 rev. A, Safe 7.
4. OneKey Classic 1S (Trezor-One-like board), then Touch/Pro (needs the H7).

Each model's status moves `planned → boots → runs → verified` in the catalog.

## 6. Automation and testing

**Status**: the driver, the scenario format, the glyph matcher, the matrix
runner and the native fetcher are built; `docs/automation.md` is the guide
and the reference for the format as implemented (the sketch below is the
original intent). Save states (`snapshot`/`restore`, `--save-state`) are
built. Open: a seed input (needs a `Wallet` method),
USB through vendor tools (needs `wltemu serve`), and golden PNGs use a small
stored-deflate encoder of ours rather than `display-png`.

### 6.1 Driver

A Rust API (`wltemu::drive`) and a small scenario format on top, both thin
layers over `Wallet`:

```text
model   coldcard-mk4
image   archive:mk/*-v5.4.5-mk4-coldcard.dfu
seed    1
boot    until screen ~ "Choose PIN"   within 30s
press   ok
type    12-12
expect  screen ~ "Confirm PIN"
usb     ckcc version                 → match /5\.4\.5/
snapshot after-pin
```

- **Screen reading**: frame hashes for exact checks; a per-model glyph matcher
  for text (the fonts are bitmaps in the firmware; templates are collected from
  emulator renders, not copied from source); golden PNGs via rsemu's
  `display-png`.
- **USB**: drive the vendor's **own host tools black-box** against the
  emulated device (`ckcc`, `trezorctl`, Suite, the OneKey app) through the
  local server's USB bridge — running a GPL program is fine, reading it is not.
  A native implementation of a vendor wire protocol in wltemu is written only
  from sources CLAUDE.md allows (Coinkite's protocol facts are in
  `../coldcard/hw-reference/install-and-usb-transport.md`).
- **Snapshots** let a scenario fork from a shared prefix (boot once, test many).

### 6.2 Matrix runner

`wltemu matrix --model trezor-t2t1 --scenario onboard.wlt` runs a scenario
against every published version (fetched and cached), in parallel processes,
and writes JSON + JUnit + a contact sheet of screenshots per version. Nightly
CI runs the matrix for every model at `runs` or above and diffs against the
previous night: a firmware release that changes behaviour shows up as a diff.

### 6.3 Accuracy evidence

- Peripheral unit tests against datasheet tables (rsemu style).
- **Device captures** where hardware exists: logic-analyser traces (SPI to the
  display, I²C/1-wire to the SE, USB) captured on real units, replayed against
  the emulator's bus trace for the same input. A mismatch is an accuracy bug.
- Boot-time and timing budgets per firmware version (virtual time to reach a
  screen), so timing regressions in models are visible.

## 7. Evaluation features

What "for evaluation" needs beyond running:

- **Tracing**: every MMIO access, SE transaction, flash write, USB transfer,
  RNG read, attributable to code address (rsemu trace + symbol maps where
  available, e.g. CatCard).
- **Entropy audit**: track TRNG/SE randomness from source to seed (the
  Coldcard RNG findings in `../coldcard/work/FINDINGS-RNG.md` motivate this).
  Live in the UI as the per-TRNG indicators (§4.1); in scenarios as
  assertions on `Wallet::entropy()` ("generating a seed drew at least 32 bytes
  from the MCU RNG"), and per firmware version in the matrix report.
- **Fault injection**: skip/flip at an instruction or a cycle, voltage-glitch
  style, scripted from the driver, for evaluating glitch resistance.
- **gdb** and the rsemu monitor on any session; snapshots to bisect.

## 8. Engineering

- One crate, `wltemu`, edition 2024, MSRV 1.95; features per wallet family
  plus `cli`, `wasm`, `web`. Depends on released `rsemu`.
- CI (`.github/workflows/ci.yml`): fmt, clippy, tests, `--no-default-features`,
  the wasm cdylib, the MSRV toolchain, the web build.
- Pages (`.github/workflows/pages.yml`): builds the wasm and the Vue app,
  deploys to `https://karpeleslab.github.io/wltemu/`.
- Firmware cache: `fw/` locally; a keyed Actions cache in CI.

## 9. Phases

| phase | deliverable | done when |
|---|---|---|
| 0 | scaffold: crate, catalog, image parsers, wasm boundary, web shell, CI, Pages | **done** |
| 1 | firmware fetcher + cache (CLI and web), version lists per model | `wltemu fw list/fetch coldcard-mk4` and the web picker list every version — **done** (CLI: `wltemu fw`, docs/automation.md) |
| 2 | rsemu: STM32L4S5 + firewall + DS28C36B; Coldcard Mk4 board; CatCard boots | CatCard selftest screen in the emulator |
| 3 | stock Coldcard Mk4 boots through its bootloader to the UI; keypad | onboarding screen; matrix over all Mk4 versions reaches it |
| 4 | driver + scenario format + matrix runner; `wltemu serve` + WS transport | a scenario runs identically in CLI, server and browser — driver, scenarios, glyph matcher and matrix **done** (`wltemu::drive`, `wltemu script/matrix/glyphs`); `serve` open |
| 5 | Mk3, Mk5, Q; USB (HID) end to end; host software attaches | `ckcc` talks to the emulated device |
| 6 | Trezor Safe 5/3B on U585; boot strategy decided (§5.2); OPTIGA | firmware UI reachable; Suite connects |
| 7 | Trezor One, T, Safe 3A, Safe 7; OneKey | — |
| 8 | evaluation tooling: entropy audit, fault injection, capture comparison | — |
