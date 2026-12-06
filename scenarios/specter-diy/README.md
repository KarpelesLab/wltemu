# Specter DIY scenarios

The published Specter DIY firmware (`initial_firmware_v*.bin`: start-up
code, bootloader and main firmware) on the emulated STM32F469I-DISCO
(docs/wallets/specter.md). The image is fetched into wltemu's cache by
`image fw:1.10.5` (GitHub release, SHA-256 from the API); `--image PATH`
uses a local file. Never commit images.

| scenario | what it proves | check |
|---|---|---|
| `boot.wlt` | first boot through the real start-up code and bootloader: read protection set to level 1, the power cycle the device asks for, the bootloader's check of the firmware, the main firmware's first start (its file system in internal flash) up to "Choose your PIN code" | each screen by its exact hash |
| `restore.wlt` (draft) | `boot.wlt`, a snapshot at the PIN screen, a confirmation that does not match, back to the snapshot, the PIN read off the scrambled keypad and typed twice (`tap-match`), "Enter recovery phrase", "abandon x11 about" typed on the touch keyboard, Done | the main menu by hash; **stops** at the firmware's ENODEV error after "Generating keys..." (rsemu#183, docs/wallets/specter.md), checked by hash; the `btc` checks of the address and xpub wait for the fix |

```sh
cd scenarios/specter-diy
wltemu script boot.wlt --out /tmp/specter-boot
wltemu script restore.wlt --out /tmp/specter-restore   # needs specter-diy.glyphs
```

`boot.wlt` is about 130 s of virtual time, eight to nine minutes of host
time on the interpreter: most of it the first start's flash writes, which
rsemu makes far slower than the part does (rsemu#175). `restore.wlt` is
about 295 s, some 11 minutes (an M-series Mac).

Screens are compared by hash; the keypad order on the PIN screen comes
from the MCU's TRNG and is the same on every run. `restore.wlt` reads the
keypad with `specter-diy.glyphs`, a font of the keypad's digits learned
from `boot.wlt`'s `choose-pin.png` (docs/wallets/specter.md, "Driving the
UI"; kept outside the repository).
