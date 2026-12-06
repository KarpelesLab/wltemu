# BitBox02 / BitBox02 Nova

BitBox Swiss (formerly Shift Crypto). Firmware and bootloader are
Apache-2.0 (`BitBoxSwiss/bitbox02-firmware`), so reading them is
licence-safe; the work here is black-box first all the same (CLAUDE.md), and
this page says what was used.

## Status

| model | board | reaches | blocked on |
|---|---|---|---|
| `bitbox02` | `machines/bitbox02.board` on rsemu's `samd51j20a` | bootloader 1.0.1 runs its OLED initialisation and idles (waiting for input); firmware 9.23.0 direct-booted runs, talks to the secure chip's I2C, and requests a system reset | the OLED controller ([rsemu#172](https://github.com/KarpelesLab/rsemu/issues/172), SH1107), the touch sliders ([rsemu#173](https://github.com/KarpelesLab/rsemu/issues/173), PTC), the boot data the bootloader leaves the firmware (open) |
| `bitbox02-nova` | none yet (the BitBox02 board runs it, with the wrong secure chip) | — | OPTIGA Trust M wiring, DA14531 BLE protocol model, the PTC |

Verified: `wltemu run bitbox02 firmware-btc.v9.23.0.signed.bin` (direct
boot) and with `WLTEMU_BOOTLOADER=bootloader_1.0.1_btconly.bin`; unit tests
in `src/wallet/bitbox.rs` for image placement.

Save states (`Wallet::save_state`; the machine and the USB host): a
synthetic application and firmware 9.29.0 (btconly, direct boot) saved,
loaded into a fresh board and run on match a straight run bit for bit
(`tests/save_state.rs`, `WLTEMU_BITBOX02_BIN`).

## Firmware

GitHub releases of `BitBoxSwiss/bitbox02-firmware` (the catalog's three
`GithubReleases` sources, checked against the API's SHA-256 digests like
every GitHub source, docs/firmware.md):

- from 9.23: `firmware-bitbox02-{multi,btconly}.vX.signed.bin` and
  `firmware-bitbox02nova-{multi,btconly}.vX.signed.bin`;
- before: `firmware.vX[.signed].bin` (multi edition) and
  `firmware-btc.vX[.signed].bin` (Bitcoin-only), tags `firmware/vX` and
  `firmware-btc-only/vX`;
- `bootloader/v1.0.0` (`bootloader_1.0.0.bin`) and `bootloader/v1.0.1`
  (`bootloader_1.0.1_btconly.bin`): the only bootloaders published as
  binaries (2019). Devices in the field run later ones.

**Image format** (black-box, comparing the two files of one release): a
`.signed.bin` is a 588-byte header followed by the application, which is
byte for byte the unsigned `.bin`. The header starts with a 4-byte magic
that differs by product and edition (`11 23 3b 0b` btconly 9.23,
`65 3f 36 2b` multi 9.29). The application's vector table (initial stack in
SRAM, reset vector above `0x10000`) puts it at `0x10000`, behind the 64 KiB
bootloader region.

## Boot

- **With a bootloader** (`bootloader` argument / `WLTEMU_BOOTLOADER`): the
  bootloader at `0x0`, the application at `0x10000`. The signing header is
  not placed anywhere yet: where the bootloader expects it (and the rest of
  its boot data) is open.
- **Direct boot (lower fidelity)**, the default: the application's own
  vector table copied to `0x0`. Firmware 9.23.0 then runs, configures its
  peripherals and soon writes `AIRCR.SYSRESETREQ` (it wants the bootloader
  for something; not established which).

## Board wiring (observed)

From what firmware 9.23.0 and bootloader 1.0.1 configure (`CTRLA.MODE`,
`PMUX`/`PINCFG`, PORT `DIR`/`OUT`; DS60001507 §32-§36) and the bootloader's
display routine:

| what | where | confidence |
|---|---|---|
| OLED, 4-wire SPI | SERCOM3 SPI master on PA16/PA17/PA18 (PMUX function D); chip select PA19 (`OUTCLR` around each command), D/C PB17 (low for a command) | from the bootloader's send-command routine; controller [?] |
| OLED controller | the init sequence `AE 00 10 B0 DC 00 81 80 20 A0 C0 A6 A8 3F D3 60 D5 51 D9 22 DB 35 AD 8A A4 ...` is the SH1107 command set (`DCh` start line, `ADh` DC-DC, offset `60h` for a 64-row glass on a 128-row part) | [?] inferred from commands; rsemu has no SH1107 (#172), the board uses its `sh1106` as a stand-in and shows nothing |
| secure chip | SERCOM5 I2C master (`CTRLA = 0x01200016`), polled from the start | wired to an unprovisioned ATECC608B at 0x60 [?] |
| USB | PA24/PA25 function H | rsemu's `samd51.usb` on bus `usb` |
| other outputs | PA0, PA2 high; PB16 high | function unknown [?] |

## Not modelled / open questions

- The touch sliders: the PTC is absent in rsemu (#173). No input reaches the
  firmware, so `Wallet::input` is ignored.
- The OLED controller (SH1107 [?], #172).
- The microSD: SDHC0 is a placeholder in rsemu 0.0.27.
- The secure chip's provisioning: BitBox's factory set-up configures and
  locks the ATECC608B (Nova: the OPTIGA Trust M) and keeps keys in MCU flash.
  Minting that state (CLAUDE.md: per-device secrets minted by the emulator)
  needs the slot configuration the firmware expects. Open.
- The boot data a bootloader leaves for the firmware and where the signing
  header is stored. Open.
- The host protocol [?] (from BitBox's public descriptions, not yet checked
  against the device): protobuf over a Noise_XX channel (Curve25519,
  ChaChaPoly, SHA-256) inside a U2F-style HID framing (64-byte reports); the
  firmware's strings name the protobuf messages (`BtcSignInitRequest`,
  `RestoreFromMnemonicRequest`, ...). A native host here needs: the HID framing, the Noise
  handshake with a static key the emulator keeps per device, the pairing
  code confirmation on the device (which needs the sliders), then the
  protobuf API. Not started.
- Nova: the DA14531 BLE co-processor at its UART protocol (as OneKey's BLE
  model), the OPTIGA Trust M on I2C.
