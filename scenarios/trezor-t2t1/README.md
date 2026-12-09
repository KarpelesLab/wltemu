# Trezor Model T scenarios

Real Model T firmware doing real work in the emulator, with wltemu itself
as the host: the `trezor` steps speak the Trezor wire protocol natively
(docs/automation.md, *Trezor steps*), so nothing is installed beside wltemu.
Each scenario boots a stock image on its stock bootloader (`bootloader
auto`), drives the touch screen (taps, swipes, "hold to confirm"), reads
the TFT with the glyph matcher, and checks the result with code that is not
Trezor's: the `btc` steps (BIP-39/32, addresses, script verification and
secp256k1, from the outscript crate). The scenarios are offline and
deterministic: no step talks to a node.

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `ResetDevice`: the seed is generated on the device; the 12 backup words are read off three swiped pages, "hold to confirm", then the backup check answered by reading the question and the three answers off the screen | the words are a valid BIP-39 mnemonic and derive the address the device then reports |
| `restore.wlt` | `RecoveryDevice`: "abandon ×11 about" typed on the device's own multi-tap keyboard (`recover-abandon.inc`) | the BIP-84/BIP-44 vector addresses and the BIP-84 account key, derived again by wltemu |
| `passphrase.wlt` | `ApplySettings use_passphrase` turned on on the device; an address with passphrase `TREZOR`, sent from the host on `PassphraseRequest`; the device shows the passphrase it got ("CONFIRM PASSPHRASE: TREZOR") and it is confirmed there | derived from BIP-39's seed for that passphrase |
| `sign-btc.wlt` | `SignTx`: a P2WPKH spend (one input from a made-up previous transaction, an external output, change); the session answers every `TxRequest`; the recipient's address, the amount, the total and the fee read off the screen and confirmed (the last one held) | the input's scripts and signature verified against the spent output (BIP-143 sighash, ECDSA, Bitcoin Core's standard script rules); outputs compared |
| `sign-message.wlt` | `SignMessage`: the signing address and the message read off the screen and confirmed (held) | the signature verified by public-key recovery against the address |
| `bootloader-update.wlt` | a firmware update as a host does it: 2.13.0 asked to `RebootToBootloader` (RESTART), INSTALL FIRMWARE tapped on the bootloader's menu (its USB starts only then), `trezor upload fw:2.13.1` answering every `FirmwareRequest`, INSTALL tapped on "UPDATE FIRMWARE" | `Features` from the bootloader (2.1.16, firmware 2.13.0), the bootloader's `Success`, then `Features` 2.13.1 from the restarted device. No font needed; about 85 s of virtual time |

`recover-abandon.inc` is the restore the last four share (`include`).
It ends with `checkpoint restored`: with a prefix cache (`wltemu matrix`
by default, `wltemu script --prefix-state DIR`) the state reached there is
kept, and the other scenarios resume from it instead of restoring again
(docs/automation.md, *Prefix states*). All five on the twelve releases
that pass (2.1.8 – 2.13.1, *Running* below and 2.5.3), `--jobs 4`, 2026-12-06, wall time: 1615 s with no
cache (`--no-prefix-state`), 895 s with an empty one (each release's
restore run once), 459 s with it filled (the onboarding, which shares
nothing, is then most of it); 60 of 60 pass each way.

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

All five pass on all 50 releases, 2.0.5 to 2.13.1 (2.8.1 and 2.0.5 –
2.0.9 on bootloaders borrowed for the unpublished 2.1.6 and 2.0.0;
docs/wallets/trezor.md, *Model T scenarios*). 2.0.5 – 2.0.7 put up
"Number of words?" at once, with no confirmation before it (the restore
taps the confirmation only when the count is not up), and show "Total
amount: 0.0009 BTC", the amount without the fee, where later releases
show 0.00091 BTC (`sign-btc.wlt` takes either). Older releases draw other screens (the older UI before 2.6; a
passphrase question and a passphrase-state exchange before 2.3): the
scenarios follow them with `repeat 1` / `break if not <screen>` blocks,
which act as an if. Onboarding before 2.6 shows the words on four pages
(two, four, four, two) under an animated "Swipe" hint, so they never
settle: it waits for each page's first number instead, and reads the
backup check ("Select word N of 12:", answers on grey buttons lower down)
with regions that reach the black panel on both sides, so the grey is
background; it reads the question `nospace`, as that face's "12" has a
gap as wide as a space.
2.1.1 and before (2.0.10, 2.1.0 on bootloaders 2.0.2/2.0.3) put the word
count straight up under "Device recovery" and go from it to the keyboard
("Type the 1st word:"); their backup check has two words typed on that
keyboard instead of chosen, and a typed word comes back in a green box
that takes a second tap.
The onboarding's backup check asks for a random word ("Select word N"): a
font that has not met all ten digits of that bold face fails on `nth`
until the missing one is learned from `final.png`. Which N comes up is
fixed by the seed and the entropy the scenario sends, so a release asks
the same N on every run and a font only needs the digits the releases
show (with `seed 1`, 2.1.6 – 2.5.3 ask for word 2 or 4 first). To learn
one: `wltemu glyphs learn $FONT final.png --region 0,55,240,25 --text
"Select word 7 of 12:"` with the digit read off the picture, then set
`space 6` back (learning raises it).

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
set `space 6` back in the file afterwards (text conditions ignore
whitespace when matching the whole screen, so `~ "0.0009 BTC"` still
matches "0 . 0009 BTC"). 6, not 5 (2026-12-10, when the font was
relearned): the older UI's word face leaves 5 columns between a `j` and
the letter after it, which a space of 5 splits ("j ust", and the mnemonic
check then counts 13 words).

Useful regions on 2.13.1: the title `0 0 240 30`; the body `0 60 240 110`;
the confirm button `72 195 160 30`; the restore's "Type word N of 12"
`0 15 240 35`; the onboarding's backup-check answers `16 82 208 32`,
`16 138 208 32`, `16 194 208 32`. Before 2.6: the backup check's question
`0 55 240 25` and answers `0 99 240 40`, `0 142 240 42`, `0 186 240 40`;
the words, page 1 `0 120 200 50`, pages 2 and 3 `0 55 200 108`, page 4
`0 55 200 52` (left of the page dots).
