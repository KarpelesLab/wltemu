# BitBox02 / BitBox02 Nova

BitBox Swiss (formerly Shift Crypto). Firmware and bootloader are
Apache-2.0 (`BitBoxSwiss/bitbox02-firmware`), so reading them is
licence-safe; the work here is black-box first all the same (CLAUDE.md), and
this page says what was used.

## Status

| model | board | reaches | blocked on |
|---|---|---|---|
| `bitbox02` | rsemu's `bitbox02` machine as rsemu ships it (the SAMD51J20A, the ATECC608A provisioned as the factory leaves it, the SH1107 OLED, the sliders on the PTC, the microSD socket), `machines/bitbox02.board` adding nothing yet | firmware 9.29.0 direct-booted, driven on its sliders: pairing, a device name, `RestoreFromMnemonic` through to the end (the password stretched with the ATECC608's `KDF`, rsemu 0.0.29), a microSD backup restored, onboarding with a backup, messages and transactions signed | — |
| `bitbox02-optiga` | the same board with rsemu's OPTIGA Trust M V3 in the ATECC608's place (`machines/bitbox02-optiga.board`: `drop object atecc`, rsemu 0.0.30), the flash saying so | firmware 9.29.0 restores a seed through to the end (the password stretched on the OPTIGA), derives the BIP-84 vector's fingerprint, xpub and address; signs messages and transactions (*Signing*); the optional passphrase, typed on the device at unlock (*The passphrase*); the multi edition speaks U2F on its second interface (*U2F*) | — |
| `bitbox02-nova` | the OPTIGA board plus the Nova's SSD1312 glass, its SPI NOR, with the BLE image in its first slot, and the DA14531 on SERCOM0's link (`machines/bitbox02-nova.board`; a protocol-level stand-in, *BitBox02 Nova*), the flash saying "BitBox02 Plus" | firmware 9.29.0 (Nova, btconly) starts, loads its image into the DA14531 and answers its requests, pairs over USB (the DA14531 powered down then), restores a seed and derives the BIP-84 vector's keys | no radio, so no Bluetooth host; the SERCOM's CTS not modelled (RTS/flow control is, rsemu 0.0.31, [rsemu#226](https://github.com/rsemu/rsemu/issues/226)) |

Re-run on rsemu 0.0.31 (2026-12-10, firmware 9.29.0) with the DA14531's
one-byte pacing gone (the SERCOM's RTS/CTS handshaking, rsemu#226, *BitBox02
Nova*): all seventeen scenarios pass, with the same virtual times as on
0.0.30 below (`nova.wlt` 9 s, `nova-restore.wlt` 156 s, `restore.wlt`
168 s, `u2f-optiga.wlt` 167 s, ...).

Re-run on rsemu 0.0.30 (2026-12-10, firmware 9.29.0; host times on a
machine loaded about 80 deep, so slow): all seventeen scenarios pass,
with the rsemu#207 pauses gone and the Nova on its SSD1312 and the SERCOM
link. `pair.wlt` (10 s virtual), `restore.wlt` (168 s), `sdcard.wlt`
(63 s), `onboarding.wlt` (66 s), `sign-message.wlt` (179 s), `sign-btc.wlt`
(177 s), `bootloader.wlt` (2 s), `bootloader-refuses.wlt` (4 s),
`usb-interfaces.wlt` (4 s); `restore-optiga.wlt` (156 s),
`onboarding-optiga.wlt` (53 s), `passphrase-optiga.wlt` (213 s),
`sign-btc-optiga.wlt` (165 s), `sign-message-optiga.wlt` (167 s),
`u2f-optiga.wlt` (167 s); `nova.wlt` (9 s), `nova-restore.wlt` (156 s,
`bitbox words`' pace).

Re-run on rsemu 0.0.29 after the ATECC608 unit moved onto rsemu's own
`bitbox02` machine (2026-12-08, firmware 9.29.0, all pass; host times on
a loaded machine): `pair.wlt`, `sdcard.wlt` (63 s virtual), `restore.wlt`
(168 s virtual), `onboarding.wlt` (66 s), `sign-message.wlt` (179 s),
`sign-btc.wlt` (177 s); `onboarding-optiga.wlt` (53 s); `nova.wlt` (9 s),
`nova-restore.wlt` (162 s); `tests/bitbox.rs` with the published image,
`tests/save_state.rs`.

Verified (model `bitbox02-optiga`, firmware 9.29.0, rsemu 0.0.28 then
0.0.29, 2026-12-08, all pass): `restore-optiga.wlt` (273 s host, 168 s virtual),
`sign-message-optiga.wlt` (292 s), `sign-btc-optiga.wlt` (283 s),
`onboarding-optiga.wlt` (112 s), `passphrase-optiga.wlt` (366 s host,
213 s virtual), `u2f-optiga.wlt` (multi edition, 303 s, 167 s virtual); `nova.wlt` (15
s), `nova-restore.wlt` (257 s, 162 s virtual). The OPTIGA scenarios type the device
password `123456` on the digits keyboard the OPTIGA unit opens on (`bitbox
pin`). Model `bitbox02`:
`scenarios/bitbox02/pair.wlt` (passes), `bootloader.wlt` and
`bootloader-refuses.wlt` (pass: the published bootloader 1.0.1 verifies
and starts firmware 4.1.0, and refuses 9.29.0), and on rsemu 0.0.29 (the ATECC608's `KDF`, rsemu#194): `restore.wlt`
(`restore.inc`; 307 s, 168 s virtual; fingerprint, xpub and address),
`sdcard.wlt` (97 s: a host-written backup listed and restored, the
fingerprint of its words checked), `onboarding.wlt` (102 s),
`sign-message.wlt` (271 s), `sign-btc.wlt` (318 s). The ATECC unit's
device password is `wltemu` (it opens on lowercase). On 0.0.29
`onboarding.wlt` and `sign-message.wlt` paused 500 ms once for rsemu#207
(*The sliders*); not since 0.0.30. `tests/bitbox.rs` (a synthetic application; with
`WLTEMU_BITBOX02_BIN` the published image reaches the lit orientation
screen and a tap moves it on); unit tests in `src/wallet/bitbox.rs` (image
placement, factory chunks, the slider mapping), `src/wallet/bitbox/da14531.rs`
(the framing against BitBox's vector, the boot ROM's exchange),
`src/drive/bitbox.rs` (framing, Noise both ways, the keyboard and its
modes) and `src/drive/bitbox/u2f.rs` (APDUs, attestation and assertion
checks).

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
those rules (`bitbox type`, `bitbox pin`, `bitbox word`, `bitbox words`).

A long request (a restore typed on the device) was sensitive to the tap
pace through [rsemu#207](https://github.com/rsemu/rsemu/issues/207),
fixed in rsemu 0.0.30: at
some timings one of the host's 200 ms polls is acknowledged by the USB
controller but never reaches the firmware, which cancels the request after
500 ms without a packet (`USB_OUTSTANDING_OP_TIMEOUT_MS`) and goes back to
its logo. `bitbox words`' pace passes on the BitBox02 and loses a poll on
the Nova; with a 500 ms pause after each word it is the other way round.
`nova-restore.wlt` types its words one by one with the pause. rsemu
diagnosed it as a transaction landing between ASF4 arming a bank and the
HID code recording it, and fixed the USB block to NAK a transaction whose
bank was not ready since its token (35f7eaef); that fix is on rsemu's
master, not in 0.0.29. On 0.0.30 (2026-12-10) the pauses are gone and
`nova-restore.wlt` types its words with `bitbox words`: every scenario
passes at the plain pace.

A password or passphrase keyboard has modes (`keyboard_switch.c`,
`trinary_input_string.c`): lowercase, uppercase, digits, and for the
passphrase the special characters (two to a group); a tap in the upper
slider's middle third (the "ABC" / "123" / "&?+" / "abc" label) moves to
the next, and the mode stays until switched again. Which one it opens on
is the firmware's (`workflow/password.rs`): the passphrase lowercase, the
device password lowercase on an ATECC unit and **digits on an OPTIGA unit**
(`default_to_digits`). `bitbox type` starts from lowercase, `bitbox pin`
from digits; both switch as the text needs (letters and digits; the
special characters are not typed).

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
  from a counter, so a run is a pure function of its inputs. A device
  that kept the host's static key from an earlier confirmation answers the
  third handshake message with `00` (no confirmation needed,
  `hww/noise.rs`), and the host then goes on without `v`, as the
  BitBoxApp does (`paired known=true`).
- **Requests**: `n` + a protobuf `Request` (its oneof), encrypted; the
  `Response` decrypted and decoded (`SCHEMA` in `src/drive/bitbox.rs`).
- **Seen working on 9.29.0**: info, reset, pairing with confirmation,
  `device_info`, `device_name` (confirmed on the device),
  `restore_from_mnemonic`, `set_password`, `create_backup`,
  `restore_backup`, `btc_pub`, `btc` signing, `set_mnemonic_passphrase_enabled`,
  `unlock`.

## The OPTIGA Trust M (later BitBox02s, the Nova)

The firmware drives one secure chip or the other by the shared chunk's
`securechip_type` byte (`src/memory/memory_shared.h`: `0x01` OPTIGA, erased
ATECC; `memory_get_securechip_type`), and reports it in `device_info`
(`OPTIGA_TRUST_M_V3`). That BitBox02 units were built with the OPTIGA is
taken from the firmware supporting it on the BitBox02 platform and the
`securechip_model` field; which units, and from when, is not established
[?]. `bitbox02-optiga` is that unit; the Nova has it too.

The part: rsemu's `infineon.optiga` (V3) at **0x30** on SERCOM5's I2C
(`src/optiga/pal/pal_ifx_i2c_config.c`; its VDD and reset pins are not
driven), the ATECC608 taken out of rsemu's `bitbox02` body. Shipped as
BitBox's factory set-up leaves it (`src/optiga/optiga.c`,
`_factory_write_config`): the platform binding secret in `0xE140` is the
MCU's I/O protection key (what `pal_os_datastore.c` reads from the flash:
`0x00..0x1f` with these factory chunks), the counter `0xE120` at 0 with its
threshold 590000, `0xF1D1` zeroed, and the metadata of every object the
factory configures, life cycle operational. The keys (`0xE200`, `0xE0F1`,
the password objects) and the write-protected HMAC objects of config v1
the production firmware makes itself, as on a device. Production builds do
not verify the metadata (`VERIFY_METADATA` is off with `NDEBUG`), so the
factory's metadata bytes are copied from the source, not checked by a run.

Seen on 9.29.0 (`restore-optiga.wlt`): the shielded connection comes up
(pre-shared secret), `device_info` reports `OPTIGA_TRUST_M_V3` with 590000
increments, `RestoreFromMnemonic` with the password typed twice ends in
`success` (589999 left), and the fingerprint (`73c5da0a`), the BIP-84
account xpub and `bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu` are the
BIP-84 vector's, checked by outscript.

## BitBox02 Nova

Same MCU and pins (`bitbox02_pins.h` serves both platforms). On top of the
OPTIGA board, `machines/bitbox02-nova.board` and the shared chunk:

- `platform` = `0x01` ("BitBox02 Plus"): the firmware then also brings up
  the SPI NOR, the UART to the DA14531 and the Bluetooth code paths;
  `info` says platform 2.
- the **SPI NOR** on SERCOM4 (PA12 SCK, PA13 MISO, PA15 MOSI, CS PA14), 2
  MiB (`SPI_MEM_MEMORY_SIZE`): rsemu's `flash.spinor` (W25Q command set)
  with a Macronix JEDEC id [?] (the part is MX25-class by the pin names).
  Without it the firmware's first status poll (`spi_mem_protected_area_lock`,
  WIP set on an empty bus) never ends and the screen stays black.
- the **BLE image** and its metadata, as BitBox's factory leaves them
  (`src/factorysetup.c`, `_setup_ble`): the image in the SPI NOR's first
  32 KiB slot, its SHA-256 as the allowed hash, its size and XOR checksum,
  `ble_active_index` 0; an identity resolving key and identity address
  (minted, fixed for every emulated unit; the address's top bits set as
  `memory_reset_hww` sets them). The image is **a stand-in minted by the
  emulator** (`da14531::stand_in_image`: a tag, and the version record
  the MCU reads at `0x110`, metadata version 1, firmware version 0), not
  BitBox's BLE firmware, which is not run and not in this repository. So
  `device_info` reports Bluetooth enabled, the stand-in's hash and version
  "0".
- the **DA14531** on SERCOM0's UART (PA04 TX, PA05 RX, PA06 RTS, PA07
  CTS; SERCOM0 replaced by one on the link `ble`, rsemu 0.0.30's `replace
  object` and SERCOM `link`, [rsemu#204](https://github.com/rsemu/rsemu/issues/204)): `bitbox.da14531`
  (`src/wallet/bitbox/da14531.rs`), **a protocol-level model, a
  shortcut**, from the MCU's side of the line in BitBox's Apache-2.0
  sources (`src/da14531/`, `src/rust/bitbox-framed-serial-link`,
  `src/rust/bitbox-da14531`, `main_loop.rs`):
  - its **boot ROM's UART boot**: `STX` every 10 ms [?] until the MCU
    answers `SOH` and the length; `ACK`; the image; its XOR; the MCU's
    `ACK` (the steps of Renesas AN-B-072 [?], which is what the MCU's
    loader expects). The MCU's loader checks the XOR against the one it
    keeps for the slot;
  - **BitBox's BLE application**, stood in for: the framed link (`7E`,
    type, length, payload, CRC-16/ARC, `7E`, with `7E`/`7D` escaped, and
    `02` too [?], which the MCU would take for a rebooted chip); once
    started it asks for the identity address, the IRK, the bond database,
    the device name and the product string [?] (order and set assumed:
    every request the MCU answers) and reports "advertising"; it answers
    the MCU's status request, stops at its power-down and goes back to the
    ROM at its reset. No radio: no central connects, pairs or sends HWW
    data. The model is end `b` of the link; its state and the bytes on the
    line go in save states, and the SERCOM times each character on the
    wire. The firmware runs SERCOM0 with RTS/CTS
    (`CONF_SERCOM_0_USART_TXPO 2`, PA06/PA07 on PAD2/PAD3), so on the
    board the chip waits while the MCU's receive buffer is full. rsemu
    0.0.31's SERCOM does that on the link
    ([rsemu#226](https://github.com/rsemu/rsemu/issues/226), fixed): with
    `TXPO` = 2 a byte stays on the link while the receive buffer and the
    shift register are full (DS60001507 §34.6.3.2), and its RTS level is
    wired to PA06's function D. So the model writes what it has queued at
    once, as the chip does: the six requests it sends after it starts (51
    bytes back to back, ~0.6 s after power-on) are all answered (checked
    2026-12-10 on 0.0.31, `nova.wlt`'s `diag`). Until 0.0.30 the link had
    no handshaking, the burst was overrun, and the model put one byte on
    the line at a time (a stop-gap, gone). CTS is not modelled (a link has
    no wire for it): the MCU never waits for the chip.
- The **SSD1312** (`variant = "ssd1312"`,
  [rsemu#202](https://github.com/rsemu/rsemu/issues/202)) in the SH1107's
  place, the shared chunk's `screen_type` (`SHARED + 2`) at `0x01`: the
  firmware's right-way-up frames (`src/ui/oled/ssd1312.c`: `A0h`, `C8h`)
  are upright only on glass whose top row is the last common, which
  rsemu 0.0.30 describes with `com-flip = true`
  ([rsemu#208](https://github.com/rsemu/rsemu/issues/208)); the Nova's
  fragment `replace`s rsemu's `oled` with it, same bus and wires. The
  screens of `nova.wlt` and `nova-restore.wlt` read upright (the
  orientation screen's upper "Tap this side" upside down, as on the
  device).

Seen (`nova.wlt`, `diag`): the Nova firmware (9.29.0 btconly) answers the
DA14531's `STX`, sends the 512-byte image, checks its XOR and starts it;
answers the identity address (6 bytes), the IRK (16), the bond database
(none), sends its name ("BitBox OFIF" on 0.0.30, "BitBox SCFL" in the 0.0.29 run; why it changed was not looked into) and product string
(`{"p":"bb02p-btconly","v":"v9.29.0"}`); powers it down when the USB host
first speaks; pairs over USB and answers `device_info` with
`OPTIGA_TRUST_M_V3` and Bluetooth enabled. `nova-restore.wlt`: the restore
of `restore-optiga.inc` on the Nova (its words typed one by one with a
no longer typed one by one: rsemu#207 is fixed in 0.0.30, *The
sliders*), then the BIP-84 vector's
fingerprint, xpub and address.

## Signing

Native, from BitBox's Apache-2.0 sources (`messages/btc.proto`; the
Python library's `btc_sign` and `btc_sign_msg`), on `bitbox02-optiga`
after a restore (and on `bitbox02` since rsemu 0.0.29: `sign-message.wlt`,
`sign-btc.wlt`):

- **Messages**: `Request.btc` with `sign_message` (coin, P2WPKH at
  m/84'/0'/0'/0/0, the text), no anti-klepto host nonce, so the device
  signs with its own nonce. It shows "Sign message / Coin: Bitcoin" (tap),
  the address (tap), the message, confirmed by the **gesture** (both
  sliders held at their right ends until the arrows meet,
  `src/ui/components/confirm_gesture.c`); the answer is `r ‖ s ‖ recid`,
  which the scenario turns into a Base64 signature (header 31 + recid) and
  `btc message` verifies against `bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu`.
- **Transactions** (`drive::bitbox::sign`, `bitbox sign-tx`): `btc_sign_init`
  (one P2WPKH account), then whatever `BTCSignNextResponse` asks: each input
  (twice), for each input its previous transaction (`prevtx_init`,
  `prevtx_input`, `prevtx_output`: 9.29 asks for it on segwit v0 inputs too),
  each output (external by type and hash, change by keypath); the last
  input's second answer comes back as `DONE` with its signature. The device
  shows "0.00090000 BTC / bc1q njg0 jd82 28a..." (tap) and "Total
  0.00091000 BTC / Fee 0.00001000 BTC" (the gesture). The host assembles
  the witnesses (DER + `SIGHASH_ALL`, the key derived from the account
  xpub) and `btc tx` verifies the result under Core's script rules.

**Onboarding** (`onboarding-optiga.wlt`): `SetPassword` with 32 bytes of
host entropy, the password typed twice; `CreateBackup` onto a blank card:
"Is today? / Tue 2023-11-14" (tap), "Create backup?" (the gesture). The
host reads the card's backup back (`bitbox backup-read`: checksum, the
directory's id, every copy alike, re-encoded byte for byte) and the
fingerprint of its words is the device's.

Not scripted yet: taproot and multisig.

## The passphrase

`passphrase-optiga.wlt`, from BitBox's Apache-2.0 sources
(`hww/api/set_mnemonic_passphrase_enabled.rs`, `hww/api/unlock.rs`,
`workflow/unlock.rs`, `messages/keystore.proto`): after the restore,
`set_mnemonic_passphrase_enabled enabled=true` ("Enable / Optional
passphrase", the gesture). The unit is power-cycled (`power cycle`): it
comes back locked, and the host, whose static key the device kept, pairs
without a confirmation. `Unlock` (inside the channel, 9.28 on): "Enter
password" (`bitbox pin`, the gesture), answered `PASSPHRASE_PENDING`
(state 0, which proto3 leaves out); "Optional passphrase" with TREZOR
typed on the device (one switch to uppercase, `bitbox type TREZOR`; the
gesture); `UnlockContinue` answered `PASSPHRASE_ENTERED`, then
`UnlockContinue` again while the device asks "You will be asked to
visually confirm your passphrase now." (tap) and shows "Confirm / TREZOR"
(the gesture), answered `DONE`. The passphrase wallet's fingerprint
(`b4e3f5ed`), BIP-84 account xpub and first address
(`bc1qv5rmq0kt9yz3pm36wvzct7p3x6mtgehjul0feu`) are then checked by
outscript with passphrase TREZOR. The host-entry branch
(`request_host_entry`, `UnlockHostInfo`) is not scripted.

## USB interfaces and U2F

Seen on 9.29.0 (`scenarios/bitbox02/usb-interfaces.wlt`, `usb interfaces`):
the multi edition's configuration has two HID interfaces (`03/00/00`), the
Bitcoin-only edition's one; the HWW protocol answers on interface #0 in
both (the multi edition's info says `edition=0`). The second is U2F/FIDO
(`src/usb/usb.c` builds it with `APP_U2F`, multi only).

**U2F** (`u2f-optiga.wlt`, model `bitbox02-optiga`, the multi edition):
spoken natively (`drive::bitbox::u2f`), from the FIDO U2F HID Protocol and
Raw Message Formats v1.2 and BitBox's `src/u2f.c` (Apache-2.0). The seed
is restored over #0 (the multi edition asks "Is now?" before "How many
words?"); `usb select 1` moves the host onto #1's endpoints
(`Wallet::usb_select_interface`); `U2FHID_INIT` on the broadcast channel
gets a channel (interface version 2, device version 9.29.x); `REGISTER`
for the application id `https://wltemu.example` is answered `6985` while
the device shows "U2F register" and the site as four BIP-39 words
(`rust_u2f_app_string`), the host sending it again every 200 ms as a
browser does, until the check mark is tapped; the answer's attestation
signature verifies under the P-256 key of the certificate it carries.
Two `AUTHENTICATE`s ("U2F auth", tapped) each verify under the registered
key, with user presence set and the counter climbing from the restore's
timestamp (`hww/api/restore.rs` sets it so: 1700000001, 1700000002).
The certificate and attestation key are the firmware's own, compiled in
(`U2F_ATT_CERT`, `U2F_ATT_PRIV_KEY`), so this is what a real unit returns.
Whose report descriptor says FIDO (usage page `0xF1D0`) is not read (the
host does not fetch HID report descriptors).

## The microSD card

The socket is rsemu's SDHC0 (`samd51.sdhc`, an `sd.card` in slot `sdhc0`);
the firmware (`src/sd.c`, ASF4's `sd_mmc`, Apache-2.0) detects a card on
**PA01** at level 0 (`PIN_SD_CD` in `src/platform/bitbox02_pins.h`, the
level in `src/sd_mmc/sd_mmc_start.c`), with the pin's pull off. rsemu's
`bitbox02` machine (0.0.29) wires the socket's `cd` to PA01 itself, driven
high while the socket is empty and low with a card in. PA02
(`PIN_SD_PWON`, the card's power) is driven high and not modelled. The
`card` steps (`card insert blank`, a 32 MiB FAT32 card) and
`Wallet::insert_card` push a card in.

The socket starts empty, as rsemu's `bitbox02` ships it (`sd-size` 0),
and the card is the size of what goes through the door (rsemu 0.0.29,
[rsemu#198](https://github.com/rsemu/rsemu/issues/198); `card insert
blank` and `Wallet::insert_card` put in a 32 MiB card). The stop-gap that
composed the board on `samd51j20a` to give the socket a 32 MiB card by an
edit is gone: the ATECC608 unit is rsemu's `bitbox02` machine itself, our
fragment after its body (`src/wallet/bitbox.rs`, `board_source`). The
OPTIGA boards are still composed on `samd51j20a` with rsemu's `bitbox02`
body less its ATECC608, since a board cannot take an object out of the
machine it extends; the Nova also edits SERCOM0's port (*BitBox02 Nova*).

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
name, the password keyboard, and, with the ATECC608's `KDF` (rsemu
0.0.29), restores it (`sdcard.wlt`: the fingerprint is the backup words').
`create_backup` writes one the host reads back (`onboarding.wlt`,
`onboarding-optiga.wlt`).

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

- Which BitBox02 units carry the OPTIGA [?].
- The Nova's DA14531 is a protocol-level stand-in: the order and set of
  its start-up requests [?], its `STX` period [?], escaping `02` [?]; its
  image is a minted stand-in, so `device_info`'s BLE version and hash are
  not a real unit's. No radio. The SERCOM's CTS input is not modelled
  (RTS is, rsemu 0.0.31).
- The bootloader path: where a bootloader expects the signing header and
  the boot data it leaves the firmware.
- U2F's HID report descriptors are not read.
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
- The passphrase entered on the host (`UnlockContinue
  request_host_entry`, `UnlockHostInfo`) is not scripted.
