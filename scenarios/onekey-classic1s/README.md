# OneKey Classic 1S scenarios

The OneKey Classic scenarios (`../onekey-classic/`, README there) on the
Classic 1S: the stock application 3.21.0 on the bootloader it carries,
driven on its four keys and, over USB, by wltemu's native Trezor host. The
1S keeps its wallet in its secure element, behind an encrypted session:
here that is `onekey.thd89`'s protocol-level stand-in for the SE's
application (docs/wallets/onekey.md, *Classic 1S: the SE protocol*), with
keys the emulator mints. A new mnemonic's entropy, the PIN check, the
BIP-39 seed, BIP-32 derivation and every signature come from that model;
each result is checked by the `btc` steps (outscript's BIP-39/32, script
verification and secp256k1; the model has its own BIP-39/32 on the same
purecrypto primitives).

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | "Create New Wallet": the 12 words the device makes from the SE's random bytes, read off its phrase pages, its quiz answered, PIN 1234 (the mnemonic stored in the SE) | a valid BIP-39 mnemonic deriving the BIP-44 and BIP-84 addresses the device reports |
| `restore.wlt` | "Import Wallet": "abandon x11 about" typed on the 1S's letter wheel (`type-word.inc`), read back, PIN 1234; addresses shown and confirmed on the device | the vector's addresses and BIP-84 xpub |
| `passphrase.wlt` | passphrase protection enabled on the device; `TREZOR` from the host, confirmed on the device ("Confirm Passphrase"), the SE's seed computed with it | the passphrase seed's address |
| `sign-btc.wlt` | `SignTx`: output, amount, total and fee confirmed, then "Do you want to sign this Bitcoin transaction?"; the SE signs the input's digest | BIP-143/ECDSA verification against the spent output; outputs and fee |
| `sign-message.wlt` | `SignMessage`, confirmed on the device; signed by the SE | public-key recovery against the address |

What differs from the Classic's: the language list comes first ("English"
picked), "to continue" for "key to continue", "Enter your 12-words",
"displaying 12 words", "Enter **W**ord #N" on a letter wheel of eight places
(`type-word.inc`), "PIN is set" with no "!", "Passphrase encryption?",
"Confirm Passphrase", and a last "Do you want to sign this Bitcoin
transaction?" before signing. Shared parts: `recover-abandon.inc` (power-on
to a restored wallet and a USB session; `checkpoint restored`),
`type-word.inc`, `pin-1234.inc`, `setup-done.inc`.

On every published release, 3.7.1 to 3.21.0, both builds where two are
published (the Bitcoin-only `-btc-` and the full one): 80 of 80 pass on
the sixteen images that load, `--versions all --jobs 3`, 1042 s of wall
time, 2026-12-09. The older
releases' wording ("Use This Passphrase?", no full stops, "display 12
words", a message's "sign this Bitcoin transaction?" on 3.7.1 and 3.9.0)
is taken where it shows. On rsemu 0.0.30 (2026-12-10): 100 of 100 on
twenty images, 2125 s: 3.14.0, whose bare file is one byte short, and
3.10.0-3.10.2, published only so, load from their assets with the SE app
appended, which the listing offers in their place (docs/wallets/onekey.md,
*Classic 1S: the SE protocol*).

```sh
wltemu matrix --model onekey-classic1s --versions all --jobs 3 \
  --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
```

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: `image fw:3.21.0` (the Bitcoin-only build, listed first),
   fetched from OneKey's GitHub releases and checked against the release's
   digest (3.7.1, 3.9.0 and 3.11.0 have none: unverified, their SHA-256
   pinned at first download). It carries its bootloader. The
   SE's own application (`thd89_app_*.enc`) is not used: it cannot run.
   Never commit images.
3. The glyph font `onekey-classic1s.glyphs`: the Classic's
   (`onekey-classic.glyphs`, learned from emulator renders of the vendor's
   font, so not in the repository) serves as it is, on every release; copy
   it under that name beside the scenarios or in
   `~/.local/share/wltemu/glyphs/`.
