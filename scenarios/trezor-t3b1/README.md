# Trezor Safe 3 (rev. B) scenarios

Real Safe 3 firmware doing real work in the emulator, with wltemu itself as
the host: the `trezor` steps speak the Trezor wire protocol natively
(docs/automation.md, *Trezor steps*); 2.13.1 speaks it without THP. Each
scenario boots a stock image on its stock bootloader (`bootloader auto`),
drives the two buttons, reads the 128×64 OLED with the glyph matcher, and
checks the result with code that is not Trezor's (the `btc` steps). Offline
and deterministic.

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `ResetDevice`: the terms, CREATE WALLET, the 12 words read off four pages of three, HOLD TO CONFIRM, the backup check: "WORD N OF 12" read and the carousel stepped until the boxed word is that one | the words are a valid BIP-39 mnemonic and derive the address the device then reports |
| `restore.wlt` | `RecoveryDevice`: "abandon ×11 about" typed on the device's carousel keyboard (`recover-abandon.inc`, `letter.inc`, `word-check.inc`) | the BIP-84/BIP-44 vector addresses and the BIP-84 account key, derived again by wltemu |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device ("TURN ON"); an address with passphrase `TREZOR`, sent from the host; "CONFIRM PASSPHRASE: TREZOR" read and confirmed | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend; "RECIPIENT #1", the amount, the total and the fee read off the OLED; HOLD TO CONFIRM | the input verifies against the spent output (BIP-143, Bitcoin Core's script rules); outputs compared |
| `sign-message.wlt` | `SignMessage`: "SIGNING ADDRESS" and "CONFIRM MESSAGE" read | the signature recovers to the address |
| `bootloader-update.wlt` | 2.12.5; the left button held through power-on keeps the bootloader (2.1.16); INSTALL FW (left) starts its USB; `trezor upload fw:2.13.1`; INSTALL, the middle choice, taken with both buttons; 2.13.1 then installs the bootloader it carries (2.1.18) at its first start. Seed 2: with seeds 1 and 7 that first start runs out of the firmware's kernel stack ("SO @ 0x0C06AA74", the firmware's own timing race) | `Features` from the bootloader (firmware 2.12.5), its `Success`, then `Features` 2.13.1 from the restarted device. No font needed |

`recover-abandon.inc` is the restore the last four share (`include`). It
ends with `checkpoint restored`: with a prefix cache (`wltemu matrix` by
default, `wltemu script --prefix-state DIR`) the state reached there is
kept, and the other scenarios resume from it instead of restoring again
(docs/automation.md, *Prefix states*). All five on the four releases that
pass (2.8.10, 2.10.0, 2.12.5, 2.13.1), `--jobs 4`, 2026-12-06, wall time:
1443 s with no cache (`--no-prefix-state`), 491 s with an empty one (each
release's restore run once), 106 s with it filled (the onboarding, which
shares nothing, is then most of it); the same results each way.

```sh
wltemu matrix --model trezor-t3b1 --versions 2.8.10,2.10.0,2.12.5,2.13.1 --jobs 4 \
  --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
```

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: `image fw:2.13.1` and `bootloader auto` fetch both from
   data.trezor.io into wltemu's cache. 2.8.3–2.8.9 name bootloader 2.1.8,
   which is not published: `bootloader auto` gives them 2.8.10's 2.1.10,
   over which they install the 2.1.8 they carry (docs/wallets/trezor.md,
   *Firmware that installs its own bootloader*). All five pass on 2.8.9
   and 2.8.7 (2.8.7 since 2026-12-09, once the boardloader stand-in left
   the clock at 160 MHz, as 2.8.7 expects); 2.8.3 since the stand-in also
   leaves the SRAM unprivileged (docs/wallets/trezor.md). 2.9.0 crashes on
   its first boot (the release's own bug, fixed in 2.9.1):
   `first-boot.inc` replugs it once, as a person would, and it runs on
   (docs/wallets/trezor.md, *2.9.0's first-boot crash*).
3. The glyph font `trezor-t3b1.glyphs` (not in the repository; beside the
   scenarios or in `~/.local/share/wltemu/glyphs/`), learned with
   `wltemu glyphs learn` from emulator renders. The OLED is 1-bit, so a
   letter is the same bitmap wherever it is drawn: the word face, the body
   face, the bold titles ("WORD N OF 12") and the boxed carousel letters
   are what the scenarios read. It was rebuilt on 2026-12-10, after the
   copy in `~/.local/share` had shrunk to a few dozen glyphs. The restore
   asks the words in order ("WORD N OF 12"), so a missing digit in that
   title is the one after the last word answered. The carousel's box
   edges are learned as `!` (e.g. `--text "e!sample!g"` for a boxed word
   with its neighbours' edges); a `~` match still finds the word. The Safe 3
   rev. A's font is the same bitmaps (`trezor-t2b1.glyphs`, a copy).

## Buttons and regions (2.13.1)

- `press right` moves on (the down arrow, CONTINUE, CONFIRM, CREATE
  WALLET); both buttons together (`hold left`, `hold right`, `run 200ms`,
  `release`…) take the middle choice ("OK, I UNDERSTAND", "SELECT");
  `hold right` for 3 s is HOLD TO CONFIRM.
- Word pages: the words `24 3 104 15`, `24 18 104 15`, `24 33 104 15`.
- The backup check: the title `0 0 128 12`; the boxed choice, read inside
  its edges, `30 25 68 13`.
- Recovery: the title `0 0 128 12`; the boxed letter `60 30 9 14`; a boxed
  word `30 30 68 14`. The letter carousel offers only letters that can
  come next, starts at a random place for each letter, and wraps; once few
  words are left it offers the words instead.
