# BitBox02 / BitBox02 Nova

BitBox Swiss (formerly Shift Crypto). Firmware and bootloader are
Apache-2.0 (`BitBoxSwiss/bitbox02-firmware`), so reading them is
licence-safe; the work here is black-box first all the same (CLAUDE.md), and
this page says what was used.

## Status

| model | board | reaches | blocked on |
|---|---|---|---|
| `bitbox02` | rsemu's `bitbox02` machine (the SAMD51J20A, the ATECC608A provisioned as the factory leaves it, the SH1107 OLED, the sliders on the PTC), `machines/bitbox02.board` adding nothing yet | firmware 9.29.0 direct-booted reaches its UI and is driven on its sliders: the orientation screen, "See the BitBoxApp", pairing (the code shown and confirmed), a device name, `RestoreFromMnemonic` with the 12 words typed on the device and the password typed twice | the password stretch: the secure chip's `KDF` is not modelled ([rsemu#194](https://github.com/KarpelesLab/rsemu/issues/194)), so setting a password, restoring or creating a seed ends in "Error SecureChip(210)" |
| `bitbox02-nova` | none yet (the BitBox02 board runs it, with the wrong secure chip and screen) | — | OPTIGA Trust M wiring, the SSD1312 glass, DA14531 BLE protocol model |

Verified: `scenarios/bitbox02/pair.wlt` (passes), `bootloader.wlt` and
`bootloader-refuses.wlt` (pass: the published bootloader 1.0.1 verifies
and starts firmware 4.1.0, and refuses 9.29.0), `restore.wlt` (draft, to
the KDF), `sdcard.wlt` (draft: the microSD card detected and mounted, a
host-written backup listed and restored as far as the KDF); `tests/bitbox.rs` (a synthetic application; with
`WLTEMU_BITBOX02_BIN` the published image reaches the lit orientation
screen and a tap moves it on); unit tests in `src/wallet/bitbox.rs` (image
placement, factory chunks, the slider mapping) and `src/drive/bitbox.rs`
(framing, Noise both ways, the keyboard).

Save states (`Wallet::save_state`; the machine with the PTC's fingers and
the USB host): a synthetic application and firmware 9.29.0 (btconly,
direct boot) saved, loaded into a fresh board and run on match a straight
run bit for bit (`tests/save_state.rs`, `WLTEMU_BITBOX02_BIN`). A run with a
`bitbox` host session cannot be saved once it has paired: the channel's
keys are not kept.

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

- **Direct boot (lower fidelity)**, the default: the application at
  `0x10000` (the `.signed.bin` less its 588-byte header) and its first
  `0x400` bytes again at `0x0`, so the core starts in the application. The
  bootloader's work (verify the signatures, hand over) is not done.
- **The factory's flash**: what rsemu's `machines/bitbox02.machine` ("The
  image") lays out from BitBox's `src/flags.h` and `src/memory/`
  (Apache-2.0): the shared chunk at `0xe000` with the MCU's three key halves
  (zero), chunk 0 at `0xe8000` marked `factory_setup_done` with the other
  halves (the keys rsemu's board puts in the ATECC's slots 0-2, `0x00..0x5f`),
  chunk 1 at `0xea000` with the noise static key (`0x80..`) and salt root
  (`0x60..`). Without it the firmware finds the unit not set up. The keys are
  fixed and public, minted by the emulator for every unit alike; an emulated
  BitBox02 is not a wallet.
- **With a bootloader** (`bootloader` argument / `WLTEMU_BOOTLOADER`, the
  scenario's `bootloader` header): the bootloader at `0x0`, the
  application at `0x10000`, the factory chunks as above, and the signed
  header in the bootloader's **boot data**: the 8 KiB chunk at `0xf8000`
  (`FLASH_BOOTDATA_START` in `src/flags.h`, the same in 1.0.1), laid out as
  `boot_data_t` (`src/memory/memory_shared.h`; inside
  `src/bootloader/bootloader.c` in 1.0.1, the same fields): hardware
  version (2 bytes), `is_initialized` (`55 55`), then the header's 584
  bytes after its 4-byte magic, which are exactly the signing keys'
  version, the three signing keys (P-256, 64 bytes each), the root keys'
  three signatures over them, the firmware version and the signing keys'
  three signatures over the firmware (4 + 192 + 192 + 4 + 192), then
  `show_firmware_hash` (0). That is what the bootloader's USB upgrade
  (`OP_WRITE_SIG_DATA`) leaves. An unsigned image leaves the boot data
  erased, and the bootloader waits for an upgrade.

  **Seen working** (`scenarios/bitbox02/bootloader.wlt`): the published
  bootloader 1.0.1 (Bitcoin-only, 2019-09-11) verifies the published
  firmware-btc 4.1.0 (2019-09-25) on rsemu's PUKCC (ECDSA P-256) and SHA
  engines, two of three signatures at each level, and starts it (VTOR
  `0x10000`, the firmware's "Tap this side" in under 2 s). One flipped bit
  in the application keeps it in its own upgrade mode ("BitBox02 / Bitcoin
  only edition / BOOTLOADER", USB `03eb:2403`), as does firmware 9.29.0
  (`bootloader-refuses.wlt`): 9.29's bootloader hashes a sighash version
  and the product id with the firmware (`_firmware_hash`), 1.0.1 the
  version and the firmware alone, so newer images need a newer bootloader,
  and none after 1.0.1 is published as a binary. The 9.29 sources' own
  bootloader (`src/bootloader/`, with a `stage0`) is not built here.

  The bootloader draws upside down: the shared chunk's `upside_down` byte
  is erased (`0xFF`, which it takes for "upside down"); what a factory
  leaves there is open.

## The sliders

Two capacitive sliders, above and below the glass, on eight PTC Y lines
measured by ADC0 (rsemu's `samd51.adc`, "The PTC"; a 2 pF finger is a firm
touch). The firmware's scroller 1 is nodes 0-3 (Y26-Y29) and scroller 0
nodes 4-7 (Y30, Y31, Y20, Y21) (BitBox02 firmware `src/qtouch/qtouch.h`).
Which is above the glass and which way each runs is observed on 9.29: Y26
is the slider at the glass's top as rsemu's board bonds it, a finger at the
right of the upper slider takes the top-right action (the check mark), one
at the left of the lower slider the left group of the keyboard.

`InputEvent::Touch` on the 128 x 64 picture is a finger on a slider: `y <
32` the upper one, else the lower one; `x` the place along it. The finger is
shared between the two electrodes either side of the place (`slider_lines`).
Each slider has its own finger, so two contacts can be held at once (the
scenario's `touch X Y down` ... `touch X Y up`): the firmware's confirm
gesture for a password is both sliders held until the arrows meet.

The keyboard (`src/ui/components/trinary_input_char.c`): the letters on
offer split in three groups on the lower slider's thirds, a tap opens a
group, a group of one letter types it; for a recovery word only the letters
that continue some BIP-39 word are offered, a unique prefix is completed,
and the last word of a 12- or 18-word phrase is typed from the 128 (32)
that complete the checksum, then confirmed again
(`src/rust/bitbox02-rust/src/workflow/mnemonic.rs`). `drive::bitbox` follows
those rules (`bitbox type`, `bitbox word`, `bitbox words`).

## The host protocol

`drive::bitbox` speaks it natively (`bitbox` scenario steps,
docs/automation.md), from BitBox's Apache-2.0 sources: the Python library
(`py/bitbox02/bitbox02/communication/u2fhid/`, `bitbox_api_protocol.py`),
`src/hww.c`, `src/usb/usb_frame.h` and `messages/*.proto`.

- **Framing**: U2F-HID style 64-byte reports on the HWW interface: channel
  id, command `0xC1`, length, 57 bytes; continuation reports with a
  sequence number and 59 bytes.
- **Arbitration** (7.0 on): requests `00` new, `01` retry, `02` cancel, `03`
  reset; replies `00` ack + payload, `01` not ready (poll with retry), `02`
  busy, `03` nack. `i` alone is the device info, answered bare (version,
  platform, edition, unlocked, initialized).
- **Pairing**: `h`, then `H` with each handshake message of
  Noise_XX_25519_ChaChaPoly_SHA256 (prologue the protocol name), then `v`,
  polled while the device shows the pairing code (the handshake hash in base
  32, its first 20 characters) until it is confirmed on the device. Noise
  is written from the Noise Protocol Framework rev. 34 on purecrypto. The
  host's static key is fixed and its ephemeral keys and channel ids come
  from a counter, so a run is a pure function of its inputs.
- **Requests**: `n` + a protobuf `Request` (its oneof), encrypted; the
  `Response` decrypted and decoded (`SCHEMA` in `src/drive/bitbox.rs`).
- **Seen working on 9.29.0**: info, reset, pairing with confirmation,
  `device_info`, `device_name` (confirmed on the device),
  `restore_from_mnemonic` (to the KDF), `set_password` (to the KDF).

## USB interfaces and U2F

Seen on 9.29.0 (`scenarios/bitbox02/usb-interfaces.wlt`, `usb interfaces`):
the multi edition's configuration has two HID interfaces (`03/00/00`), the
Bitcoin-only edition's one; the HWW protocol answers on interface #0 in
both (the multi edition's info says `edition=0`). The second is U2F/FIDO
(`src/usb/usb.c` builds it with `APP_U2F`, multi only). It is enumerated,
not exercised: the host moves packets on one interface's endpoints, and a
U2F exchange (`U2FHID_INIT` on #1, a register and an authenticate) is not
written. Whose report descriptor says FIDO (usage page `0xF1D0`) is not
read either (the host does not fetch HID report descriptors).

## The microSD card

The socket is rsemu's SDHC0 (`samd51.sdhc`, an `sd.card` in slot `sdhc0`);
the firmware (`src/sd.c`, ASF4's `sd_mmc`, Apache-2.0) detects a card on
**PA01** at level 0 (`PIN_SD_CD` in `src/platform/bitbox02_pins.h`, the
level in `src/sd_mmc/sd_mmc_start.c`), with the pin's pull off, so
`machines/bitbox02.board` wires the card's active-low `cd` to PA01 with a
pull-up [?] (the level the detect needs; not read off a schematic). PA02
(`PIN_SD_PWON`, the card's power) is driven high and not modelled. The
`card` steps (`card insert blank`, a 32 MiB FAT32 card) and
`Wallet::insert_card` push a card in.

STOP-GAP ([rsemu#198](https://github.com/KarpelesLab/rsemu/issues/198)):
rsemu 0.0.28's `samd51j20a` socket card has no `size`, so it holds 512
KiB and takes no larger image, and `bitbox02` (which `extends` it) cannot
change that. `src/wallet/bitbox.rs` composes the board on `samd51j20a`
with the card given 32 MiB and rsemu's `bitbox02` body spliced in from its
catalog at run time.

**Backups** (`src/rust/bitbox02-rust/src/backup.rs`, `messages/backup.proto`,
Apache-2.0): a directory `bitbox02/<id>` with three copies of one protobuf
`Backup`, named `backup_<Mon>_<YYYY-MM-DD>T<HH-MM-SS>Z_<n>.bin`; `<id>` is
HMAC-SHA256 (key "backup") of the seed (the BIP-39 entropy) padded to 32
bytes, hex; each copy carries a SHA-256 checksum over its fields
(`drive::bitbox::backup` writes one, `bitbox backup-put`). Seen on 9.29.0:
`check_sdcard` false then true once a card is in; `list_backups` empty on a
blank card, then the host-written backup with its id, time and name (so the
firmware mounted the FAT32 card, read the three copies, and accepted the
checksum and the id); `restore_backup` shows "Restore backup?", the backup's
name, the password keyboard, and stops at the KDF ("Could not restore
backup / SecureChip(210)"). Making a backup (`create_backup`) needs a seed,
so the KDF, first.

## Board wiring

rsemu's `bitbox02` machine has it, with its sources (BitBox02 firmware
`src/platform/bitbox02_pins.h`, `driver_init.c`, `src/atecc/atecc.c`):

| what | where |
|---|---|
| OLED | SH1107, 128 x 64, on SERCOM3's SPI (PA16 SCK, PA17 MOSI), chip select PA19, D/C PB17, reset PB16; the glass's top row on COM96 |
| secure chip | ATECC608A at `0x60` on SERCOM5's I2C, its configuration zone the firmware's `_configuration`, both zones and slots 0-2 locked; the wake pulse bit-banged on SDA (PA23) |
| sliders | ADC0's PTC, Y20, Y21, Y26-Y31 |
| USB | the device port on bus `usb` (HWW HID interface; the host here uses the first interface's endpoints) |
| microSD | SDHC0 (PA08 CMD, PA09-PA11 and PB10 data, PB11 clock), card detect PA01 active low, power PA02 (see *The microSD card*) |

## Not modelled / open questions

- The secure chip's `KDF` (rsemu#194): the password stretch needs it, so
  setting a password, restoring and creating a seed stop there.
- The microSD card detect's pull-up (PA01) is assumed, not read off a
  schematic; `create_backup` waits for the KDF.
- The bootloader path: where a bootloader expects the signing header and
  the boot data it leaves the firmware.
- U2F: speaking it on interface #1 (and reading the report descriptors).
- What a factory leaves in the shared chunk's `auto_enter` and
  `upside_down` bytes (erased here, so a bootloader draws upside down).
- The catalog lists the newest 100 releases of the repository and needs
  GitHub's asset digests, which 2019 assets lack: firmware before ~9.x and
  the bootloaders are fetched by hand (`scenarios/bitbox02/README.md`).
- The keys a factory writes are fixed for every emulated unit (rsemu's
  board carries them in its ATECC configuration); minting them per machine
  seed would need the ATECC's slots set from the board too.
- Attestation (`a`): not exercised; the factory never wrote an attestation
  key or certificate here, so a host checking it would refuse the unit.
- The U2F interface (multi edition) is not spoken.
- Nova: the DA14531 BLE co-processor at its UART protocol (as OneKey's BLE
  model), the OPTIGA Trust M on I2C, the SSD1312 glass.
