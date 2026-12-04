import { defineConfig } from "vite";
import vue from "@vitejs/plugin-vue";

export default defineConfig({
  // Relative: the site lives under /wltemu/ on GitHub Pages, at / when
  // `wltemu serve` hosts it, and in dist/ under any static server. The page
  // fetches ./wltemu.wasm relative to itself in all three.
  base: "./",
  plugins: [vue()],
  // public/ is copied verbatim: that is where the cargo-built wltemu.wasm goes.
  publicDir: "public",
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
  server: { port: 8080, strictPort: false },
});
