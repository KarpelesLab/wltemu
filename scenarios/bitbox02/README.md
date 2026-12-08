# BitBox02 scenarios

The published BitBox02 firmware (`firmware-bitbox02-btconly.v9.29.0.signed.bin`,
Apache-2.0) direct-booted on rsemu's `bitbox02` board, the unit
factory-installed (docs/wallets/bitbox02.md). The image is fetched into
wltemu's cache by `image fw:9.29.0` (GitHub release, SHA-256 from the API);
`--image PATH` uses a local file. Never commit images.

The host is the scenario's own (`bitbox` steps, `wltemu::drive::bitbox`):
U2F-HID framing on the device's HID interface, the HWW arbitration layer,
the Noise_XX handshake with the pairing code confirmed on the device, and
protobuf requests over the encrypted channel. No BitBoxApp, no Python.

| scenario | what it proves | check |
|---|---|---|
| `pair.wlt` | first start (the orientation screen, a tap on the lower slider), the unencrypted device info, a session reset, the Noise handshake, the pairing code confirmed on the upper slider, a device name set over the channel and confirmed on the device | the device info before and after (`name=Emu`), the outcomes of each request |
| `restore.wlt` | `restore.inc`: as `pair.wlt` to the pairing, then `RestoreFromMnemonic`: "12 words" chosen, "abandon x11 about" typed on the device's trinary keyboard (each word confirmed, the last from the 128 that complete the checksum and confirmed twice), the device password `wltemu` typed twice and each confirmed with both sliders held, stretched with the ATECC608's `KDF` (rsemu 0.0.29, rsemu#194) | the fingerprint, the BIP-84 account xpub and first address, derived again by outscript |
| `onboarding.wlt`, `sign-message.wlt`, `sign-btc.wlt` | the OPTIGA scenarios of the same names on the ATECC608 unit (`restore.inc`; the password on the lowercase keyboard); the first two pause 500 ms once, where at the plain pace a host poll is lost (rsemu#207; the fix is on rsemu's master, not in 0.0.29, and without the pause `onboarding.wlt` still fails on 0.0.29) | as theirs |
| `sdcard.wlt` | as `pair.wlt` to the pairing, then the microSD card: the socket empty, a blank card pushed in and detected, the device's (empty) backup list; a backup of "abandon x11 about" written onto the card as the device writes one (`bitbox backup-put`), listed by the device with its id, time and name (the device checks the copy's checksum and that its directory is the seed's id), then `RestoreBackup`: "Restore backup?", "Name: Emu backup", the password typed twice | the device's answers (`check_sdcard`, `list_backups` with the id the host derived), `success`, and the restored seed's fingerprint against the backup's words |
| `restore-optiga.wlt` | model `bitbox02-optiga` (the OPTIGA Trust M in the ATECC608's place): `restore-optiga.inc` restores "abandon x11 about" as `restore.wlt` does, through to `success` (the password stretched on the OPTIGA; the device password `123456`, typed on the digits keyboard the OPTIGA unit opens on, `bitbox pin`) | the fingerprint, the BIP-84 account xpub and first address, derived again by outscript (`btc fingerprint`, `btc xpub`, `btc address`) |
| `sign-message-optiga.wlt` | the same restore, then `BTCRequest.sign_message` for m/84'/0'/0'/0/0, read on the device ("Sign message / Coin: Bitcoin", the address, the message) and confirmed by the gesture (both sliders held at their right ends) | the signature recovers to `bc1qcr8te4kr609gcawutmrza0j4xv80jy8z306fyu` (`btc message`) |
| `sign-btc-optiga.wlt` | the same restore, then `bitbox sign-tx`: one input of 100000 sat, 90000 out, 9000 change, the device asked for its previous transaction; "0.00090000 BTC / bc1q njg0...", then "Total 0.00091000 BTC / Fee 0.00001000 BTC" confirmed by the gesture | the signed transaction verifies under Bitcoin Core's script rules, BIP-143, and pays what it should (`btc tx`) |
| `onboarding-optiga.wlt` | a new wallet: `SetPassword` (host entropy), the password typed twice, `CreateBackup` onto a blank microSD card | the card's backup read back by the host (`bitbox backup-read`); its words' fingerprint is the device's |
| `passphrase-optiga.wlt` | the same restore, then `set_mnemonic_passphrase_enabled` (the gesture), a power cycle, pairing again without a confirmation (the device knows the host), `Unlock`: the device password, then the passphrase TREZOR typed on the device (one switch to uppercase), shown back and confirmed | the passphrase wallet's fingerprint, BIP-84 account xpub and first address, derived by outscript with passphrase TREZOR |
| `u2f-optiga.wlt` | the multi edition: the restore (it asks "Is now?" first), then `usb select 1` and U2F: `U2FHID_INIT`, `REGISTER` for `https://wltemu.example` confirmed on the device ("U2F register"), two `AUTHENTICATE`s ("U2F auth") | the attestation signature under the certificate's P-256 key, each assertion under the registered key, user presence |
| `nova.wlt` | model `bitbox02-nova`: the Nova firmware starts, loads its BLE image into the DA14531 stand-in and answers its requests (`diag`), pairs, and answers `device_info`; the DA14531 is powered down when USB speaks | `info` platform 2, `OPTIGA_TRUST_M_V3`, Bluetooth enabled |
| `nova-restore.wlt` | model `bitbox02-nova`: the restore of `restore-optiga.inc` on the Nova, its words typed one by one with a pause (`bitbox words`' pace loses a host poll on this board, rsemu#207) | the fingerprint, BIP-84 account xpub and first address (outscript) |
| `usb-interfaces.wlt` | the multi edition (`fw:firmware-bitbox02-multi.v9.29.0.signed.bin`) enumerates two HID interfaces, HWW on #0 and U2F on #1, and the host's session answers on #0 | `usb interfaces 03 2`; the info's `edition=0` (the Bitcoin-only edition has one interface and `edition=1`) |
| `bootloader.wlt` | a real boot: the published bootloader 1.0.1 (Bitcoin-only) verifies the published firmware-btc 4.1.0 (its signing keys against the root keys, the firmware against the signing keys) and starts it | the firmware's own screens ("Tap this side", then "See the BitBox App"), by hash |
| `bootloader-refuses.wlt` | bootloader 1.0.1 with firmware 9.29.0: the signatures do not verify under it, so it stays in its upgrade mode | the bootloader's screen, by hash |

The bootloader scenarios need two 2019 files the catalog cannot list (its
GitHub listing is the newest 100 releases, and GitHub gives no digest for
assets that old). Fetch them into the gitignored `fw/` and check them:

```sh
mkdir -p fw/bitbox02 && cd fw/bitbox02
gh release download firmware-btc-only/v4.1.0 -R BitBoxSwiss/bitbox02-firmware -p 'firmware-btc.v4.1.0.signed.bin'
gh release download bootloader/v1.0.1 -R BitBoxSwiss/bitbox02-firmware
shasum -a 256 *
# 8ffb1a055d10e9ade4940ef7c22d5f9513d4bee9f751eb953f1f24f6ae53807c  bootloader_1.0.1_btconly.bin
# 6c32bff2f86953896f7257f86d962d44928a6bac89e3f6589fd2fbeac2c17bad  firmware-btc.v4.1.0.signed.bin
```

```sh
cd scenarios/bitbox02
wltemu script pair.wlt --out /tmp/bitbox-pair          # ~10 s virtual, ~20 s
wltemu script restore.wlt --out /tmp/bitbox-restore    # ~165 s virtual, ~7 min
wltemu script sdcard.wlt --out /tmp/bitbox-sdcard      # ~62 s virtual, ~100 s
wltemu script bootloader.wlt --out /tmp/bitbox-boot     # ~2 s virtual, ~9 s
```

No glyph font: the device's screens are checked through the host protocol
and saved as PNGs. The pairing code and the keyboard's layout come out of
the protocol and the firmware's rules, not off the screen.
