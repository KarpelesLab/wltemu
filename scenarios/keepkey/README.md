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
| `restore.wlt` | `RecoveryDevice`: "abandon ×11 about" entered through the device's substitution cipher, read off the screen for every letter (6.3 on), or by the scrambled words each step names (6.2.2 and before; `trezor cipher` does both); the BIP-84 and BIP-44 addresses shown on the OLED (read there) and confirmed | the BIP-84/BIP-44 vector addresses, derived again by wltemu; the account zpub |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device; the passphrase `TREZOR` (sent on `PassphraseRequest`) shown by the device and confirmed; the BIP-44 address | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend (one input, an external output, change; on 5.6.1 and 5.7.0, which have no native segwit, the same plan as a P2PKH spend paying a legacy address); the session answers every `TxRequest` (legacy `TxAck`); the output address and amount, then the total and the fee, read on the OLED and confirmed | the input's signature verified against the spent output (BIP-143, or the legacy sighash for P2PKH; Bitcoin Core's standard script rules); outputs and fee compared |
| `sign-message.wlt` | `SignMessage`: the message shown on the device and confirmed | the signature verified by public-key recovery against the address |

`boot.inc` powers on and asks for `Features` (shared by `onboarding.wlt` and
`recover-abandon.inc`); on the 5.0.0 pre-release it first answers bootloader
1.0.x's "UNOFFICIAL FIRMWARE / Do you want to continue booting?" by holding
the button until its icon turns into a check mark, as on the device.
`recover-abandon.inc` is the restore the last four share (`include`), ending
in `checkpoint restored` (a prefix cache resumes there); `confirm.inc` holds
the button to confirm (1.2 s, again for 3.5 s on 5.x, which wants it held
longer).

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: `image fw:7.14.2` and `bootloader auto` fetch the release
   from `keepkey/keepkey-firmware` and the bootstrap, bootloader 2.1.4 and
   variant from `keepkey/keepkey-diy` into wltemu's cache, each SHA-256
   checked (for older releases bootloader 2.0.0, 1.1.0 or 1.0.x and the 1.x
   bootstrap, from KeepKey's releases; none for 5.1 to 5.4,
   docs/firmware.md). Never commit them.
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
screen per letter). Every confirmation is a 1.2 s hold of the button (the
backup pages of `onboarding.wlt` 1.5 s, past the check mark, which 7.4.0
needs): a KeepKey confirms on a held press.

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
- the BIP-44 address screen of `restore.wlt` for the bold face
  (`--line 1`);
- 6.2.2's first scrambled-word step (`Enter the word "nose".`) for the
  double quote, two one-column marks learned as `''` each (`--line 2
  --text "Enter the word ''nose''."`).

```sh
wltemu glyphs learn ~/.local/share/wltemu/glyphs/keepkey-k1-14.glyphs cipher.png --region 70,0,186,14 --text "abcdefghijklm"
wltemu glyphs learn ... ping.png --line 1 --text "ABCDEFGHIJKLM"
```

## Notes

- From 6.5 the backup pages show the words on one half of the panel and
  their complement on the other, so every row lights as many pixels
  whatever the words (firmware behaviour, docs/wallets/keepkey.md,
  *Investigated*); the scenario reads the left half there, and the whole
  width before 6.5, where all twelve words are on one page.
- `SignMessage` shows the message with its spaces as `\x20` on 7.14.x.
- Across releases (`wltemu matrix --scenario X.wlt --model keepkey-k1-14
  --versions all`): the per-release table is in docs/wallets/keepkey.md,
  *Release matrix*. Releases before 6.3 recover by scrambled words typed
  on the host, not the cipher: 24 steps, each naming a decoy (`Enter the
  word "nose".`) or a word of the seed by its place; the same step reads
  and answers them. Releases up to 5.7.0 have no native segwit (they answer
  the BIP-84 path with its P2PKH address, which `restore.wlt` checks as
  such) and take no bech32 address in a transaction, so `sign-btc.wlt`
  spends a P2PKH output there (the first BIP-44 address, BIP-44 change,
  paying `1BvBMSEYstWetqTFn5Au4m4GFg7xJaNVN2`): it shows the BIP-84
  address first and picks the plan by what the device draws, as
  `restore.wlt` does. The legacy address on the transaction screen is in
  the bold face, learned from 5.6.1's (`--line 1`).
- 6.7 to 7.2 and 7.14.0/7.14.1 draw the amount and address of the
  transaction screen in a face of their own: learned from 6.7.0's
  "Send 0.0009 BTC to" screen (`--region` per line).
