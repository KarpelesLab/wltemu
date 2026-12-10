# Automation: fetching firmware, driving wallets, running matrices

This is the user guide to PLAN §6 (phases 1 and 4). Everything here is built
on the `Wallet` trait (`src/wallet/mod.rs`) and nothing more specific, so it
drives every board the same way: the Coldcard Mk3 today, the Mk4, Trezors and
OneKeys as their boards land.

| piece | where | what |
|---|---|---|
| firmware fetcher + cache | `src/bin/wltemu/fw.rs`, `pgp.rs`, `src/http.rs` | `wltemu fw list/fetch` |
| driver | `src/drive/mod.rs` | Rust API: keys, touch, typing, waits, hashes, PNGs, entropy |
| glyph matcher | `src/drive/glyph.rs`, `src/bin/wltemu/glyphs.rs` | read text off the screen; `wltemu glyphs` |
| scenario format | `src/drive/script.rs`, `src/bin/wltemu/script.rs` | `.wlt` files; `wltemu script` |
| matrix runner | `src/drive/report.rs`, `src/bin/wltemu/matrix.rs` | `wltemu matrix`: JSON, JUnit, contact sheet |
| web runs | `src/serve/run.rs`, `src/bin/wltemu/serve.rs`, `web/src/scenarios.js` | scenarios run from the web UI, streamed live (below) |
| bridges | `src/bridge/` | the emulated USB device offered to vendor host tools (`udp:` for trezorlib) |
| host steps | `src/drive/script.rs` (`Host`), `src/bin/wltemu/script.rs` (`DirHost`) | host commands beside the wallet, variables, loops |
| Bitcoin checks | `src/drive/btc/` (`btc` feature) | BIP-39/32 derivation, addresses, signed messages, transaction verification, backed by the outscript crate; optional JSON-RPC to a node: independent of the wallet vendor |
| examples | `scenarios/*.wlt`, `scenarios/trezor-t1b1/` | the Model One's end-to-end scenarios; `docs/scenarios.md` is the plan for every wallet |
| tests | `tests/drive.rs`, `tests/bridge.rs`, unit tests | a synthetic `Wallet`: no firmware needed |

The library part (`wltemu::drive`) is `no_std + alloc` and does no I/O; the
CLI does the files and the network. The emulator runs at about ×0.05 of real
time today (rsemu#87), so a scenario that waits 10 s of virtual time takes
over three minutes. Keep scenarios short; the matrix runs versions in
parallel; and a build with the `jit` feature runs most Cortex-M boards
1.5 to 2.5 times faster with `--engine jit` ("Engines" below).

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
- **Trezor**: `releases.json`, from the `trezor/data` GitHub repository
  first and data.trezor.io as the fallback (images and `bootloader auto`
  too). No checksum is published, so these images are
  listed as **UNVERIFIED**. The SHA-256 of the first download is recorded
  beside the file, so a cached copy that changes later is still caught.

The cache is `$XDG_CACHE_HOME/wltemu/fw` (or `~/.cache/wltemu/fw`; `--cache
DIR` overrides): `lists/` holds the raw lists (refreshed after an hour; a
stale copy is used, with a warning, when the network fails), `files/<source>/`
the images. **Every read of an image checks its SHA-256** against the trusted
list (or the first-seen record); a mismatch discards the copy and downloads
again, and a download that does not match is refused.

HTTPS is [rsurl](https://crates.io/crates/rsurl) (KarpelesLab; purecrypto's
TLS, certificates checked against its embedded roots) behind `src/http.rs`:
`https://` only, redirects included, and the proxy from the environment
(`https_proxy`, `no_proxy`).

`wltemu serve` lists and fetches firmware for the web UI with this same
fetcher and cache (`--cache DIR`), so a page connected to it never reaches
the internet itself (docs/firmware.md, *Through `wltemu serve`*).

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
- **Save states**: `save_state()` and `load_state(&bytes)` write and load
  the wallet's whole state with the driver's virtual clock ("Save states"
  below); the scenario steps are `snapshot <name>` and `restore <name>`,
  `state save <file>` and the `state <file>` header ("Scenarios from a
  state"), and `checkpoint <name>` ("Prefix states").

## Save states

A save state is the running wallet written to bytes: rsemu's machine
snapshot (every device: the core, RAM, flash, the display controller, the
secure elements, the card in the slot) and what wltemu keeps beside the
machine (the USB host that plays the PC, SE1's tap on a Coldcard, the
replug bookkeeping), in a `.wltstate` file (`src/wallet/state.rs` documents
the format). Loading one continues **bit for bit**: a wallet saved, loaded
into a fresh wallet of the same image, and run for N ms has the screen, the
diagnostics line and the rsemu state of the wallet that ran straight
through (`tests/save_state.rs` checks exactly that, and the whole state's
bytes too).

```rust
let bytes = wallet.save_state()?;      // Wallet: model + image identity + versions
wallet.load_state(&bytes)?;            // refused if any of them differ
let bytes = driver.save_state()?;      // the same, plus the driver's clock
driver.load_state(&bytes)?;
```

| | |
|---|---|
| **Boards** | every family: Coldcard (Mk3, Mk4, Mk5, Q), Trezor (Model One, Model T, Safe 3, Safe 5), OneKey (Classic, Classic 1S, Pro, Touch), KeepKey, Specter DIY, BitBox02, Passport, Krux. A board that cannot save says so (`Error::Unimplemented`). |
| **Refused** | a state of another model, of another image (FNV-1a 128 of the image, of the bootloader it was given, the machine seed and the resource package it was given), or written by another wltemu or rsemu version, with a message naming both sides; the wallet runs on as it was. A truncated or malformed file is refused the same way. |
| **At every instant** | enumeration included: a control transfer the USB host has under way is saved with rsemu's `ControlTransfer::save` and resumes at the transaction it had reached (tests/save_state.rs forks a published Model One and KeepKey at every millisecond of their enumeration). |
| **Not in a state** | the entropy counters (they keep counting), the frame `generation` (it moves on, so front ends redraw), and what runs beside a driver: a Trezor host session is stopped by a load (its half of the conversation belongs to the run replaced; start another), a USB bridge stays attached. Scenario variables are not rewound by `restore`. |
| **Size** | sections are run-length coded, so erased flash and empty cards cost next to nothing: about 0.5 MB for a booted Model One, 1.5 MB for a Coldcard Mk4 or Q (whose socket model holds a 32 MiB card even when the slot is empty). |

States cross hosts: one the CLI wrote loads in the browser build and runs
on to the same state (rsemu's snapshot format is little-endian and
fixed-width by design).

**CLI.** `wltemu run <model> <image> [ms] --load-state FILE` continues from
a state before running; `--save-state FILE` writes one at the end (both
forms of `run`; the live form also writes it on `quit`, and takes `save
<file>` and `load <file>` lines on stdin). The image (and
`WLTEMU_BOOTLOADER`, `--seed`) must be the ones the state was taken on.

**Web UI.** The *Save state* panel (beside *Firmware*) downloads a
`.wltstate` file and keeps it, named, in the browser's IndexedDB with the
firmware image it was taken on (when the page holds the image's bytes; one
the local server fetched stays on the server). *Load* takes a saved state
or a dropped file: on the open wallet if it fits, else after re-opening the
image the browser kept for it; the screen comes back and the wallet runs
on. The browser build's exports are `wltemu_save_state()` (1 and the bytes
in the result buffer, or 0 and `{"error"}`), `wltemu_load_state(ptr, len)`
and `wltemu_state_info(ptr, len)` (`{"ok": {model, image, wltemu, rsemu,
sections, fits, why?}}`). The local server (`wltemu serve`,
src/serve/session.rs) answers the same on the session's WebSocket:

| call | args | answer |
|---|---|---|
| `saveState` | | `{bytes: n}`, right after the file itself as a binary message of type 2 (`[2, 0, 0, 0]` then the `.wltstate` bytes) |
| `loadState` | the binary message sent just before | `null`, and the restored screen as a whole frame; or the refusal. A paused run loop stays paused (`pause {paused: false}` runs it on) |
| `stateInfo` | the binary message sent just before | `{model, image, wltemu, rsemu, sections, fits, why?}`: `fits` is whether it loads into the open wallet (`null` with none open), `why` the refusal when not |

**Storage.** The panel's *storage* button lists what this browser keeps for
the page, all models: every state (name, model, size) and every firmware
image kept for them (size, how many states need it), with the browser's own
usage and quota figures (`navigator.storage.estimate()`), and deletes
either. An image goes by itself when the last state taken on it is deleted,
and the panel drops any image no state needs when it opens (images kept by
earlier pages). Deleting an image a state still needs is allowed: that
state then loads only while the image is open (`web/src/states.js`).

### Scenarios from a state

A scenario can start where another left off instead of at power-on:

```text
model   trezor-t1b1
image   fw:1.14.3
font    trezor-t1b1.glyphs
state   restored.wltstate          # header: start from this state

trezor  send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS
...
```

and writes such a state with `state save <file>` (the CLI puts it in
`--out`; a run in the web UI shows it with the run's files to download, and
the browser build also keeps it with its image in the *Save state*
panel's IndexedDB store). In the browser build, which has no files, the
scenarios tab asks for the state a `state` header names (the listing's
`state`): a `.wltstate` file the user picks, or one of the states the
browser keeps for the model (those the *Save state* panel saved, and those
`state save` steps wrote); the page hands it over by the header's name
(`wltemu_stage` kind 4, `BundleHost::add_input`). `wltemu script X.wlt --load-state FILE` is the
header given on the command line (relative to the current directory, where
the header is relative to the scenario). The state must be of the
scenario's model and image (and bootloader, machine seed, wltemu and rsemu
versions): anything else is refused before the first step, as the
`Save states` refusals say, with the file named
(`state p.wltstate: this save state was taken on another firmware image
...`).

A **run state** is a `.wltstate` with one more section, `script`
(`src/drive/script/runstate.rs`): what the runner carries between steps
beyond the wallet and the clock. So the scenario that starts from it sees
what the steps after a `state save` in the original would have seen:

| in a run state | |
|---|---|
| the wallet, the driver's clock | the `board` and `driver` sections, as any save state |
| variables | every `env`/`capture` value (`$MNEMONIC` after `include recover-abandon.inc`) |
| the screen mark | what `screen changed` compares with |
| the last `trezor expect` / `ckcc expect` fields, the last `rpc` result | for `capture` |
| `keytime`, `host timeout` | as set |
| `snapshot`s | the in-memory ones, for `restore` |
| a Trezor (or KeepKey) host session | its settings (auto `ButtonAck`, passphrase) and clock; it is attached again on load. It must be idle: nothing queued, half-received or received and not taken, no `sign-tx` in progress, or the save is refused saying which |

Not in it: a ckcc session, a bridge, host processes (a save with any of
them attached is refused), the entropy counters (they start at zero in the
run that loads it, so `expect entropy` counts from there), and the steps
that produced it. Any save state loads as a scenario's `state` (one from
the web UI's panel or `wltemu run --save-state`: no variables, no session),
and a run state loads anywhere a save state does (its extra section is
ignored).

### Prefix states: `checkpoint`

Scenarios of one wallet often share a long beginning: the four Model One
scenarios that need a seed first restore "abandon x11 about" by matrix
recovery (`include recover-abandon.inc`, about 23 s of virtual time and
40 s of host time, of which the rest of each scenario is a few seconds).
A `checkpoint <name>` step marks the end of such a prefix. When the front
end keeps a **prefix cache**, the run state reached there is kept, keyed by
everything that decides it, and any later run of any scenario with the
same prefix continues from it instead of running it:

```sh
wltemu script restore.wlt    --prefix-state ~/.cache/wltemu/prefix   # runs the prefix, keeps it
wltemu script sign-btc.wlt   --prefix-state ~/.cache/wltemu/prefix   # resumes at the checkpoint
```

The key is an FNV-1a 128 of: the wltemu and rsemu versions; the wallet's
identity (model, image, bootloader, machine seed); the glyph font's
`space` and `pitch` (not its glyphs, below); the state the run started
from (`state` header), if any; the driver's timings and clock at the start;
and every step up to the checkpoint **as parsed** (the command, not its
spelling: comments, spacing and the line it sits on do not matter, so the
same `include` at another line of another scenario shares it).

The font's glyphs are left out so that learning glyphs does not throw
every kept state away. In their place a prefix state keeps every glyph
the run read off the screen before the checkpoint, with what it read as
(`Driver::record_reads`; a few hundred small bitmaps), and a run resumes
from it only when its own font reads each of them the same way: a font's
reading of a screen is its segmentation (the bitmap and `pitch`), its
spaces (`space`) and each glyph's reading, so every text a step read, and
every step's outcome, is then what this font gives. A font that learned
new glyphs resumes; one that reads a glyph the run read otherwise (a
relabel, or a glyph that was unknown and is known now) does not (`prefix
state ...: this font reads N of the M glyphs its run read otherwise ...;
ignored`), and runs the prefix itself. `script::tests::
a_prefix_state_outlives_learned_glyphs_but_not_a_relabel` checks both. Every cache keeps a state under the key's **name**
(`script::prefix_name`): the first 16 hex digits of the build's identity,
a dash, and the FNV-1a 128 of `<build>/<key>`, where the build's identity
is the FNV-1a 128 of the running executable (the CLI, `wltemu serve`) or of
the `wltemu.wasm` the page fetched (the browser), so a rebuilt wltemu never
resumes from an older build's states and a cache tells its own build's
states from others' by name. Without a cache a `checkpoint` does nothing;
it may not sit inside a `repeat`.

A resumed run is **the same run**: the steps before the checkpoint are
reported with the results and virtual times the run that kept them had
(as this scenario spells them), their log lines are in the report, and
the wallet, the clock, the variables and the Trezor session continue
bit for bit: a resumed run's final screen, diagnostics, step list, log and
whole save state equal a straight run's (`tests/drive.rs`, `run_states`:
on a synthetic Model One always, and on the published 1.14.3 image running
`scenarios/trezor-t1b1/restore.wlt`, its session in the state, given
`WLTEMU_T1_FW`). The log says which happened: `checkpoint restored: prefix
state kept (558 KiB at 22980 ms)` or `checkpoint restored: resumed from
the prefix state at 22980 ms (the first 19 steps not run)`.

