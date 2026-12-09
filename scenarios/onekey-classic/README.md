# OneKey Classic scenarios

The stock OneKey Classic firmware (application 3.12.0 on its stock
bootloader 2.0.0) doing real work in the emulator, driven on its own four
keys and, over USB, by wltemu itself: the Classic speaks the Trezor wire
protocol, so the native `trezor` steps (docs/automation.md, *Trezor steps*)
are its host, and nothing is installed beside wltemu. Each scenario reads
the device's OLED with the glyph matcher and checks the result with code
that is not OneKey's: the `btc` steps (BIP-39/32, addresses, script
verification and secp256k1). They are offline and deterministic.

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | "Create New Wallet" on the device: the 12 words generated there are read off its two "Recovery Phrase" pages, the device's word quiz is answered from them ("Check Word #N": the right one of three found on the screen), a PIN set; then the wallet's addresses over USB | the words are a valid BIP-39 mnemonic and derive the BIP-44 and BIP-84 addresses the device reports |
| `restore.wlt` | "Import Wallet" on the device: "abandon x11 about" typed letter by letter (`type-word.inc`), read back off the device's own summary pages, a PIN set; the BIP-84 and BIP-44 addresses shown on the device and confirmed there | the vector's addresses, derived again by wltemu |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device; an address with passphrase `TREZOR` (sent on `PassphraseRequest`) | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend (one input from a made-up previous transaction, an external output, change); the session answers every `TxRequest`; the device's confirmations | the input's scripts and signature verified against the spent output (BIP-143, ECDSA, Bitcoin Core's standard script rules); outputs compared |
| `sign-message.wlt` | `SignMessage`, confirmed on the device | the signature verified by public-key recovery (SEC 1) against the address |

Shared parts (`include`): `recover-abandon.inc` (power-on to a restored
wallet, PIN 1234, a USB session), `type-word.inc` (one word on the word
entry), `pin-1234.inc` (the PIN screen), `setup-done.inc` (the screens
after the PIN, to the home screen).

`recover-abandon.inc` ends with `checkpoint restored`: with a prefix cache
(`wltemu matrix` by default, `wltemu script --prefix-state DIR`) the state
reached there is kept, and restore, passphrase, sign-btc and sign-message
resume from it instead of setting the wallet up again (docs/automation.md,
*Prefix states*). All five on every 3.x release, 3.0.0 to 3.12.0 (twelve;
3.11.0 and 3.12.0 checked against their digest, the older ones unverified,
their first-seen SHA-256 pinned): 60 of 60 pass, `--jobs 3`, 1212 s of
wall time, 2026-12-09, and again on rsemu 0.0.30, 1356 s, 2026-12-10
(docs/wallets/onekey.md, *Across releases*). The PIN pad's last step looks
for its check mark (`✓`): the font needs that glyph (and `•` for the digits
entered) on the releases before 3.12.0. The
scenarios take the older releases' wording and page order, each checked
where it shows. The 2.x releases stop at "Unknown bootloader detected" on
bootloader 2.0.0, the only one published.

```sh
wltemu matrix --model onekey-classic --jobs 3 \
  --versions 3.12.0,3.11.0,3.10.0,3.9.0,3.8.0,3.7.1,3.6.0,3.4.0,3.3.0,3.2.0,3.1.0,3.0.0 \
  --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
```

## How the device is driven

- **Keys**: `ok`, `up`, `down`, `back` (PC2, PC3, PC5, PA1; docs/wallets/onekey.md).
- **PIN**: each place starts on a digit the device picks, `down` steps it
  (0-9, then ✓), `ok` takes it; ✓ ends the PIN. The scenario reads the digit
  shown and steps until it is the one wanted.
- **Words**: each place offers the letters that can follow what is typed,
  `down` steps, `ok` takes one; once few words are left the device lists
  them, and the scenario steps to the one wanted.
- **Titles** are drawn in a bar with rounded ends, which the reader does
  not take for a highlight bar on the whole screen: the scenarios read them
  by region (`region 3 0 122 11`), which crops the rounded ends.

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: `image fw:3.12.0` and `bootloader auto`. wltemu fetches
   both from OneKey's GitHub releases into its cache: the application
   checked against the release's digest, the bootloader (published only
   inside the `classic-boot` 2.0.0 updater, an asset with no digest)
   against a SHA-256 pinned in wltemu. Never commit images.
3. The glyph font `onekey-classic.glyphs`, learned from emulator renders of
   the vendor's font, so not in the repository: beside the scenarios or in
   `~/.local/share/wltemu/glyphs/`. A screen with an unknown glyph reads `?`
   there; teach it from the scenario's `final.png` (or a `png` it saved):

   ```sh
   FONT=~/.local/share/wltemu/glyphs/onekey-classic.glyphs
   wltemu glyphs show  final.png --font $FONT
   wltemu glyphs learn $FONT final.png --line 1 --text "Your backup is complete."
   wltemu glyphs learn $FONT final.png --region 3,0,122,11 --text "Set PIN"
   ```

   The recovery phrase pages carry a scroll bar at the right edge that joins
   every row into one band: read and teach them by region
   (`--region 0,12,124,38`).

## Running

```sh
cd scenarios/onekey-classic
wltemu script onboarding.wlt   --out /tmp/ok-onboarding
wltemu script restore.wlt      --out /tmp/ok-restore
wltemu script passphrase.wlt   --out /tmp/ok-passphrase
wltemu script sign-btc.wlt     --out /tmp/ok-sign-btc
wltemu script sign-message.wlt --out /tmp/ok-sign-message
```

Each takes two to four minutes of host time (two to four minutes of virtual
time: the device's own flows are slow, writing the wallet alone takes most
of a minute).
