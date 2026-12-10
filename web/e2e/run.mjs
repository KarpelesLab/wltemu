#!/usr/bin/env node
// Browser tests of the web UI: the page as a person uses it, in a headless
// Chrome, against both backends.
//
//   wasm    the Pages build, served as static files (what GitHub Pages does)
//   server  the same build behind `wltemu serve` (the page talks to the
//           native emulator over its WebSocket)
//
//   npm run test:browser                       # both, building the page first
//   npm run test:browser -- --mode wasm        # one backend
//   npm run test:browser -- --only save        # tests whose name contains "save"
//   npm run test:browser -- --headed --keep    # watch it; keep the browser open on failure
//   npm run test:browser -- --slow             # also a real scenario run (minutes)
//
// Needs: web/public/wltemu.wasm (wasm mode) and a wltemu binary (server mode;
// $WLTEMU_BIN, else target/release/wltemu, else target/debug/wltemu), a
// Chrome or Chromium ($CHROME, else the usual install paths) and Node >= 22
// (its built-in WebSocket speaks the DevTools protocol; no npm package).
// web/README.md, "Browser tests", has the build commands.
//
// The images are synthetic (e2e/fixtures.mjs). Tests that need a real one
// read it from the firmware cache (~/.cache/wltemu/fw, `wltemu fw`) and skip
// when it is not there.

