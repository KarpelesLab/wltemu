# Trezor Model One scenarios

Real Model One firmware doing real work in the emulator, driven by the real
host tool. Each scenario boots a stock image (bootloader included), opens a
UDP bridge to the emulated USB device, runs `trezorctl` against it, presses
the device's buttons, reads its OLED with the glyph matcher, and checks the
result with something that is not Trezor code.

| scenario | what it proves | independent check |
|---|---|---|
| `onboarding.wlt` | `device setup`: the seed is generated on the device, both passes of the 12 backup words are read off the OLED | the words read are a valid BIP-39 mnemonic and derive the address the device then reports (embit) |
| `restore.wlt` | `device recover`: "abandon ×11 about" entered through the matrix recovery, the grid read off the screen | the BIP-84 / BIP-44 test-vector addresses; the account xpub derived by embit |
| `passphrase.wlt` | `set passphrase on` (confirmed on the device), then an address with passphrase `TREZOR` | the BIP-39 vector's seed with that passphrase (embit), and that it differs from the empty passphrase's |
| `sign-btc.wlt` | a regtest transaction, its output and fee confirmed on the device | Bitcoin Core's `testmempoolaccept`, then mined; and the witness signature verified by embit against the spent output's key |
| `sign-message.wlt` | `btc sign-message`, confirmed on the device | the compact signature recovered and verified with a secp256k1 implementation of our own (tools/verify.py) |

`recover-abandon.inc` is the restore part the last four share (`include`).

## Prerequisites

1. A release build of wltemu: `cargo build --release` (the binary is
   `target/release/wltemu`).
2. The firmware: the scenarios say `image fw:1.14.3`, which `wltemu` fetches
   from data.trezor.io into its cache (`wltemu fw fetch trezor-t1b1 1.14.3`);
   `--image PATH` uses a local file instead. Never commit images.
3. Host tools, in a virtualenv outside the repository:

   ```sh
   python3 -m venv ~/.venvs/wltemu-t1
   ~/.venvs/wltemu-t1/bin/pip install trezor embit
   export PATH=~/.venvs/wltemu-t1/bin:$PATH     # trezorctl and python3 with embit
   ```

   Tested with trezor 0.20.2 (trezorctl, LGPL: run as a tool, never read)
   and embit 0.8 (MIT). `TREZORCTL` and `PYTHON` override the commands.
   `script` (util-linux) must be on the PATH: trezorctl reads the matrix
   keys and the passphrase from a terminal, so it runs under `script` for a
   pty. `sign-btc.wlt` needs `bitcoind` and `bitcoin-cli` (Bitcoin Core,
   any recent version).
4. The glyph font `trezor-t1b1.glyphs`. It is learned from emulator renders of
   the vendor's fonts, so it is not in the repository; the scenarios look for
   it beside themselves, then in `~/.local/share/wltemu/glyphs/`. See
   *Learning the font* below.

## Running

```sh
cd scenarios/trezor-t1b1
wltemu script onboarding.wlt   --out /tmp/t1-onboarding
wltemu script restore.wlt      --out /tmp/t1-restore
wltemu script passphrase.wlt   --out /tmp/t1-passphrase
wltemu script sign-btc.wlt     --out /tmp/t1-sign-btc
wltemu script sign-message.wlt --out /tmp/t1-sign-message
```

Each prints its steps with their virtual times, the host commands' output,
and PASSED or FAILED (exit status 0 or 1). Host commands run from this
directory; `$WLT_OUT` is the `--out` directory (the regtest node's datadir
and the transaction files go there). At about ×0.2 of real time a run takes
5 to 15 minutes; `onboarding.wlt` is the shortest.

Across releases (each run gets its own bridge port and regtest node, so
`--jobs` is safe):

```sh
wltemu matrix --scenario restore.wlt --model trezor-t1b1 --versions 1.9.4,1.10.5,1.11.2,1.12.1,1.13.0,1.14.3 --jobs 6 --out /tmp/t1-matrix
```

## Learning the font

`wltemu glyphs learn` labels the glyphs of a saved frame (docs/automation.md).
The font needs: the prompts' bold and regular faces, the icons, the button
labels, the double-size face of the seed words (every lowercase letter),
the capitals and `-` of the recovery grid, the lowercase of its word lists,
and the digits of "Nth word". A scenario that meets an unknown glyph fails
on it, with `?` in the text it read; save that screen (`png name.png` before
the failing step) and label it:

```sh
FONT=~/.local/share/wltemu/glyphs/trezor-t1b1.glyphs
wltemu glyphs show  frame.png --font $FONT                    # how it reads now
wltemu glyphs learn $FONT frame.png --line 4 --text "A-B │ T-Z │ S"
wltemu glyphs learn $FONT frame.png --region 24,31,80,20 --text "habit"
```

Conventions the scenarios and tools rely on: the gaps between the grid's
boxes are `│`; the icons are `ⓘ` and `⍰`; the buttons' marks `✓` and `✗`;
the rule above the buttons `─`. The seed word sits in the region
`24 31 80 20`. The bold `l` and the grid's capital `I` are the same bitmap
(tools/matrix.py reads `l` as `I` in a cell of capitals).

`onboarding.wlt` saves each seed word's screen (`word-<N>thwordis:.png`):
the words are random, so a rare letter (`j`) may first appear in a run that
then fails on it; label it from that file.

To build a font from nothing, run the scenarios with `png` steps added
before each `capture`, and label what they save: `onboarding.wlt` with
24 words (`device setup -t 256`) shows most lowercase letters, and
`restore.wlt` walks the grid's capitals and digits 1 to 12.
