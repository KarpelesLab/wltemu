# KeepKey scenarios

Real KeepKey firmware doing real work in the emulator, with wltemu itself as
the host: the `trezor` steps speak the KeepKey wire protocol natively (the
Trezor framing with a schema learned from a KeepKey image,
`tools/keepkey-schema/`), so nothing is installed beside wltemu. Each
scenario boots a stock image behind KeepKey's own bootstrap and bootloader
(`bootloader auto`, docs/firmware.md), holds the device's one button to
confirm, reads its OLED with the glyph matcher, and checks the result with
code that is not KeepKey's: the `btc` steps (BIP-39/32, addresses, script
verification and secp256k1, from the outscript crate). Offline and
deterministic.

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `ResetDevice` (12 words): the seed is generated on the device (with the host's `EntropyAck`); the backup words are read off the OLED, page by page, each page confirmed by holding the button | the words are a valid BIP-39 mnemonic and derive the address the device then reports |
| `restore.wlt` | `RecoveryDevice`: "abandon ×11 about" entered through the device's substitution cipher, read off the screen for every letter (`trezor cipher`); the BIP-84 and BIP-44 addresses shown on the OLED (read there) and confirmed | the BIP-84/BIP-44 vector addresses, derived again by wltemu; the account zpub |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device; the passphrase `TREZOR` (sent on `PassphraseRequest`) shown by the device and confirmed; the BIP-84 address | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend (one input, an external output, change); the session answers every `TxRequest` (legacy `TxAck`); the output address and amount, then the total and the fee, read on the OLED and confirmed | the input's signature verified against the spent output (BIP-143, Bitcoin Core's standard script rules); outputs and fee compared |
| `sign-message.wlt` | `SignMessage`: the message shown on the device and confirmed | the signature verified by public-key recovery against the address |

`recover-abandon.inc` is the restore the last four share (`include`).

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: `image fw:7.14.2` and `bootloader auto` fetch the release
   from `keepkey/keepkey-firmware` and the bootstrap, bootloader 2.1.4 and
   variant from `keepkey/keepkey-diy` into wltemu's cache, each SHA-256
   checked. Never commit them.
3. The glyph font `keepkey-k1-14.glyphs` (renders of KeepKey's fonts: not in
   the repository), beside the scenarios or in
   `~/.local/share/wltemu/glyphs/`. See *Learning the font*.

## Running

```sh
cd scenarios/keepkey
wltemu script onboarding.wlt   --out /tmp/kk-onboarding
wltemu script restore.wlt      --out /tmp/kk-restore
wltemu script passphrase.wlt   --out /tmp/kk-passphrase
wltemu script sign-btc.wlt     --out /tmp/kk-sign-btc
wltemu script sign-message.wlt --out /tmp/kk-sign-message
```

On an M-series laptop: onboarding about 40 s of wall time (17 s virtual),
the others about 100 s (50 s virtual; most of it the recovery, one cipher
screen per letter). Every confirmation is a 1.2 s hold of the button: a
KeepKey confirms on a held press.

## Learning the font

Every screen body seen so far is one proportional font; the 34-character
legacy address on the address screen is a bolder one; titles use a third
(not read). They were learned from:

- the recovery cipher screen (`trezor send RecoveryDevice ...`, then the
  first `CharacterRequest`): its rows `abcdefghijklm` / `nopqrstuvwxyz`, and
  the scrambled rows under them (grey on grey: binarised the same, but the
  shapes differ by a pixel here and there, so they are learned too, labelled
  by reading the bitmaps `wltemu glyphs show` prints);
- `Ping` with `button_protection=true` and a message of your choosing:
  `ABCDEFGHIJKLM`, `NOPQRSTUVWXYZ`, `0123456789`, punctuation;
- backup pages (`1.essence 2.sport` ...) for the digits as drawn there;
- the BIP-44 address screen of `restore.wlt` for the bold face.

```sh
wltemu glyphs learn ~/.local/share/wltemu/glyphs/keepkey-k1-14.glyphs cipher.png --region 70,0,186,14 --text "abcdefghijklm"
wltemu glyphs learn ... ping.png --line 1 --text "ABCDEFGHIJKLM"
```

## Notes

- The backup pages show the words on the left half of the panel; the right
  half holds the same, inverted (docs/wallets/keepkey.md, *Open
  questions*). The scenario reads the left half.
- `SignMessage` shows the message with its spaces as `\x20` (7.14.2).
- Run with `--image fw:<version>`: onboarding passes on 6.7.0, 7.2.1,
  7.5.2, 7.10.0 and 7.14.2; restore on 6.7.0, 7.2.1 and 7.14.2 (6.x-7.2 on
  bootloader 2.0.0, which `bootloader auto` picks). sign-btc on 6.7.0 and
  7.2.1 signs but its screen check stops at "Send 0.0009 BTC to": those
  releases draw the amount in a face the font has not learned yet.
