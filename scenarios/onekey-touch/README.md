# OneKey Touch scenarios

The stock OneKey Touch firmware (application 4.12.0 on its stock
bootloader 2.5.2) in the emulator, from a blank board: the bootloader's
factory flow first (`factory.inc`), then the application on the eMMC the
factory prepared, with OneKey's resource package on it
(docs/wallets/onekey.md, *Touch: the eMMC*). The touch screen is driven by
taps; the TFT is read with the glyph matcher; over USB wltemu speaks the
Trezor wire protocol itself (`trezor` steps), and checks with code that is
not OneKey's (`btc` steps: BIP-39/32 and addresses, from outscript).

| scenario | what it proves | independent check |
|---|---|---|
| `first-screen.wlt` | the factory flow (touch test, ATECC provisioning, factory tests, Factory Mode: serial number, certificate, reboot), then the application mounts its two FAT volumes, reads its fonts off the first and draws its set-up's first screen, "Language" | the screen's text |
| `onboarding.wlt` | "Create New Wallet" on the device: 12 words, PIN 1234 (after its two acknowledgements); the words read off the "Recovery Phrase" page, the device's quiz ("Word #N", the right one of three) answered from them for all 12; the KeyTag backup skipped; the introduction, then the home screen | the words are a valid BIP-39 mnemonic and derive the BIP-84 and BIP-44 addresses the device reports over USB |
| `restore.wlt` | "Import Wallet" on the device: PIN 1234, 12 words, "abandon x11 about" typed on its keyboard a letter at a time (`type-word.inc`) | the vector's addresses and account key, derived again by wltemu |

Shared parts (`include`): `factory.inc` (a blank board to a device as it
leaves the factory: the bootloader's flow driven as the factory would, then
the reboot into the application), `pin-1234.inc` (the PIN pad),
`type-word.inc` (one word on the keyboard). Each scenario reaches the
first screen the same way and says `checkpoint touch-language` there: with
a prefix cache (`wltemu script --prefix-state DIR`, `wltemu matrix`) the
factory flow runs once and the others resume from it (docs/automation.md,
*Prefix states*). The state is small (8.7 MiB): the eMMC's factory image is
rebuilt from the package, and only what the firmware wrote is saved.

## How the device is driven

- **Factory**: the bootloader's colour bars and touch test take taps; its
  beeper and motor tests a tap on *Yes*; Factory Mode is answered over USB
  (`trezor send "#10001"`, `"#10006"`, `"#30000"`: wire ids the schema
  lacks). The serial number is `WLTEMU-20221201-0001`: 7 characters and a
  date of manufacture, from which the firmware tells the board revision
  (docs/wallets/onekey.md, *The serial number tells the board revision*).
- **Taps** by position, 480 x 800 (buttons: the bottom bar at y 744, left
  half / right half at x 120 / 356; list rows from y 562, 96 apart). A tap
  while a page is still coming in is not taken: the scenarios `settle`
  first, and tap again where the device ignored one.
- **Text**: the titles are a heavy face whose letters touch (learned as
  pairs, `{Wo}{rd}`), the body text a lighter one, the words a monospaced
  one; a word read on the quiz's grey buttons is binarised differently from
  the same word on the phrase page, so both are learned. The matcher's
  space width is 10 columns (the monospaced face's word gap; the body face's
  spaces are narrower and read as none).

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware and the resources: `image fw:4.12.0`, `bootloader auto`
   (the Touch's last published bootloader, 2.5.2, SHA-256 pinned) and
   `resources auto` (OneKey's `res-4.12.0.zip`, 60 MB, from its asset
   host, SHA-256 pinned). wltemu fetches all three into its cache. Never
   commit them.
3. The glyph font `onekey-touch.glyphs`, learned from emulator renders of
   the vendor's fonts, so not in the repository: beside the scenarios or in
   `~/.local/share/wltemu/glyphs/`. Learn what a run cannot read from its
   `final.png` or the `png` it saved (docs/automation.md, *Reading text*).

## Running

```sh
cd scenarios/onekey-touch
wltemu script first-screen.wlt --out /tmp/okt-first --prefix-state /tmp/okt-prefix
wltemu script onboarding.wlt   --out /tmp/okt-onboarding --prefix-state /tmp/okt-prefix
wltemu script restore.wlt      --out /tmp/okt-restore --prefix-state /tmp/okt-prefix
```

The factory flow is about 33 s of virtual time and three minutes of host
time; the application's first screen comes 5 s after the reboot.
