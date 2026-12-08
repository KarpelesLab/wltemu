# OneKey Pro scenarios

The stock OneKey Pro firmware (application 4.21.0 on its stock bootloader
2.8.4) in the emulator, from a blank board: the bootloader's first boot and
Factory Mode (`factory.inc`), then the application on the eMMC the factory
prepared, with OneKey's resource package on it (docs/wallets/onekey.md,
*Pro bootloader 2.8.4* to *Pro: onboarding*). The touch screen is driven by
taps; the TFT is read with the glyph matcher; wltemu's own BIP-39 checks
what the device shows.

| scenario | what it proves | independent check |
|---|---|---|
| `first-screen.wlt` | the bootloader pins its four SEs' and its co-processor's keys, takes a serial number and a certificate in Factory Mode, reboots; the application opens its SE sessions, checks its co-processor, mounts its two FAT volumes and draws "Language" | the screen's text |
| `onboarding.wlt` | English, a PIN (1234, set in the SE), the fingerprint skipped, "Create New Wallet": 12 words made from the SE's random bytes, read off "Recovery Phrase"; the device's quiz of three "Word #N" answered from them; "Verified", "Wallet is Ready" | the words are a valid BIP-39 mnemonic |

Not yet: `restore`, `passphrase`, `sign-btc`, `sign-message`. After the
introduction the application's lock screen stays up even after its PIN is
accepted by the SE, and its USB stays soft-disconnected, so no address or
signature can be asked over USB (docs/wallets/onekey.md, *Pro:
onboarding*).

Shared parts (`include`): `factory.inc` (a blank board to a device as it
leaves the factory: the Factory Mode messages on USB, then the reboot),
`pin-1234.inc` (the PIN pad). Both scenarios say `checkpoint pro-language`
at the first screen: with a prefix cache (`wltemu script --prefix-state
DIR`) the factory flow runs once.

## How the device is driven

- **Factory**: Factory Mode is answered over USB (`trezor send "#10001"`,
  `"#10006"`, `"#30000"`): a serial number `WLTEMU-20240601-0001` (ours)
  and a 300-byte stand-in certificate, which the bootloader writes into the
  master SE. The application's own factory tests and burn-in (NFC with a
  OneKey Lite card, fingerprint sensor, flash LED) cannot be passed in the
  emulator: the board leaves their records as the factory would (a
  declared stand-in).
- **Taps** by position, 480 x 800: the bottom button at y 744, two buttons
  at y 637 / 744, list rows from y 327; the PIN pad's keys at x 80 / 240 /
  398, y 385 / 500 / 617 / 736 (confirm bottom right).
- **Text**: titles in a heavy face (touching letters learned as cut pairs,
  `[a:26 g]`, `[#:26 3]`), the phrase in a monospaced one, the quiz's
  choices in a semibold one. The matcher's space width is 8 columns.

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware and the resources: `image fw:4.21.0`, `bootloader auto`,
   `resources auto` fetch them into the cache (`wltemu fw fetch`).
3. The glyph font `onekey-pro.glyphs` in `~/.local/share/wltemu/glyphs/`,
   learned from the emulator's own renders (`wltemu glyphs learn`; wltemu
   ships no vendor font).
