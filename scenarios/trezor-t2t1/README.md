# Trezor Model T scenarios

Real Model T firmware doing real work in the emulator, with wltemu itself
as the host: the `trezor` steps speak the Trezor wire protocol natively
(docs/automation.md, *Trezor steps*), so nothing is installed beside wltemu.
Each scenario boots a stock image on its stock bootloader (`bootloader
auto`), drives the touch screen (taps, swipes, "hold to confirm"), reads
the TFT with the glyph matcher, and checks the result with code that is not
Trezor's: wltemu's own BIP-39/32, addresses and secp256k1 (`btc` steps),
and a Bitcoin Core node over JSON-RPC (`rpc` steps; `$BTC_RPC`, default
`https://rpc.modchain.net/chain/bitcoin/rpc`, mainnet, read-only calls
only).

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `ResetDevice`: the seed is generated on the device; the 12 backup words are read off three swiped pages, "hold to confirm", then the backup check answered by reading the question and the three answers off the screen | the words are a valid BIP-39 mnemonic and derive the address the device then reports |
| `restore.wlt` | `RecoveryDevice`: "abandon ×11 about" typed on the device's own multi-tap keyboard (`recover-abandon.inc`) | the BIP-84/BIP-44 vector addresses and the BIP-84 account key, derived again by wltemu |
| `passphrase.wlt` | `ApplySettings use_passphrase` turned on on the device; an address with passphrase `TREZOR`, sent from the host on `PassphraseRequest`; the device shows the passphrase it got ("CONFIRM PASSPHRASE: TREZOR") and it is confirmed there | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend (one input from a made-up previous transaction, an external output, change); the session answers every `TxRequest`; the recipient's address, the amount, the total and the fee read off the screen and confirmed (the last one held) | the signature verified by wltemu's BIP-143 sighash and ECDSA against the spent output; outputs compared; decoded by Bitcoin Core (`decoderawtransaction`) |
| `sign-message.wlt` | `SignMessage`: the signing address and the message read off the screen and confirmed (held) | the signature verified by wltemu's secp256k1 (public-key recovery) and by Bitcoin Core's `verifymessage` |

`recover-abandon.inc` is the restore the last four share (`include`).

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: the scenarios say `image fw:2.13.1` and `bootloader auto`;
   wltemu fetches both from data.trezor.io into its cache (`bootloader
   auto` takes the bootloader releases.json names for the release, or for
   releases naming none, the one the nearest later release names).
   `--image PATH` uses a local file. Never commit images.
3. The glyph font `trezor-t2t1.glyphs`, learned from emulator renders of
   the vendor's fonts, so not in the repository. The scenarios look for it
   beside themselves, then in `~/.local/share/wltemu/glyphs/`. See
   *Learning the font*.
4. Network access to the RPC node for the `rpc` steps (an `https_proxy`
   is honoured).

## Running

```sh
cd scenarios/trezor-t2t1
wltemu script onboarding.wlt   --out /tmp/t2-onboarding
wltemu script restore.wlt      --out /tmp/t2-restore
wltemu script passphrase.wlt   --out /tmp/t2-passphrase
wltemu script sign-btc.wlt     --out /tmp/t2-sign-btc
wltemu script sign-message.wlt --out /tmp/t2-sign-message
```

Or from the web UI: `wltemu serve --scenarios scenarios`, then the
*Scenarios* view.

Each prints its steps with their virtual times, every wire message both
ways, the checks, and PASSED or FAILED. A run takes 25 to 90 s of virtual
time and two and a half to four minutes of host time (most of it the
restore: twelve words typed on the keyboard).

Across releases (results in docs/wallets/trezor.md, *Model T scenarios*):

```sh
wltemu matrix --scenario restore.wlt --model trezor-t2t1 \
  --versions 2.1.8,2.3.6,2.4.3,2.6.4,2.7.2,2.8.10,2.9.4,2.10.0,2.11.1,2.12.5,2.13.1 \
  --jobs 4 --out /tmp/t2-matrix
```

All five pass on 2.6.4 to 2.13.1; restore, passphrase and both signing
scenarios on 2.1.8, 2.3.6 and 2.4.3 too. Older releases draw other screens
(the older UI before 2.6; a passphrase question and a passphrase-state
exchange before 2.3): the scenarios follow them with `repeat 1` /
`break if not <screen>` blocks, which act as an if. Not yet: onboarding
before 2.6 (an animated "Swipe" hint on the backup pages, another flow),
and 2.5.x, which draws with its colours byte-swapped (docs/wallets/trezor.md).

## Touch and timing

- Taps last 100 ms (the controller reports every 16 ms); "hold to confirm"
  is `touch X Y 2500ms`.
- A tap during a screen's fade-in is dropped: `settle 300ms` (or a `wait`
  on its text, then `settle`) before tapping a new screen.
- The confirm button is the wide one at the bottom right (`touch 160 212`);
  the narrow one at the bottom left cancels.

## Learning the font

`wltemu glyphs learn` labels the glyphs of a saved frame (docs/automation.md).
A scenario that meets an unknown glyph reads it as `?`; its `final.png` (or
the `png` it saved) is the screen to label. The TFT's fonts are
anti-aliased: read a part of the screen with `--region X,Y,W,H`, which is
binarised against its own background, so dark text on the light buttons
reads too.

```sh
FONT=~/.local/share/wltemu/glyphs/trezor-t2t1.glyphs
wltemu glyphs show  frame.png --font $FONT --region 0,0,240,30
wltemu glyphs learn $FONT frame.png --region 0,0,240,30 --text "P{ASS}PHR{AS}E WALL{ET}"
```

Letters that touch in the bold face are one glyph, written `{ab}`: when a
line's glyph count does not match its label, the error prints each glyph's
`width@x`, from which the groups follow. The capital `I` and the lowercase
`l` are the same bitmap in the body font; keep it labelled `l`. The address
and amount font is monospaced, with gaps between its letters as wide as
the body font's space: learning a line of it raises the font's `space`, so
set `space 5` back in the file afterwards (text conditions ignore
whitespace when matching the whole screen, so `~ "0.0009 BTC"` still
matches "0 . 0009 BTC").

Useful regions on 2.13.1: the title `0 0 240 30`; the body `0 60 240 110`;
the confirm button `72 195 160 30`; the restore's "Type word N of 12"
`0 15 240 35`; the onboarding's backup-check answers `16 82 208 32`,
`16 138 208 32`, `16 194 208 32`.