A checkpoint keeps nothing (and says why in the log, without failing) when
a step before it reached outside the machine, since then the steps alone
do not decide the state: a host command, a bridge, an `rpc`, a `card
insert`/`card put` of a file, a `camera` picture from a file; nor when the
save itself is refused (a ckcc session or a bridge attached, a busy Trezor
session, the USB host enumerating).

`Host::prefix_enabled` / `prefix_load` / `prefix_save` are the front end's
side. Where each front end keeps them:

| front end | prefix cache |
|---|---|
| `wltemu script` | `--prefix-state DIR` (none without it) |
| `wltemu matrix` | `--prefix-state DIR`, default `prefix-states/` in the firmware cache (`~/.cache/wltemu/fw/prefix-states`); `--no-prefix-state` for none |
| `wltemu serve` | the same as the matrix, for every scenario run of the page (`--prefix-state DIR`, `--no-prefix-state`) |
| the browser build | the page's IndexedDB (`prefixes` store, `web/src/states.js`), for in-tab runs |
| tests | `MemoryHost { prefixes: Some(..) }`, in memory |

The CLI's `DirHost` keeps one `<name>.wltstate` per key in the directory
(written aside and renamed, so concurrent runs never read half a file). A
resumed run reports it: the server's and the browser's runs send a
`resumed` message (`index, line, checkpoint, atMs`, repeated as `resumed`
in `done`; `null` when the run went from the start), and the scenarios tab
shows *resumed from checkpoint NAME at T s*, the steps up to it marked as
kept rather than run.

The browser cannot read IndexedDB from inside a blocked worker, so an
in-tab run asks first: the worker calls `wltemu_scenario_keys` (the
library's `script::prefix_keys`: the keys of every `checkpoint`, after the
`state` header is loaded, as the run computes them), salts them with
`wltemu_build_salt` (the module's FNV-1a 128), posts the names to the
page, stages the states the page found (`wltemu_stage` kind 5), and runs;
a state the run keeps leaves through the `prefix_keep` import and the page
stores it (`library::Prefixes` on the `BundleHost`).

**Pruning.** Each state is about 0.5 MB for a Model One, 1.5 MB for a
Coldcard. After every state it keeps, a CLI cache drops other builds'
states not used for a day (another worktree's build may still use its
own), half-written files older than an hour, then the least recently used
states (a state resumed from counts as used) until the directory fits its
cap: 2 GiB, or `--prefix-cap MB` (`script`, `matrix`, `serve`; 0 for no
cap). `wltemu matrix --prune-prefix-states` drops every other build's
state and applies the cap at once (alone it does only that; with
`--scenario` the matrix then runs). The browser drops other builds'
states whenever it keeps one (a page runs one build) and the least
recently used above 512 MiB; the *Save state* panel's *storage* view lists
them (how many, how much) and *clear* forgets them all.

## Engines: the interpreter, or the JIT

rsemu runs a Cortex-M core on its interpreter or on its translated engine:
Thumb-2 lifted into rsemu's IR and compiled to host code
(`engine = "jit-host"`; x86-64 Linux, aarch64 Linux and macOS). wltemu
offers the second as an opt-in feature, `jit`, chosen per run:

```sh
cargo build --release --features jit
wltemu --engine jit run trezor-t1b1 trezor-t1b1-1.14.3.bin 3000
wltemu --engine jit script scenarios/trezor-t1b1/sign-btc.wlt
wltemu --engine jit matrix ...          # every job
wltemu --engine jit serve               # the default for the page's wallets, and its runs
WLTEMU_ENGINE=jit wltemu script ...     # the same, from the environment
```

In Rust it is `OpenOptions { engine: Engine::Jit, .. }`
(`wallet::Engine`); `BootMemory::open_on` and `runner::open_driver` take
one too, and `BootMemory::open_engine` also answers which engine the cores
ended up on and why (`EngineUsed`). The browser build has no JIT (rsemu's
host code generators are native) and stays on the interpreter; its web
page says so where a server's offers the choice.

**Per wallet, from the web UI.** `wltemu serve`'s `--engine` is only the
default: the page's `open` takes `engine: "interp"|"jit"` for each wallet,
and `loadState` takes one too, re-opening the wallet's image on that engine
before loading the state (which is how the page switches a running wallet:
save, then load on the other engine; a refused state leaves the wallet as
it was). Both answer the engine in effect, `"engine"` with `"engineAsked"`,
and `"engineNote"` saying why when the JIT was asked for and the
interpreter runs instead (a build without the feature, a board without an
ARMv7-M core, a host without a code generator); the status push carries
`engine`, and `engines` answers `{default, available, native}`.
src/serve/session.rs has the protocol, web/README.md the control.

**Per run, and in a scenario.** A scenario run's engine is, first to last:
the front end's choice (the page's per-run `engine` on `runScenario`,
following the same engine choice as its wallets; `--engine` or
`WLTEMU_ENGINE` for `wltemu script`, `wltemu matrix` and the runs of a
`wltemu serve` given one), then the scenario's own `engine interp|jit`
header, then the interpreter (`runner::engine_for`). The header is a
preference for a long scenario, not a requirement: whoever runs it may
choose otherwise, and the run is the same either way (below). The browser
build interprets whatever the header says. A run reports the engine its
cores ran on: `started` and `done` carry `engine`, `engineAsked` and, on
a fallback, `engineNote`; the run's log opens with `engine: <interp|jit>` (or
`engine: interp (jit asked; no <why>)`), and the page shows *on JIT* /
*on interpreter* beside the run. `runner::open_driver` answers it
(`EngineUsed`), for every front end's scenario runs.

A prefix state (`checkpoint`) is not keyed by engine either: one kept by a
run on the JIT resumes a run on the interpreter and the other way round,
to the same steps, log, virtual time, screen and whole-machine state as
the run that went straight through (`tests/drive.rs`,
`a_checkpoint_kept_on_one_engine_resumes_on_the_other`; over the server,
`tests/serve.rs`, `a_run_takes_an_engine_and_its_prefix_states_cross_engines`).

**The same run.** rsemu holds its translated engine to the interpreter's
state hash: registers, memory, the cycle count, SysTick and `DWT_CYCCNT`,
where every exception and fault is taken, where each scheduler round ends.
So the engine is a speed knob and nothing else: a scenario passes or fails
the same way at the same virtual instants, a recording replays on either,
and a save state taken on one loads and runs on the other (the engine is
not part of a state's identity). `tests/jit.rs` checks the whole state's
bytes after runs on both engines and across a save taken on one and loaded
on the other, on a synthetic Model One running a hand-assembled workload
(shifted operands, register-offset loads and stores, a divide, SysTick
interrupts), and on a published one with `WLTEMU_T1_FW`. Checked by hand on
the published images below: the state after the run is byte-identical on
both engines on every board measured, and `scenarios/trezor-t1b1/sign-btc.wlt`
passes on both with the same virtual time (27 560 ms) and final screen.

The one thing that differs is the diagnostics line, which gains the
engine's statistics on the JIT: ` jit=lifted:<blocks> compiled:<blocks run
as host code> retired:<instructions in blocks> interpreted:<instructions
the interpreter ran in a block's place>`. A scenario's `diag` step logs it.

**Which cores.** The lifter translates ARMv7-M: the Cortex-M3, M4 and M7
of the Coldcards, Trezor Model One, Model T and Safe 3 rev. A, OneKeys,
Passport, BitBox02, Specter DIY and KeepKey. Another core on such a board
stays on the interpreter (the Coldcard Q's Cortex-M0+ GPU co-processor). A
model with no ARMv7-M core (Trezor Safe 3 rev. B, Safe 5 and Safe 7, a
Cortex-M33; the Ledger Nano S; Krux's K210) refuses `Engine::Jit` with
`Error::Unimplemented`; the CLI's scenario runs, the matrix and `serve` then
run it on the interpreter with a note. A build without the feature refuses
`--engine jit`. On a host rsemu has no code generator for (Windows, Intel
macOS) rsemu runs the interpreter in the JIT's place, which is faster there;
`wltemu` says so on stderr (`Engine::native`).

**How much faster.** Wall time for 3 s of virtual time from power-on
(`wltemu run`, 2 s for the Passport), release build, an M-series Mac under
heavy load from other jobs (load average about 20), so the ratios matter
more than the seconds:

| board | image | interpreter | JIT | |
|---|---|---|---|---|
| KeepKey | 7.14.2 | 6.0 s | 2.3 s | ×2.6 |
| OneKey Classic 1S | 3.21.0 | 3.6 s | 1.5 s | ×2.5 |
| Trezor Model One | 1.14.3 | 8.7 s | 4.8 s | ×1.8 |
| Coldcard Mk4 | 5.6.3 (factory) | 6.3 s | 3.9 s | ×1.6 |
| BitBox02 | 9.29.0 multi | 4.4 s | 3.0 s | ×1.5 |
| Trezor Model T | 2.9.4 (direct boot) | 3.4 s | 2.8 s | ×1.2 |
| Coldcard Mk3 | 4.2.0 | 5.5 s | 5.1 s | ×1.07 |
| Coldcard Q | 1.5.3Q (factory) | 33.8 s | 32.4 s | ×1.04 |
| Passport | 2.4.0 | 234 s | 252 s | ×0.93 |
| Specter DIY | initial 1.10.5 | 13.2 s | 18.2 s | ×0.72 |

A scenario: `scenarios/trezor-t1b1/sign-btc.wlt` without prefix states,
60.5 s on the interpreter, 42.3 s on the JIT.

Where the JIT does not pay, the core is not where the time goes, or the
code does not run in blocks. The Mk3, the Q and the Passport spend most of
their time in rsemu's scheduler and devices rather than executing
instructions (on the Passport, 70 % of the host's samples are in
`Scheduler::run_quantum_bounded`, `visit_lazy` and `turn_line`; the Mk3's
core retires 127 M instructions in 3 s, all in blocks). On the Specter DIY
the firmware ends up executing at `0x0000078e`, where nearly every
instruction is handed back to the interpreter (`interpreted:277M`
against `retired:0.9M`), and the hand-back costs more than interpreting
outright. Both are rsemu's to improve (the draft issues are in
docs/wallets/passport.md and docs/wallets/specter.md).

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
with `--line N`; `--region X,Y,W,H` reads only that part, for `show` too); spaces do not count as glyphs but teach the space width.
Learning refuses, and changes nothing, when a line's glyphs cannot be
matched with its label, or when a glyph is already known as another
character (`--force` relabels).

### Keeping fonts safe

A learned font lives outside the repository and only on your machine (see
the end of this section), so losing glyphs means relearning them screen by
screen. `glyphs learn` therefore never loses any (`src/bin/wltemu/glyphs.rs`,
`save_font`):

- it writes the new version to `<font>.tmp.<pid>` beside the font, flushes
  it to disk and renames it over the font: an interrupted learn leaves the
  old font whole;
- it refuses, and writes nothing, when the new font would have **fewer
  glyphs** than the one on disk or would lack one of its templates, and when
  the file on disk does not parse or cannot be read (an unreadable font is
  not an empty one to start over from). `--force` writes it anyway;
- it keeps the last three versions beside the font, `<font>.bak` (the one
  just replaced), `<font>.bak.2`, `<font>.bak.3`: copy one back to undo a
  learn;
- it holds `<font>.lock` from reading the font to writing it, so two learns
  of the same font at once do not each drop the other's glyphs (a lock older
  than a minute, left by a learn that died, is taken over);
