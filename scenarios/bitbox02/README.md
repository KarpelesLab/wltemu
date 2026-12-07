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
| `restore.wlt` (draft) | as `pair.wlt` to the pairing, then `RestoreFromMnemonic`: "12 words" chosen, "abandon x11 about" typed on the device's trinary keyboard (each word confirmed, the last from the 128 that complete the checksum and confirmed twice), the device password typed twice and each confirmed with both sliders held | **stops** at the secure chip's `KDF`, which rsemu's ATECC608 does not model ([rsemu#194](https://github.com/KarpelesLab/rsemu/issues/194)): the device shows "Error SecureChip(210)" and answers a generic error, which is checked; the fingerprint and xpub checks against outscript wait for the fix |
| `sdcard.wlt` (draft) | as `pair.wlt` to the pairing, then the microSD card: the socket empty, a blank card pushed in and detected, the device's (empty) backup list; a backup of "abandon x11 about" written onto the card as the device writes one (`bitbox backup-put`), listed by the device with its id, time and name (the device checks the copy's checksum and that its directory is the seed's id), then `RestoreBackup`: "Restore backup?", "Name: Emu backup", the password typed twice | the device's answers (`check_sdcard`, `list_backups` with the id the host derived); **stops** at the same `KDF` as `restore.wlt` ("Could not restore backup / SecureChip(210)", a generic error) |

```sh
cd scenarios/bitbox02
wltemu script pair.wlt --out /tmp/bitbox-pair          # ~10 s virtual, ~20 s
wltemu script restore.wlt --out /tmp/bitbox-restore    # ~165 s virtual, ~7 min
wltemu script sdcard.wlt --out /tmp/bitbox-sdcard      # ~62 s virtual, ~100 s
```

No glyph font: the device's screens are checked through the host protocol
and saved as PNGs. The pairing code and the keyboard's layout come out of
the protocol and the firmware's rules, not off the screen.
