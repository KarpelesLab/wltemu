# wltemu web UI

A Vue 3 + Vite app that drives wltemu through one of two backends
(`src/backend.js`):

- **wasm** — wltemu compiled to `wasm32-unknown-unknown`, running in the tab.
  This is what <https://karpeleslab.github.io/wltemu/> serves.
- **server** — a native `wltemu serve` on your machine, over a WebSocket: the
  same page, the emulator at native speed, and no CORS limits on firmware
  downloads. Selected when the server injects `window.WLTEMU_SERVER`, or by
  `?server=ws://host:port/ws`. (The server side is planned: docs/PLAN.md §4.2.)

Both backends answer the same calls, which mirror `src/wasm.rs`.

| Path | |
|---|---|
| `src/backend.js` | the two transports; the whole JS side of the wasm ABI |
| `src/firmware.js` | version listings and downloads per firmware source (docs/firmware.md) |
| `src/App.vue` | layout, the event console |
| `src/components/` | `ModelList`, `DeviceFace`, `FirmwarePanel`, `HardwareSheet` |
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

Firmware images are fetched by the browser straight from their publishers
(Coldcard archive, data.trezor.io) or dropped in by the user; nothing is
uploaded anywhere.