- a learn that changes nothing does not rewrite the file.

With `--commit` (or `WLTEMU_GLYPHS_COMMIT=1`), when the font's directory
is the top of a git repository of its own (`git init
~/.local/share/wltemu/glyphs`: a local repository, never pushed anywhere,
since the fonts are renders of vendor firmware), the font is committed
after each learn that changed it, with a message naming it and the glyphs
added; only the font file is staged. A font in a directory *inside* some
other work tree (beside a scenario in a wltemu checkout) is never committed
there, nor one in a directory that is no repository: both only get a
warning, and the font is written either way.

When a run fails and the final screen holds glyphs its font cannot read,
every front end says so after the failure, in the same words (the runner's
`Outcome::unknown_glyphs`, `UnknownGlyphs::note`): how many, which font
file, and the `glyphs show` / `glyphs learn` commands to run on the
`final.png` it saved. `wltemu script` prints it (the `final.png` in
`--out`); `wltemu matrix` prints it under the failing row (that row's
`<version>/final.png`) and its `report.json` gives the run an
`unknown_glyphs: {count, font}`; a run from the web UI logs it in the run's
log and the page's console, and its `done` message carries it as
`unknownGlyphs: {count, font, note}` (`wltemu serve` names the font file and
the run directory's `final.png`; the browser build, which keeps its font in
the page, names neither).

### Touching letters

A bold face draws some letters with no blank column between them; they
segment as one glyph, a *blob*. Reading splits a blob that no template
equals into templates side by side: on the line's baseline (or, for a word
that is one blob, on the descender's), each starting where the last ends,
their ink together **exactly** the blob's. Of the rows of templates that
do, the one with fewest pieces wins; if two that read differently tie, the
blob stays unknown rather than a guess. A font may say `overlap N` (by hand,
in the file) for a face whose letters share up to N columns: pieces may
then overlap by that much, ink ORed, and when nothing fits exactly a few
pixels may differ in the shared columns only (one in 40 of the blob's ink),
for a letter drawn with its background over its neighbour's edge. The
search is bounded by a count of templates tried, so it reads the same on
every run.

A blob can be learned three ways in `--text`:

| unit | learns |
|---|---|
| `{ab}` | the blob whole, as a ligature reading `ab` (fixed UI strings) |
| `[a b c]` | its letters: it must split into templates of those letters already learned and at most **one** letter not learned yet, which takes the columns left over |
| `[a:10 b:12 c]` | its letters, cut at those widths (columns; the last takes the rest). `glyphs show` prints each glyph's `x+width` |
| plain `abc` | when the line has fewer glyphs than the text has characters, the characters are aligned with the glyphs (a blob takes several, never across a space), each blob split as `[a b c]`; the alignment that learns the fewest new templates is taken, and refused when another learns as few |

`[` and `{` start a group; a literal one is written `{[}`, `{{}`.

So a font can be taught letter by letter: from screens where a letter
stands alone, then from blobs that add one letter at a time; a blob with
two new letters is cut by widths. Random words then read whatever their
letters touch. `tests/glyph_words.rs` checks all of this on real screens
(backup words), which stay out of the repository: it runs only when
`WLTEMU_GLYPH_WORDS="/path/a.png=word;..."` names them (see its header).

How a frame is read (details in `src/drive/glyph.rs`): binarise against the
most common colour of the frame's edges (so light-on-dark and dark-on-light
both work, and a screen mostly covered by light boxes still reads); split
into lines at blank rows (a 1-row gap next to a sliver, the dot of an `i`,
does not split, nor a 2-row gap next to a 4-row sliver in a double-size
font); a line whose box has ink on all four edges is a highlight bar and is
read inverted; a band holding something solid as tall as itself (an icon
beside two lines of text, or several bars side by side) is split around it,
each bar read inverted; split lines into glyphs at blank columns; place each glyph
against the line's baseline (`-` vs `_`); a gap of at least the learned space
width is a space. A text condition matches if one line contains the text, or
the whole screen does once whitespace is removed.

A face set so tight that no blank row separates its lines (the Coldcard's
13-row story text, where a `g` touches the capital under it) reads as one
band. A font that says `pitch N` (by hand, in the file: the rows from one
line to the next) has such a band, taller than one and a half lines, taken
apart into its 8-connected pieces, each piece given to the line it starts
in (a piece starting two thirds of a pitch below the line's first starts
the next line), so a descender stays with its letter. Fonts without it
read as before.

Limits: a blob with a letter not learned yet reads as one unknown glyph,
U+FFFD (`�`, `glyph::UNKNOWN`), never confused with a `?` the font knows
(so `nth` takes "Which is word 5?" and refuses only text with unread
glyphs); a `?` in a text condition (`~ "Proceed?"`) matches either, so a
font that never learned `?` still meets it. Identical bitmaps (`l`/`I` in some fonts) cannot be told apart.
Fonts are plain text (`font`, `space`, optional `overlap` and `pitch`,
`glyph <char> <w> <h> <rise> <rows...>`), one per firmware
font. **Learned fonts are renders of vendor fonts, so they are kept out of
the repository**: scenarios name them by file, looked up beside the scenario
and then in `$XDG_DATA_HOME/wltemu/glyphs/` (`~/.local/share/wltemu/glyphs/`).

## Scenarios: `.wlt`

