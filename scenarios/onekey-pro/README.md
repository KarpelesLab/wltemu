# OneKey Pro scenarios

The stock OneKey Pro firmware (application 4.21.0 on its stock bootloader
2.8.4) in the emulator, from a blank board: the bootloader's first boot and
Factory Mode (`factory.inc`), then the application on the eMMC the factory
prepared, with OneKey's resource package on it (docs/wallets/onekey.md,
*Pro bootloader 2.8.4* to *Pro: USB*). The touch screen is driven by
taps; the TFT is read with the glyph matcher; over USB wltemu speaks the
Trezor wire protocol itself (`trezor` steps), and checks with code that is
not OneKey's (`btc` steps: BIP-39/32, addresses, transactions and
messages, from outscript).

| scenario | what it proves | independent check |
|---|---|---|
| `first-screen.wlt` | the bootloader pins its four SEs' and its co-processor's keys, takes a serial number and a certificate in Factory Mode, reboots; the application opens its SE sessions, checks its co-processor, mounts its two FAT volumes and draws "Language" | the screen's text |
| `onboarding.wlt` | English, a PIN (1234, set in the SE), the fingerprint skipped, "Create New Wallet": 12 words made from the SE's random bytes, read off "Recovery Phrase"; the device's quiz of three "Word #N" answered from them; "Verified", "Wallet is Ready"; the introduction, the lock screen and the PIN (`unlock.inc`), the home screen; USB up | the words are a valid BIP-39 mnemonic and derive the BIP-84 and BIP-44 addresses the device reports over USB |
| `restore.wlt` | "Import Wallet", "Recovery Phrase", 12 Words: "abandon x11 about" typed on its keyboard a letter at a time (`recover-abandon.inc`, `type-word.inc`); "Wallet is Ready", the PIN, the home screen | the vector's BIP-84 and BIP-44 addresses and BIP-84 account key, derived again by wltemu |
| `sign-btc.wlt` | a P2WPKH transaction signed over USB (`trezor sign-tx`): its review read off the screen and confirmed, then "Slide to Sign" swiped | the signed transaction verified against the spent output under Bitcoin Core's script rules (`btc tx`, outscript), its outputs compared |
| `sign-message.wlt` | `SignMessage` with the first BIP-44 address: "Sign Bitcoin Message" and the message read off the screen, Sign | the signature recovers to the address (`btc message`) |
| `wallpaper.wlt` | the JPEG wallpapers: Settings -> General -> Wallpaper -> Lock Screen -> Change lists them as thumbnails (each a JPEG codec decode and a DMA2D YCbCr conversion); the second picked and confirmed; locked over USB, the lock screen shows it | the thumbnails' and the lock screen's mean colours against the resource package's files decoded by Pillow (`region ... colour`) |
| `passphrase.wlt` | passphrase protection turned on ("Enable Passphrase", confirmed on the device); the host answers `PassphraseRequest` with `on_device`, `TREZOR` is typed on the device's keyboard (capitals) and confirmed | the BIP-84 address is the one BIP-39's seed for `TREZOR` derives |

Shared parts (`include`): `factory.inc` (a blank board to a device as it
leaves the factory: the Factory Mode messages on USB, then the reboot),
`recover-abandon.inc` (from there, a PIN, "abandon x11 about" imported on
the device, the home screen and a USB session), `unlock.inc` (from
"Wallet is Ready" to the home screen), `pin-1234.inc` (the PIN pad),
`type-word.inc` (one word on the keyboard). Each scenario says `checkpoint
pro-language` at the first screen, and those that need the vector's
wallet `checkpoint pro-restored` after the import: with a prefix cache
(`wltemu script --prefix-state DIR`, `wltemu matrix`) the factory flow
and the import run once and the others resume from them.

## How the device is driven

- **Factory**: Factory Mode is answered over USB (`trezor send "#10001"`,
  `"#10006"`, `"#30000"`): a serial number `WLTEMU-20240601-0001` (ours)
  and a 300-byte stand-in certificate, which the bootloader writes into the
  master SE. The application's own factory tests and burn-in (NFC with a
  OneKey Lite card, fingerprint sensor, flash LED) cannot be passed in the
  emulator: the board leaves their records as the factory would (a
  declared stand-in).
- **Taps** by position, 480 x 800: the bottom button at y 744, two buttons
  at x 120 / 356 (Cancel / Confirm, the introduction's arrows); list rows
  from y 327 ("Language"), y 650 / 746 ("Import Wallet"), y 362, 48 apart
  ("Ready to Import"); the PIN pad's keys at x 80 / 240 / 398, y 385 /
  500 / 617 / 736 (confirm bottom right); "Tap to unlock" anywhere low on
  the lock screen (y 700). The recovery-phrase and passphrase keyboards
  are the Touch's, key for key.
- **Text**: titles in a heavy face (touching letters learned as cut pairs,
  `[a:26 g]`, `[#:26 3]`), the phrase and a message in a monospaced one
  (`fir[m:15 w]are`), the quiz's choices in a semibold one. The matcher's
  space width is 8 columns: a label in the light face reads without its
  spaces ("EnterPassphrase"), so the scenarios match a word of it.
- **The wallpaper**: the default one (`wallpaper-7.jpg`) is all black;
  it is decoded by the JPEG codec, MDMA and DMA2D since rsemu 0.0.32
  (rsemu#234, #235; until then the lock screen read LVGL's "No data").
  The app drawer's icons are the package's PNGs. No scenario reads the
  wallpaper (docs/wallets/onekey.md, *Pro application 4.21.0*).

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware and the resources: `image fw:4.21.0`, `bootloader auto`,
   `resources auto` fetch them into the cache (`wltemu fw fetch`). Never
   commit them.
3. The glyph font `onekey-pro.glyphs` in `~/.local/share/wltemu/glyphs/`,
   learned from the emulator's own renders (`wltemu glyphs learn`; wltemu
   ships no vendor font).

## Running

```sh
cd scenarios/onekey-pro
wltemu script first-screen.wlt --out /tmp/okp-first --prefix-state /tmp/okp-prefix
wltemu script onboarding.wlt   --out /tmp/okp-onboarding --prefix-state /tmp/okp-prefix
wltemu script restore.wlt      --out /tmp/okp-restore --prefix-state /tmp/okp-prefix
wltemu script sign-btc.wlt     --out /tmp/okp-sign --prefix-state /tmp/okp-prefix
wltemu script sign-message.wlt --out /tmp/okp-msg --prefix-state /tmp/okp-prefix
wltemu script passphrase.wlt   --out /tmp/okp-pass --prefix-state /tmp/okp-prefix
```

The first screen comes 8 s of virtual time from a blank board (40 s of
host time); the import to `checkpoint pro-restored` is 66 s of virtual
time and about five minutes of host time; from that state the signing
and passphrase scenarios take 13-37 s of host time each (2026-12-09, all
six passing on 4.21.0). Re-run on rsemu 0.0.30 with no stop-gap
(2026-12-10, a loaded machine): **all six pass** on 4.21.0; first screen
8.0 s virtual (76 s host), onboarding 53 s virtual, the import 76 s
virtual (6.4 minutes host), signing and passphrase 22-85 s host each
from `pro-restored`. The prefix states are about 7 MiB each. On rsemu
0.0.32 (2026-12-10) all six pass again (`wltemu matrix --jobs 2`, 657 s).
