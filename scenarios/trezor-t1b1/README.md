# Trezor Model One scenarios

Real Model One firmware doing real work in the emulator, with wltemu itself
as the host: the `trezor` steps speak the Trezor wire protocol natively
(docs/automation.md, *Trezor steps*), so nothing is installed beside wltemu.
Each scenario boots a stock image (bootloader included), presses the
device's buttons, reads its OLED with the glyph matcher, and checks the
result with code that is not Trezor's: wltemu's own BIP-39/32, addresses
and secp256k1 (`btc` steps), and a Bitcoin Core node over JSON-RPC (`rpc`
steps; `$BTC_RPC`, default `https://rpc.modchain.net/chain/bitcoin/rpc`,
mainnet, read-only calls only).

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `ResetDevice`: the seed is generated on the device; both passes of the 12 backup words are read off the OLED and agree | the words are a valid BIP-39 mnemonic and derive the address the device then reports |
| `restore.wlt` | `RecoveryDevice`, matrix method: "abandon ×11 about" entered by reading each grid off the screen (`trezor matrix`); the BIP-84 and BIP-44 addresses shown on the OLED and confirmed there | the BIP-84/BIP-44 vector addresses, derived again by wltemu; the account zpub; the node's `validateaddress` |
| `passphrase.wlt` | `ApplySettings use_passphrase` confirmed on the device; an address with passphrase `TREZOR` (sent on `PassphraseRequest`) | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend (one input from a made-up previous transaction, an external output, change); the session answers every `TxRequest`; the output address and amount, the total and the fee confirmed on the device, as shown | the signature verified by wltemu's BIP-143 sighash and ECDSA against the spent output; outputs and fee compared; decoded by Bitcoin Core (`decoderawtransaction`) |
| `sign-message.wlt` | `SignMessage`, the message and address confirmed on the device | the signature verified by wltemu's secp256k1 (public-key recovery, SEC 1) and by Bitcoin Core's `verifymessage` |

`recover-abandon.inc` is the restore part the last three share (`include`).

## Prerequisites

1. A release build: `cargo build --release`.
2. The firmware: the scenarios say `image fw:1.14.3`, which wltemu fetches
   from data.trezor.io into its cache; `--image PATH` uses a local file.
   Never commit images.
3. The glyph font `trezor-t1b1.glyphs`, learned from emulator renders of
   the vendor's fonts, so not in the repository. The scenarios look for it
   beside themselves, then in `~/.local/share/wltemu/glyphs/`. See
   *Learning the font*.
4. Network access to the RPC node for the `rpc` steps (an `https_proxy`
   is honoured).

## Running

```sh
cd scenarios/trezor-t1b1
wltemu script onboarding.wlt   --out /tmp/t1-onboarding
wltemu script restore.wlt      --out /tmp/t1-restore
wltemu script passphrase.wlt   --out /tmp/t1-passphrase
wltemu script sign-btc.wlt     --out /tmp/t1-sign-btc
wltemu script sign-message.wlt --out /tmp/t1-sign-message
```

Or from the web UI: `wltemu serve --scenarios scenarios`, then the
*Scenarios* view (live screen, steps, every wire message, variables).

Each prints its steps with their virtual times, every wire message both
ways (`trezor -> GetAddress {...}`), the checks, and PASSED or FAILED. A run
takes about a minute of host time.

Across releases:

```sh
wltemu matrix --scenario restore.wlt --model trezor-t1b1 --versions 1.9.4,1.10.5,1.11.2,1.12.1,1.13.0,1.14.3 --jobs 6 --out /tmp/t1-matrix
```

## Learning the font

`wltemu glyphs learn` labels the glyphs of a saved frame (docs/automation.md).
A scenario that meets an unknown glyph fails on it, with `?` in the text it
read; its `final.png` (or the `png` it saved) is the screen to label:

```sh
FONT=~/.local/share/wltemu/glyphs/trezor-t1b1.glyphs
wltemu glyphs show  frame.png --font $FONT                    # how it reads now
wltemu glyphs learn $FONT frame.png --line 4 --text "A-B │ T-Z │ S"
wltemu glyphs learn $FONT frame.png --region 24,31,80,20 --text "habit"
```

Conventions: the gaps between the grid's boxes are `│`; the icons `ⓘ`, `⍰`
and `⊞` (the recovery grid's); the buttons' marks `✓` and `✗`; the rule above
the buttons `─`. The seed word sits in the region `24 31 80 20` (1.10 and
later, on a bar); before 1.10 it is drawn large on the panel, in the region
`0 26 128 24` (rows 27..43 with descenders, clear of the "1st word is:" line
above, which ends at row 25, and of the rule at row 51). A region starting
higher (`0 24 128 22`) takes in the bottom two rows of that line: they join
the word's band and its letters into blobs, and the 2–3 pixel fragments
at its right end are those rows' letters. Templates 17 rows tall whose top
row is such a fragment (then blank rows) were learned that way and are
worth deleting from a font. The large face's letters stand two columns apart, so each is learned
alone; a blob of touching letters is read by splitting it into them, and
taught letter by letter with `[a b]` or `[a:W b]` (docs/automation.md). The bold
`l` and the grid's capital `I` are the same bitmap: keep it labelled `l`
(the matrix step reads it as `I` in a cell of capitals). When rows of text
touch (descenders), match a row by region instead of the whole screen
(`passphrase.wlt`).

To build a font from nothing: run `onboarding.wlt` with `strength=256`
(24 words cover most lowercase letters; it saves every word's screen), then
`restore.wlt` (the grid's capitals and word lists, the address font).