```text
# comments start with #
model   coldcard-mk3
image   fw:3.0.6                    # or a path, relative to this file
font    coldcard-mk3.glyphs         # optional; for text conditions
seed    1                           # the machine seed (Trezor boards; others note it)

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
| `model <id>`, `image <path\|fw:VERSION[:factory]>`, `font <file>`, `seed <n>`, `bootloader <path\|auto\|none\|fw:VERSION[:factory]>`, `resources <path\|auto>` | header (any line; applied before the steps). `resources`: files the device carries beside its firmware as its factory leaves them (`wallet::OpenOptions::resources`: the OneKey Touch's resource package on its eMMC; `auto` fetches the one published for the image's version; `WLTEMU_RESOURCES=<file>` when the scenario names none). Part of the state identity. In the browser build the page gathers it before the run (*In the browser*, "Files a run reads") |
| `engine <interp\|jit>` | header: the engine to run on when the front end names none (`--engine`, `WLTEMU_ENGINE`, the page's choice win over it). A speed knob only: the run is the same on both, and where the JIT cannot run (the browser build, a board without an ARMv7-M core) it interprets with a note ("Engines") |
| `state <file.wltstate>` | header: start from this state instead of power-on (a `state save` file or any save state of the same model and image; "Scenarios from a state") |
| `run <time>` | advance virtual time |
| `press <key>`, `hold <key>`, `release <key>` | keys by label |
| `type <text>` | one key per character |
| `touch <x> <y> [<time>]` | tap the touch panel (with a time: hold it that long, e.g. "hold to confirm") |
| `touch <x> <y> down`, `touch <x> <y> up` | put a finger down and leave it while other steps run, or lift it: two contacts at once (the BitBox02's confirm gesture holds both sliders) |
| `swipe <x0> <y0> <x1> <y1> [<time>]` | drag across it (default 300 ms, 16 steps), then lift |
| `wait <cond> within <time>` (`boot until <cond> within <time>`) | run until the condition holds |
| `expect <cond> [within <time>]` | check now (or wait) |
| `expect entropy <source> <draws\|delivered\|internal> <op> <n>` | entropy since `mark entropy` (source by part number prefix or index; op `>= > <= < ==`) |
| `mark [screen]`, `mark entropy` | references for `changed` and `expect entropy` |
| `keytime <down> <gap> [settle <quiet>]` | how long `press` (and `type`) holds a key and the pause after it; with `settle`, then run until the screen has stayed unchanged for `quiet` (at most 5 s; a screen still moving then is not an error), as a person waits to see a key taken. The defaults are the model's (`Wallet::key_timing`): 80 ms, 120 ms, no settle, except where a board's own key handling needs more (Coldcard Mk3: 100 ms, 200 ms, settle 800 ms; docs/wallets/coldcard.md) |
| `png <file>` | save the screen |
| `show` | log the screen's hash and text |
| `diag` | log the wallet's diagnostics line (PC, faults, USB state) |
| `power cycle` | cut and restore power (`Wallet::power_cycle`): what a person does when the device asks to be unplugged; flash, secure elements and the card keep their contents |
| `power usb off\|on` | pull or plug external power on a board that can run from its battery (`Wallet::external_power`; the Coldcard Q's NOT_BATTERY): the USB data link stays. The server's `externalPower` call (`{on: false}`) and wasm's `wltemu_external_power(on)` do the same |
| `nfc tap [TEXT]` | a phone taps the NFC antenna (`Wallet::nfc_tap`: field on, Inventory, a read of the tag's first 256 bytes, field off, at one virtual instant; Coldcard Mk4/Mk5/Q); with TEXT, what it read must contain it ("NFC is working"). The bytes read go to the log |
| `usb send <hex>`, `usb expect <hex> [within <time>]` | raw USB payloads via `Wallet::usb_send/usb_take` |
| `usb interfaces CLASS N` | the configuration the host enumerated (`Wallet::usb_configuration`, the descriptor set as read) has N interfaces of class CLASS (hex: `03` HID); every interface is logged (`#0 03/00/00, #1 03/00/00`). Boards whose host keeps it: BitBox02 |
| `usb select N` | move the packets `usb send`/`usb expect` and the protocol sessions use onto interface N's endpoints (`Wallet::usb_select_interface`), until the device enumerates again: the BitBox02 multi edition's U2F interface is 1. Boards whose host can: BitBox02 |
| `usb line <text>` | a text protocol's command line: TEXT (variables expanded) and CR LF (Specter's `fingerprint`, `xpub m/84h/0h/0h`) |
| `capture NAME usb [within <time>]` | the next line of text the device sends on USB, trimmed, skipping empty lines and `ACK` (default limit 10 s) |
| `card insert <image>\|blank` | push a microSD card in (an image file, or a freshly formatted 32 MiB card) |
| `card slot N <step>` | any `card` step on slot N rather than 0 (`Wallet::card_slots`; the Coldcard Q's slot B is 1): `card slot 1 insert blank` |
| `card eject` | take it out |
| `card put <name> <file>` | card out (a blank one if the slot is empty), `file` written onto it as `name`, card back in ; `file` = `ckcc:FIELD` writes a bytes field of the last `ckcc expect` outcome instead (`ckcc:backup`, a backup the device made) |
| `card get <name-or-glob> <file>` | save the one file on the card matching (`*-signed.psbt`) as `file` |
| `card expect <name-or-glob> [within <time>]` | exactly one file matches (polls every 500 ms of virtual time) |
| `card save <file>` | the whole card image |
| `camera qr <text>` | hold a QR code of the text (level M; alphanumeric mode when every character is in its set, as phone wallets show BBQr and upper-case UR, byte mode otherwise; `wltemu::drive::qr::encode_auto`) in front of the camera, black on white in a 640 x 480 picture; it stays until the next `camera` step (Passport, Krux) |
| `camera qr-close <text>` | the same code held close, as a person holds a dense code up to fill the viewfinder: the code and its four-module quiet zone fill the height of a 4:3 picture, four pixels a module (`CameraImage::qr_close`). A single UR of a whole PSBT on the Passport (`scenarios/passport/sign-qr-single.wlt`). Both steps go through `Wallet::camera_qr(text, QrDistance::Normal / Close)`, the call the web UI's distance choice, the server's `camera {qr, distance}` and wasm's `wltemu_camera_qr_at` make |
| `camera <file.png>` / `camera none` | a picture from a file instead / nothing in front of the lens |
| `camera noise [SEED]` | a 64 x 48 picture of random colours (SplitMix64 from SEED, default 0; the sensor scales it to its frame), the same every run: the scene for a wallet that draws entropy from its camera (Krux's New Mnemonic -> Via Camera) |
| `qr <text>` | (variables expanded) hold a code up to a QR *scanner module* (`Wallet::show_code`; Specter DIY's GM65): `text` is what the module decodes, verbatim, no picture is drawn. Codes shown faster than the firmware reads them queue, so the parts of an animated QR can follow one another. The web UI's way in is the server's `showCode` call (`{code: "text"}`, or `{upload: true}` for the binary message sent just before, a code that is not text; answers `null` or the board's refusal) and wasm's `wltemu_show_code(ptr, len)` (`null` or the error as a JSON string in the result buffer) |
| `snapshot <name>` | keep the wallet's save state and the virtual clock under `name` (in memory) |
| `state save <file>` | write the run state (the wallet, the clock, the variables, an idle Trezor session) for another scenario's `state` header; fails when it cannot be taken (a ckcc session or bridge attached, a busy session) |
| `checkpoint <name>` | the end of a shared prefix: with a prefix cache (`--prefix-state`, the matrix), the run state here is kept, and runs of any scenario with the same steps so far resume from it ("Prefix states"); otherwise nothing. Not inside `repeat` |
| `restore <name>` | continue from that snapshot: the wallet, its screen and the clock as they were, so one scenario forks from a shared prefix (variables are not rewound; a Trezor host session stops) |
| `settle <time> [within <time>]` | run until the screen has not changed for that long (an animation is over; default limit 10 s) |
| `bridge <spec>` | open a bridge (`udp:0`: a free port) and pump it as virtual time passes; sets `$BRIDGE` (`udp:127.0.0.1:<port>`) |
| `env NAME value` | a variable, exported to host commands |
| `capture NAME screen\|region X Y W H [or X Y W H ...] [line N] [nospace\|words]` | the text read there into a variable (lines joined by ` \| `); with `or`, the first region that reads with no unknown glyph (a screen laid out differently in another release); `append NAME ...` adds to it with a space |
| `capture NAME host [@p] output` | the last non-empty line a host command printed |
| `capture NAME qr [parts] [within <time>]` | the QR code on the screen, read off the frame (`wltemu::drive::qr::read_rgba`: finder patterns, format, unmasking, every block Reed-Solomon corrected as a phone reader does, within the standard's limits; numeric, alphanumeric and byte segments), as text. With `parts`, the wallet runs (polled every 20 ms, default limit 30 s) until every part of an animated code has shown: Krux's `pMofN` parts are joined in order; BBQr parts (`B$ZP0300...`, any order) are joined and inflated; multi-part UR (`ur:crypto-psbt/1-3/...`, either case) is fountain-decoded (both through outscript; `btc` feature); a code that is not a part is taken alone. A binary PSBT (BBQr type `P`, a `crypto-psbt`/`psbt` UR) comes out in Base64, other binary data in hex |
| `host start [@p] <cmd>` | run a shell command line (`sh -c`, verbatim) in the background as process `p` (default `host`) |
| `host run [@p] <cmd>` | start it, wait for it (within `host timeout`, default 60 s), fail unless it exits 0 |
| `host wait [@p] [within <time>]` | run the wallet until it exits |
| `host send [@p] <text>`, `host type [@p] <text>` | a line (with newline), or characters (without), to its standard input |
| `host kill [@p]`, `host timeout <time>` | stop it; the default wait |
| `expect host [@p] exit [== N]`, `expect host [@p] output ~\|!~ "text"` | its exit code (default 0); its output |
| `repeat N` ... `end`, `break if <cond>` | a loop of at most N passes (N a number, or a variable holding one, `repeat $D`, read as the loop starts: press a key D times); `<cond>` is a screen condition, `host [@p] exited` or `host [@p] output ~ "text"`; inside, `$N` is the innermost loop's pass, from 1 (`png screen-$N.png`), unless a variable `N` is set |
| `include <file>` | another scenario's lines here (relative to the top scenario's directory); its header applies where this one has none |
| `fail <message>` | stop here |
| `trezor start` | a native Trezor host session on the device's USB (below) |
| `trezor send <Message> [name=value ...]` | queue a message; `trezor send "#ID" [hex:PAYLOAD]` sends one the schema lacks by wire id (quoted: `#` starts a comment), as older releases use (Model T before 2.3 waits for `#78` after its `#77`); a message from the device the schema lacks is named `#ID`, with its bytes as `raw` |
| `trezor expect <Message> [name=value ...] [within <time>]` | the next message from the device is that one, with those field values (default limit 60 s) |
| `trezor passphrase <text>`, `trezor autoack on\|off` | how the session answers `PassphraseRequest` and `ButtonRequest` by itself |
| `trezor matrix <mnemonic>` | a Model One matrix recovery: read each grid off the screen, answer `WordAck` with the key of the cell holding the word asked for, until `Success`; on releases with no matrix recovery (1.3.6–1.4.2, scrambled words), type the word the screen names instead |
| `trezor cipher <mnemonic>` | a KeepKey recovery (`RecoveryDevice`): at each `CharacterRequest`, read the substitution cipher off the screen and answer `CharacterAck` with the word's next letter through it (its first four letters), a space between words, `done` after the last, until `Success` (`drive::keepkey`). On a KeepKey, `trezor start` speaks the KeepKey schema (`tools/keepkey-schema/`) |
| `trezor upload <file\|fw:VERSION>` | install that firmware image through the bootloader (the device in bootloader mode, its USB up): `FirmwareErase` with the image's length, then every `FirmwareRequest` answered with the bytes it asks for (or, on a Model One, the whole image after the erase's `Success`), by the session itself; `trezor expect Success` then waits for the bootloader's verdict, while the scenario confirms on the device. `fw:VERSION` is the model's published image, from the firmware cache (the CLI and `wltemu serve`; in the browser build the page gathers it before the run: *In the browser*, "Files a run reads"). `drive::trezor::update`, docs/wallets/trezor.md *Bootloader mode* |
| `trezor words <mnemonic>` | a KeepKey scrambled-word recovery (5.6.1 to 6.2.2): at each `WordRequest`, read the word the screen names (`Enter the word "nose".`, a decoy, or `Enter the 12th word of your recovery sentence.`, the seed's) and answer `WordAck` with it, until `Success`. `trezor cipher` and `trezor words` each answer whichever request the release sends, so one scenario recovers on every KeepKey release |
| `btc mnemonic WORDS [count N]` | a valid BIP-39 mnemonic (of N words), checked by `wltemu::drive::btc` (below). For every `btc` step that takes WORDS, a word read in capitals means I by l, and a word of four or more letters that begins exactly one BIP-39 word is that word (a word the screen cuts short) |
| `btc address WORDS PATH ADDRESS [passphrase P] [script p2pkh\|p2sh-p2wpkh\|p2wpkh\|p2tr]` | the mnemonic derives that address (script type from the path's purpose: 44, 49, 84, 86; or as `script` says, for a device that answers a path with another type) |
| `btc fingerprint WORDS HEX [passphrase P]` | the mnemonic's master key fingerprint is HEX (8 digits, any case) |
| `btc xpub WORDS PATH XPUB [passphrase P]` | the mnemonic derives that extended key |
| `trezor sign-tx in PATH ADDRESS AMOUNT ... out ADDRESS AMOUNT ... [change PATH AMOUNT ...]` | send `SignTx` and answer every `TxRequest` from that plan (inputs funded by made-up previous transactions paying ADDRESS, never broadcast); `trezor expect TxRequest request_type=TXFINISHED` then has the signed transaction as `signed_tx` |
| `btc tx HEX spends ADDRESS AMOUNT ... pays ADDRESS AMOUNT ...` | every input verifies against the output it spends under Bitcoin Core's standard script rules (legacy, P2SH, BIP-143, BIP-341 key and script path), and the outputs include those |
| `btc psbt TEXT spends ADDRESS AMOUNT ... pays ADDRESS AMOUNT ...` | a signed PSBT (the file's text: Base64 or hex, as `host run base64 -w0 FILE` prints it) finalized (BIP-174 Input Finalizer, for inputs the signer left unfinalized), extracted, then checked as `btc tx` checks a transaction. `wltemu::drive::btc::psbt::unsigned` makes the unsigned PSBT a scenario hands the device. Before `spends`: `signer WORDS` checks every input holds exactly one partial signature, by the key that wallet derives at the path the input records for its fingerprint (a cosigner's partial result); `cosign WORDS` has that wallet sign too (outscript's BIP-174 Signer) before finalizing, so a multisig threshold is met and the script interpreter checks the first signature with it. `psbt::multisig_unsigned` makes a multisig wallet's PSBT |
| `btc message ADDRESS SIGNATURE MESSAGE` | a valid signed message (signature in Base64, or the device's 65 bytes in hex) |
| `rpc METHOD ARGS... [== VALUE]` | optional, needs the network: a Bitcoin Core JSON-RPC call to `$BTC_RPC` (default rpc.modchain.net, mainnet); the result compared with `VALUE` when given; `capture NAME rpc` keeps it. No shipped scenario uses it (they stay offline and deterministic); it is there for a node's second opinion |
| `break if trezor received MESSAGE` | (a loop condition) that message from the device is waiting |
| `nth NAME LIST TEXT` | NAME is item N (from 1) of the space-separated LIST, N the first number in TEXT ("Select word 8 of 12:", "Which is word 5?"); fails on unread glyphs (each read as U+FFFD, never a `?` the font knows) |
| `multitap TEXT KEY=X,Y ... [gap T]` | type on a multi-tap touch keyboard: each key the letters it cycles through and where it is (`abc=40,92`); same-key letters `gap` apart (default 1.2 s) |
| `qrparts NAME bbqr\|ur SIZE TEXT` | NAME is the space-separated codes a phone wallet animates to show TEXT (`wltemu::drive::qr::sequence`): BBQr parts of at most SIZE characters (compressed when shorter), or the first UR parts of fragments of at most SIZE bytes, in upper case; a PSBT (Base64 or hex) goes as binary (BBQr `P`, UR `crypto-psbt`), other text as text (`U`, `bytes`). `NAME_COUNT` is how many; `nth P "$NAME" $N` in a `repeat` shows them in turn |
| `prefix NAME TEXT N` | NAME is TEXT's first N characters (a BIP-39 word's unique four) |
| `char NAME TEXT N` | NAME is TEXT's Nth character (from 1; empty past its end); N may be a variable (`$N`, a loop's pass), expanded when the step runs: a letter at a time on a carousel keyboard |
| `tap-match TEXT region X Y W H [region X Y W H ...]` | touch the centre of the region whose text (spaces ignored) is TEXT (a quiz answer) |
| `press-match TEXT KEY region X Y W H [KEY region X Y W H ...]` | press the key of the region whose text (spaces ignored) is TEXT (a quiz on a keypad: Coldcard's "Word N is?") |
| `nest-pick WORD [DOWN OK] [region X Y W H]` | pick WORD in a nested word menu (Coldcard's Seed Word Nest Menu): sorted entries, a prefix ending in `-` opens the next level, the selection a lit bar. The bar is found by its rows and the lines around it read band by band; the selection moves down (key `8`) while the entry below sorts at or before WORD, then OK (`ok`). The region leaves out a line the panel cuts off |
| `menu-pick TEXT [DOWN OK] [region X Y W H]` | pick TEXT in a menu whose selection is a lit bar (read as `nest-pick` reads it): the selection moves down (key `8`) until the bar begins with TEXT (spaces and case ignored), then OK (`ok`); fails once it has gone round the menu. For menus whose order differs between releases (Coldcard Mk3 3.0.6 against 4.x) |
| `capture NAME trezor <field>[:base64]` | a field of the last message `trezor expect` took (`address`, `node.depth`, `path[2]`) |
| `ckcc start [v1\|v2\|v3\|clear]` | a native ckcc host session on a Coldcard's USB (below): the encrypted link first (`ncry`, version 1 unless named; v3 is the authenticated link of firmware after the Mk3's), or none with `clear` |
| `ckcc send OPCODE [hex:BYTES \| TEXT]` | one request as is (`vers`, `blkc`, `ping hex:0102`); its reply is the next outcome |
| `ckcc expect NAME [name=value ...] [within <time>]` | the next outcome is NAME (a reply code: `okay`, `asci`, `biny`, `int1`, `mypb`, `smrx`, `strx`, `refu`, `err_`, `fram`; or a helper's: `xpub`, `addr`, `msg`, `psbt`, `tx`, `mitm`), with those field values (default limit 60 s) |
| `ckcc xpub PATH`, `ckcc addr PATH FORMAT` | `xpub`; `show` (the address on the screen too). FORMAT `p2pkh`, `p2wpkh`, `p2sh-p2wpkh`, `p2tr` or a number. Outcomes `xpub` {xpub}, `addr` {address} |
| `ckcc msg PATH FORMAT TEXT` | `smsg`, then `smok` polled every 250 ms while the scenario approves on the device; outcome `msg` {address, signature} |
| `ckcc sign-psbt FILE [finalize]` | the PSBT (binary, Base64 or hex) uploaded, `stxn`, `stok` polled while the scenario approves, the result downloaded and its SHA-256 checked; outcome `psbt` {psbt, sha256}, or `tx` {tx} with `finalize`. Needs the encrypted link |
| `ckcc mitm` | the device signs the session key with its master key; outcome `mitm` once the signature checks against the xpub `mypb` gave |
| `ckcc passphrase TEXT` | `pass` (a BIP-39 passphrase), then `pwok` polled while the scenario confirms on the device; outcome `pass` {xpub}, the new master xpub. Needs the encrypted link |
| `ckcc backup` | `back`, then `bkok` polled while the scenario takes the password words down and passes the quiz, the file downloaded (staging region 0 on the Mk3) and its SHA-256 checked; outcome `backup` {backup, sha256}. Needs the encrypted link |
| `ckcc backup-check WORDS [contains TEXT]` | the last `backup` outcome is a 7-Zip archive (signature, header CRCs) encrypted with AES-256 under WORDS (the password the device showed), whose files decrypt and pass their CRCs (`drive::ckcc::backup`, from 7-Zip's published format); with `contains`, one holds TEXT |
| `ckcc restore [FILE] [flag N]` | a backup file (or, without FILE, the last `backup` outcome) uploaded and `rest` (length, SHA-256, flag byte N, default 0; usb-ckcc-protocol.md §3.5); outcome its reply. Not in Mk3 firmware (4.2.0 answers `err_Unknown cmd`) |
| `ckcc enroll FILE` | a multisig setup file (Coldcard's text format) uploaded and `enrl`; outcome its reply, `okay` while the device asks the person to approve |
| `ckcc msck FILE`, `ckcc multisig-addr FILE SUBPATH` | `msck` with the file's M, N and fingerprints (outcome `int1` {value}: 1 once enrolled); `p2sh` for the file's address at SUBPATH (`0/0`): the script built from the xpubs (BIP-67 order) and each key's fingerprint and path, outcome `addr` {address} |
| `ckcc save FIELD FILE` | a bytes field of the last outcome (`backup`, `psbt`, `tx`) written to FILE in `--out` |
| `btc multisig-address FILE SUBPATH ADDRESS` | ADDRESS is the multisig setup file's at SUBPATH, derived from its xpubs alone (P2SH, P2WSH or P2SH-P2WSH; `drive::btc::multisig`) |
| `capture NAME ckcc <field>[:base64]`, `break if ckcc received NAME` | a field of the last outcome `ckcc expect` took; an outcome waiting |
| `catcard pair [within <time>]` | CatCard's own USB protocol (`drive::catcard`; CatCard docs/USB.md): `PairCommit` with the commitment to a host X25519 key (derived from a counter, so runs repeat), the device's key, `PairReveal`; both ends derive the channel's keys and the six-digit pairing code, logged and kept for `capture NAME catcard code` (`123 456`, as the device shows it) |
| `catcard confirm [within <time>]` | the host's sealed `PairConfirm`, sent again every 250 ms while the device answers `NotNow` (its person has not accepted yet); passes on a sealed `Ok` |
| `catcard send\|tamper\|clear OPCODE [HEX]` | a request (`Ping`, `Identify`, `HostInfo`, ... or four hex digits): sealed in `NcryMsg` (ChaCha20-Poly1305, the direction's counter as nonce); sealed with one bit of its tag flipped; or in the clear |
| `catcard expect [clear] STATUS [HEX] [within <time>]` | the next reply has that status (`Ok`, `NotNow`, `BadRequest`, `Declined`, `Busy`, ...) and its payload starts with HEX; a reply to a sealed request must be sealed, unless `clear` (the device refused the record) |
| `catcard abort`, `capture NAME catcard code\|payload\|text\|FIELD` | `PairAbort`; the pairing code, the last reply's payload (hex, or as text), or a field of the last `catcard result` (below) |
| `catcard result [STATUS] [within <time>]` | the host-wallet commands' outcome (CatCard USB.md, "Host-wallet commands"): sealed `HostResult` sent every 250 ms while the device answers `NotNow` (its person is deciding), then paged from rising offsets until whole (default limit 10 s). Passes on `Ok` and a result that parses, or on STATUS (`Declined`, `Refused`) when given. Its fields, for `capture NAME catcard FIELD`: addresses: `xfp`, `account`, `count`, `xpub:FORMAT[:CHAIN]`, `address:FORMAT[:CHAIN]` (the first receive address), `path:FORMAT[:CHAIN]`, `pubkey:FORMAT[:CHAIN]` (CHAIN `btc` when left out); one address: `address`, `pubkey`, `path`, `xfp`; a Bitcoin signature: `psbt` (Base64), `psbt-version`, `tx` (hex, empty unless final); a message: `address`, `signature`, `scheme`, `path` (`drive::catcard::result_fields`) |
| `catcard address CHAIN FORMAT PATH [show]` | sealed `HostAddressAt` (CHAIN `btc`, `eth`, `sol`, ...; FORMAT `p2pkh`, `p2sh-p2wpkh`, `p2wpkh`, `p2tr`, `evm`, `tron`, `solana`; `show`: on the device's screen too), answered `Ok` (queued for the person) |
| `catcard message CHAIN FORMAT SCHEME PATH TEXT` | sealed `HostSignMessage` (SCHEME `bip137`, `bip322`, `bip322-full`, `eip191`, `tip191`, `eip712`, `solana-offchain`, `solana-offchain-v0`), answered `Ok` |
| `catcard sign CHAIN FILE PATH...` | the sign blob (`[1][chain][keys][paths][u32 length][tx]`, the file a PSBT in binary, Base64 or hex for `btc`) uploaded: `HostSignBegin`, `HostSignData` chunks of the size its reply allows (at most 1018 bytes, a sealed record over several reports), `HostSignCommit`, each answered `Ok` |
| `catcard upgrade FILE [within <time>]` | the image offered in the clear (`UpgradeOffer`: a DfuSe file's one element, unwrapped on the host as CatCard's tool does, or a raw image; `fw:VERSION` names a cached release), and its reply `Ok` with the device's description of it (default limit 300 s) |
| `bitbox start` | a native BitBox02 host session on the device's USB HID (`drive::bitbox`: U2F-HID framing, the HWW arbitration layer, Noise_XX_25519_ChaChaPoly_SHA256, protobuf `Request`/`Response`) |
| `bitbox info`, `bitbox reset` | the unencrypted device info (outcome `info` {version, platform, edition, unlocked, initialized}); a session reset (`reset`) |
| `bitbox pair` | the Noise handshake; the device shows the pairing code and waits for it to be confirmed on its sliders, unless it knows the host's static key from an earlier confirmation (then no `v`, as the BitBoxApp does); outcome `paired` {code, confirmed, known, device_static}. The host's static key is fixed and its ephemeral keys come from a counter, so a run is deterministic |
| `bitbox send NAME [field=value ...]` | one encrypted `Request` with its oneof field NAME (`device_info`, `device_name name=Emu`, `set_password entropy=hex:...`, `restore_from_mnemonic timestamp=... timezone_offset=0`, `fingerprint`, `btc_pub coin=BTC keypath=m/84h/0h/0h xpub_type=XPUB`, `show_mnemonic`, `reboot`, `reset`, `unlock`); outcome the `Response` field (`success`, `error`, `device_info`, `pub`, `fingerprint`, ...) |
| `bitbox expect NAME [field=value ...] [within <time>]` | the next outcome is NAME, with those fields (a repeated field: any of its values; `a.b` or `a[1].b` a path into it, `info.name`); its fields are left in `$BITBOX_<FIELD>` (`$BITBOX_PUB`, `$BITBOX_FINGERPRINT`). Default limit 60 s |
| `bitbox type TEXT`, `bitbox pin TEXT`, `bitbox word WORD`, `bitbox words MNEMONIC` | type on the device's own trinary keyboard (the lower slider's thirds; the keyboard switch, "ABC"/"123"/"abc", in the upper slider's middle): a password or passphrase (letters and digits; `type` from the lowercase keyboard the passphrase and an ATECC unit's device password open on, `pin` from the digits an OPTIGA unit's device password opens on), one BIP-39 word (only the letters that continue a word are offered; a unique prefix is completed), or a whole 12- or 18-word phrase, each word confirmed, the last from the words that complete the checksum and confirmed twice, as the firmware asks |
| `bitbox sign-tx ACCOUNT XPUB in PATH AMOUNT ... out ADDRESS AMOUNT ... [change PATH AMOUNT ...]` | sign a P2WPKH transaction natively (`drive::bitbox::sign`): `btc_sign_init`, then every input, previous transaction (made up: one per input, paying AMOUNT to the key at PATH, which the host derives from XPUB, the account's at ACCOUNT) and output the device asks for; ends in the outcome `signed` with `tx` (hex, the witnesses assembled from the device's signatures), so `$BITBOX_TX` for `btc tx`. A signed message (`bitbox expect btc` after `btc sign_message...`) leaves `$BITBOX_SIGNATURE` in the Base64 form `btc message` reads |
| `bitbox u2f-init`, `bitbox u2f-register APP_ID CHALLENGE`, `bitbox u2f-auth APP_ID CHALLENGE` | FIDO U2F on the interface `usb select` chose (the multi edition's #1; `drive::bitbox::u2f`): `U2FHID_INIT` on the broadcast channel (outcome `u2f_init` {cid, interface, major, minor, build, capabilities}); `REGISTER` with the SHA-256 of APP_ID and of CHALLENGE, sent again while the device answers `6985` and asks on its screen (outcome `u2f_register` {pubkey, key_handle, cert, attestation=verified}: the signature checked under the attestation certificate's P-256 key, or the outcome is `failed`); `AUTHENTICATE` (enforce user presence) with the credential registered for APP_ID (outcome `u2f_authenticate` {user_present, counter, signature=verified}, checked under the registered key) |
| `bitbox backup-read` | the one microSD backup on the card read and checked as the device reads it (checksum, the directory being the seed's id, every copy alike): `$BITBOX_BACKUP_WORDS` (its seed as BIP-39 words), `$BITBOX_BACKUP_ID`, `$BITBOX_BACKUP_NAME`. Needs the `fat` feature |
| `bitbox backup-put NAME TIMESTAMP MNEMONIC` | a microSD backup of the phrase's seed, named NAME, made at TIMESTAMP (Unix time), written onto the card (a blank one if the slot is empty) as the device writes one: `bitbox02/<id>/backup_<date>_{0,1,2}.bin` (`drive::bitbox::backup`); the id is left in `$BITBOX_BACKUP_ID`. Needs the `fat` feature |

The `btc` steps are `wltemu::drive::btc`, a thin layer over the outscript
crate (KarpelesLab, MIT, no_std): its BIP-39, BIP-32, addresses, BIP-137
signed messages, transaction parsing and its port of Bitcoin Core's script
interpreter, run with Core's standard verification flags, so a signature a
node would not relay does not pass. The layer adds what a scenario needs on
top: the mnemonic as read off a screen (any case, any whitespace), the
script type a path's purpose names, and BIP-137 segwit headers held to the
address kind they name. They need no network: the scenarios stay offline and
deterministic.

Conditions: `[not] screen|region X Y W H` then `~ "text"`, `!~ "text"`,
`== HASH`, `!= HASH`, `changed`, `unchanged`, `lit`, `blank`; and for a
region `colour RRGGBB T`: its mean colour (`drive::region_mean`) within T
levels of RRGGBB on every channel, for a picture the device draws (a
wallpaper) checked against its source file's colours. Times: `30s`,
`500ms`, `1.5s`, `2m`, `100us`; a bare number is milliseconds.

Parsing reports every bad line with its number. The runner stops at the
first failing step and reports its line, the condition, and what the screen
showed (its hash, and its text when a font is loaded).

```sh
wltemu script scenarios/coldcard-mk3-boot.wlt [--image PATH|fw:V] [--font F] [--out DIR] [--cache DIR] [--load-state FILE] [--prefix-state DIR]
```

`--load-state FILE` starts from a state (as a `state` header);
`--prefix-state DIR` keeps and resumes prefix states at `checkpoint` steps
in DIR ("Prefix states").

Exit status 0 if every step passed, 1 otherwise. `show` lines and the step
list go to stderr; `png`, `card get`/`card save` files and `final.png` (the
last screen, passed or failed) to `--out` (default `.`). Files a scenario
reads (`include`, an `image`/`bootloader`/`resources` path, `trezor
upload`, `card insert`, `card put`, `camera`, `ckcc`, `btc
multisig-address`) are found relative to the scenario file; a step's file
name has its `$NAME` variables expanded. `WLTEMU_BOOTLOADER=<file>` gives boot code to
an image that carries none, as for `wltemu run` (CatCard on a stock
Coldcard bootloader), when the scenario names none; `bootloader
fw:VERSION` names a published release of the model instead, whose boot
code is taken from the firmware cache (`bootloader fw:3.0.6` under `image
fw:7.0.0-beta1`: CatCard on the stock v3.0.6 bootloader, fetched like any
release, here and in the browser).

### Host steps

A scenario can run host software beside the wallet: the vendor's tool
talking to the emulated device through a bridge, a verifier, a regtest
node. The library stays I/O-free: it asks its `Host` (the CLI's `DirHost`)
to start, poll, feed and stop processes, and keeps running the wallet while
they run, so a scenario presses the device's buttons while `trezorctl` waits
for them.

- Commands run with `sh -c`, from the scenario's directory, with the
  scenario's variables in their environment plus `WLT_OUT` (the `--out`
  directory, absolute). The command line is passed as written, quotes and
  all; `$NAME` there is the shell's. wltemu itself expands `$NAME` and
  `${NAME}` in `host send`/`type`, `type`, `png` names, the names of the
  files steps read and the text of conditions.
- Output (standard output and error together) is kept per process; it goes
  to the log when the process is seen to exit, and failures quote its tail.
- `host wait` and `host run` count **virtual** time: the wallet keeps running
  while they wait. Processes still running when the scenario ends are
  killed.
- A tool that reads keys from a terminal (trezorctl's matrix recovery and
  passphrase prompts) runs under `script -qfec "<cmd>" /dev/null`, which
  gives it a pty fed from `host send`/`type`.
- `seed <n>` sets rsemu's machine `seed` parameter (the TRNG's stream, the
  chip UID) on the boards that take it (Trezor so far; `wallet::open_opts`);
  elsewhere the log notes that it was not applied. The host side's own
  randomness (trezorctl's entropy) is not covered by it.

```text
bridge  udp:0
host start @setup ${TREZORCTL:-trezorctl} -p $BRIDGE device setup -t 128
wait    screen ~ "create a new wallet?" within 60s
press   right
repeat  12
  wait    screen ~ "word is:" within 30s
  settle  300ms
  append  WORDS region 24 31 80 20 nospace
  press   right
end
host wait @setup
host run ${PYTHON:-python3} tools/verify.py mnemonic-valid "$WORDS"
```

### Trezor steps: the wire protocol, natively

`trezor start` attaches a `wltemu::drive::trezor::Session` to the driver: a
host speaking the Trezor wire protocol over the emulated USB, with nothing
installed beside wltemu. It is pumped every millisecond of virtual time; it
sends what `trezor send` queued once the device is configured, reassembles
the device's 64-byte reports (`?##`, type and length big-endian, then `?`
per report), and answers `ButtonRequest` with `ButtonAck` by itself (the
device then waits for its own button, which the scenario presses) and
`PassphraseRequest` with the `trezor passphrase`, when one is set. Every
message both ways goes to the log (`trezor -> ResetDevice {strength: 128}`,
`(auto)` for the session's own answers).

Values in `name=value`: numbers (`0x` for hex), `true`/`false`, an enum
value's name, text (quote it if it has spaces), `hex:...` for bytes, a
BIP-32 path (`address_n=m/84h/0h/0h/0/0`) for a repeated integer, and
`a.b=v` for a field of a sub-message. The schema is
`wltemu::drive::trezor::schema` (docs/wallets/trezor.md, *Wire protocol*).

```text
trezor start
trezor send   Initialize
trezor expect Features within 10s
trezor send   GetAddress address_n=m/84h/0h/0h/0/0 script_type=SPENDWITNESS show_display=true
wait    screen ~ "Confirm"  within 30s
press   right
trezor expect Address
capture ADDR trezor address
```

### ckcc steps: a Coldcard's USB protocol, natively

`ckcc start` attaches a `wltemu::drive::ckcc::Session`: the host side of
Coinkite's ckcc protocol, written from hw-reference
`usb-ckcc-protocol.md` (no Coinkite code read), with nothing installed.
It frames requests into 64-byte reports (flag byte: length, `0x40`
encrypted, `0x80` last), sets up the encrypted link (the host's ephemeral
secp256k1 key, the device's `mypb`, SHA-256 of the shared point as an
AES-256-CTR key, one keystream each way), encrypts every request once it
is up, and runs what the scenario queues one request at a time. The
compound operations (sign a message, sign a PSBT) poll the device every
250 ms of virtual time while the scenario presses its keys, and end in one
outcome. Every message both ways goes to the log (`ckcc -> upld {offset:
0, total: 236, length: 236}`, `(auto)` for polls) and to the web UI's wire
log. The host key is derived from a counter, so a run is deterministic.
Version 3 of the link (authenticated, newer firmware) is not spoken yet.

```text
ckcc start
ckcc expect mypb within 30s           # {pubkey, xfp, xpub}
ckcc xpub m/84h/0h/0h
ckcc expect xpub within 30s
capture XPUB ckcc xpub
btc xpub "$WORDS" m/84h/0h/0h "$XPUB"
ckcc sign-psbt unsigned.psbt
wait screen ~ "TO SEND?" within 60s
press ok
ckcc expect psbt within 120s
capture SIGNED ckcc psbt:base64
btc psbt "$SIGNED" spends ... pays ...
```

## Cards: microSD images

`Wallet::insert_card(slot, image)`, `card(slot)`, `eject_card(slot)` and
`card_slots()` (src/wallet/mod.rs) are a board's removable media: a card is
a whole image, as `dd` reads it off a real one, and inserting it is a hot
plug at the current virtual instant (the card powers up and the board's
card-detect pin says so). Boards with a socket: every Coldcard (one 32 MiB
SDSC card; the Q has two, slot A as 0 and slot B as 1, `card slot 1 ...`). `wltemu::fat` (src/fat.rs, on fstool's FAT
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
| `udp:<port>`, `udp:<addr>:<port>`, `udp:0` | trezorlib / `trezorctl -p udp:127.0.0.1:<port>` (Trezor's emulator transport; `udp:0` takes a free port) |

The same bridges serve a scenario (`bridge <spec>`, which sets `$BRIDGE` to
its endpoint, e.g. `udp:127.0.0.1:40751`; the driver pumps it after every
millisecond of virtual time, as a `drive::Attachment`) and a `wltemu serve`
session (the call `{"call":"bridge","args":{"spec":"udp:21324"}}` attaches
one to the session's wallet and answers its endpoint; `spec: null` closes
it). `--seed N` sets the machine seed, as a scenario's `seed` does.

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

### `udp:`: trezorlib

trezorlib's UDP transport, as observed by pointing `trezorctl get-features` at
a socket we controlled (no trezorlib source read): it sends `PINGPING` and
expects `PONGPONG` before it uses a path, from a fresh source port each
time; then one 64-byte datagram per USB packet (`?##` + message type and
length, as on the interrupt endpoint), and takes the answers as 64-byte
datagrams. The bridge answers pings only while `Wallet::usb_ready` says the
host side has the device configured, so "found" means plugged in and
enumerated.

```sh
# a person at the device, trezorctl in another terminal:
wltemu run trezor-t1b1 trezor-t1b1-1.14.3.bin --bridge udp:21324
trezorctl -p udp:127.0.0.1:21324 get-features
```

Speed: the emulator runs the Model One at about ×0.2 of real time, and
OLED animations (screen swipes) far slower in host time, since every SPI
byte is modelled. trezorctl's own timeouts were not a problem in the Model
One scenarios: it waits on the device without a deadline once connected.
Give `wait-for-emulator` a timeout (`-t 60`).

## Scenarios from the web UI

`wltemu serve` offers the scenarios under `--scenarios DIR` (default: the
repository's `scenarios/`) to the page: its **scenarios** tab lists them, runs
one, and shows it as it goes: the screen live (the same component and binary
frame stream as an interactive session), each step with its state and
virtual time, a log (host-process output as it arrives, `show`, `diag`,
`capture` lines), the variables set so far, the files a run saves (`png`
screenshots shown inline), and at the end the verdict, the failing step and
the report.

```sh
cargo build --release && (cd web && npm ci && npm run build)
target/release/wltemu serve --scenarios scenarios     # http://127.0.0.1:8080/?view=scenarios
```

A run goes through the same code as `wltemu script`: the CLI loads the file,
resolves `image` (`fw:` from the firmware cache), `bootloader` and `font`,
builds the wallet (`drive::runner::open_driver`) and a `DirHost` for its
host commands (`src/bin/wltemu/serve.rs`, over `serve::run::Scenarios`); the
server runs it with `drive::runner::execute` (which calls
`script::run_observed`) on a thread of its own and streams what its
`Observer` (steps, variables), a `Watch` on the driver (the screen, the
clock, every 10 ms of virtual time) and a proxy of the `Host` (log lines,
files, process output) see. The browser-only build runs the same
`execute` in the tab (below, *In the browser*), so both front ends send the
same messages. Host commands run in the scenario's directory,
and files go to `--runs-dir DIR/<run id>/` (default: `wltemu-runs-<pid>`
in the system's temporary directory), as `wltemu script --out` would put
them, plus `final.png` and `report.json`.

What a page may ask is narrow: a scenario by its listed relative path (no
`..`, no hidden files, `.wlt` only), an image as `fw:<version>` or bytes it
uploads (never a path on this machine), a seed and a pace. Run files are
served only from the run's own directory, PNGs as images and the rest as
downloads. The server listens on 127.0.0.1 and accepts the WebSocket only
from the page's own origin (src/serve/mod.rs), but a scenario's `host`
steps are shell commands: offer only directories you would run with
`wltemu script`.

### Protocol

Requests, on the session's WebSocket (src/serve/session.rs has the rest):

| call | args | answer |
|---|---|---|
| `scenarios` | | `[{path, title, model, image, font, bootloader, state, steps, hostSteps, error}]` (`drive::library::Listing`); `title` is the file's first comment line, `state` its `state` header's file, `hostSteps` whether it has `host`/`bridge` steps (which only a server can run), `error` why it does not parse |
| `bootloaderAuto` | `{model, note}` | what `bootloader auto` means for a release whose listing note is `note` (`json::bootloader_auto`): on a Trezor the file of Trezor's data tree (`bootloader/t2t1/bootloader-t2t1-2.1.16.bin`, `firmware::sources::trezor_bootloader_auto`), on a OneKey Classic, Touch or Pro the pinned file `{file, url, sha256, version}` (`firmware::sources::onekey_bootloader_auto`); the device view uses it, when the page fetches for itself, to boot a release on its stock bootloader; a bootloader wltemu makes itself is `{derived: {file, version, installer, on}}` |
| `deriveBootloader` | `{model, version, installer: n}`; the binary message sent just before is the installing release's image (`n` bytes), then the bootloader it goes over (none for one the release carries) | `{bytes: n}`, right after the bootloader itself as a binary message of type 3 (`[3, 0, 0, 0]` then its bytes): the `{derived}` bootloader made from files the page fetched (`t3::derived_bootloader_named`, what the browser build's `wltemu_derive_bootloader` runs), for a page that fetches for itself |
| `firmwareList` | `{model}` | one entry per source of the model's catalog `firmware`: `{versions: [{file, label, date, sha256, note}], warnings}` or `{error}` (`src/serve/firmware.rs`; the `wltemu fw` fetcher and cache). `sha256: null` is an unverified file (the source publishes no checksum); the note leaves the CLI's `unverified` out |
| `firmwareFetch` | `{model, source, file, bootloader?}` | the listed image, downloaded into the cache (or read from it) and checked; with `bootloader`, also its stock bootloader (`bootloader auto`: a Trezor's from its manifest, a OneKey's or KeepKey's pinned). `{name, label, file, size, sha256, verified, note, boot, report}`, `boot` `{file, size, verified}` or `null` (`verified`: every file matched a pinned SHA-256); the bytes stay staged on the server for `open {model, staged: true}`. The page asks it with `bootloader` for the models that need their stock boot code (`web/src/firmware/index.js` `needsBootCode`: Model T, the Safes, OneKey Classic, Touch and Pro, KeepKey), and asks again, from the cache, to restart such an image or re-open it for a save state taken on it |
| `scenario` | `{path}` | its text |
| `runScenario` | `{path, image?, upload?, seed?, speed?, engine?}` | `{run: <id>}`. `image`: `"fw:<version>[:factory]"` instead of the scenario's; `upload: true`: the binary message sent just before is the image; `seed`: a decimal string (u64) replacing the scenario's `seed`; `speed`: virtual seconds per wall second, 0 (default) = as fast as the host goes; `engine`: `"interp"` or `"jit"` for this run (absent: the server's `--engine`, else the scenario's `engine` header, else the interpreter; "Engines"). One run per session at a time; it closes the interactive wallet |
| `stopScenario` | | `null`; the run ends within 10 ms of virtual time (or before its next step) with `done`, its current step failed as `stopped: by the front end` |

While a run is going, the screen arrives as the usual binary frames (a whole
frame first, then dirty rectangles, at most ~60 a second), and its progress
as text pushes `{"push":"run","run":<id>,"event":<event>,...}`:

| event | fields | when |
|---|---|---|
| `preparing` | `path` | loading, fetching the image, booting the board |
| `started` | `path, model, image, seed, files, engine, engineAsked, engineNote?, steps: [{index, line, source}]` | ready; `files` is the URL prefix of its files (`/runs/<id>/`), `engine` the one the cores run on (`engineNote`: why not `engineAsked`), `steps` every step after `include`, by index |
| `step` | `index, line, state, atMs, error?` | `state` `running` when a step starts, `passed` or `failed` (with `error`) when it ends, at `atMs` of virtual time; inside a `repeat`, each pass |
| `variable` | `name, value` | a variable set or changed (`capture`, `append`, `env`, `BRIDGE`) |
| `log` | `line` | a log line: `show`, `diag`, `NAME = "..."`, `[proc] exit N`, notes; `btc: ...` and `rpc METHOD -> ...` are the results of passing `btc`/`rpc` checks, which the page lists under *checks* (a failing one is its step's `failed` event) |
| `wire` | `entry` | a Trezor wire message of the run's `trezor` session, either way, as it happens: `entry` is a history entry of [the Trezor host panel](#the-trezor-host-panel) (`index, dir, atNs, name, wireId, auto, text, fields`). Delivered through the driver's `Watch::wire` after every 1 ms slice, and after each step before that step's `passed`/`failed`, so a message always precedes the end of the step that caused it |
| `proc` | `proc, cmd` | a host command started |
| `output` | `proc, text` | what it wrote since the last one (chunks, not lines), at most every 200 ms of wall time and at each step's end |
| `file` | `name, url, bytes` | a file saved (`png`, `card get`, `card save`, `final.png`); `url` is under `files` |
| `status` | `virtualMs, speed, entropy` | about five times a second while time runs (`entropy` as the session's status push) |
| `resumed` | `index, line, checkpoint, atMs` | the run resumed from the prefix state kept at the `checkpoint` step `index` ("Prefix states"), at `atMs`: the `step` events before it replayed the results of the run that kept the state |
| `done` | `passed, cancelled, virtualMs, wallMs, finalHash, resumed, engine, engineAsked, engineNote?, unknownGlyphs?, failure: {line, source, error} \| null, report` — or `passed: false, error` when it could not start | the end; `resumed` is the `resumed` event's fields or `null`; `report` is the JSON `wltemu matrix` writes (`drive::report::json`), for a matrix of one; `unknownGlyphs: {count, font, note}` when it failed on a screen with glyphs its font lacks (the note `wltemu script` prints, also logged) |

On the page, the step list gets a *trezor wire* pane beside it for a scenario
with `trezor` steps (each message labelled with the line of the step that
caused it, opened into its field tree), and the data pane lists the `btc` /
`rpc` checks, green when they pass and red with the reason when they fail.

The page's side is `web/src/scenarios.js`: a *transport* (`ServerScenarios`
over this protocol, `WasmScenarios` in the browser-only build) and
`applyEvent`, which folds these messages into what the panel shows,
whichever transport produced them.

### In the browser

The browser-only build (GitHub Pages) runs scenarios in the tab, with no
server: open the **scenarios** tab, pick one, run it. What it runs:

- **The repository's `scenarios/` tree**, bundled into the page at build
  time (`web/vite.config.js`, the `virtual:wltemu-scenarios` module:
  `{path: text}` for every `.wlt` and `.inc`). The library's
  `drive::library::Bundle` lists it and resolves `include` from it, relative
  to the including file, never outside the tree.
- **The image** from the same published sources and checks as the firmware
  panel (`fw:<version>`: Trezor's manifest, Coinkite's signed list, GitHub
  releases), or a file the user uploads; downloads are kept in the
  browser's Cache Storage, so a second run fetches nothing. `bootloader
  auto` fetches the file the library names for the release
  (`firmware::sources::trezor_bootloader_auto`, the rule `wltemu script`
  follows: the bootloader the manifest names, or for a release naming none
  the one the nearest later release names) from Trezor's data tree (the
  `trezor/data` GitHub mirror, then data.trezor.io). Image and bootloader
  paths relative to the scenario are not bundled: give `fw:` or upload.
- **The glyph font**: `font trezor-t1b1.glyphs` names templates learned from
  renders of the vendor's fonts, which are not in the repository and not in
  the page. The panel says when the selected scenario needs one, and the
  user picks the file once (from `~/.local/share/wltemu/glyphs/`, or
  wherever `wltemu glyphs learn` wrote it); it is kept in the browser's
  local storage under the scenario's name for it, and never sent anywhere.
  A run without it fails before booting, saying which font it needs.
- **The state** a `state` header names: picked by the user, a file or a
  state kept in the browser ("Scenarios from a state").
- **Files a run reads**: what the CLI reads beside the scenario or from
  its firmware cache. An `include` the bundle lacks (a text kept out of
  the repository), an `image`, `bootloader` or `resources` header's file
  named by a path, the `resources auto` package and a OneKey's
  `bootloader auto`, and the files steps read: `trezor upload`, `card
  insert`, `card put`, `camera <file.png>`, `ckcc sign-psbt`/`enroll`/
  `restore`/`multisig-addr`/`msck` and `btc multisig-address`. The
  library lists them (`wltemu_scenario`'s `needs` call,
  `wasm::scenarios::needs`, from `drive::library::Bundle::load_gathering`,
  `drive::script::reads` and the rules the CLI fetches by:
  `firmware::sources::resources_auto` and `onekey_bootloader_auto`), each
  with the key the page keeps a chosen file under (`<model>/<name>`; an
  include's is its path in the bundle) and where it is published: `fw:VERSION` (the
  model's published image, found in the same listings as the image) or a
  pinned URL and SHA-256. The panel shows a box per file: *fetched when the
  run starts*, or *needed* for a file only the user can supply (a path; the
  page bundles the repository's scenario texts and the text files beside
  them, `.psbt` and `.txt`, which need no box, but no binaries), and a
  chooser. A file chosen is kept in the
  browser's IndexedDB (`files` store, checked against its pinned SHA-256
  where it has one) and wins over a download. Before the run the page takes
  each from there, else fetches and checks it as the firmware panel does
  (Cache Storage keeps downloads). OneKey's asset host allows no other
  origin (no CORS), so in the tab the Touch's resource package has to be
  chosen once (`~/.cache/wltemu/fw/files/onekey/touch-res-<v>.zip` after a
  CLI run). A step's file the page cannot get is staged as missing
  (`wltemu_stage` kind 7): the step that reads it fails saying why and where
  to choose it; an include, an image, a resource package or a bootloader it
  cannot get fails the run before it boots. Includes come first: a kept
  include is read into the scenario (`needs`' `extra`, and staged as a
  bundle file), and the page asks again, since its headers, steps, nested
  includes and variables change what the run reads; the listing counts the
  kept ones too. A `$` variable in a step's file name is expanded as the
  run expands it when it is known before the run: set by `env` steps
  earlier in the file, always to the same value, from constants, and by no
  other step (`drive::script::reads`). One set by `capture`, `nth`,
  `qrparts` and the like, or not set before the step, is known only when
  the step runs: the panel says so and does not gather it (the step reads
  the bundle, and fails saying the file is not in it).
- **Prefix states** from the page's IndexedDB ("Prefix states").
- **The host** is `drive::library::BundleHost`: files the run saves (`png`,
  `final.png`, `report.json`) stay in memory and are shown inline (object
  URLs); `host` and `bridge` steps are refused with a message saying where
  they run (`wltemu script`, or a local `wltemu serve`), and the panel marks
  such scenarios `host` and does not offer to run them. `rpc` steps work:
  the request goes out as a synchronous `XMLHttpRequest` from the worker, to
  a node that allows browsers (`rpc.modchain.net` answers CORS); a node that
  does not fails the step with "no answer (offline, or ... CORS)".

The runner is synchronous (a step blocks until it is done), so the page runs
it in a **Web Worker** (`web/src/scenario-worker.js`) with its own instance
of the module (compiled once, posted to the worker): the tab stays
responsive and the screen updates live. The worker stages the inputs
(`wltemu_stage`: bundle files, image, boot code, font, a `state` header's
file and the files the steps read that the page gathered, the resource
package, the names it could not get with why, the prefix states the page
found) and calls
`wltemu_scenario_run({id, path, image, seed, speed, prefix})`, which runs
`drive::runner::execute` and returns when the run is over; the messages
above, the screens and the files leave through the module's `wltemu_host`
imports (`event`, `done`, `frame`, `file`, `now`, `post`/`take`,
`prefix_keep`) and are
posted to the page. The wall clock (`now`, `performance.now()`) only paces
and throttles, as on the server. **Stop** terminates the worker: the page
ends the run itself with `done` (`cancelled: true`), since a blocked worker
cannot be asked. Listing, the files a run reads and the `bootloader auto`
question are `wltemu_scenario({"call": "list" | "needs" | "bootloader",
...})` on the page's own
instance (`src/wasm/scenarios.rs`).

The wasm interpreter is slower than native: the Model One onboarding
(17.5 s virtual) takes about 80 s in headless Chrome on an Apple M-series
machine, the Model T's (27 s virtual) about 150 s.

## The Trezor host panel

On the **device** view, a wallet that speaks the Trezor wire protocol
(Trezor, OneKey) gets a *Trezor host* panel under its screen: wltemu is the
host, as `trezorctl` would be over USB, on the wallet running interactively.
Start a session, pick any wire message of the schema (`src/drive/trezor/
schema.rs`, learned from a published image), fill its fields in a form
generated from the schema (enums as dropdowns, repeated fields as lists, a
BIP-32 path box with presets for `address_n`, sub-messages as nested forms,
bytes as text or hex), send it, and watch the traffic both ways, every
message's fields as a tree; what the session answered by itself (`ButtonAck`
for a `ButtonRequest`, `PassphraseAck`) is marked `auto`. Quick actions send
`Initialize`, `GetFeatures`, `GetAddress` / `GetPublicKey` (path, coin,
script type from the path's purpose) and `SignMessage`. The screen keeps
updating and the device's buttons and touch screen keep working meanwhile:
with auto `ButtonAck` on, the device waits for its own button, which you
press on the page. A sent message's *edit & resend* puts it back in the form.

It works the same over `wltemu serve` and in the browser-only build, because
both run the interactive wallet in a `drive::Driver` and answer the panel
with one library function, `drive::trezor::live::call` (JSON in, JSON out):

```sh
# Local server
cargo build --release && (cd web && npm ci && npm run build)
target/release/wltemu serve                    # http://127.0.0.1:8080/?model=trezor-t1b1
# Browser only (what GitHub Pages serves)
T=~/.rustup/toolchains/stable-aarch64-apple-darwin/bin   # or any toolchain with wasm32
RUSTC=$T/rustc $T/cargo rustc --crate-type cdylib --target wasm32-unknown-unknown \
    --no-default-features --features web --release
cp target/wasm32-unknown-unknown/release/wltemu.wasm web/public/
(cd web && npm run build && cd dist && python3 -m http.server 8000)
```

Load a firmware image (the firmware panel), and the panel appears.

| call (server) | `call` (wasm) | args | answer |
|---|---|---|---|
| `trezorSchema` | `schema` | | `{messages: [{name, wireId, fields: [{name, tag, type, ref?, repeated}]}], enums: [{name, values: [[NAME, n], ...]}]}`; `type` is `uint`, `sint`, `bool`, `string`, `bytes`, `enum` or `message`, `ref` the enum's or message's name, `wireId` `null` for a message that only travels inside another. Needs no wallet |
| `trezorStart` | `start` | `{autoAck?, passphrase?}` | attaches a session to the open wallet, or changes the running one's settings (`passphrase: null`: do not answer `PassphraseRequest`); answers as `trezorHistory` from its end |
| `trezorStop` | `stop` | | `{session: false}` |
| `trezorSend` | `send` | `{name, fields?}` | `{index}`: the message's place in the history. It goes out at the next 1 ms slice once the device's USB is configured |
| `trezorHistory` | `history` | `{from?}` | `{session: true, autoAck, passphrase, next, entries: [...]}` from entry `from` on (`next` is where the next call starts), or `{session: false}` |

`fields` in a send is an object by field name: integers as numbers or as
decimal / `0x` strings (a `uint64` past 2^53 needs a string), `true`/`false`,
enums by value name or number, strings, bytes as hex (`hex:` prefix
optional) or `{"text": "..."}` for UTF-8, a repeated field as an array — or,
for a repeated integer, a path string `"m/84'/0'/0'/0/0"` (`h` or `'`
hardened) — and a message as an object. Unknown names and values that do not
fit are refused with the reason.

A history entry is `{index, dir: "out"|"in", atNs, name, wireId, auto,
text, fields}`: `atNs` the session's virtual time, `text` the one-line form
scenario logs print, `fields` a tree, `[{name, type, value}]` in wire order
(a repeated field once per element) with `type` `int` (a number, or a
decimal string past 2^53), `bool`, `string`, `bytes` (hex), `enum` (`value`
its name or `null`, plus `number`) or `message` (`value` the sub-message's
fields). Messages from the device are not consumed by anything else: the
panel reads them from the history.

The server pushes new entries as they happen, `{"push":"trezor","next":n,
"entries":[...]}` (after `trezorStart`, whose answer carries what came
before); the tab, which runs the emulator itself, reads `history {from}`
ten times a second. The browser build's export is `wltemu_trezor(ptr, len)`
with `{"call": ..., "args": {...}}` as UTF-8 JSON, answering `{"ok": ...}` or
`{"error": "..."}` in the result buffer. A session and a `bridge` both want
the wallet's USB, so the server refuses one while the other is open; opening
another image ends the session.

## The matrix: `wltemu matrix`

```sh
wltemu matrix --scenario scenarios/coldcard-mk3-boot.wlt --versions all --jobs 8 --out mk3-matrix
wltemu matrix --scenario s.wlt --model coldcard-mk4 --versions 5.4.5,5.4.4 --factory
cd scenarios/trezor-t1b1 && wltemu matrix --versions 1.14.3,1.12.1 --out /tmp/t1 \
    --scenario onboarding.wlt,restore.wlt,passphrase.wlt,sign-btc.wlt,sign-message.wlt
```

`--scenario` takes several files (comma-separated, or the option given
again); each then reports under `--out/<scenario>/`.

Lists the model's images (the vendor's own source unless `--source`;
`--factory` for `-factory` images; `--edge` includes Coldcard Edge builds),
fetches and checks each (sequentially: a failed fetch becomes a failed
result), then runs the scenario on `--jobs` threads (default: the CPU count),
oldest version first. Each run builds its own wallet; the image line of the
scenario is ignored. Writes:

| file | what |
|---|---|
| `report.json` | per version: SHA-256 and whether it was verified, pass/fail, the failing step, every step with its virtual time, the final frame hash, `show` lines, host time, the engine (`engine`, `engineAsked`, `engineNote` on a fallback) |
| `junit.xml` | one test case per version |
| `contact-sheet.png` | every final screen, framed green (pass) or red (fail), captioned with its version |
| `<version>/final.png` and the scenario's `png` files | per version |

Exit status 0 if every version passed. The final hash per version is what a
nightly job diffs: a release that changes behaviour shows as a changed hash
or a new failure.

**Prefix states.** The matrix keeps a prefix cache ("Prefix states") in
`--prefix-state DIR` (default `<cache>/prefix-states`, i.e.
`~/.cache/wltemu/fw/prefix-states`; `--no-prefix-state` runs every step of
every run). Per version, scenarios whose steps up to their first
`checkpoint` are the same form a group: the first of each group runs
first, and the others start once it kept the prefix state (or found it
kept by an earlier matrix, or ended without one), then resume from it.
Each version is its own image, so its own states. A run that resumed says
`(from a prefix state)` after its time. The reports are those of full runs
(the skipped steps keep their results and virtual times).

On the Trezor Model One 1.14.3, the five scenarios of
`scenarios/trezor-t1b1` (four of which `include recover-abandon.inc`, which
ends with `checkpoint restored`), on an 18-core Mac (release build, wall time):

| | `--jobs 1` | default `--jobs` |
|---|---|---|
| `--no-prefix-state` | 222 s | 65 s |
| prefix cache empty (restore runs the prefix, three resume) | 88 s | 60 s |
| prefix cache kept from an earlier matrix (four resume) | 48 s | 36 s |

With one job, the shared prefix runs once instead of four times (each
resumed scenario takes 2.5-7 s instead of 41-54 s); with a job per
scenario, the first of the group still runs the prefix while the others
wait for it, so the wall time is bounded by the longest scenario
(`onboarding.wlt`, 32-37 s, which shares nothing), and the gain is the
CPU time. The reports of all six runs are identical but for their wall
times.

## The camera and the QR scanner

On the **device** view, a board with a lens gets a row under its screen:
a text box, a button, and an *image…* picker. Which kind of lens comes from
the catalog's chips:

- **A camera** (Passport, Krux): the firmware reads frames from an image
  sensor. *Show as QR* holds a QR code of the text in front of it, at the
  distance chosen beside it (`Wallet::camera_qr` with a `QrDistance`):
  *normal*, centred in a 640 x 480 picture (`CameraImage::qr`, a
  scenario's `camera qr`), or *close*, filling the view's height as a
  person holds a dense code (`CameraImage::qr_close`, a scenario's
  `camera qr-close`); the log says *held close*. *image…* holds a picture
  (any format the browser decodes, scaled down to fit 1280 x 960, as RGB);
  *nothing* takes it away. What is shown stays until replaced.
- **A QR scanner** (Specter DIY's GM65, the Coldcard Q's module): the module
  decodes and hands the firmware the text (`Wallet::show_code`, a scenario's
  scanner step). *Scan* gives it the text; *image…* decodes a QR code in the
  picture in the page (the browser's `BarcodeDetector`; a browser without
  it says so) and gives it the text.

A board that does not model its lens answers with an error, which the
console shows.

| | browser build | `wltemu serve` |
|---|---|---|
| QR code of text | `wltemu_camera_qr_at(ptr, len, distance)`: `distance` 0 normal, 1 close (`len` 0: nothing); `wltemu_camera_qr(ptr, len)` is it at 0 | `camera {qr, distance}`: `distance` `"normal"` (the default) or `"close"` (`{}`: nothing) |
| a picture | `wltemu_camera_image(width, height, ptr, len)`: `len` is `width * height` grey bytes or three times that (RGB), row-major from the top | `camera {image: {width, height}}`, the pixels as the binary message sent just before |
| scanner text | `wltemu_show_code(ptr, len)` | `showCode {code}` |

The camera calls answer `null` or the error as a JSON string (wasm), `null`
or `{error}` (server).

## Tests

`tests/bridge.rs` runs the UDP bridge against a synthetic device that echoes
packets (pings unanswered until it is configured, packets both ways, the
driver pumping it) and the host steps through a scripted fake host
(variables, loops, `host run` failures, verbatim commands, `include`).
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
hand-assembled loop that watches the card-detect pin. `tests/save_state.rs`
saves synthetic Coldcard, Trezor and OneKey boards part way, loads them into
fresh wallets and into themselves after running on, and compares screen,
diagnostics and the whole state with a straight run; it checks the refusals
and the `snapshot`/`restore` steps, and, given `WLTEMU_T1_FW`,
`WLTEMU_T2T1_BIN`, `WLTEMU_MK3_DFU` or `WLTEMU_ONEKEY_CLASSIC1S`, does the
same on published firmware (the Model One saved with its USB configured).
`tests/drive.rs` (`run_states`) runs scenarios straight, keeping a
prefix state at a `checkpoint`, and resumed from it (the same scenario and
another sharing the prefix), and from a `state save` file through a `state`
header, and compares steps, log, clock, screen, diagnostics and the whole
state; it checks the cache misses on another prefix or image and the
refusal of another image's state, and, given `WLTEMU_T1_FW`, does it with
`scenarios/trezor-t1b1/restore.wlt` on the published image.
`tests/serve.rs` covers the server's `saveState`/`loadState`/`stateInfo`
and `camera`. `tests/jit.rs` (with `--features jit`; CI runs it) compares
the whole state after runs on both engines and across a save taken on one
and loaded on the other ("Engines"). No test needs firmware or the network.

**The web UI** has browser tests (`web/e2e/`, `npm run test:browser`; web/README.md,
*Browser tests*): a headless Chrome driven over the DevTools protocol uses
the page as a person would, against the Pages build served as static files
and against the same build behind `wltemu serve`: uploading images,
stop / run / restart, the bootloader kept in flash and *boot directly*, save
states (save, list, download, load onto a re-opened image, the refusals),
the storage view, the firmware panel's report of each container, the
firmware panel over the server (a version listed from a cache with no
network, fetched, booted, restarted, and re-opened for a state taken on
it), the Trezor host panel's generic form (a message with
nested and repeated sub-messages, bytes, paths; *edit & resend*), the camera
row, and a scenario run to PASS in the scenarios tab. The images are
synthetic; tests that want a published one take it from the firmware cache
and skip without it.

## Open points

- A run state keeps a Trezor host session only when it is idle, and no
  ckcc session, bridge or host process at all, so Coldcard scenarios that
  talk ckcc before their checkpoint keep nothing yet. Only the Model One's
  `recover-abandon.inc` ends with a `checkpoint` so far; the other Trezor
  models' includes would take one the same way.
- A browser run cannot gather a file whose name a step's variable gives
  only while the run goes (`capture`d text, a loop's `$N`): the page asks
  for files before the run starts.
- `usb` steps are raw payloads; vendor tools go through bridges (`ckcc`,
  `udp`). The web UI has no bridge or card controls yet (the local server
  has the `bridge` call).
- Trezor's manifest has a `fingerprint` per image; what it hashes is not
  published outside GPL sources, so it is not checked (images are listed as
  unverified).
- The emulator speed (rsemu#87) bounds how much a matrix can do per night.
