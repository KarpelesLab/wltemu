# Specter DIY scenarios

The published Specter DIY firmware (`initial_firmware_v*.bin`: start-up
code, bootloader and main firmware) on the emulated STM32F469I-DISCO
(docs/wallets/specter.md). The image is fetched into wltemu's cache by
`image fw:1.10.5` (GitHub release, SHA-256 from the API); `--image PATH`
uses a local file. Never commit images.

| scenario | what it proves | check |
|---|---|---|
| `boot.wlt` | first boot through the real start-up code and bootloader: read protection set to level 1, the power cycle the device asks for, the bootloader's check of the firmware, the main firmware's first start (its file system in internal flash) up to "Choose your PIN code" | each screen by its exact hash |
| `setup.inc`, `abandon.inc` | shared prefixes: `setup.inc` is `boot.wlt` through the PIN, USB switched on and the device's reboot, to the main menu (`checkpoint usb-on`); `abandon.inc` types "abandon x11 about" from there (`checkpoint keyed`) | |
| `onboarding.wlt` | `setup.inc`, then "Generate new key": the twelve words read off the screen (the glyph font), Done; the key's fingerprint, xpub and first address over USB; Settings, "Show recovery phrase" (the PIN again), the words read again, "Show as QR code", "Plaintext" read off the screen (`capture NAME qr`) | the words a valid BIP-39 mnemonic; its fingerprint, m/84h/0h/0h xpub and first address equal the device's (outscript); the words shown again and the QR code's derive the same fingerprint |
| `passphrase.wlt` | `setup.inc`, `abandon.inc`, then Settings, "Enter passphrase", TREZOR typed on the passphrase keyboard (shift, then the letters), Done | the fingerprint (`b4e3f5ed`), m/84h/0h/0h xpub and first address over USB against BIP-39's seed for the passphrase |
| `restore.wlt` | `setup.inc`: `boot.wlt`, a snapshot at the PIN screen, a confirmation that does not match, back to the snapshot, the PIN read off the scrambled keypad and typed twice (`tap-match`); USB switched on in Device settings and the reboot the device asks for (its software reset, the PIN again); then `abandon.inc`: "Enter recovery phrase", "abandon x11 about" typed on the touch keyboard; then the USB text protocol and the QR scanner | the master fingerprint, the m/84h/0h/0h xpub and the first receive address against outscript's BIP-32; a PSBT shown to the scanner, confirmed on the review, the signed PSBT read back off the screen (`capture NAME qr`) and its transaction verified under Bitcoin Core's script rules (`btc psbt`) |

```sh
cd scenarios/specter-diy
wltemu script boot.wlt --out /tmp/specter-boot
wltemu script restore.wlt --out /tmp/specter-restore   # needs specter-diy.glyphs
wltemu script onboarding.wlt --out /tmp/specter-onboarding
wltemu script passphrase.wlt --out /tmp/specter-passphrase
```

`boot.wlt` is about 16 s of virtual time, a minute or so of host time on
the interpreter. `restore.wlt` is about 195 s,
nine to ten minutes (an M-series Mac); `onboarding.wlt` about 110 s and
`passphrase.wlt` about 200 s. With `--prefix-state DIR` the scenarios
share `setup.inc`'s `usb-on` and `abandon.inc`'s `keyed` checkpoints, so
after one run the others take seconds to a minute or two. `unsigned.psbt` is the
PSBT it signs (the Coldcard scenarios' one; `tests/specter.rs` keeps it the
generated one and the scenario's `env PSBT` line equal to it).

Screens are compared by hash; the keypad order on the PIN screen comes
from the MCU's TRNG and is the same on every run. `restore.wlt` reads the
keypad with `specter-diy.glyphs`, a font of the keypad's digits learned
from `boot.wlt`'s `choose-pin.png`, to which `onboarding.wlt` adds the
recovery phrase's lowercase letters (docs/wallets/specter.md, "Driving
the UI"; kept outside the repository).
