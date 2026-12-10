# wltemu web UI

A Vue 3 + Vite app that drives wltemu through one of two backends
(`src/backend.js`):

- **wasm** — wltemu compiled to `wasm32-unknown-unknown`, running in the tab.
  This is what <https://rsemu.github.io/wltemu/> serves.
- **server** — a native `wltemu serve` on your machine, over a WebSocket: the
  same page, the emulator at native speed, and no CORS limits on firmware
  downloads. Selected when the server injects `window.WLTEMU_SERVER`, or by
  `?server=ws://host:port/ws`.

Both backends answer the same calls, which mirror `src/wasm.rs`. The run loop
differs: with wasm the page drives the emulator from `requestAnimationFrame`;
with the server, the server runs it natively and pushes screen updates (dirty
rectangles), speed and entropy counters, and the page only renders them
(`App.vue`'s `start()`, `src/serve/session.rs` for the wire format).

| Path | |
|---|---|
| `src/backend.js` | the two transports; the whole JS side of the wasm ABI |
| `src/firmware/` | version listings and downloads per firmware source (docs/firmware.md), downloads kept in Cache Storage |
| `src/App.vue` | layout, the event console |
| `src/scenarios.js` | scenario runs behind a transport (`ServerScenarios` over `wltemu serve`, `WasmScenarios` in the tab), and the fold of their events into what the panel shows |
| `src/scenario-worker.js` | the Web Worker an in-tab scenario run happens in (its own instance of the module) |
| `src/fonts.js` | glyph fonts the user picked for in-tab runs, kept in local storage |
| `virtual:wltemu-scenarios` | the repository's `scenarios/` texts (`.wlt`, `.inc`, `.psbt`, `.txt`), bundled at build time (`vite.config.js`) |
| `src/components/` | `ModelList`, `DeviceFace`, `FirmwarePanel`, `StatePanel` (save states, storage), `CameraPanel` (camera / QR scanner), `TrezorPanel`, `HardwareSheet`, `ScenarioPanel` (the scenarios tab) |
| `src/states.js` | save states and the images they need, the prefix states of in-tab scenario runs, and the files chosen for them (images, resource packages, includes, the files steps read), in IndexedDB |
| `e2e/` | the browser tests (below) |
| `public/wltemu.wasm` | *not committed*: copy the cargo build product in |

## Build

```sh
# from the repository root: the browser cdylib
cargo rustc --crate-type cdylib --target wasm32-unknown-unknown \
    --no-default-features --features web --release
cp "$(cargo metadata --format-version 1 --no-deps | jq -r .target_directory)"/wasm32-unknown-unknown/release/wltemu.wasm web/public/

cd web
npm ci
npm run dev      # http://localhost:8080
npm run build    # dist/, what Pages publishes
```

## Local server

```sh
cd web && npm ci && npm run build && cd ..   # web/dist; no wltemu.wasm needed
cargo run --release -- serve                 # http://127.0.0.1:8080/
```

`--listen ADDR` (default `127.0.0.1:8080`; keep it on loopback), `--web-dir DIR`
(default `web/dist`, looked up in the current directory, then the source tree
the binary was built from). The server serves `dist/` from disk and adds
`window.WLTEMU_SERVER` to `index.html`. It accepts `Host: localhost` or an IP
literal only, and a WebSocket only from the origin it served the page from.

**Engine.** Over a server, the device view's header has an engine choice,
*interpreter* or *JIT* (rsemu's translated engine; docs/automation.md,
"Engines"), starting on the server's own (`wltemu --engine jit serve`). It
applies to each wallet booted from then on; changed while one runs, the
wallet goes on from where it is on the other engine (the page saves its
state and the server loads it back on a re-opened wallet: the run is the
same on both). Beside it, *on JIT* / *on interpreter* is the engine the open
wallet actually runs on; when the server could not use the JIT (a board with
no ARMv7-M core, a host rsemu has no code generator for) it says so in the
log and the tooltip. *JIT* is disabled when the server was built without
the `jit` feature (`cargo build --release --features jit`). The tab has no
choice: the browser build runs the interpreter, and its header says so.

The scenarios tab has the same choice among a run's options (one choice:
changing it there changes the device view's too), and a server run goes on
it (`runScenario`'s `engine`, which wins over a scenario's `engine` header).
Beside the run's progress, *on JIT* / *on interpreter* is the engine its
cores actually ran on, amber with the reason in the tooltip when the JIT was
asked for and could not run; the run's log opens with the same. In-tab runs
show *on interpreter*.

The **scenarios** tab (`?view=scenarios`) runs the end-to-end scenarios
under `--scenarios DIR` (default `scenarios/`) on the server and shows them
live: the screen, the steps, host output, captured variables, screenshots and
the report (docs/automation.md, "Scenarios from the web UI"). Runs keep and
resume prefix states (`checkpoint`) in the server's cache (`--prefix-state
DIR`, default `~/.cache/wltemu/fw/prefix-states`); a resumed run shows
*resumed from checkpoint NAME*.

The browser-only build runs the same tab without a server: the repository's
scenarios are bundled into the page, and the same runner runs them in a Web
Worker (docs/automation.md, *In the browser*). Firmware comes from the
published sources (`fw:<version>`, and `bootloader auto` for the Model T,
KeepKey and OneKey) or an upload. Scenarios that read the screen need their glyph font, which is
learned from vendor renders and so not shipped: the panel asks for the file
once and keeps it in the browser; a scenario with a `state` header asks for
its `.wltstate` the same way (a file, or a state this browser keeps).
The files a run reads are listed by the library, as the CLI resolves them
beside the scenario or from its firmware cache (the `needs` call,
src/wasm/scenarios.rs): an `include` the bundle lacks, an `image`,
`bootloader` or `resources` header's file (a path, the OneKey Touch's
`resources auto` package, a OneKey's `bootloader auto`), and what the
steps read (`trezor upload`, `card insert`/`card put`, `camera`, `ckcc`,
`btc multisig-address`), their `$` variables expanded as the run will
where a constant `env` sets them. The panel shows a box per file, fetched
from the published source when the run starts or chosen once and kept in
IndexedDB (checked against its pinned SHA-256 where it has one; the
resource package's host allows no other origin, so it is chosen). Text
files beside the scenarios (`.psbt`, `.txt`) are bundled and need no box.
An include, image, bootloader or package the page cannot get fails the
run before it boots; a step's file fails that step, saying why.
Prefix states (`checkpoint`) are kept in IndexedDB, under the names the CLI
uses salted with this `wltemu.wasm`'s hash; the *Save state* panel's
*storage* view shows them and clears them. `host`/`bridge` steps need the
server.
To try it locally:

```sh
# after the Build steps above (wltemu.wasm in public/, npm run build)
cd dist && python3 -m http.server 8000
# http://127.0.0.1:8000/?view=scenarios&scenario=trezor-t1b1/onboarding.wlt
# choose ~/.local/share/wltemu/glyphs/trezor-t1b1.glyphs in the font box, run
```

To work on the UI with Vite's dev server against a native emulator:

```sh
cargo run --release -- serve --allow-origin http://localhost:5173
npm run dev -- --port 5173   # open http://localhost:5173/?server=ws://127.0.0.1:8080/ws
```

## Browser tests

`e2e/run.mjs` drives the page in a headless Chrome over the DevTools
protocol, as a person would, against both backends: the Pages build served
as static files (wasm), and the same build behind `wltemu serve`. It needs
no npm package beyond the build's (Node >= 22 has the WebSocket the protocol
runs over), a Chrome or Chromium already installed (`$CHROME`, else the
usual paths), and the two Rust build products:

```sh
# from the repository root
cargo rustc --crate-type cdylib --target wasm32-unknown-unknown \
    --no-default-features --features web --release
cp target/wasm32-unknown-unknown/release/wltemu.wasm web/public/
cargo build --release                      # target/release/wltemu, or set $WLTEMU_BIN

cd web && npm ci
npm run test:browser                       # both backends, ~10 s
npm run test:browser -- --mode wasm        # one of them (wasm | server)
npm run test:browser -- --only "save"      # tests whose name contains it
npm run test:browser -- --headed --keep    # watch; leave the browser open on a failure
npm run test:browser -- --slow             # also a real scenario run (minutes)
```

It builds the page into a temporary directory with the scenarios of
`e2e/scenarios/` added under `e2e/` (`WLTEMU_EXTRA_SCENARIOS`, read by
`vite.config.js`; a normal build has none), starts a static server and
`wltemu serve --listen 127.0.0.1:0` on it, and runs every test in a fresh tab
of a throwaway profile per backend. The images are synthetic
(`e2e/fixtures.mjs`: the same few-instruction images the Rust tests build).
Coinkite's list is synthetic too: the test build pins a fresh RSA key in
place of Coinkite's release key (`WLTEMU_E2E_COINKITE_KEY`, a module read by
`vite.config.js` in place of `src/firmware/coinkite-key.ts`; a normal build
never sets it), the tests clearsign a `signatures.txt` with it
(`fixtures.mjs` `pgpKey`), and the tab's requests to the archive are answered
over the DevTools protocol (`Page.route` in `cdp.mjs`), so the page's whole
path runs, signature check included. With `--no-build` that test skips.
Tests that want a published image (the Trezor host talking to a Model One,
a listed version fetched by the server, `--slow`'s scenario) take it from
the firmware cache (`~/.cache/wltemu/fw`, or `$WLTEMU_FW_CACHE`) and skip
without it. A failure prints the page's console and log and keeps a
screenshot.

| test | what it checks |
|---|---|
| firmware upload, stop, resume, restart | an upload boots; *stop* halts it (the console shows where); *run* runs on; *restart* boots the same image again; the same file chosen twice boots twice |
| save state | save (named, listed, downloaded as `.wltstate`); load onto another image (the one it was taken on is re-opened); a file that is not a state and a state of another model are refused |
| engine | over the server: a wallet booted on the JIT shows *on JIT*; switched to the interpreter while it runs and back, it goes on, and halts where the image spins (skipped when the server lacks the `jit` feature). In the tab: no choice, *interpreter* |
| storage | the storage view lists states and images with sizes; deleting the states drops the image they needed |
| bootloader in flash | a release brings its bootloader; an application alone then runs on it; *boot directly* runs it without |
| trezor host: generic form | `GetAddress` with a multisig of two pubkeys (nested messages, paths, hex bytes) and two signatures (repeated bytes): what was sent, field by field; *edit & resend* refills the form and the changed message goes out |
| firmware panel over the server (offline) | a `wltemu serve` of its own on a cache holding a CatCard list and image, the network a dead proxy: Coinkite's list fails in its place, 9.9.9 is listed, fetched by the server (verified) and boots; *restart* has the server fetch it again; a state saved on it, loaded after another image ran, re-opens it through the server; the storage view lists it as the server's |
| firmware list steers to the factory image | a synthetic Coinkite list of a Mk4 release (plain build listed first) and an older plain build: the list puts *9.9.9 (factory)* first and marks the plain builds *needs factory image first*; `?version=9.9.9` opens the factory build (in the tab: verified, boots, and the plain build then boots on the bootloader it left; `?version=9.9.8`, with no factory build, opens as asked with a warning). Over the server, whose Coinkite list is checked against Coinkite's own key, the server's `firmwareList` answer is replaced by the same release in its shape (its order and `needsFactory` are tests/serve.rs's) and the test checks that the page asks the server for the factory file |
| image reports | the panel's report of a Trezor, Passport, Specter DIY and BitBox02 image (no page error on any) |
| firmware from the server's cache | (cached images) a listed Model One 1.12.1 fetched by the server boots and restarts; a OneKey Classic 3.12.0 boots on its pinned stock bootloader 2.0.0 and draws |
| camera | on a Passport: a QR code of text, a PNG, nothing |
| camera: QR distance | on a Passport: the distance choice offers *normal* and *close*; a dense UR shown *close* is logged *held close* and shown as *QR (close)*, then at *normal*; a text too long for any code is refused by the emulator |
| scenarios tab | a scenario on an uploaded image runs to *passed* |
| scenarios tab: resumed | a scenario with a `checkpoint` run twice: the second resumes there (*resumed from checkpoint*, the kept steps marked) and ends on the same screen; in the tab, the storage view lists the prefix state and *clear* makes the next run start over (`wltemu serve` keeps its states in the test's work directory) |
| scenarios tab: engine | over the server: a scenario with a `checkpoint` run on the JIT shows *on JIT*, then on the interpreter *on interpreter*, resumes from the prefix state and ends on the same screen; the device view's choice follows (skipped when the server lacks the `jit` feature). In the tab: no choice, *on interpreter* |
| scenarios tab: `state` header | (tab only) a scenario's `state save` file, kept in the browser, chosen for another scenario's `state` header, which runs from it |
| scenarios tab: `trezor upload fw:VERSION` | in the tab: the file box lists the image; with none kept and no such version published the step fails saying why; a file chosen is kept (still there on a fresh page, forgotten with its ✕) and the step reads it. Over the server: the step fails saying the cache has no such version |
| scenarios tab: `resources` | a OneKey Touch stand-in with a tiny synthetic ZIP as its package: in the tab the run first fails asking for it, then runs with the file chosen; the server reads it beside the scenario |
| scenarios tab: files beside the scenario | an include the bundle lacks, an `image` named by a path and a `btc multisig-address` file named by a variable the include sets: in the tab the page asks for each (the name shown as unknown until the include is kept, then expanded), the run fails before booting without the include, the step fails without its file, and with all three kept it passes; the server reads them beside the scenario |
| scenarios tab: `resources auto` | (tab only) `onekey-touch/first-screen.wlt` names 4.12.0's package and the pinned bootloader; a chosen file that is not the package is refused (SHA-256); another version names its own; an upload has no version to name one by |
| `--slow`: a firmware update | `trezor-t1b1/bootloader-update.wlt` on cached 1.14.2 and 1.14.3 (in the tab, 1.14.3 chosen in the file box) |
| `--slow`: `resources auto` | `onekey-touch/first-screen.wlt` with the cached `touch-res-4.12.0.zip` (chosen in the tab) and the learned font; the image and bootloader are fetched (network) |

CI runs them on both backends (`.github/workflows/ci.yml`): the wasm job
after the page build, the test job against the debug `wltemu` that
`cargo test` built. Only the synthetic tests run there (no firmware cache).
That debug binary is fast enough because debug builds optimise the
dependencies, where all the emulation is (Cargo.toml, `profile.dev.package."*"`
at opt-level 1). Measured on two cores (`taskset -c 2,3`), the
checkpoint scenario (750 ms of virtual time): 5.7 s with the dependencies at
opt-level 0, 0.87 s at 1, 0.79 s at 2, 0.66 s for the release binary; rsemu
alone at 1 gives 2.8 s (the crates it calls matter too). The server path
adds nothing measurable on top of the emulation: `wltemu script` and a
server-mode run of the same scenario take the same time. The browser tests'
scenario runs, server mode, two cores: 2.6 s and 11.6 s before, 0.8 s and
2.3 s after.

Firmware images are fetched by the browser straight from their publishers
(Coldcard archive, data.trezor.io) or dropped in by the user; nothing is
uploaded anywhere. Over `wltemu serve` the server lists and fetches them
instead, into its firmware cache with `wltemu fw`'s checks, and the bytes
stay there: the page keeps only where an image came from, and a restart or
a save state's re-open has the server fetch it again from its cache. A
release that needs its stock boot code (Model T and the Safes, OneKey
Classic, Touch and Pro, KeepKey) boots on what `bootloader auto` names for
it, on either backend.
