# Trezor Safe 5 scenarios

Real Safe 5 firmware doing real work in the emulator, with wltemu itself as
the host: the `trezor` steps speak the Trezor wire protocol natively
(docs/automation.md, *Trezor steps*); 2.13.1 speaks it without THP. Each
scenario boots a stock image on its stock bootloader (`bootloader auto`),
drives the touch screen, reads the TFT with the glyph matcher, and checks
the result with code that is not Trezor's (the `btc` steps). Offline and
deterministic.

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `ResetDevice`: the terms, "Create wallet" held, the 12 words one per page, "I wrote down all 12 words" held, the backup check answered by reading "Select word N of 12" and the three answers | the words are a valid BIP-39 mnemonic and derive the address the device then reports |
| `restore.wlt` | `RecoveryDevice`: "abandon ×11 about" typed on the device's multi-tap keyboard (`recover-abandon.inc`) | the BIP-84/BIP-44 vector addresses and the BIP-84 account key, derived again by wltemu |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device; an address with passphrase `TREZOR`, sent from the host; the device shows it ("Confirm passphrase: TREZOR") and it is confirmed there | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend; the recipient, the amount, the total and the fee read off the screen; "Hold to sign" | the input verifies against the spent output (BIP-143, Bitcoin Core's script rules); outputs compared |
| `sign-message.wlt` | `SignMessage`: the signing address and the message read off the screen; "Hold to confirm" | the signature recovers to the address |
| `bootloader-update.wlt` | a finger held through power-on keeps the bootloader (2.1.16); INSTALL FIRMWARE tapped (its USB starts only then); `trezor upload fw:2.13.1`; INSTALL tapped on "UPDATE FIRMWARE" | `Features` from the bootloader (firmware 2.13.0), its `Success`, then `Features` 2.13.1 from the restarted device. No font needed |
| `bootloader-downgrade.wlt` | the same on 2.8.7 and the bootloader it names, 2.1.9 (made by `bootloader auto`), with `trezor upload fw:2.8.3`: 2.1.9 asks on "DOWNGRADE FW", takes INSTALL only some seconds after showing it, writes 2.8.3, which then installs its 2.1.8 | `Features` 2.1.9 / firmware 2.8.7 from the bootloader, its `Success`, then `Features` 2.8.3. No font needed |

`recover-abandon.inc` is the restore the last four share (`include`). It
ends with `checkpoint restored`: with a prefix cache (`wltemu matrix` by
default, `wltemu script --prefix-state DIR`) the state reached there is
kept, and the other scenarios resume from it instead of restoring again
(docs/automation.md, *Prefix states*). All five on the three releases that
pass (2.11.1, 2.12.5, 2.13.1), `--jobs 4`, 2026-12-06, wall time: 865 s
with no cache (`--no-prefix-state`), 391 s with an empty one (each
release's restore run once), 249 s with it filled (the onboarding, which
shares nothing, is then most of it); the same results each way.

```sh
wltemu matrix --model trezor-t3t1 --versions 2.11.1,2.12.5,2.13.1 --jobs 4 \
  --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
```

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: `image fw:2.13.1` and `bootloader auto` fetch both from
   data.trezor.io into wltemu's cache. Releases before 2.11 name bootloaders
   that are not published (2.1.6–2.1.10 answer 404); `bootloader auto`
   makes them: it inflates the 2.1.6 that 2.7.2 carries, and runs the
   release that installs each other one (2.8.7 → 2.1.9 over 2.1.16, 2.8.3
   → 2.1.8 over that, 2.8.9 → 2.1.10 over 2.1.16), keeping the result in
   the cache (never in the repository). Each release then runs on the
   bootloader it names. 2.9.0 crashes on its first boot (the release's own
   bug, fixed in 2.9.1): `first-boot.inc` replugs it once, as a person
   would, and it runs on. docs/wallets/trezor.md, *Firmware that installs
   its own bootloader*, *2.9.0's first-boot crash* and *Safe 5, What runs*.
3. The glyph font `trezor-t3t1.glyphs`, learned from emulator renders of
   the vendor's fonts, so not in the repository; looked up beside the
   scenarios, then in `~/.local/share/wltemu/glyphs/`. Learn it as for the
   Model T (`scenarios/trezor-t2t1/README.md`, *Learning the font*). The
   text is anti-aliased, so a letter is a slightly different bitmap on each
   screen: a run that meets a new screen or a new word reads `?` and needs
   that screen learned. 2.8.9 draws nearly every glyph (digits included)
   slightly apart from 2.8.10's and later: its screens are learned on
   their own. Keep the font in the glyph directory's history (a local git
   repository): commit after learning, and restore from there rather than
   relearn if it shrinks (it was lost once, 2026-12-10).

## Running

```sh
cd scenarios/trezor-t3t1
wltemu script onboarding.wlt --out /tmp/t5-onboarding
wltemu matrix --scenario restore.wlt --model trezor-t3t1 \
  --versions 2.11.1,2.12.5,2.13.1 --jobs 3 --out /tmp/t5-matrix
```

A run takes 50 to 200 s of virtual time and 2 to 5 minutes of host time
(the restore's twelve words are most of it).

## Touch and regions (2.13.1)

- "Tap to continue" is anywhere; the scenarios tap `120 228`. 2.8.7 (the
  older UI) says "Swipe up" instead and ignores the tap: `next.inc`, which
  every scenario uses to move on, taps and then swipes up (`swipe 120 200
  120 40`) while the screen still says "Swipe up". The rest is where
  2.13.1 has it. "Tap to
  confirm" and "Hold to confirm" / "Hold to sign" are the circle in the
  middle: `touch 120 130` (held: `touch 120 130 3000ms`).
- The word pages: the word `10 90 220 60`, its number `0 72 30 18`. The
  backup check: the question `0 22 180 18`, the answers `0 60 240 40`,
  `0 125 240 40`, `0 190 240 40`.
- Recovery: "Word N of 12" `30 10 180 30`; the keyboard (`abc` `40,82` …
  `yz` `200,212`); the suggestion `170 28`, which completes the word in a
  green box (read inside it: `70 16 130 24`) that takes a second tap.