import { spawn, spawnSync } from "node:child_process";
import { createServer } from "node:http";
import { cpSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { dirname, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { deflateSync } from "node:zlib";
import { Browser, findChrome } from "./cdp.mjs";
import * as fx from "./fixtures.mjs";

const WEB = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ROOT = resolve(WEB, "..");

// -- options ------------------------------------------------------------------

const argv = process.argv.slice(2);
const flag = (n) => argv.includes(n);
const opt = (n) => {
  const i = argv.indexOf(n);
  return i >= 0 ? argv[i + 1] : undefined;
};
const MODES = (opt("--mode") ?? "wasm,server").split(",");
const ONLY = opt("--only");
const HEADED = flag("--headed");
const KEEP = flag("--keep");
const BUILD = !flag("--no-build");
const SLOW = flag("--slow");
// How long a synthetic scenario run may take to reach its verdict. CI's
// server mode runs the debug `wltemu` the tests built, on a two-core runner.
// That binary's emulation was ~8x slower than a release one's (15-30 s for a
// run the browser build ends in a second) until debug builds optimised the
// dependencies (Cargo.toml, profile.dev: 0.8 s for that run and 2.3 s for the
// checkpoint test's two, on two local cores); the margin stays.
const RUN_MS = 180_000;

const work = mkdtempSync(join(tmpdir(), "wltemu-e2e-work-"));
const dist = join(work, "dist");
const files = join(work, "files");
const downloads = join(work, "downloads");
mkdirSync(files);
mkdirSync(downloads);

function binary() {
  const c = [process.env.WLTEMU_BIN, join(ROOT, "target/release/wltemu"), join(ROOT, "target/debug/wltemu")];
  return c.find((p) => p && existsSync(p)) ?? null;
}

// -- the page and the two ways to serve it -------------------------------------

// The Coinkite release key the test build pins in place of Coinkite's own
// (vite.config.js, `WLTEMU_E2E_COINKITE_KEY`): the tests sign a synthetic
// signatures.txt with it, so the page's list, signature check included, runs
// on synthetic files. Only a page built here has it (not with --no-build).
const COINKITE = fx.pgpKey();

function buildPage() {
  if (!existsSync(join(WEB, "public/wltemu.wasm"))) {
    console.warn("note: web/public/wltemu.wasm is missing: the wasm mode will fail to load (web/README.md)");
  }
  const key = join(work, "coinkite-key.e2e.js");
  writeFileSync(key, `export const COINKITE_KEY = ${JSON.stringify(COINKITE.armored)};\nexport const COINKITE_FINGERPRINT = ${JSON.stringify(COINKITE.fingerprint)};\n`);
  const r = spawnSync("npx", ["vite", "build", "--outDir", dist, "--emptyOutDir", "--logLevel", "warn"], {
    cwd: WEB,
    stdio: "inherit",
    env: { ...process.env, WLTEMU_EXTRA_SCENARIOS: join(WEB, "e2e/scenarios"), WLTEMU_E2E_COINKITE_KEY: key },
  });
  if (r.status !== 0) throw new Error("vite build failed");
}

const MIME = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".wasm": "application/wasm", ".svg": "image/svg+xml", ".png": "image/png", ".json": "application/json" };

/** A static server for `dir`, as GitHub Pages serves it; resolves its origin. */
function serveStatic(dir) {
  const srv = createServer((req, res) => {
    const p = join(dir, decodeURIComponent(new URL(req.url, "http://x").pathname));
    const f = existsSync(p) && statSync(p).isDirectory() ? join(p, "index.html") : p;
    if (!f.startsWith(dir) || !existsSync(f)) {
      res.writeHead(404).end();
      return;
    }
    res.writeHead(200, { "content-type": MIME[extname(f)] ?? "application/octet-stream" });
    res.end(readFileSync(f));
  });
  return new Promise((r) => srv.listen(0, "127.0.0.1", () => r({ origin: `http://127.0.0.1:${srv.address().port}`, close: () => srv.close() })));
}

/**
 * `wltemu serve` on a free port: the repository's scenarios, and
 * e2e/scenarios as e2e/... (as the page bundles them). `cache`: its
 * firmware cache (else $WLTEMU_FW_CACHE, else the user's); `offline`: the
 * network a dead proxy, so the server lists and fetches only what the cache
 * holds.
 */
function serveNative(bin, { cache, offline = false } = {}) {
  const scen = join(work, "scenarios");
  cpSync(join(ROOT, "scenarios"), scen, { recursive: true });
  cpSync(join(WEB, "e2e/scenarios"), join(scen, "e2e"), { recursive: true });
  // Prefix states in the work directory, not the user's cache.
  const args = ["serve", "--listen", "127.0.0.1:0", "--web-dir", dist, "--scenarios", scen, "--runs-dir", join(work, "runs"), "--prefix-state", join(work, "prefix")];
  const fw = cache ?? process.env.WLTEMU_FW_CACHE;
  if (fw) args.push("--cache", fw);
  const env = { ...process.env };
  if (offline) {
    for (const k of ["HTTPS_PROXY", "all_proxy", "ALL_PROXY", "no_proxy", "NO_PROXY"]) delete env[k];
    env.https_proxy = "http://127.0.0.1:1";
  }
  const p = spawn(bin, args, {
    stdio: ["ignore", "ignore", "pipe"],
    env,
  });
  return new Promise((resolve, reject) => {
    let err = "";
    p.stderr.on("data", (d) => {
      err += d;
      const m = /serving (http:\/\/\S+)\//.exec(err);
      if (m) resolve({ origin: m[1], close: () => p.kill() });
    });
    p.on("exit", (c) => reject(new Error(`wltemu serve exited (${c}): ${err}`)));
  });
}

// -- fixtures on disk (a file input takes paths) ------------------------------

function file(name, bytes) {
  const p = join(files, name);
  writeFileSync(p, bytes);
  return p;
}

/** A PNG of a grey checkerboard, w x h (for the camera's file picker). */
function png(w, h) {
  const crcTable = Array.from({ length: 256 }, (_, n) => {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    return c >>> 0;
  });
  const crc = (b) => {
    let c = 0xffffffff;
    for (const x of b) c = crcTable[(c ^ x) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
  };
  const chunk = (type, data) => {
    const out = Buffer.alloc(12 + data.length);
    out.writeUInt32BE(data.length, 0);
    out.write(type, 4, "latin1");
    data.copy(out, 8);
    out.writeUInt32BE(crc(out.subarray(4, 8 + data.length)), 8 + data.length);
    return out;
  };
  const raw = Buffer.alloc((w + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) raw[y * (w + 1) + 1 + x] = ((x >> 3) + (y >> 3)) & 1 ? 255 : 0;
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(w, 0);
  ihdr.writeUInt32BE(h, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 0; // greyscale
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", ihdr), chunk("IDAT", deflateSync(raw)), chunk("IEND", Buffer.alloc(0))]);
}

/** A cached published image, or null (the test then skips). */
function cached(sub, name) {
  const p = join(process.env.WLTEMU_FW_CACHE ?? join(homedir(), ".cache/wltemu/fw"), "files", sub, name);
  return existsSync(p) ? p : null;
}

// -- page helpers ----------------------------------------------------------------

// Installed in every page: find by text, fill a v-model input, read the log.
const HELPERS = `
window.__t = {
  all: (sel) => [...document.querySelectorAll(sel)],
  byText(sel, text) {
    return this.all(sel).find((e) => e.textContent.trim() === text) ?? this.all(sel).find((e) => e.textContent.includes(text)) ?? null;
  },
  click(sel, text) {
    const e = text === undefined ? document.querySelector(sel) : this.byText(sel, text);
    if (!e) throw new Error("nothing to click: " + sel + (text ? " " + JSON.stringify(text) : ""));
    if (e.disabled) throw new Error("disabled: " + sel + (text ? " " + JSON.stringify(text) : ""));
    e.click();
    return true;
  },
  fill(el, v) {
    if (typeof el === "string") el = document.querySelector(el);
    if (!el) throw new Error("nothing to fill");
    el.value = v;
    el.dispatchEvent(new Event("input", { bubbles: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
    return true;
  },
  log: () => [...document.querySelectorAll(".console .line")].map((l) => l.textContent),
  logHas: (s) => [...document.querySelectorAll(".console .line")].some((l) => l.textContent.includes(s)),
};
true`;

class T {
  constructor(page, mode, origin) {
    this.p = page;
    this.mode = mode;
    this.origin = origin;
  }
  eval(js) {
    return this.p.eval(js);
  }
  until(js, what, ms) {
    return this.p.until(js, what, ms);
  }
  async open(query) {
    await this.p.goto(`${this.origin}/${query}`);
    await this.eval(HELPERS);
    await this.until(`!!document.querySelector(".pill") && (!!document.querySelector(".side .panel") || !!document.querySelector(".rail .item"))`, "the page to load", 30_000);
    const kind = await this.eval(`document.querySelector(".pill").className`);
    if (!kind.includes(this.mode)) throw new Error(`expected the ${this.mode} backend, got ${kind}`);
  }
  click(sel, text) {
    return this.eval(`__t.click(${JSON.stringify(sel)}, ${JSON.stringify(text)})`);
  }
  fill(sel, v) {
    return this.eval(`__t.fill(${JSON.stringify(sel)}, ${JSON.stringify(v)})`);
  }
  logged(s, ms = 20_000) {
    return this.until(`__t.logHas(${JSON.stringify(s)})`, `the log to say ${JSON.stringify(s)}`, ms);
  }
  async logCount(s) {
    return this.eval(`__t.log().filter((l) => l.includes(${JSON.stringify(s)})).length`);
  }
  async noErrors() {
    const errs = await this.eval(`[...document.querySelectorAll(".console .line.error")].map((l) => l.textContent)`);
    if (errs.length) throw new Error(`errors in the log: ${errs.join(" | ")}`);
  }
  /** Upload into the device view's firmware panel. */
  async firmware(path) {
    await this.p.setFiles(".side section.panel:first-child input[type=file]", [path]);
  }
}

class Skip extends Error {}
const skip = (why) => {
  throw new Skip(why);
};
const assert = (c, msg) => {
  if (!c) throw new Error(msg);
};

// -- the tests ------------------------------------------------------------------
//
// Each runs in a fresh tab of the mode's browser; a mode's tabs share one
// profile (one IndexedDB), in this order.

const TESTS = [
  [
    "firmware upload, stop, resume, restart",
    async (t) => {
      const img = file("synthetic-t1b1.bin", fx.trzf());
      await t.open("?model=trezor-t1b1");
      await t.firmware(img);
      await t.logged("Trezor Model One: running synthetic-t1b1.bin");
      await t.until(`!!document.querySelector(".stage-head .stop")`, "the stop button");
      await t.click(".stage-head .stop");
      await t.logged("halted:");
      const halted = await t.eval(`__t.log().find((l) => l.includes("halted:"))`);
      assert(halted.includes("pc=0x08010500"), `the synthetic image spins at 0x08010500: ${halted}`);
      await t.until(`!document.querySelector(".stage-head .stop")`, "the machine to stop");
      await t.click(".stage-head button", "run");
      await t.until(`!!document.querySelector(".stage-head .stop")`, "the machine to run again");
      await t.click(".stage-head button", "restart");
      await t.until(`__t.log().filter((l) => l.includes("running synthetic-t1b1.bin")).length === 2`, "a second boot");
      await t.until(`!!document.querySelector(".stage-head .stop")`, "the restarted machine to run");
      // The same file again re-boots it (the input forgets its last choice).
      await t.firmware(img);
      await t.until(`__t.log().filter((l) => l.includes("running synthetic-t1b1.bin")).length === 3`, "the same file to boot again");
      await t.noErrors();
    },
  ],
  [
    "engine: chosen per wallet over the server, the interpreter in the tab",
    async (t) => {
      const img = file("synthetic-t1b1.bin", fx.trzf());
      await t.open("?model=trezor-t1b1");
      if (t.mode === "wasm") {
        // No choice in the tab, and it says so.
        assert(!(await t.eval(`!!document.querySelector(".engine-pick")`)), "no engine choice in the tab");
        const now = await t.eval(`document.querySelector(".stage-head .engine-now")?.dataset.engine`);
        assert(now === "interp", `the tab says it interprets (${now})`);
        return;
      }
      await t.until(`!!document.querySelector(".engine-pick")`, "the engine choice");
      const jit = await t.eval(`!document.querySelector(".engine-pick option[value=jit]").disabled`);
      if (!jit) skip("this wltemu serve was built without the `jit` feature (cargo build --release --features jit)");
      const now = () => t.eval(`document.querySelector(".stage-head .engine-now")?.dataset.engine ?? null`);
      // Booted on the JIT.
      await t.fill(".engine-pick", "jit");
      await t.firmware(img);
      await t.logged("running synthetic-t1b1.bin");
      await t.until(`document.querySelector(".stage-head .engine-now")?.dataset.engine === "jit"`, "the wallet on the JIT");
      const fellBack = await t.eval(`document.querySelector(".stage-head .engine-now").classList.contains("fallback")`);
      assert(!fellBack, "no fallback on a host the JIT runs on");
      // Onto the interpreter while it runs, and back: it goes on from where it was.
      await t.fill(".engine-pick", "interp");
      await t.logged("now on the interpreter");
      assert((await now()) === "interp", `on the interpreter (${await now()})`);
      await t.until(`!!document.querySelector(".stage-head .stop")`, "the wallet to keep running");
      await t.fill(".engine-pick", "jit");
      await t.logged("now on the JIT");
      assert((await now()) === "jit", `back on the JIT (${await now()})`);
      // A stop still halts where the synthetic image spins.
      await t.click(".stage-head .stop");
      await t.logged("halted:");
      const halted = await t.eval(`__t.log().find((l) => l.includes("halted:"))`);
      assert(halted.includes("pc=0x08010500"), `the synthetic image spins at 0x08010500: ${halted}`);
      await t.noErrors();
    },
  ],
  [
    "save state: save, list, load, refusals",
    async (t) => {
      const a = file("synthetic-t1b1.bin", fx.trzf());
      const b = file("synthetic-t1b1-other.bin", fx.trzf(1));
      await t.open("?model=trezor-t1b1");
      await t.until(`document.querySelector(".states button.act")?.disabled === true`, "save to wait for a wallet");
      await t.firmware(a);
      await t.logged("running synthetic-t1b1.bin");
      await t.fill(".states input.name", `e2e ${t.mode}`);
      await t.click(".states button.act", "save");
      await t.logged(`saved state "e2e ${t.mode}"`);
      await t.until(`__t.byText(".states .list .n", "e2e ${t.mode}")`, "the state in the list");
      const dl = join(downloads, `e2e_${t.mode}.wltstate`);
      for (let i = 0; i < 50 && !existsSync(dl); i++) await new Promise((r) => setTimeout(r, 100));
      assert(existsSync(dl), `the .wltstate download (${dl})`);

      // Another image runs; loading the state re-opens the one it was taken on.
      await t.firmware(b);
      await t.logged("running synthetic-t1b1-other.bin");
      await t.eval(`__t.byText(".states .list li", "e2e ${t.mode}").querySelector("button.act").click()`);
      await t.logged("re-opening synthetic-t1b1.bin");
      await t.logged(`continued from "e2e ${t.mode}"`);
      await t.until(`!!document.querySelector(".stage-head .stop")`, "the loaded state to run");
      await t.noErrors();

      // Refused: not a state; a state of another model.
      const junk = file("junk.wltstate", Buffer.from("hello"));
      await t.p.setFiles(".states input[type=file]", [junk]);
      await t.until(`__t.log().some((l) => l.startsWith && l.includes("load state junk.wltstate:"))`, "junk to be refused");
      await t.open("?model=coldcard-mk3");
      await t.p.setFiles(".states input[type=file]", [dl]);
      await t.logged("it is a state of a trezor-t1b1; select that model first");
      // The list is per model.
      const n = await t.eval(`document.querySelectorAll(".states .list li").length`);
      assert(n === 0, `coldcard-mk3 lists no trezor states (${n})`);
    },
  ],
  [
    "storage: sizes, delete, unreferenced images dropped",
    async (t) => {
      const a = file("synthetic-t1b1.bin", fx.trzf());
      await t.open("?model=trezor-t1b1");
      await t.firmware(a);
      await t.logged("running synthetic-t1b1.bin");
      for (const n of ["keep-1", "keep-2"]) {
        await t.fill(".states input.name", n);
        await t.click(".states button.act", "save");
        await t.logged(`saved state "${n}"`);
      }
      await t.click(".states button", "storage");
      await t.until(`!!document.querySelector(".storage")`, "the storage view");
      const imgs = () => t.eval(`__t.all(".storage .images li").map((l) => l.textContent)`);
      await t.until(`__t.all(".storage .images li").some((l) => l.textContent.includes("synthetic-t1b1.bin"))`, "the image listed");
      // Every state of that image goes; the image goes with the last one.
      const states = await t.eval(`__t.all(".storage .states li").length`);
      assert(states >= 2, `states listed (${states})`);
      for (let i = 0; i < states; i++) {
        await t.eval(`document.querySelector(".storage .states li button.del").click()`);
        await t.until(`__t.all(".storage .states li").length === ${states - i - 1}`, "a state deleted");
      }
      await t.until(`!__t.all(".storage .images li").some((l) => l.textContent.includes("synthetic-t1b1.bin"))`, "the unreferenced image dropped");
      assert(!(await imgs()).length, "no image left");
      await t.until(`__t.all(".states .list li").length === 0`, "the panel's list to follow");
    },
  ],
  [
    "bootloader in flash and boot directly",
    async (t) => {
      const rel = file("mk3-release.dfu", fx.mk3Release());
      const app = file("mk3-app.dfu", fx.mk3App());
      await t.open("?model=coldcard-mk3");
      await t.firmware(rel);
      await t.logged("Coldcard Mk3: running mk3-release.dfu");
      await t.firmware(app);
      await t.logged("running mk3-app.dfu on the bootloader already in flash");
      // Stop only once an animation frame has run it: a stop before the
      // first slice halts a machine that has not left reset (cycles=0).
      await t.until(`parseFloat(document.querySelector(".stage-head .speed")?.textContent.slice(1)) > 0`, "the app to run");
      await t.click(".stage-head .stop");
      await t.logged("halted:");
      const h = await t.eval(`__t.log().find((l) => l.includes("halted:"))`);
      assert(h.includes("pc=0x08000100"), `the app ran on the kept bootloader: ${h}`);
      await t.eval(`__t.byText(".side label", "boot directly").querySelector("input").click()`);
      await t.firmware(app);
      await t.logged("running mk3-app.dfu (direct boot)");
      await t.noErrors();
    },
  ],
  [
    "trezor host: generic form, repeated and nested fields, edit & resend",
    async (t) => {
      await t.open("?model=trezor-t1b1");
      await t.firmware(file("synthetic-t1b1.bin", fx.trzf()));
      await t.logged("running synthetic-t1b1.bin");
      await t.until(`!!document.querySelector(".trezor .picker input")`, "the schema");
      await t.fill(".trezor .picker input", "GetAddress");
      // GetAddress .multisig (a message) .pubkeys (repeated messages) each
      // with .address_n (a path) and .node (a message: bytes, integers);
      // .signatures (repeated bytes); .m (an integer).
      const field = (form, name) => `[...${form}.querySelectorAll(":scope > .field")].find((f) => f.querySelector(":scope > .name").firstChild.textContent.trim() === ${JSON.stringify(name)})`;
      const ctl = (form, name, sel = "input") => `${field(form, name)}.querySelector(${JSON.stringify(sel)})`;
      const root = `document.querySelector(".trezor .compose > .form")`;
      await t.until(`!!${root} && !!${field(root, "multisig")}`, "the GetAddress form");
      await t.eval(`__t.fill(${ctl(root, "address_n")}, "m/48'/0'/0'/2'/0/0")`);
      await t.eval(`__t.fill(${ctl(root, "coin_name")}, "Bitcoin")`);
      await t.eval(`${ctl(root, "multisig", "button.add")}.click()`);
      const ms = `${field(root, "multisig")}.querySelector(".form")`;
      await t.until(`!!${ms}`, "the multisig sub-form");
      await t.eval(`__t.fill(${ctl(ms, "m")}, "2")`);
      for (let i = 0; i < 2; i++) {
        await t.eval(`${field(ms, "pubkeys")}.querySelector(":scope > .list > button.add").click()`);
        await t.eval(`${field(ms, "signatures")}.querySelector(":scope > .list > button.add").click()`);
      }
      const pk = (i) => `${field(ms, "pubkeys")}.querySelectorAll(":scope > .list > .item > .form")[${i}]`;
      await t.until(`!!${pk(1)}`, "two pubkeys");
      for (const i of [0, 1]) {
        await t.eval(`__t.fill(${ctl(pk(i), "address_n")}, "m/0/${i}")`);
        await t.eval(`${ctl(pk(i), "node", "button.add")}.click()`);
        const node = `${field(pk(i), "node")}.querySelector(".form")`;
        await t.until(`!!${node}`, "the node sub-form");
        for (const f of ["depth", "fingerprint", "child_num"]) await t.eval(`__t.fill(${ctl(node, f)}, "${i}")`);
        for (const [f, n] of [["chain_code", 32], ["public_key", 33]]) {
          await t.eval(`${ctl(node, f, "button.mini")}.click()`);
          await t.eval(`__t.fill(${ctl(node, f, "textarea")}, "${String(i + 1).repeat(2 * n)}")`);
        }
        await t.eval(`__t.fill(${field(ms, "signatures")}.querySelectorAll(":scope > .list > .item input")[${i}], "sig${i}")`);
      }
      await t.click(".trezor .picker button.go", "send");
      const outs = `__t.all(".trezor .history .msg.out")`;
      await t.until(`${outs}.length === 1`, "the message in the history");
      await t.eval(`${outs}[0].querySelector("button.row").click()`);
      const body = await t.until(`${outs}[0].querySelector(".body")?.textContent`, "its fields");
      for (const s of ["pubkeys", "signatures", "m/48'/0'/0'/2'/0/0", "m/0/1", "1111", "2222", "sig1", "m2wire"]) assert(body.includes(s), `the sent GetAddress shows ${s}: ${body}`);
      // Edit & resend: the form comes back with the same fields.
      await t.eval(`__t.byText(".trezor .history .msg.out .body button", "edit & resend").click()`);
      await t.until(`${pk(1)} && ${ctl(pk(1), "address_n")}.value === "m/0/1"`, "the form refilled");
      await t.eval(`__t.fill(${ctl(ms, "m")}, "7")`);
      await t.click(".trezor .picker button.go", "send");
      await t.until(`${outs}.length === 2`, "the resent message");
      await t.eval(`${outs}[1].querySelector("button.row").click()`);
      const b2 = await t.until(`${outs}[1].querySelector(".body")?.textContent`, "its fields");
      for (const s of ["1111", "2222", "sig0", "sig1", "m/0/1", "m7wire"]) assert(b2.includes(s), `the resent GetAddress keeps ${s}: ${b2}`);
      const err = await t.eval(`document.querySelector(".trezor .err")?.textContent ?? ""`);
      assert(!err, `the panel shows no error: ${err}`);
    },
  ],
  [
    "trezor host on a published Model One (cached image)",
    async (t) => {
      const fw = cached("trezor", "trezor-t1b1-1.12.1.bin");
      if (!fw) skip("no cached trezor-t1b1-1.12.1.bin (`wltemu fw get trezor-t1b1 1.12.1`)");
      await t.open("?model=trezor-t1b1");
      await t.firmware(fw);
      await t.logged("running trezor-t1b1-1.12.1.bin");
      await t.until(`!!document.querySelector(".trezor .quick button")`, "the panel");
      await t.click(".trezor .quick button", "GetFeatures");
      await t.until(`__t.all(".trezor .history .msg.in .name").some((n) => n.textContent === "Features")`, "Features from the device", 180_000);
    },
  ],
  [
    "Safe 5 2.8.7: the bootloader Trezor does not publish, made in the page (cached images)",
    async (t) => {
      // 2.8.7 names bootloader 2.1.9, which Trezor does not publish: the
      // page runs 2.8.7 over the published 2.1.16 until it has installed
      // its 2.1.9, reads that back (wltemu_derive_bootloader, in a worker),
      // keeps it, and boots 2.8.7 on it, as `bootloader auto` does in the
      // CLI (src/firmware/sources.rs TREZOR_DERIVED_BOOTLOADERS).
      if (t.mode !== "wasm") skip("over the server, firmwareFetch makes it as `wltemu fw` does");
      const fw = cached("trezor", "trezor-t3t1-2.8.7.bin");
      const bl = cached("trezor", "bootloader-t3t1-2.1.16.bin");
      const manifest = join(process.env.WLTEMU_FW_CACHE ?? join(homedir(), ".cache/wltemu/fw"), "lists", "trezor-t3t1.json");
      if (!fw || !bl || !existsSync(manifest)) skip("no cached Safe 5 2.8.7, bootloader 2.1.16 and manifest (`wltemu fw fetch trezor-t3t1 2.8.7 --bootloader`)");
      // Trezor's data tree, answered from the firmware cache.
      await t.p.route(["https://raw.githubusercontent.com/trezor/data/*", "https://media.githubusercontent.com/media/trezor/data/*", "https://data.trezor.io/*"], (url) => {
        if (url.endsWith("/firmware/t3t1/releases.json")) return { body: readFileSync(manifest), type: "application/json" };
        const f = url.endsWith("/trezor-t3t1-2.8.7.bin") ? fw : url.endsWith("/bootloader-t3t1-2.1.16.bin") ? bl : null;
        return f ? { body: readFileSync(f) } : { status: 404, body: Buffer.alloc(0) };
      });
      await t.open("?model=trezor-t3t1&version=2.8.7");
      await t.logged("bootloader-t3t1-2.1.9.bin: not published; running 2.8.7 on bootloader 2.1.16", 60_000);
      await t.logged("bootloader-t3t1-2.1.9.bin: 115712 bytes, installed by 2.8.7 over 2.1.16 (made in this page)", 600_000);
      // The same bytes as the CLI makes, where it made them.
      const sum = cached("trezor", "derived/bootloader-t3t1-2.1.9.bin.sha256");
      if (sum) {
        const got = await t.eval(`caches.open("wltemu-firmware").then((s) => s.match("https://wltemu.invalid/trezor/derived/bootloader-t3t1-2.1.9.bin")).then((r) => r?.headers.get("x-wltemu-sha256"))`);
        assert(got === readFileSync(sum, "utf8").trim(), `the page's 2.1.9 is the CLI's: ${got}`);
      }
      await t.logged("running Trezor 2.8.7");
      await t.until(`parseFloat(document.querySelector(".stage-head .speed")?.textContent.slice(1)) > 0`, "2.8.7 to run on it");
      // Again: from this browser's cache, not made a second time.
      await t.open("?model=trezor-t3t1&version=2.8.7");
      await t.logged("bootloader-t3t1-2.1.9.bin: not published; made in this browser earlier", 60_000);
      assert((await t.logCount("running 2.8.7 on bootloader 2.1.16")) === 0, "not made again");
      await t.logged("running Trezor 2.8.7");
      await t.noErrors();
    },
  ],
  [
    "Safe 5 2.7.2: the bootloader 2.1.6 it carries, inflated in the page (cached image)",
    async (t) => {
      // 2.7.2 names 2.1.6, not published; it carries it DEFLATE-compressed,
      // and the page inflates it (t3::carried_bootloader), as the CLI does.
      if (t.mode !== "wasm") skip("over the server, firmwareFetch makes it as `wltemu fw` does");
      const fw = cached("trezor", "trezor-t3t1-2.7.2.bin");
      const manifest = join(process.env.WLTEMU_FW_CACHE ?? join(homedir(), ".cache/wltemu/fw"), "lists", "trezor-t3t1.json");
      if (!fw || !existsSync(manifest)) skip("no cached Safe 5 2.7.2 and manifest (`wltemu fw fetch trezor-t3t1 2.7.2`)");
      await t.p.route(["https://raw.githubusercontent.com/trezor/data/*", "https://media.githubusercontent.com/media/trezor/data/*", "https://data.trezor.io/*"], (url) => {
        if (url.endsWith("/firmware/t3t1/releases.json")) return { body: readFileSync(manifest), type: "application/json" };
        if (url.endsWith("/trezor-t3t1-2.7.2.bin")) return { body: readFileSync(fw) };
        return { status: 404, body: Buffer.alloc(0) };
      });
      await t.open("?model=trezor-t3t1&version=2.7.2");
      await t.logged("bootloader-t3t1-2.1.6.bin: not published; inflating the one 2.7.2 carries", 60_000);
      await t.logged("bootloader-t3t1-2.1.6.bin: 109568 bytes, carried by 2.7.2 (made in this page)", 120_000);
      await t.logged("running Trezor 2.7.2");
      await t.until(`parseFloat(document.querySelector(".stage-head .speed")?.textContent.slice(1)) > 0`, "2.7.2 to run on it");
      await t.noErrors();
    },
  ],
  [
    "firmware from the server's cache (a listed version)",
    async (t) => {
      if (t.mode !== "server") skip("the page fetches published images itself in the browser build (network)");
      if (!cached("trezor", "trezor-t1b1-1.12.1.bin")) skip("no cached trezor-t1b1-1.12.1.bin");
      await t.open("?model=trezor-t1b1");
      const listed = `__t.all(".side .versions button").find((b) => b.querySelector(".mono")?.textContent === "1.12.1")`;
      await t.until(`!!${listed}`, "1.12.1 in the list", 60_000);
      await t.eval(`${listed}.click()`);
      await t.logged("(fetched by the server)", 60_000);
      await t.logged("Trezor Model One: running Trezor 1.12.1");
      await t.until(`!!document.querySelector(".stage-head .stop")`, "it to run");
      // The bytes stay on the server; a restart has it fetch them again (from its cache).
      await t.click(".stage-head button", "restart");
      await t.until(`__t.log().filter((l) => l.includes("running Trezor 1.12.1")).length === 2`, "a second boot");
      await t.noErrors();
    },
  ],
  [
    "firmware panel over the server: list, fetch, boot, restart, a state's image re-opened (offline)",
    async (t) => {
      if (t.mode !== "server") skip("the page fetches published images itself in the browser build (network)");
      // A cache holding a CatCard list and its image, and no network: what
      // the server lists and fetches comes from there (tests/serve.rs,
      // the_binary_serves_its_firmware_cache).
      const cache = join(work, "fwcache-offline");
      const img = fx.mk3Release();
      const sha = createHash("sha256").update(img).digest("hex");
      const name = "catcard-mk3-9.9.9.dfu";
      mkdirSync(join(cache, "lists"), { recursive: true });
      mkdirSync(join(cache, "files/catcard"), { recursive: true });
      writeFileSync(
        join(cache, "lists/github-TibaneLabs-catcard.json"),
        JSON.stringify([{ tag_name: "v9.9.9", draft: false, prerelease: false, published_at: "2026-12-06T00:00:00Z", assets: [{ name, digest: `sha256:${sha}` }] }]),
      );
      writeFileSync(join(cache, "files/catcard", name), img);
      const srv = await serveNative(binary(), { cache, offline: true });
      try {
        const u = new T(t.p, "server", srv.origin);
        await u.open("?model=coldcard-mk3");
        const listed = `__t.all(".side .versions button").find((b) => b.querySelector(".mono")?.textContent === "9.9.9")`;
        await u.until(`!!${listed}`, "9.9.9 in CatCard's list", 30_000);
        // Coinkite's list needs the network: its error, in its place.
        await u.until(`__t.all(".side .err").length === 1`, "Coinkite's list to fail offline", 30_000);
        await u.eval(`${listed}.click()`);
        await u.logged("CatCard 9.9.9: SHA-256 verified (fetched by the server)");
        await u.logged("Coldcard Mk3: running CatCard 9.9.9");
        await u.until(`document.querySelector(".side .report")?.textContent.includes("DfuSe")`, "the image's report");
        await u.until(`!!document.querySelector(".stage-head .stop")`, "it to run");
        // Restart: the server fetches it again.
        await u.click(".stage-head button", "restart");
        await u.until(`__t.log().filter((l) => l.includes("running CatCard 9.9.9")).length === 2`, "a second boot");
        // A state of it, loaded after another image ran: the server fetches
        // the image it was taken on again.
        await u.fill(".states input.name", "e2e remote");
        await u.click(".states button.act", "save");
        await u.logged('saved state "e2e remote"');
        await u.firmware(file("mk3-app.dfu", fx.mk3App()));
        await u.logged("running mk3-app.dfu");
        await u.eval(`__t.byText(".states .list li", "e2e remote").querySelector("button.act").click()`);
        await u.logged("re-opening CatCard 9.9.9");
        await u.logged('continued from "e2e remote"');
        await u.until(`!!document.querySelector(".stage-head .stop")`, "the loaded state to run");
        await u.click(".states button", "storage");
        await u.until(`__t.all(".storage .images li").some((l) => l.textContent.includes("CatCard 9.9.9") && l.textContent.includes("fetched by the server"))`, "the image listed as the server's");
        await u.noErrors();
        const thrown = t.p.console.filter((l) => /^\[(error|exception)\]/.test(l));
        assert(!thrown.length, `the page threw: ${thrown.join(" | ")}`);
      } finally {
        srv.close();
      }
    },
  ],
  [
    "the firmware list steers to the factory image, and ?version= lands on it (synthetic Coinkite list)",
    async (t) => {
      // One Mk4/Mk5 release as Coinkite lists it, the plain build first:
      // its factory build carries the bootloader the plain one needs.
      const factory = "2026-09-30T2026-v9.9.9-mk-coldcard-factory.dfu";
      const plain = "2026-09-30T2025-v9.9.9-mk-coldcard.dfu";
      const older = "2026-08-01T1200-v9.9.8-mk-coldcard.dfu";
      const files = [[plain, fx.mk4Plain()], [factory, fx.mk4Factory()], [older, fx.mk4Plain()]];
      let u = t;
      let srv;
      if (t.mode === "wasm") {
        // The page fetches Coinkite's signed list and the images itself:
        // answered here, the list signed with the key this build pins.
        if (!BUILD) skip("only a page built by this run pins the test key (not --no-build)");
        const archive = "TibaneLabs/coldcard-firmware-archive";
        await t.p.route([`https://raw.githubusercontent.com/${archive}/*`, `https://media.githubusercontent.com/media/${archive}/*`, "https://api.github.com/repos/TibaneLabs/catcard/*"], (url) => {
          if (url.endsWith("/signatures.txt")) return { body: Buffer.from(COINKITE.clearsign(fx.coinkiteSums(files))), type: "text/plain" };
          if (url.includes("api.github.com")) return { body: Buffer.from("[]"), type: "application/json" };
          const f = files.find(([n]) => url.endsWith(`/${n}`));
          return f ? { body: f[1] } : { status: 404, body: Buffer.alloc(0) };
        });
      } else {
        // The server lists Coinkite's builds itself, against Coinkite's own
        // key (src/bin/wltemu/fw.rs; its order and `needsFactory` are
        // tests/serve.rs's and sources.rs's to check): its answer for the
        // Coinkite source is replaced by the same release as it lists it,
        // and the page's `firmwareFetch` calls recorded. The server runs
        // offline on an empty cache, so the fetch itself fails.
        const sha = (b) => createHash("sha256").update(b).digest("hex");
        const listed = [
          { file: factory, label: "9.9.9 (factory)", date: "2026-09-30", sha256: sha(files[1][1]), note: "", needsFactory: false },
          { file: plain, label: "9.9.9", date: "2026-09-30", sha256: sha(files[0][1]), note: "", needsFactory: true },
          { file: older, label: "9.9.8", date: "2026-08-01", sha256: sha(files[2][1]), note: "", needsFactory: true },
        ];
        await t.p.addInitScript(`(() => {
          const LIST = ${JSON.stringify(listed)};
          const Native = WebSocket;
          window.__e2eFetches = [];
          window.WebSocket = class extends Native {
            #lists = new Set();
            send(d) {
              if (typeof d === "string") {
                const m = JSON.parse(d);
                if (m.call === "firmwareList" && m.args?.model === "coldcard-mk4") this.#lists.add(m.id);
                if (m.call === "firmwareFetch") window.__e2eFetches.push(m.args);
              }
              return super.send(d);
            }
            addEventListener(type, fn, opts) {
              if (type !== "message") return super.addEventListener(type, fn, opts);
              return super.addEventListener(type, (ev) => {
                if (typeof ev.data === "string") {
                  const m = JSON.parse(ev.data);
                  if (this.#lists.has(m.id) && Array.isArray(m.ok)) {
                    m.ok[0] = { versions: LIST, warnings: [] };
                    return fn({ data: JSON.stringify(m) });
                  }
                }
                return fn(ev);
              }, opts);
            }
          };
        })();`);
        const cache = join(work, "fwcache-empty");
        mkdirSync(cache, { recursive: true });
        srv = await serveNative(binary(), { cache, offline: true });
        u = new T(t.p, "server", srv.origin);
      }
      try {
        // The list: the release's factory build first, its plain build
        // marked as needing it.
        await u.open("?model=coldcard-mk4");
        const rows = `__t.all(".side .versions")[0]?.querySelectorAll("li")`;
        await u.until(`${rows}?.length === 3`, "Coinkite's three builds listed", 30_000);
        const shown = await u.eval(`[...${rows}].map((li) => li.querySelector(".mono").textContent + (li.querySelector(".needs") ? " +needs" : ""))`);
        assert(JSON.stringify(shown) === JSON.stringify(["9.9.9 (factory)", "9.9.9 +needs", "9.9.8 +needs"]), `the factory build first, the plain ones marked: ${JSON.stringify(shown)}`);

        // ?version=9.9.9 names the plain build and lands on the factory one.
        await u.open("?model=coldcard-mk4&version=9.9.9");
        await u.logged("version 9.9.9: opening 9.9.9 (factory)", 30_000);
        if (t.mode === "wasm") {
          await u.logged("Coinkite (signed) 9.9.9 (factory): SHA-256 verified");
          await u.logged("Coldcard Mk4: running Coinkite (signed) 9.9.9 (factory)");
          // The plain build then boots on the bootloader that left in flash.
          await u.until(`parseFloat(document.querySelector(".stage-head .speed")?.textContent.slice(1)) > 0`, "the factory image to run");
          await u.eval(`[...${rows}][1].querySelector("button").click()`);
          await u.logged("running Coinkite (signed) 9.9.9 on the bootloader already in flash");
          await u.noErrors();
        } else {
          const asked = await u.until(`window.__e2eFetches.length && window.__e2eFetches`, "the page to ask the server for an image");
          assert(asked.length === 1 && asked[0].file === factory && asked[0].source === 0, `the server asked for the factory build: ${JSON.stringify(asked)}`);
        }
        // A plain build with no factory build of its own opens as asked, with a warning.
        if (t.mode === "wasm") {
          await u.open("?model=coldcard-mk4&version=9.9.8");
          await u.logged("version 9.9.8 carries no bootloader and this release has no factory build");
          await u.logged("Coinkite (signed) 9.9.8: SHA-256 verified");
        }
      } finally {
        srv?.close();
      }
    },
  ],
  [
    "firmware from the server's cache, on its stock bootloader (cached OneKey Classic 3.12.0)",
    async (t) => {
      if (t.mode !== "server") skip("the page fetches published images itself in the browser build (network)");
      if (!cached("onekey", "classic.3.12.0-Stable-0205-05bae9f.signed.bin") || !cached("onekey", "classic-boot.2.0.0-0510-6d616dc.signed.bin")) {
        skip("no cached OneKey Classic 3.12.0 and bootloader 2.0.0 (`wltemu fw fetch onekey-classic 3.12.0 --bootloader`)");
      }
      await t.open("?model=onekey-classic");
      const listed = `__t.all(".side .versions button").find((b) => b.querySelector(".mono")?.textContent === "3.12.0")`;
      await t.until(`!!${listed}`, "3.12.0 in the list", 60_000);
      // The idle face, to tell the firmware's first frame from it.
      const sum = `(() => { const c = document.querySelector(".stage canvas") ?? document.querySelector("canvas"); const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data; let h = 0; for (let i = 0; i < d.length; i++) h = (h * 31 + d[i]) | 0; return h; })()`;
      const idle = await t.eval(sum);
      await t.eval(`${listed}.click()`);
      await t.logged("classic-boot.2.0.0-0510-6d616dc.signed.bin: the stock bootloader (SHA-256 verified)", 60_000);
      await t.logged("OneKey Classic: running OneKey 3.12.0");
      await t.until(`${sum} !== ${idle}`, "the firmware to draw", 120_000);
      await t.noErrors();
    },
  ],
  [
    "image reports: the panel describes every container",
    async (t) => {
      const cases = [
        ["trezor-t1b1", "synthetic-t1b1.bin", fx.trzf(), "TRZF"],
        ["passport-founders", "synthetic-passport.bin", fx.passport(), "Passport · 0.0.1"],
        ["specter-diy", "synthetic-specter.bin", fx.specter(), "Specter DIY initial firmware"],
        ["bitbox02", "synthetic-bitbox02.bin", fx.bitbox02(), "BitBox02 application · unsigned"],
      ];
      for (const [model, name, bytes, says] of cases) {
        await t.open(`?model=${model}`);
        await t.firmware(file(name, bytes));
        await t.until(`document.querySelector(".side .report")?.textContent.includes(${JSON.stringify(says)})`, `${model}'s report to say ${JSON.stringify(says)}`);
      }
      const thrown = t.p.console.filter((l) => /^\[(error|exception)\]/.test(l));
      assert(!thrown.length, `the page threw: ${thrown.join(" | ")}`);
    },
  ],
  [
    "scenarios tab: a published image to PASS (--slow; cached Model One 1.14.3)",
    async (t) => {
      // trezor-t1b1/sign-message.wlt: a matrix recovery read off the screen,
      // then a signed message checked by `btc`. ~100 s native, longer in the tab.
      if (!SLOW) skip("a real scenario takes minutes; run with --slow");
      const fw = cached("trezor", "trezor-t1b1-1.14.3.bin");
      if (!fw) skip("no cached trezor-t1b1-1.14.3.bin (`wltemu fw get trezor-t1b1 1.14.3`)");
      const font = join(process.env.WLTEMU_GLYPHS ?? join(homedir(), ".local/share/wltemu/glyphs"), "trezor-t1b1.glyphs");
      if (!existsSync(font)) skip(`no ${font} (docs/automation.md, "Reading text")`);
      await t.open("?view=scenarios&scenario=trezor-t1b1/sign-message.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "trezor-t1b1/sign-message.wlt"`, "it selected");
      if (t.mode === "wasm") {
        // The page asks for the font once and keeps it; the upload stands in
        // for the download from data.trezor.io.
        await t.p.setFiles(".fontbox input[type=file]", [font]);
        await t.until(`!!document.querySelector(".fontbox .ok")`, "the font stored");
        await t.p.setFiles(".opts input[type=file]", [fw]);
      }
      await t.click(".stage-head .go");
      await t.until(`["passed", "failed", "stopped"].includes(document.querySelector(".verdict")?.textContent.trim())`, "the run to end", 900_000);
      const v = await t.eval(`document.querySelector(".verdict").textContent.trim()`);
      const why = await t.eval(`[...document.querySelectorAll(".bad, .err")].map((e) => e.textContent).join(" | ")`);
      assert(v === "passed", `the run ${v}: ${why}`);
    },
  ],
  [
    "camera: QR text and an image file",
    async (t) => {
      await t.open("?model=passport-founders");
      await t.firmware(file("synthetic-passport.bin", fx.passport()));
      await t.logged("running synthetic-passport.bin");
      await t.until(`!!document.querySelector(".lens")`, "the camera controls");
      await t.fill(".lens input.qrtext", "UR:CRYPTO-PSBT/HELLO");
      await t.click(".lens button", "show as QR");
      await t.logged("camera: a QR code of");
      await t.p.setFiles(".lens input[type=file]", [file("checker.png", png(64, 48))]);
      await t.logged("camera: checker.png (64 × 48)");
      await t.click(".lens button", "nothing");
      await t.logged("camera: nothing in front of the lens");
      await t.noErrors();
    },
  ],
  [
    "camera: a dense QR code held close, and back to normal",
    async (t) => {
      // The web UI's way to a scenario's `camera qr-close`: the distance is a
      // `Wallet::camera_qr` option (wasm's `wltemu_camera_qr_at`, the
      // server's `camera {qr, distance}`).
      await t.open("?model=passport-founders");
      await t.firmware(file("synthetic-passport.bin", fx.passport()));
      await t.logged("running synthetic-passport.bin");
      await t.until(`!!document.querySelector(".lens select.distance")`, "the distance choice");
      const opts = await t.eval(`__t.all(".lens select.distance option").map((o) => o.value).join(",")`);
      assert(opts === "normal,close", `distances offered: ${opts}`);
      assert((await t.eval(`document.querySelector(".lens select.distance").value`)) === "normal", "the default distance is normal");
      const ur = fx.denseUr();
      await t.fill(".lens input.qrtext", ur);
      await t.fill(".lens select.distance", "close");
      await t.click(".lens button", "show as QR");
      await t.logged(`(${ur.length} bytes, held close)`);
      await t.until(`document.querySelector(".lens .now")?.textContent.startsWith("QR (close): UR:CRYPTO-PSBT/")`, "the close code shown");
      await t.fill(".lens select.distance", "normal");
      await t.click(".lens button", "show as QR");
      await t.logged(`(${ur.length} bytes)`);
      await t.until(`document.querySelector(".lens .now")?.textContent.startsWith("QR: UR:CRYPTO-PSBT/")`, "the normal code shown");
      await t.noErrors();
      // Too long for any QR code, at either distance: the emulator says so.
      await t.fill(".lens input.qrtext", fx.denseUr(2200));
      await t.fill(".lens select.distance", "close");
      await t.click(".lens button", "show as QR");
      await t.logged("too long for a QR code");
    },
  ],
  [
    "QR scanner: a code read by the module (Specter DIY)",
    async (t) => {
      await t.open("?model=specter-diy");
      await t.firmware(file("synthetic-specter.bin", fx.specter()));
      await t.logged("running synthetic-specter.bin");
      await t.until(`!!document.querySelector(".lens")`, "the scanner controls");
      await t.fill(".lens input.qrtext", "bitcoin:bc1qtest");
      await t.click(".lens button", "scan");
      await t.logged('scanner: read "bitcoin:bc1qtest"');
      await t.noErrors();
    },
  ],
  [
    "scenarios tab: a run to PASS",
    async (t) => {
      const img = file("synthetic-t1b1.bin", fx.trzf());
      await t.open("?view=scenarios&scenario=e2e/synthetic-t1b1.wlt");
      await t.until(`__t.all(".rail .item").some((i) => i.textContent.includes("synthetic-t1b1.wlt"))`, "the e2e scenario listed");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-t1b1.wlt"`, "it selected");
      await t.p.setFiles(".opts input[type=file]", [img]);
      await t.until(`document.querySelector(".opts .file .mono")?.textContent === "synthetic-t1b1.bin"`, "the upload chosen");
      await t.click(".stage-head .go");
      await t.until(`document.querySelector(".verdict")?.textContent.trim() === "passed"`, "the run to pass", RUN_MS);
    },
  ],
  [
    "scenarios tab: a run resumed from a checkpoint",
    async (t) => {
      const img = file("synthetic-t1b1.bin", fx.trzf());
      const scenario = async () => {
        await t.open("?view=scenarios&scenario=e2e/synthetic-checkpoint.wlt");
        await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-checkpoint.wlt"`, "it selected");
        await t.p.setFiles(".opts input[type=file]", [img]);
        await t.until(`document.querySelector(".opts .file .mono")?.textContent === "synthetic-t1b1.bin"`, "the upload chosen");
      };
      // One run to the end: the verdict, the final screen, whether it resumed.
      const go = async () => {
        await t.click(".stage-head .go");
        await t.until(`document.querySelector(".verdict")?.textContent.trim() === "passed"`, "the run to pass", RUN_MS);
        return t.eval(`({
          hash: document.querySelector(".verdict-line .dim.mono")?.textContent ?? "",
          resumed: document.querySelector(".progress .resumed")?.textContent ?? null,
          kept: __t.all(".steps li.kept").length,
        })`);
      };
      await scenario();
      const first = await go();
      assert(first.hash.startsWith("final screen "), `a final screen: ${first.hash}`);
      assert(first.resumed === null && first.kept === 0, `the first run runs it all: ${JSON.stringify(first)}`);
      await t.logged("checkpoint booted: prefix state kept");
      const again = await go();
      assert(again.resumed?.includes("resumed from checkpoint booted at 0.40 s"), `the second run resumed: ${JSON.stringify(again)}`);
      assert(again.kept === 3, `the steps up to the checkpoint are marked kept: ${again.kept}`);
      assert(again.hash === first.hash, `the same final screen: ${again.hash} vs ${first.hash}`);
      await t.logged("checkpoint booted: resumed from the prefix state at 400 ms");
      if (t.mode !== "wasm") return;
      // The browser's prefix cache in the storage view, and its clear.
      await t.open("?model=trezor-t1b1");
      await t.click(".states button", "storage");
      await t.until(`document.querySelector(".storage .prefixes")?.textContent.includes("1 kept")`, "the prefix state listed");
      await t.click(".storage .prefixes button.clear");
      await t.until(`document.querySelector(".storage .prefixes")?.textContent.includes("none")`, "the prefix cache cleared");
      await scenario();
      const cleared = await go();
      assert(cleared.resumed === null, `after clear, the run starts over: ${JSON.stringify(cleared)}`);
      assert(cleared.hash === first.hash, "the same final screen");
    },
  ],
  [
    "scenarios tab: a run goes on the engine chosen, and says which ran",
    async (t) => {
      const img = file("synthetic-t1b1.bin", fx.trzf());
      await t.open("?view=scenarios&scenario=e2e/synthetic-checkpoint.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-checkpoint.wlt"`, "it selected");
      await t.p.setFiles(".opts input[type=file]", [img]);
      await t.until(`document.querySelector(".opts .file .mono")?.textContent === "synthetic-t1b1.bin"`, "the upload chosen");
      const go = async () => {
        await t.click(".stage-head .go");
        await t.until(`document.querySelector(".verdict")?.textContent.trim() === "passed"`, "the run to pass", RUN_MS);
        return t.eval(`({
          hash: document.querySelector(".verdict-line .dim.mono")?.textContent ?? "",
          resumed: document.querySelector(".progress .resumed")?.textContent ?? null,
          engine: document.querySelector(".progress .engine-ran")?.dataset.engine ?? null,
          fallback: document.querySelector(".progress .engine-ran")?.classList.contains("fallback") ?? null,
        })`);
      };
      if (t.mode === "wasm") {
        // No choice in the tab: the run interprets, and says so.
        assert(!(await t.eval(`!!document.querySelector(".opts .engine-pick")`)), "no engine choice in the tab");
        const r = await go();
        assert(r.engine === "interp" && !r.fallback, `the run interpreted: ${JSON.stringify(r)}`);
        return;
      }
      await t.until(`!!document.querySelector(".opts .engine-pick")`, "the engine choice");
      const jit = await t.eval(`!document.querySelector(".opts .engine-pick option[value=jit]").disabled`);
      if (!jit) skip("this wltemu serve was built without the `jit` feature (cargo build --release --features jit)");
      // On the JIT (a prefix state the earlier run kept on the interpreter
      // resumes here, if this server kept one) ...
      await t.fill(".opts .engine-pick", "jit");
      const onJit = await go();
      assert(onJit.engine === "jit" && !onJit.fallback, `the run went on the JIT: ${JSON.stringify(onJit)}`);
      // ... then on the interpreter: it resumes from the prefix state a run
      // kept (on either engine) and ends on the same screen.
      await t.fill(".opts .engine-pick", "interp");
      const onInterp = await go();
      assert(onInterp.engine === "interp" && !onInterp.fallback, `the run interpreted: ${JSON.stringify(onInterp)}`);
      assert(onInterp.resumed?.includes("resumed from checkpoint booted"), `it resumed: ${JSON.stringify(onInterp)}`);
      assert(onInterp.hash === onJit.hash, `the same final screen: ${onInterp.hash} vs ${onJit.hash}`);
      // The choice is the device view's too.
      await t.click(".views button", "device");
      await t.until(`document.querySelector(".stage-head .engine-pick")?.value === "interp"`, "the device view's engine follows");
      await t.noErrors();
    },
  ],
  [
    "scenarios tab: a `state` header from a state saved in the browser",
    async (t) => {
      if (t.mode !== "wasm") skip("the server reads a `state` header's file from its disk");
      const img = file("synthetic-t1b1.bin", fx.trzf());
      await t.open("?view=scenarios&scenario=e2e/synthetic-save.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-save.wlt"`, "it selected");
      await t.p.setFiles(".opts input[type=file]", [img]);
      await t.until(`document.querySelector(".opts .file .mono")?.textContent === "synthetic-t1b1.bin"`, "the upload chosen");
      await t.click(".stage-head .go");
      await t.until(`document.querySelector(".verdict")?.textContent.trim() === "passed"`, "the saving run to pass", RUN_MS);
      // The run state it wrote is kept with this browser's save states.
      await t.click(".rail .item", "synthetic-from-state.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-from-state.wlt"`, "it selected");
      await t.until(`!!document.querySelector(".statebox.missing")`, "the page to ask for the state");
      const opt = `[...document.querySelectorAll(".statebox select.saved option")].find((o) => o.textContent.includes("mid.wltstate"))`;
      await t.until(`!!${opt}`, "the saved run state offered");
      await t.eval(`__t.fill(".statebox select.saved", ${opt}.value)`);
      await t.until(`document.querySelector(".statebox .ok")?.textContent.includes("mid.wltstate")`, "the state chosen");
      await t.click(".stage-head .go");
      await t.until(`document.querySelector(".verdict")?.textContent.trim() === "passed"`, "the run from the state to pass", RUN_MS);
      await t.logged("state mid.wltstate: continuing at 150 ms");
      await t.noErrors();
    },
  ],
  [
    "scenarios tab: `trezor upload fw:VERSION` from a file kept in the browser",
    async (t) => {
      const img = file("synthetic-t1b1.bin", fx.trzf());
      const up = file("synthetic-upload.bin", fx.trzf(2));
      await t.open("?view=scenarios&scenario=e2e/synthetic-upload.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-upload.wlt"`, "it selected");
      await t.p.setFiles(".opts input[type=file]", [img]);
      await t.until(`document.querySelector(".opts .file .mono")?.textContent === "synthetic-t1b1.bin"`, "the upload chosen");
      const failure = `document.querySelector(".failure")?.textContent ?? ""`;
      const ended = (v, what) => t.until(`document.querySelector(".verdict")?.textContent.trim() === "${v}"`, what, 120_000);
      if (t.mode === "server") {
        // Natively, `fw:` comes from the server's firmware cache, as for
        // `wltemu script`: no such version is published.
        await t.click(".stage-head .go");
        await ended("failed", "the run to fail");
        const why = await t.eval(failure);
        assert(why.includes("upload fw:0.0.1-e2e") && why.includes("the firmware image fw:0.0.1-e2e"), `the step says why: ${why}`);
        return;
      }
      const box = `document.querySelector('.needbox[data-need="fw:0.0.1-e2e"]')`;
      await t.until(`${box}?.textContent.includes("fetched when the run starts")`, "the page to list the image the step reads");
      // Nothing kept, and no such version is published: the step fails, saying why.
      await t.click(".stage-head .go");
      await ended("failed", "the run to fail");
      const why = await t.eval(failure);
      assert(
        why.includes("upload fw:0.0.1-e2e") && why.includes("fw:0.0.1-e2e: not in this browser, and fetching it failed") && why.includes("choose the file in the scenario's file box"),
        `the step says why: ${why}`,
      );
      // Chosen once, kept: the run reads it.
      await t.p.setFiles('.needbox[data-need="fw:0.0.1-e2e"] input[type=file]', [up]);
      await t.until(`${box}?.querySelector(".ok")?.textContent === "synthetic-upload.bin"`, "the file kept");
      await t.click(".stage-head .go");
      await ended("passed", "the run to pass");
      await t.logged("fw:0.0.1-e2e: synthetic-upload.bin, kept in this browser (1284 bytes)");
      await t.logged("trezor upload: fw:0.0.1-e2e, 1284 bytes");
      // Still kept on a fresh page; forgotten with its ✕.
      await t.open("?view=scenarios&scenario=e2e/synthetic-upload.wlt");
      await t.until(`${box}?.querySelector(".ok")?.textContent === "synthetic-upload.bin"`, "the file still kept");
      await t.eval(`${box}.querySelector("button.mini").click()`);
      await t.until(`${box}?.textContent.includes("fetched when the run starts")`, "the file forgotten");
      // The storage view lists what is kept, and forgets it too.
      await t.p.setFiles('.needbox[data-need="fw:0.0.1-e2e"] input[type=file]', [up]);
      await t.until(`${box}?.querySelector(".ok")?.textContent === "synthetic-upload.bin"`, "the file kept again");
      await t.open("?model=trezor-t1b1");
      await t.click(".states button", "storage");
      await t.until(`document.querySelector(".storage .files")?.textContent.includes("trezor-t1b1/fw:0.0.1-e2e")`, "the kept file listed");
      await t.click(".storage .files button.del");
      await t.until(`!document.querySelector(".storage .files li")`, "the kept file deleted");
    },
  ],
  [
    "scenarios tab: a `resources` package (OneKey Touch)",
    async (t) => {
      const img = file("synthetic-touch.bin", fx.oktf());
      const res = file("e2e-res.zip", fx.zip([["res/hello.txt", new TextEncoder().encode("hello from the e2e package\n")], ["res/fonts/a.bin", new Uint8Array([1, 2, 3])]]));
      // The server reads it beside the scenario, as `wltemu script` does.
      if (t.mode === "server") cpSync(res, join(work, "scenarios/e2e/e2e-res.zip"));
      await t.open("?view=scenarios&scenario=e2e/synthetic-resources.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-resources.wlt"`, "it selected");
      await t.p.setFiles(".opts input[type=file]", [img]);
      await t.until(`document.querySelector(".opts .file .mono")?.textContent === "synthetic-touch.bin"`, "the upload chosen");
      const verdict = (v, what) => t.until(`document.querySelector(".verdict")?.textContent.trim() === "${v}"`, what, 120_000);
      if (t.mode === "wasm") {
        const box = `document.querySelector('.needbox[data-need="e2e-res.zip"]')`;
        await t.until(`${box}?.classList.contains("missing")`, "the page to ask for the package");
        await t.click(".stage-head .go");
        await verdict("failed", "the run to fail");
        const why = await t.eval(`document.querySelector(".failure")?.textContent ?? ""`);
        assert(why.includes("resources e2e-res.zip: files are not bundled with the page: choose the file in the scenario's file box"), `the run says why: ${why}`);
        await t.p.setFiles('.needbox[data-need="e2e-res.zip"] input[type=file]', [res]);
        await t.until(`${box}?.querySelector(".ok")?.textContent === "e2e-res.zip"`, "the package kept");
      }
      await t.click(".stage-head .go");
      await verdict("passed", "the run to pass");
      if (t.mode === "wasm") await t.logged("e2e-res.zip: e2e-res.zip, kept in this browser (");
    },
  ],
  [
    "scenarios tab: an include, an image path and a step's file, named by a variable",
    async (t) => {
      const img = file("e2e-image.bin", fx.trzf());
      const inc = file("e2e-private.inc", "# kept out of the bundle\nenv     DIR .\nenv     MS $DIR/e2e-ms.txt\nrun     100ms\n");
      const ms = file("e2e-ms.txt", readFileSync(join(ROOT, "scenarios/coldcard-mk3/multisig.txt")));
      const addr = "bc1qm43n7nnev58aj3nrznz2xscgv98t7gxycq5pmp20a5vzfp5t0q2s7r6twa";
      const verdict = (v, what) => t.until(`document.querySelector(".verdict")?.textContent.trim() === "${v}"`, what, 120_000);
      const failure = `document.querySelector(".failure")?.textContent ?? ""`;
      if (t.mode === "server") {
        // The server reads them beside the scenario, as `wltemu script` does.
        for (const f of [img, inc, ms]) cpSync(f, join(work, "scenarios/e2e", f.slice(f.lastIndexOf("/") + 1)));
      }
      await t.open("?view=scenarios&scenario=e2e/synthetic-files.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "e2e/synthetic-files.wlt"`, "it selected");
      if (t.mode === "wasm") {
        const box = (n) => `document.querySelector('.needbox[data-need="${n}"]')`;
        await t.until(`${box("e2e-private.inc")}?.classList.contains("missing")`, "the page to ask for the include");
        assert(await t.eval(`!!${box("e2e-image.bin")}?.classList.contains("missing")`), "the page asks for the image");
        await t.until(`${box("$MS")}?.textContent.includes("known only when the step runs")`, "a name the include sets: not known yet");
        // Without the include, the run fails before it boots, saying why.
        await t.click(".stage-head .go");
        await verdict("failed", "the run to fail");
        let why = await t.eval(failure);
        assert(why.includes("include e2e-private.inc: not in the page's bundle: choose the file in the scenario's file box"), `the run says why: ${why}`);
        // Kept, the include's `env` names the step's file.
        await t.p.setFiles('.needbox[data-need="e2e-private.inc"] input[type=file]', [inc]);
        await t.until(`${box("e2e-private.inc")}?.querySelector(".ok")?.textContent === "e2e-private.inc"`, "the include kept");
        await t.until(`${box("./e2e-ms.txt")}?.textContent.includes("btc (line ")`, "the variable expanded as the run will");
        assert(!(await t.eval(`!!${box("$MS")}`)), "no unknown name left");
        await t.p.setFiles('.needbox[data-need="e2e-image.bin"] input[type=file]', [img]);
        await t.until(`${box("e2e-image.bin")}?.querySelector(".ok")?.textContent === "e2e-image.bin"`, "the image kept");
        // The step's file not chosen: that step fails, saying why.
        await t.click(".stage-head .go");
        await verdict("failed", "the run to fail at the step");
        why = await t.eval(failure);
        assert(why.includes("multisig-address") && why.includes("./e2e-ms.txt: files are not bundled with the page"), `the step says why: ${why}`);
        await t.p.setFiles('.needbox[data-need="./e2e-ms.txt"] input[type=file]', [ms]);
        await t.until(`${box("./e2e-ms.txt")}?.querySelector(".ok")?.textContent === "e2e-ms.txt"`, "the file kept");
      }
      await t.click(".stage-head .go");
      await verdict("passed", "the run to pass");
      await t.logged(`btc: ${addr} is the 2-of-3`);
      if (t.mode === "wasm") await t.logged("e2e-image.bin: e2e-image.bin, kept in this browser (");
    },
  ],
  [
    "scenarios tab: `resources auto` names the release's package and checks a chosen one",
    async (t) => {
      if (t.mode !== "wasm") skip("the server fetches it into its firmware cache");
      await t.open("?view=scenarios&scenario=onekey-touch/first-screen.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "onekey-touch/first-screen.wlt"`, "it selected");
      const res = `[...document.querySelectorAll(".needbox")].find((b) => b.textContent.startsWith("resources"))`;
      await t.until(`${res}?.textContent.includes("(touch-res-4.12.0.zip)")`, "the package of 4.12.0 named");
      const boot = `[...document.querySelectorAll(".needbox")].find((b) => b.textContent.startsWith("bootloader"))`;
      assert(await t.eval(`!!${boot}?.textContent.includes("bootloader.2.5.2-Stable-0310-0fd4e6b.signed.bin")`), "the Touch's pinned bootloader named");
      // A file that is not the package is refused against its pinned SHA-256.
      await t.eval(`${res}.querySelector("input[type=file]").id = "res-pick"`);
      await t.p.setFiles("#res-pick", [file("not-touch-res.zip", fx.zip([["x", new Uint8Array([1])]]))]);
      await t.until(`__t.all(".bad").some((e) => e.textContent.includes("not-touch-res.zip: not touch-res-4.12.0.zip (SHA-256"))`, "the file refused");
      // Another release's is named for it; an upload has no release.
      await t.fill(".opts input.mono", "fw:4.13.0");
      await t.until(`${res}?.textContent.includes("(touch-res-4.13.0.zip)")`, "4.13.0's package named");
      await t.p.setFiles(".opts input[type=file]", [file("synthetic-touch.bin", fx.oktf())]);
      await t.until(`document.querySelector(".needs-error")?.textContent.includes("\`resources auto\` needs a published image")`, "the page to say why");
    },
  ],
  [
    "scenarios tab: a firmware update through the bootloader (--slow; cached Model One 1.14.2, 1.14.3)",
    async (t) => {
      // trezor-t1b1/bootloader-update.wlt: `trezor upload fw:1.14.3`. In the
      // tab the image to install is chosen in the file box (the upload
      // stands in for the scenario's fw:1.14.2), natively it comes from the
      // server's firmware cache.
      if (!SLOW) skip("a real scenario takes minutes; run with --slow");
      const from = cached("trezor", "trezor-t1b1-1.14.2.bin");
      const to = cached("trezor", "trezor-t1b1-1.14.3.bin");
      if (!from || !to) skip("no cached trezor-t1b1-1.14.2.bin and 1.14.3.bin (`wltemu fw get trezor-t1b1 1.14.2`)");
      await t.open("?view=scenarios&scenario=trezor-t1b1/bootloader-update.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "trezor-t1b1/bootloader-update.wlt"`, "it selected");
      if (t.mode === "wasm") {
        await t.p.setFiles(".opts input[type=file]", [from]);
        await t.p.setFiles('.needbox[data-need="fw:1.14.3"] input[type=file]', [to]);
        await t.until(`document.querySelector('.needbox[data-need="fw:1.14.3"] .ok')?.textContent === "trezor-t1b1-1.14.3.bin"`, "the image kept");
      }
      await t.click(".stage-head .go");
      await t.until(`["passed", "failed", "stopped"].includes(document.querySelector(".verdict")?.textContent.trim())`, "the run to end", 900_000);
      const v = await t.eval(`document.querySelector(".verdict").textContent.trim()`);
      const why = await t.eval(`[...document.querySelectorAll(".bad, .err")].map((e) => e.textContent).join(" | ")`);
      assert(v === "passed", `the run ${v}: ${why}`);
    },
  ],
  [
    "scenarios tab: OneKey Touch to its first screen on `resources auto` (--slow; network, cached package)",
    async (t) => {
      // onekey-touch/first-screen.wlt: the image and the bootloader fetched
      // as the page fetches published files (GitHub, through the proxy);
      // the resource package's host allows no other origin (no CORS), so
      // in the tab it is the cached one, chosen in the file box.
      if (!SLOW) skip("a real scenario takes minutes; run with --slow");
      const res = cached("onekey", "touch-res-4.12.0.zip");
      if (!res) skip("no cached touch-res-4.12.0.zip (`wltemu script scenarios/onekey-touch/first-screen.wlt` fetches it)");
      const font = join(process.env.WLTEMU_GLYPHS ?? join(homedir(), ".local/share/wltemu/glyphs"), "onekey-touch.glyphs");
      if (!existsSync(font)) skip(`no ${font} (docs/automation.md, "Reading text")`);
      await t.open("?view=scenarios&scenario=onekey-touch/first-screen.wlt");
      await t.until(`document.querySelector(".stage-head .dim.mono")?.textContent === "onekey-touch/first-screen.wlt"`, "it selected");
      if (t.mode === "wasm") {
        await t.p.setFiles(".fontbox input[type=file]", [font]);
        await t.until(`!!document.querySelector(".fontbox .ok")`, "the font stored");
        const box = `[...document.querySelectorAll(".needbox")].find((b) => b.textContent.startsWith("resources"))`;
        await t.until(`!!${box}`, "the package box");
        await t.eval(`${box}.querySelector("input[type=file]").id = "res-pick"`);
        await t.p.setFiles("#res-pick", [res]);
        await t.until(`${box}.querySelector(".ok")?.textContent === "touch-res-4.12.0.zip"`, "the package kept", 60_000);
      }
      await t.click(".stage-head .go");
      await t.until(`["passed", "failed", "stopped"].includes(document.querySelector(".verdict")?.textContent.trim())`, "the run to end", 900_000);
      const v = await t.eval(`document.querySelector(".verdict").textContent.trim()`);
      const why = await t.eval(`[...document.querySelectorAll(".bad, .err")].map((e) => e.textContent).join(" | ")`);
      assert(v === "passed", `the run ${v}: ${why}`);
    },
  ],
];

// -- runner ---------------------------------------------------------------------

async function main() {
  const chrome = findChrome();
  if (!chrome) {
    console.error("no Chrome or Chromium found; set $CHROME");
    process.exit(2);
  }
  if (BUILD) buildPage();
  else cpSync(join(WEB, "dist"), dist, { recursive: true });

  let pass = 0;
  let fail = 0;
  let skipped = 0;
  for (const mode of MODES) {
    let srv;
    if (mode === "wasm") srv = await serveStatic(dist);
    else if (mode === "server") {
      const bin = binary();
      if (!bin) {
        console.log(`- server: skipped (no wltemu binary; cargo build --release, or set $WLTEMU_BIN)`);
        continue;
      }
      srv = await serveNative(bin);
    } else throw new Error(`unknown mode ${mode}`);
    const browser = await Browser.launch({ chrome, headless: !HEADED });
    console.log(`${mode} (${srv.origin})`);
    try {
      for (const [name, fn] of TESTS) {
        if (ONLY && !name.includes(ONLY)) continue;
        const page = await browser.page();
        await page.downloadsTo(downloads);
        const t = new T(page, mode, srv.origin);
        const t0 = Date.now();
        try {
          await fn(t);
          pass++;
          console.log(`  ok    ${name} (${((Date.now() - t0) / 1000).toFixed(1)} s)`);
        } catch (e) {
          if (e instanceof Skip) {
            skipped++;
            console.log(`  skip  ${name}: ${e.message}`);
          } else {
            fail++;
            console.log(`  FAIL  ${name}: ${e.message}`);
            const log = await t.eval(`window.__t ? __t.log().slice(0, 12) : []`).catch(() => []);
            for (const l of log) console.log(`          | ${l}`);
            for (const l of page.console.slice(-8)) console.log(`          ! ${l}`);
            const shot = join(work, `${mode}-${name.replace(/\W+/g, "_")}.png`);
            writeFileSync(shot, await page.screenshot().catch(() => Buffer.alloc(0)));
            console.log(`          screenshot: ${shot}`);
            if (KEEP) {
              console.log("  --keep: leaving the browser open; ^C to end");
              await new Promise(() => {});
            }
          }
        }
        await page.close();
      }
    } finally {
      await browser.close();
      srv.close();
    }
  }
  console.log(`\n${pass} passed, ${fail} failed, ${skipped} skipped`);
  if (!fail) rmSync(work, { recursive: true, force: true });
  else console.log(`work files kept in ${work}`);
  process.exit(fail ? 1 : 0);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
