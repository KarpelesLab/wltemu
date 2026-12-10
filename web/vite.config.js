import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { createHash } from "node:crypto";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";

// The module is served from public/ at a fixed name, which a browser (and
// GitHub Pages' 10-minute cache) will happily keep across a deploy. Its
// content hash goes into the URL the page fetches, so a new build is a new
// URL. In `vite dev` without a module yet, the hash is just "dev".
const wasm = "public/wltemu.wasm";
const wasmHash = existsSync(wasm)
  ? createHash("sha256").update(readFileSync(wasm)).digest("hex").slice(0, 12)
  : "dev";

// The repository's scenarios/ tree, bundled into the page so the in-browser
// build can run them (src/scenarios.js, WasmScenarios): `import bundle from
// "virtual:wltemu-scenarios"` is `{ "trezor-t1b1/onboarding.wlt": "<text>",
// ... }`, scenario texts, the `.inc` files they include and the text files
// their steps read (`.psbt`, `.txt`: `ckcc sign-psbt unsigned.psbt`). Only
// text the repository holds: no firmware, no glyph fonts (those are learned
// from vendor renders and stay out of the tree; the page asks the user for
// them), no binaries (the page asks for those too).
const SCENARIOS = resolve(import.meta.dirname, "../scenarios");
const VIRTUAL = "virtual:wltemu-scenarios";

// The browser tests (e2e/) add their synthetic scenarios with
// `WLTEMU_EXTRA_SCENARIOS=<dir>`, listed under `e2e/`; a normal build has none.
const EXTRA = process.env.WLTEMU_EXTRA_SCENARIOS ? resolve(process.env.WLTEMU_EXTRA_SCENARIOS) : null;

function scenarioFiles(dir = SCENARIOS, out = {}, root = SCENARIOS, prefix = "") {
  if (!existsSync(dir)) return out;
  for (const name of readdirSync(dir).sort()) {
    if (name.startsWith(".")) continue;
    const p = join(dir, name);
    if (statSync(p).isDirectory()) scenarioFiles(p, out, root, prefix);
    else if (/\.(wlt|inc|psbt|txt)$/.test(name)) out[prefix + relative(root, p).split(sep).join("/")] = readFileSync(p, "utf8");
  }
  return out;
}

function scenarios() {
  return {
    name: "wltemu-scenarios",
    resolveId: (id) => (id === VIRTUAL ? "\0" + VIRTUAL : null),
    load(id) {
      if (id !== "\0" + VIRTUAL) return null;
      const files = scenarioFiles();
      for (const f of Object.keys(files)) this.addWatchFile(join(SCENARIOS, f));
      if (EXTRA) Object.assign(files, scenarioFiles(EXTRA, {}, EXTRA, "e2e/"));
      return `export default ${JSON.stringify(files)};`;
    },
  };
}

// The browser tests (e2e/) pin a test key of their own in place of Coinkite's
// release key, `WLTEMU_E2E_COINKITE_KEY=<module>` (exporting COINKITE_KEY and
// COINKITE_FINGERPRINT as src/firmware/coinkite-key.ts does), to sign a
// synthetic signatures.txt the page then checks like the real one. A normal
// build (Pages, `wltemu serve`'s dist) never sets it.
const E2E_KEY = process.env.WLTEMU_E2E_COINKITE_KEY ? resolve(process.env.WLTEMU_E2E_COINKITE_KEY) : null;

function e2eKey() {
  return {
    name: "wltemu-e2e-coinkite-key",
    enforce: "pre",
    resolveId: (id) => (E2E_KEY && id.endsWith("/coinkite-key.ts") ? E2E_KEY : null),
  };
}

export default defineConfig({
  // Relative: the site lives under /wltemu/ on GitHub Pages, at / when
  // `wltemu serve` hosts it, and in dist/ under any static server. The page
  // fetches ./wltemu.wasm relative to itself in all three.
  base: "./",
  plugins: [vue(), scenarios(), e2eKey()],
  define: { __WLTEMU_WASM_HASH__: JSON.stringify(wasmHash) },
  // public/ is copied verbatim: that is where the cargo-built wltemu.wasm goes.
  publicDir: "public",
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
  // The scenario runner's worker is an ES module (it imports nothing, but
  // keep it a module so it may).
  worker: { format: "es" },
  server: { port: 8080, strictPort: false },
});
