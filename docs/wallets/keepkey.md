# KeepKey

**Provenance:** the KeepKey firmware (`keepkey/keepkey-firmware`) is
LGPL-3.0 and derives from Trezor's GPL-3.0 code. Its source, its `.proto`
files and its documentation are never read (CLAUDE.md), nor is anything of
Trezor's. Sources here: KeepKey's own hardware material (the DIY guide,
`keepkey/keepkey-diy`, MIT, hardware and flashing instructions only), the
product page, a published teardown, the datasheets, and black-box
observation of the published images running on rsemu.

## Board

`machines/keepkey-k1-14.board`, `src/wallet/keepkey.rs`,
`src/firmware/keepkey.rs`, `tests/keepkey.rs`. Catalog id `keepkey-k1-14`.

| fact | source | confidence |
|---|---|---|
| MCU STM32F205RGT6 (Cortex-M3, 1 MiB) | teardown ([AussieHash, "KeepKey under the hood"](https://medium.com/@AussieHash/keepkey-under-the-hood-3beac31e1064)); the images run on rsemu's F205; the firmware is linked at `0x0806_0000` and runs to ~600 KiB past it, which needs the 1 MiB part (DS6329 Table 2) | high |
| Display 256×64, SSD1322 controller, 8080 parallel | KeepKey ([product page](https://www.keepkey.com/product), [DIY guide](https://github.com/keepkey/keepkey-diy) *Display Options*: "256x64 Resolution, SSD1322 Controller, 8080 Parallel Connection Support") | high |
| Display pins: D0-D7 = PA0-PA7, RD# = PA8, WR# = PA9, D/C = PB1, RES# = PB5, CS# = PA10 | DIY guide, *Assembly / Display*; confirmed: the stock bootloader sets PA0-PA10 and PB1/PB5 as outputs (`GPIOA_MODER = 0xAA95_5555`, `GPIOB_MODER = 0x0000_0685`) and strobes CS# low, WR# low-high around each byte, D/C low for commands; with this wiring the SSD1322 model draws every screen correctly | high |
| One button on PB7, a switch to ground with a pull-up on the board | DIY guide, *Button* ("Connect to STM32 pin B7"; the firmware enables no internal pull, so the board has one); confirmed: `GPIOB_PUPDR` leaves PB7 floating, and a press (PB7 low) confirms a held-button dialog | high |
| USB OTG FS (PA11/PA12, AF10), enumerates as `2B24:0002` | `GPIOA_MODER` / observed enumeration | high |
| Flash map: bootstrap `0x0800_0000`, variant `0x0801_0000`, bootloader `0x0802_0000` (256 KiB), firmware `0x0806_0000` (its 256-byte header first) | DIY guide, *Debug Build and Flash*; confirmed by every published image's reset vector (`0x0806_0xxx`) and the bootloader's (`0x0802_xxxx`) | high |
| Storage in flash sectors 1-3 (`0x0800_4000`-`0x0800_FFFF`) | the firmware writes its first record at `0x0800_8000` on first boot | medium (observed) |
| The display shows rsemu's SSD1322 frame upside down | every screen reads upright only with the rows flipped (`src/wallet/keepkey.rs`, `flip_rows`) | **[?]** see *Open questions* |
| Bootloader 2.x sets RDP level 2 and write-protects sectors 0, 5, 6 | `FLASH_OPTCR = 0xFF9E_CCFC` after it ran | high (observed) |

Save states: the machine and the USB host model (`save_board`; tests/save_state.rs forks a synthetic board and, with `WLTEMU_KK_FW`/`WLTEMU_KK_BOOT`, 7.14.2 up on USB).

Not modelled: VBUS sensing (the OTG core takes the session as valid: a
cable always in), the display's supply rails.

## Firmware and boot

Releases: GitHub releases of `keepkey/keepkey-firmware`, the `v*` tags
(`firmware.keepkey.bin`; `keepkey_main.bin` before 5.4; `keepkey.bin` in
4.0.3). Only 2026 releases carry a GitHub digest; the rest are listed
**unverified** (docs/firmware.md, *KeepKey*). `src/firmware/keepkey.rs` has
the `KPKY` header as observed.

The release images carry no bootstrap, variant or bootloader. Where the
boot code comes from:

| piece | published by KeepKey as | notes |
|---|---|---|
| bootloader 2.1.4 | `keepkey-diy/build_bl2.1.4_release/bootloader.bin`; also carried verbatim by the `v7.3.2` release's `blupdater.bin` (at file offset `0x3204`) | byte-identical; double SHA-256 `fe98454e…02cf3eb` is the hash the 7.x firmware reports for it in `Features.bootloader_hash` |
| bootloader 2.0.0 | carried by `bl_v2.0.0/blupdater.bin` (offset `0x2EDF`) | |
| bootloader 1.1.0 | carried by `bl_v1.1.0/blupdater.bin` (offset `0x2738`, 175,872 bytes) | not 256 KiB: not found by the board's search, and untried |
| bootloader 1.0.x | `v4.0.1/bootloader_main.bin` (152,264 bytes) | untried |
| bootstrap | `keepkey-diy/build_bl2.1.4_release/bootstrap.bin` (816 bytes); `v4.0.1/bootstrap_main.bin` (552 bytes) | |
| variant (logo, name) | `keepkey-diy/build_bl2.1.4_release/variant.keepkey.bin` (`KKWL`) | the firmware shows the same screens without it |

`wltemu::wallet::open_with` takes the boot code as one blob: any of those
files concatenated, in any order (`BootParts::split`). A missing bootstrap
is replaced by a stand-in of ours that enters the bootloader's vector table
(lower fidelity, said in `diag`); a bootloader is required.

Observed boot (firmware 7.14.2 on bootloader 2.1.4): the bootloader checks
the firmware's signatures (~3 s of virtual time, nothing on screen), the
firmware runs from ~3.0 s, initialises its storage, and at ~4.8 s draws its
first screen. USB is configured by then.

Bootloader / firmware pairing: firmware that predates a bootloader refuses
it with "Unknown bootloader. Contact support." (6.0.4 on 2.0.0 and 2.1.4;
6.7.0, 7.0.3, 7.1.8 and 7.2.1 on 2.1.4), as the device does. 6.1.0 to 7.2.1 run on 2.0.0, 7.3.2 and later on 2.1.4.

Holding the button through reset enters the bootloader's update mode
("FIRMWARE UPDATE MODE", its version and the device serial).

## Wire protocol

Framing as Trezor's (`?##`, u16 type, u32 length, 64-byte reports), so the
host session is `drive::trezor::Session` with a KeepKey schema,
`src/drive/keepkey/schema.rs`, generated by `tools/keepkey-schema/` from the
7.14.2 image's message map and nanopb field tables
(`tools/keepkey-schema/FORMAT.md`). Scenarios open it with `trezor start`.

### Driving it

Observed on 7.14.2, all through the native session:

- A confirmation is a **held** press: the dialog's corner icon fills as a
  circle while the button is down (about a second), then the device acts.
  The scenarios hold 1.2 s.
- `ResetDevice` asks `EntropyRequest` at once, then shows a backup intro
  and the words in pages of four or five, numbered (`1.essence 2.sport`),
  each confirmed (`ButtonRequest` `ConfirmWord`); no second pass. Then
  `Success "Device reset"`.
- `RecoveryDevice` (after one confirmation) asks one `CharacterRequest`
  {`word_pos`, `character_pos`} per character and draws a fresh
  substitution cipher for each (the alphabet over a scrambled one); the host
  answers `CharacterAck` with the cipher letter. With `enforce_wordlist`,
  four letters name a word; then a space, and `done` after the last word.
  `Success "Device recovered"`.
- `GetAddress` with `show_display` draws the address with a QR code; a
  legacy address in a bold face, a bech32 one in the body font.
- With passphrase protection, the device shows the passphrase the host sent
  and asks to confirm it.
- `SignMessage` shows the message with its spaces as `\x20`.
- `SignTx` (P2WPKH) asks no previous transaction; it confirms the external
  output ("Send 0.0009 BTC to" and the address), then the total and the fee.

Scenarios: `scenarios/keepkey/` (all five pass on 7.14.2).

## Open questions

- **Display orientation.** rsemu's SSD1322 renders the stock screens upside
  down; the board flips rows. The firmware programs `A0h 14h 11h` (nibble
  re-map, COM scan `COM[N-1]`→`COM0`, dual COM line mode) and the 256-pixel
  window at column addresses `1Ch`-`5Bh`. Either the module is mounted that
  way, or dual COM line mode (which rsemu records and does not apply) maps
  the rows so. A photo of the module's flex orientation, or the module's
  datasheet, settles it. Filed upstream as [rsemu#178](https://github.com/KarpelesLab/rsemu/issues/178).
- **First screen after boot.** Until the host sends a message, every
  firmware tried (6.1.0, 7.3.2, 7.5.2, 7.10.0, 7.14.2) shows a white panel
  with a one-pixel black border (the firmware's canvas really holds that);
  after the first message it draws its home screen (the KeepKey logo on
  black, a padlock icon). Whether a device does the same is unchecked.
- **Backup pages.** The words sit on the left half of the panel and the
  right half holds the same picture inverted; the firmware's canvas in RAM
  holds exactly that. A firmware quirk, or an instruction the emulated core
  gets wrong on the way (the first screen above has an inversion in it
  too)? Unchecked against a device.
- Bootloaders 1.x (`bootloader_main.bin`, the 1.1.0 updater) have not been
  booted; the firmware releases from before 6.1 need them.
- The retail model name "K1-14AM" is from the white-label release tag
  (`wl_k114wlfox_v2`) and the strings in the image (`K1-14WL-*`), not a
  board photo.
