# Automation: fetching firmware, driving wallets, running matrices

This is the user guide to PLAN §6 (phases 1 and 4). Everything here is built
on the `Wallet` trait (`src/wallet/mod.rs`) and nothing more specific, so it
drives every board the same way: the Coldcard Mk3 today, the Mk4, Trezors and
OneKeys as their boards land.

| piece | where | what |
|---|---|---|
| firmware fetcher + cache | `src/bin/wltemu/fw.rs`, `pgp.rs`, `http.rs` | `wltemu fw list/fetch` |
| driver | `src/drive/mod.rs` | Rust API: keys, touch, typing, waits, hashes, PNGs, entropy |
| glyph matcher | `src/drive/glyph.rs`, `src/bin/wltemu/glyphs.rs` | read text off the screen; `wltemu glyphs` |
| scenario format | `src/drive/script.rs`, `src/bin/wltemu/script.rs` | `.wlt` files; `wltemu script` |
| matrix runner | `src/drive/report.rs`, `src/bin/wltemu/matrix.rs` | `wltemu matrix`: JSON, JUnit, contact sheet |
| examples | `scenarios/*.wlt` | |
| tests | `tests/drive.rs`, unit tests | a synthetic `Wallet`: no firmware needed |

The library part (`wltemu::drive`) is `no_std + alloc` and does no I/O; the
CLI does the files and the network. The emulator runs at about ×0.05 of real
time today (rsemu#87), so a scenario that waits 10 s of virtual time takes
over three minutes. Keep scenarios short; the matrix runs versions in
parallel.

## Firmware: `wltemu fw`

```sh
wltemu fw list  coldcard-mk3                 # every image the model's sources list
wltemu fw list  coldcard-mk3 --source catcard
wltemu fw fetch coldcard-mk3 3.0.6           # prints the cached path
wltemu fw fetch coldcard-mk4 5.4.5 --factory # the -factory image (bootloader)
wltemu fw fetch coldcard-mk3 catcard-mk3-7.0.0-beta1.dfu   # by file name
```

Sources and trust are the web UI's (docs/firmware.md):

- **Coldcard**: Coinkite's `signatures.txt`. Its clearsigned PGP signature is
  checked against the pinned release key (`src/bin/wltemu/coinkite-key.asc`,
  fingerprint `4589 779A DFC1 4F33 2753 4EA8 A3A3 1BAD 5A2A 5B10`, the same
  block as `web/src/firmware/coinkite-key.ts`) on **every** read, cached or
  not, and only the signed text is used. A cached list that stops verifying
  is fetched again once; if that fails too, nothing from it is offered.
  `pgp.rs` is a port of `web/src/firmware/pgp.ts`: v4 RSA key, one v4
  canonical-text signature, SHA-256/384/512, RSASSA-PKCS1-v1_5 from
  purecrypto.
- **GitHub releases** (CatCard, OneKey): the API's per-asset `digest`; bytes
  through `gh-release.tibane.net`. Assets without a digest are not offered.
- **Trezor**: `releases.json`. No checksum is published, so these images are
  listed as **UNVERIFIED**. The SHA-256 of the first download is recorded
  beside the file, so a cached copy that changes later is still caught.

The cache is `$XDG_CACHE_HOME/wltemu/fw` (or `~/.cache/wltemu/fw`; `--cache
DIR` overrides): `lists/` holds the raw lists (refreshed after an hour; a
stale copy is used, with a warning, when the network fails), `files/<source>/`
the images. **Every read of an image checks its SHA-256** against the trusted
list (or the first-seen record); a mismatch discards the copy and downloads
again, and a download that does not match is refused.

HTTPS is purecrypto's TLS (certificates checked against its embedded roots)
under a small HTTP/1.1 GET of ours (`http.rs`); see the `Cargo.toml` comment
for why not a general HTTP crate.

## The driver: `wltemu::drive`

```rust
use wltemu::drive::{Driver, Predicate, ms};
let mut d = Driver::new(wltemu::wallet::open("coldcard-mk3", &image)?);
d.set_font(Some(font));                       // for text conditions
d.wait_until(&Predicate::Text("Replug".into()), ms(10_000))?;
d.press("ok")?;                               // down 80 ms, then a 120 ms gap
d.type_text("1234")?;                         // keypad labels, or a keyboard
d.expect(&Predicate::Changed)?;
let png = d.png();                            // the screen as a PNG
let e = d.entropy_since_mark();               // per Model::entropy_sources
```

- **Time** is the wallet's virtual time (`Driver::now_ns`). `wait_until`
  advances in `poll_ns` slices (10 ms) and re-checks when the frame changes.
- **Keys** are named by their catalog labels, case-insensitive (`ok`, `x`,
  `1`, `left`, `right`). `press` holds a key for `key_down_ns` (80 ms) then
  pauses `key_gap_ns` (120 ms); `hold`/`release` give full control. `touch`
  taps (x, y) on models with a touch panel; `type_text` presses the key whose
  label is each character, or sends keyboard events on the Coldcard Q.
- **Screen conditions** (`Predicate`): `Hash` (FNV-1a 64 over the frame,
  `frame_hash`), `RegionHash`, `Changed` / `RegionChanged` (against the last
  mark; every input call marks first), `Lit` (anything differs from the
  background), `Text` / `RegionText`, and `Not`.
- **Entropy**: `entropy()` reads `Wallet::entropy()`; `mark_entropy` and
  `entropy_since_mark` give deltas.
- **Snapshots**: the `Wallet` trait has none yet, so the scenario's
  `snapshot` command fails with a message saying so. When the trait grows
  `snapshot`/`restore`, the driver wraps them and the matrix can fork from a
  shared boot prefix.

## Reading text: glyph templates

Vendor fonts are bitmaps inside vendor firmware, so wltemu ships none and
copies none. Instead, templates are **learned from emulator renders**: save a
frame, tell wltemu what it says, and it keeps one template per character.
Matching is exact bitmap equality (renders are pixel-exact and
deterministic), so there are no false positives to tune.

```sh
# in a scenario: png replug.png
wltemu glyphs show  replug.png                          # how it segments
wltemu glyphs learn ~/.local/share/wltemu/glyphs/coldcard-mk3.glyphs replug.png --text "Replug"
wltemu glyphs show  replug.png --font ~/.local/share/wltemu/glyphs/coldcard-mk3.glyphs
```

`--text` gives every text line of the frame, separated by `|` (or one line
with `--line N`); spaces do not count as glyphs but teach the space width.
Learning refuses, and changes nothing, when a line's glyph count does not
match its label, or when a glyph is already known as another character
(`--force` relabels).

How a frame is read (details in `src/drive/glyph.rs`): binarise against the
most common colour (so light-on-dark and dark-on-light both work); split into
lines at blank rows (a 1-row gap next to a sliver, the dot of an `i`, does not
split); a line whose box has ink on all four edges is a highlight bar and is
read inverted; split lines into glyphs at blank columns; place each glyph
against the line's baseline (`-` vs `_`); a gap of at least the learned space
width is a space. A text condition matches if one line contains the text, or
the whole screen does once whitespace is removed.

Limits: touching glyphs read as one unknown glyph (`?`); identical bitmaps
(`l`/`I` in some fonts) cannot be told apart. Fonts are plain text
(`font`, `space`, `glyph <char> <w> <h> <rise> <rows...>`), one per firmware
font. **Learned fonts are renders of vendor fonts, so they are kept out of
the repository**: scenarios name them by file, looked up beside the scenario
and then in `$XDG_DATA_HOME/wltemu/glyphs/` (`~/.local/share/wltemu/glyphs/`).

## Scenarios: `.wlt`

```text
# comments start with #
model   coldcard-mk3
image   fw:3.0.6                    # or a path, relative to this file
font    coldcard-mk3.glyphs         # optional; for text conditions
seed    1                           # recorded (Wallet has no seed input yet)

wait    screen changed              within 5s
boot    until screen ~ "Replug"     within 10s
press   ok
type    1234
expect  screen ~ "Confirm PIN"
expect  region 0 0 128 16 == 6b1c0e3a9f2d4c11
expect  screen changed              within 2s     # `within` makes it a wait
expect  entropy STM32L496RGT6 delivered >= 32
png     after-pin.png
```

| command | meaning |
|---|---|
| `model <id>`, `image <path\|fw:VERSION[:factory]>`, `font <file>`, `seed <n>` | header (any line; applied before the steps) |
| `run <time>` | advance virtual time |
| `press <key>`, `hold <key>`, `release <key>` | keys by label |
| `type <text>` | one key per character |
| `touch <x> <y>` | tap the touch panel |
| `wait <cond> within <time>` (`boot until <cond> within <time>`) | run until the condition holds |
| `expect <cond> [within <time>]` | check now (or wait) |
| `expect entropy <source> <draws\|delivered\|internal> <op> <n>` | entropy since `mark entropy` (source by part number prefix or index; op `>= > <= < ==`) |
| `mark [screen]`, `mark entropy` | references for `changed` and `expect entropy` |
| `keytime <down> <gap>` | how long `press` holds a key |
| `png <file>` | save the screen |
| `show` | log the screen's hash and text |
| `usb send <hex>`, `usb expect <hex> [within <time>]` | raw USB payloads via `Wallet::usb_send/usb_take` |
| `card insert <image>\|blank` | push a microSD card in (an image file, or a freshly formatted 32 MiB card) |
| `card eject` | take it out |
| `card put <name> <file>` | card out (a blank one if the slot is empty), `file` written onto it as `name`, card back in |
| `card get <name-or-glob> <file>` | save the one file on the card matching (`*-signed.psbt`) as `file` |
| `card expect <name-or-glob> [within <time>]` | exactly one file matches (polls every 500 ms of virtual time) |
| `card save <file>` | the whole card image |
| `snapshot <name>` | not supported yet (fails, saying so) |

Conditions: `[not] screen|region X Y W H` then `~ "text"`, `!~ "text"`,
`== HASH`, `!= HASH`, `changed`, `unchanged`, `lit`, `blank`. Times: `30s`,
`500ms`, `1.5s`, `2m`, `100us`; a bare number is milliseconds.

Parsing reports every bad line with its number. The runner stops at the
first failing step and reports its line, the condition, and what the screen
showed (its hash, and its text when a font is loaded).

```sh
wltemu script scenarios/coldcard-mk3-boot.wlt [--image PATH|fw:V] [--font F] [--out DIR] [--cache DIR]
```

Exit status 0 if every step passed, 1 otherwise. `show` lines and the step
list go to stderr; `png` and `card get`/`card save` files to `--out`
(default `.`). Files a scenario reads (`card insert`, `card put`) are found
relative to the scenario file. `WLTEMU_BOOTLOADER=<file>` gives boot code to
an image that carries none, as for `wltemu run` (CatCard on a stock
Coldcard bootloader).

## Cards: microSD images

`Wallet::insert_card(slot, image)`, `card(slot)`, `eject_card(slot)` and
`card_slots()` (src/wallet/mod.rs) are a board's removable media: a card is
a whole image, as `dd` reads it off a real one, and inserting it is a hot
plug at the current virtual instant (the card powers up and the board's
card-detect pin says so). Boards with a socket: every Coldcard (one 32 MiB
SDSC card; on the Q, slot A). `wltemu::fat` (src/fat.rs, on fstool's FAT
driver) makes a blank card the way an SD card ships (MBR, FAT16 at this
size) and reads, writes, lists and globs files on any FAT image, long names
included; it is what the `card put/get/expect` steps use. It is not in the
browser build.

From the command line, `--card` starts `wltemu run` in live mode with a card
in, and stdin takes `card ...` lines (below):

```sh
wltemu run coldcard-mk3 fw.dfu --card blank          # or --card card.img
  card put unsigned.psbt tx.psbt     # card out, file on, card in
  card get *-signed.psbt signed.psbt
  card ls
  card save card.img
```

## Bridges: host tools on the emulated USB

`wltemu run <model> <image> [ms] --bridge <spec>` keeps the wallet running
(for `ms` if given, else until `quit` on stdin) with its USB link offered to
host software (src/bridge/, a small `Bridge` trait pumped between 1 ms
slices of virtual time). The screen is printed when it changes, the USB
state when it changes, and stdin takes keys by label (`ok`, `x`, `1`…),
`hold`/`release`, `card ...`, `show`, `png <file>` and `quit`.

| spec | for |
|---|---|
| `ckcc` / `ckcc:<path>` | Coinkite's `ckcc` CLI and library (`ckcc-protocol`), through their simulator transport: a Unix datagram socket at `/tmp/ckcc-simulator.sock` (`ckcc -x`) or `<path>` (`ckcc -s <path>`) |

```sh
WLTEMU_BOOTLOADER=coldcard-mk3-3.0.6.dfu \
  wltemu run coldcard-mk3 catcard-mk3-7.0.0-beta1.dfu --bridge ckcc
# elsewhere, once the device is configured (`usb=... configured`):
CKCC_DEFAULT_TIMEOUT=600000 ckcc -x version
```

The bridge is a cable: one datagram is one 64-byte HID report each way, as
ckcc's `UnixSimulatorPipe` sends them (its HID report number dropped), so
stock ckcc works unmodified and nothing in wltemu parses the protocol.
Reports sent before the host side has the device configured are dropped
(and counted), as there is no device yet. ckcc waits 3 s of wall time for a
reply and the emulator runs at a fraction of real time, so raise
`CKCC_DEFAULT_TIMEOUT` (ms). `wltemu::bridge::ckcc::{frame, Reassembly}` is
ckcc's report framing, for tests and scripts that speak it directly.

## The matrix: `wltemu matrix`

```sh
wltemu matrix --scenario scenarios/coldcard-mk3-boot.wlt --versions all --jobs 8 --out mk3-matrix
wltemu matrix --scenario s.wlt --model coldcard-mk4 --versions 5.4.5,5.4.4 --factory
```

Lists the model's images (the vendor's own source unless `--source`;
`--factory` for `-factory` images; `--edge` includes Coldcard Edge builds),
fetches and checks each (sequentially: a failed fetch becomes a failed
result), then runs the scenario on `--jobs` threads (default: the CPU count),
oldest version first. Each run builds its own wallet; the image line of the
scenario is ignored. Writes:

| file | what |
|---|---|
| `report.json` | per version: SHA-256 and whether it was verified, pass/fail, the failing step, every step with its virtual time, the final frame hash, `show` lines, host time |
| `junit.xml` | one test case per version |
| `contact-sheet.png` | every final screen, framed green (pass) or red (fail), captioned with its version |
| `<version>/final.png` and the scenario's `png` files | per version |

Exit status 0 if every version passed. The final hash per version is what a
nightly job diffs: a release that changes behaviour shows as a changed hash
or a new failure.

## Tests

`tests/drive.rs` drives a synthetic `Wallet` (a counter on two buttons or a
touch panel, drawn in a 3×5 font made up for the test): the scenario runner
end to end, glyph learning from the fake's own renders, failure reporting,
touch, hashes, and the reports. `src/drive/*` and `src/bin/wltemu/*` carry
unit tests: PNG round trip, segmentation and learning, parsing, the PGP
verifier against a freshly made key and message (and a tampered copy), the
pinned key's fingerprint, the JSON reader, and the cache's SHA-256 checks.
`src/fat.rs` tests the FAT helper (layout, long names, globs, a
whole-device volume); `src/drive/script.rs` runs the `card` steps against a
fake wallet that "signs" a PSBT on its card; `src/bridge/ckcc.rs` checks
ckcc's report framing and drives the bridge with a client socket bound as
ckcc binds one; `tests/coldcard_io.rs` puts a card in a Mk3 running a
hand-assembled loop that watches the card-detect pin.
No test needs firmware or the network.

## Open points

- `Wallet` has no `snapshot`/`restore` and no seed input; `snapshot` and
  `seed` are parsed and reported as unsupported/not applied.
- `usb` steps are raw payloads; vendor tools go through `run --bridge`
  (ckcc today). The local server and the web UI have no bridge or card
  controls yet.
- Trezor's manifest has a `fingerprint` per image; what it hashes is not
  published outside GPL sources, so it is not checked (images are listed as
  unverified).
- The emulator speed (rsemu#87) bounds how much a matrix can do per night.
