import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";
import { createHash } from "node:crypto";
import { existsSync, readFileSync } from "node:fs";

// The module is served from public/ at a fixed name, which a browser (and
// GitHub Pages' 10-minute cache) will happily keep across a deploy. Its
// content hash goes into the URL the page fetches, so a new build is a new
// URL. In `vite dev` without a module yet, the hash is just "dev".
const wasm = "public/wltemu.wasm";
const wasmHash = existsSync(wasm)
  ? createHash("sha256").update(readFileSync(wasm)).digest("hex").slice(0, 12)
  : "dev";

export default defineConfig({
  // Relative: the site lives under /wltemu/ on GitHub Pages, at / when
  // `wltemu serve` hosts it, and in dist/ under any static server. The page
  // fetches ./wltemu.wasm relative to itself in all three.
  base: "./",
  plugins: [vue()],
  define: { __WLTEMU_WASM_HASH__: JSON.stringify(wasmHash) },
  // public/ is copied verbatim: that is where the cargo-built wltemu.wasm goes.
  publicDir: "public",
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
  server: { port: 8080, strictPort: false },
});
