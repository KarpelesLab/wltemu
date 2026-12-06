# Specter DIY scenarios

The published Specter DIY firmware (`initial_firmware_v*.bin`: start-up
code, bootloader and main firmware) on the emulated STM32F469I-DISCO
(docs/wallets/specter.md). The image is fetched into wltemu's cache by
`image fw:1.10.5` (GitHub release, SHA-256 from the API); `--image PATH`
uses a local file. Never commit images.

| scenario | what it proves | check |
|---|---|---|
| `boot.wlt` | first boot through the real start-up code and bootloader: read protection set to level 1, the power cycle the device asks for, the bootloader's check of the firmware, the main firmware's first start (its file system in internal flash) up to "Choose your PIN code" | each screen by its exact hash |

```sh
cd scenarios/specter-diy
wltemu script boot.wlt --out /tmp/specter-boot
```

About 145 s of virtual time, eight to nine minutes of host time on the
interpreter: most of it the first start's flash writes, which rsemu makes
far slower than the part does (rsemu#175).

Screens are compared by hash because no glyph font has been learned for
Specter's anti-aliased fonts yet; the keypad order on the PIN screen comes
from the MCU's TRNG and is the same on every run.
