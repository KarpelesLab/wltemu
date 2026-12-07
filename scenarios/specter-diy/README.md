# Specter DIY scenarios

The published Specter DIY firmware (`initial_firmware_v*.bin`: start-up
code, bootloader and main firmware) on the emulated STM32F469I-DISCO
(docs/wallets/specter.md). The image is fetched into wltemu's cache by
`image fw:1.10.5` (GitHub release, SHA-256 from the API); `--image PATH`
uses a local file. Never commit images.

| scenario | what it proves | check |
|---|---|---|
| `boot.wlt` | first boot through the real start-up code and bootloader: read protection set to level 1, the power cycle the device asks for, the bootloader's check of the firmware, the main firmware's first start (its file system in internal flash) up to "Choose your PIN code" | each screen by its exact hash |
| `restore.wlt` | `boot.wlt`, a snapshot at the PIN screen, a confirmation that does not match, back to the snapshot, the PIN read off the scrambled keypad and typed twice (`tap-match`); USB switched on in Device settings and the reboot the device asks for (its software reset, the PIN again); "Enter recovery phrase", "abandon x11 about" typed on the touch keyboard; then the USB text protocol and the QR scanner | the master fingerprint, the m/84h/0h/0h xpub and the first receive address against outscript's BIP-32; a PSBT shown to the scanner, confirmed on the review, the signed PSBT read back off the screen (`capture NAME qr`) and its transaction verified under Bitcoin Core's script rules (`btc psbt`) |

```sh
cd scenarios/specter-diy
wltemu script boot.wlt --out /tmp/specter-boot
wltemu script restore.wlt --out /tmp/specter-restore   # needs specter-diy.glyphs
```

`boot.wlt` is about 16 s of virtual time, a minute or so of host time on
the interpreter. `restore.wlt` is about 195 s,
nine to ten minutes (an M-series Mac); with `--prefix-state DIR` a second
run resumes at its `usb-on` or `keyed` checkpoint. `unsigned.psbt` is the
PSBT it signs (the Coldcard scenarios' one; `tests/specter.rs` keeps it the
generated one and the scenario's `env PSBT` line equal to it).

Screens are compared by hash; the keypad order on the PIN screen comes
from the MCU's TRNG and is the same on every run. `restore.wlt` reads the
keypad with `specter-diy.glyphs`, a font of the keypad's digits learned
from `boot.wlt`'s `choose-pin.png` (docs/wallets/specter.md, "Driving the
UI"; kept outside the repository).
