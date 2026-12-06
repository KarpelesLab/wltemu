// Scenario runs (`.wlt` files, docs/automation.md), behind a *transport* so
// the panel does not care where they run:
//
//   ServerScenarios  `wltemu serve` runs them natively, with host tools, and
//                    streams the screen and progress over its WebSocket
//   WasmScenarios    the browser-only build: the scenarios bundled into the
//                    page (vite.config.js), run in this tab by the same
//                    runner, in a Web Worker (src/scenario-worker.js);
//                    `host` and `bridge` steps cannot run here
//
// A transport has `kind`, `available`, `reason` (when not available), and
//   list()                    -> [{path, title, model, image, font, bootloader,
//                                  state, steps, hostSteps, error}]
//   source(path)              -> the scenario's text
//   start(path, opts, sink)   -> the run id; opts {image, bytes, seed, speed,
//                                state}; `state` {name, bytes}: the file a
//                                `state` header names (in-tab runs only);
//                                then sink.event(msg) for each run message
//                                and sink.frame(f) for each screen
//   stop()                    -> ask the run to stop (it ends with `done`)
//   fileUrl(file)             -> a URL to show a run file (`file` message)
//   needsFont                 -> whether the page must supply glyph fonts
//                                (and `state` header files)
//
// Both keep a prefix cache for `checkpoint` steps (docs/automation.md,
// "Prefix states"): the server on its disk (`wltemu serve --prefix-state`),
// the browser build in IndexedDB (src/states.js, the `prefixes` store). A
// resumed run says so with a `resumed` message.
//
// The run messages are the server's `{"push":"run",...}` pushes, documented
// in docs/automation.md (`wire` among them: each Trezor message the run's
// session sends or receives); `newRun` / `applyEvent` fold them into what the
// panel shows, whichever transport produced them.

import bundle from "virtual:wltemu-scenarios";
import { bootCode, download, listVersions } from "./firmware/index.js";
import { getFont } from "./fonts.js";
import { getPrefixes, putImage, putPrefix, putState } from "./states.js";

/**
 * The model and image identity a `.wltstate` names (its header,
 * src/wallet/state.rs), or null when the bytes are not one.
 */
export function stateIdentity(bytes) {
  if (bytes.length < 12 || new TextDecoder().decode(bytes.subarray(0, 8)) !== "WLTSTATE") return null;
  const dv = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  let o = 12;
  const str = () => {
    const n = Number(dv.getBigUint64(o, true));
    o += 8;
    if (o + n > bytes.length) throw new Error("truncated save state");
    const t = new TextDecoder().decode(bytes.subarray(o, o + n));
    o += n;
    return t;
  };
  try {
    return { model: str(), image: str() };
  } catch {
    return null;
  }
}

export class ServerScenarios {
  kind = "server";
  available = true;
  #off = [];
  #sink = null;
  #id = null;
  #early = [];

  constructor(backend) {
    this.b = backend;
    this.#off.push(
      backend.on("run", (m) => {
        if (!this.#sink) return;
        // The reply with the id comes first on the wire, but be safe:
        // keep what arrives before it and replay it.
        if (this.#id === null) return void this.#early.push(m);
        if (m.run !== this.#id) return;
        this.#sink.event(m);
        if (m.event === "done") this.#sink = null;
      }),
      backend.on("frame", (f) => this.#sink?.frame(f)),
    );
  }

  list() {
    return this.b.scenarios();
  }

  source(path) {
    return this.b.scenarioSource(path);
  }

  async start(path, opts, sink) {
    this.#sink = sink;
    this.#id = null;
    this.#early = [];
    try {
      const { run } = await this.b.runScenario(path, opts);
      this.#id = run;
    } catch (e) {
      this.#sink = null;
      throw e;
    }
    for (const m of this.#early.splice(0)) if (m.run === this.#id && this.#sink) this.#sink.event(m);
    return this.#id;
  }

  stop() {
    return this.b.stopScenario();
  }

  fileUrl(f) {
    return `${new URL(f.url, this.b.httpBase).href}${f.v ? `?v=${f.v}` : ""}`;
  }

  dispose() {
    for (const off of this.#off) off();
  }
}

/**
 * In-tab runs on the wasm build. Before the worker starts, the page gathers
 * what the CLI would find on disk: the image (`fw:<version>` from the same
 * published sources and checks as the firmware panel, or an upload), the
 * bootloader (`bootloader auto`: the file the library names for the
 * release, from Trezor's data tree), and the glyph font (stored in this
 * browser, src/fonts.js).
 */
export class WasmScenarios {
  kind = "wasm";
  available = true;
  needsFont = true;
  #worker = null;
  #sink = null;
  #id = 0;
  #urls = new Map();
  #list = null;

  /** `models`: a function answering the catalog (it loads after the panel may mount). */
  constructor(backend, models) {
    this.b = backend;
    this.models = models;
  }

  async list() {
    this.#list = this.b.scenarioCall({ call: "list", bundle });
    return this.#list;
  }

  async source(path) {
    const t = bundle[path];
    if (t === undefined) throw new Error(`${path}: not in this page's bundle`);
    return t;
  }

  async #listing(path) {
    const l = (await (this.#list ?? this.list())).find((x) => x.path === path);
    if (!l) throw new Error(`${path}: not in this page's bundle`);
    if (l.error) throw new Error(l.error);
    return l;
  }

  /** The published version `spec` (`fw:<v>[:factory]`) names, from the model's sources. */
  async #published(model, spec) {
    const m = /^fw:(.+?)(:factory)?$/.exec(spec);
    if (!m) {
      throw new Error(`image ${JSON.stringify(spec)}: image files are not bundled with the page; give fw:<version>, or upload the image`);
    }
    const label = m[2] ? `${m[1]} (factory)` : m[1];
    const errors = [];
    for (const src of model.firmware) {
      try {
        const v = (await listVersions(model, src)).find((x) => x.label === label);
        if (v) return v;
      } catch (e) {
        errors.push(e.message);
      }
    }
    throw new Error(`${model.id}: no published image ${m[1]}${errors.length ? ` (${errors.join("; ")})` : ""}`);
  }

  async start(path, opts, sink) {
    if (this.#worker) throw new Error("a scenario is running; stop it first");
    const id = ++this.#id;
    this.#sink = sink;
    for (const u of this.#urls.values()) URL.revokeObjectURL(u);
    this.#urls.clear();
    sink.event({ push: "run", run: id, event: "preparing", path });
    try {
      const l = await this.#listing(path);
      if (l.hostSteps) throw new Error("this scenario has host or bridge steps, which need a local `wltemu serve` (or `wltemu script`)");
      const model = this.models().find((m) => m.id === l.model);
      if (!model) throw new Error(`${l.model}: not in this build's catalog`);
      // The font first: it is the one thing the user may have to supply.
      let font = null;
      if (l.font) {
        font = getFont(l.font);
        if (font == null) throw new Error(`this scenario reads the screen with the glyph font ${l.font}, which is not in this browser yet: choose the file in the font box (learned with \`wltemu glyphs learn\`; not shipped with the page)`);
      }
      let image;
      let label;
      let version = null;
      if (opts.bytes) {
        image = opts.bytes;
        label = "uploaded image";
      } else {
        const spec = opts.image || l.image;
        if (!spec) throw new Error("no image: the scenario names none; give fw:<version> or upload one");
        version = await this.#published(model, spec);
        image = await download(version);
        label = version.label;
      }
      let boot = null;
      const b = l.bootloader;
      if (b === "none" || b === "direct") boot = new Uint8Array(0);
      else if (b === "auto") {
        if (!version) throw new Error("`bootloader auto` needs a published image (fw:<version>), not an upload");
        boot = await bootCode(model, version, this.b);
      } else if (b) throw new Error(`bootloader ${b}: files are not bundled with the page`);
      // `state <file>`: the page holds no files; the user picked it.
      const inputs = {};
      if (l.state) {
        if (!opts.state?.bytes) throw new Error(`this scenario starts from the state ${l.state}: choose the file, or a state saved in this browser, in the state box`);
        inputs[l.state] = opts.state.bytes;
      }
      if (this.#id !== id) return id; // stopped while fetching
      // The prefix cache: this build's states in IndexedDB.
      const prefix = this.b.salt && opts.prefix !== false ? this.b.salt : null;
      const req = { id, path, image: label, seed: opts.seed || null, speed: Number(opts.speed) || 0, prefix };
      const files = {};
      for (const [p, t] of Object.entries(bundle)) if (p.endsWith(".wlt") || p.endsWith(".inc")) files[p] = t;
      const w = new Worker(new URL("./scenario-worker.js", import.meta.url), { type: "module" });
      this.#worker = w;
      let gen = 0;
      w.onmessage = ({ data: m }) => {
        if (this.#worker !== w) return;
        if (m.type === "event") {
          this.#sink?.event(m.msg);
          if (m.msg.event === "done") this.#finish();
        } else if (m.type === "frame") {
          this.#sink?.frame({ width: m.width, height: m.height, rgba: m.rgba, generation: ++gen });
        } else if (m.type === "file") {
          const old = this.#urls.get(m.name);
          if (old) URL.revokeObjectURL(old);
          const type = m.name.endsWith(".png") ? "image/png" : m.name.endsWith(".json") ? "application/json" : "application/octet-stream";
          this.#urls.set(m.name, URL.createObjectURL(new Blob([m.bytes], { type })));
          // A run state (`state save`): kept with this browser's save
          // states, and the image it was taken on, for the Save state panel.
          const sid = m.name.endsWith(".wltstate") ? stateIdentity(m.bytes) : null;
          if (sid) {
            const name = `${path.replace(/\.wlt$/, "")}: ${m.name}`;
            putState({ name, model: sid.model, image: sid.image, bytes: m.bytes })
              .then(() => putImage({ image: sid.image, name: label, bytes: image, boot }))
              .catch(() => {});
          }
        } else if (m.type === "keys") {
          // The prefix states the run would resume from, if kept.
          getPrefixes(m.names)
            .catch(() => [])
            .then((found) => this.#worker === w && w.postMessage({ type: "prefixes", found }));
        } else if (m.type === "prefix") {
          putPrefix({ name: m.name, salt: prefix, model: l.model, scenario: path, bytes: m.bytes }).catch(() => {});
        } else if (m.type === "crash") {
          this.#done(id, { error: m.error });
        } else if (m.type === "end") {
          this.#finish();
        }
      };
      w.onerror = (ev) => this.#done(id, { error: `the run's worker failed: ${ev.message}` });
      w.postMessage({ module: this.b.module, files, inputs, image, boot, font, req });
    } catch (e) {
      this.#done(id, { error: e.message });
    }
    return id;
  }

  /** End the run from this side (stopped, crashed, failed to prepare). */
  #done(id, extra) {
    if (this.#id !== id || !this.#sink) return;
    this.#sink.event({ push: "run", run: id, event: "done", passed: false, ...extra });
    this.#finish();
  }

  #finish() {
    this.#worker?.terminate();
    this.#worker = null;
    this.#sink = null;
  }

  async stop() {
    // The runner cannot be interrupted from outside its thread: end the
    // worker, and the run with it.
    this.#done(this.#id, { cancelled: true, error: "stopped" });
    this.#id += 1; // a preparation still fetching gives up
  }

  fileUrl(f) {
    return this.#urls.get(f.name) ?? "";
  }

  dispose() {
    this.#finish();
    for (const u of this.#urls.values()) URL.revokeObjectURL(u);
  }
}

export class Unavailable {
  kind = "none";
  available = false;

  constructor(reason) {
    this.reason = reason;
  }

  async list() {
    return [];
  }
  async source() {
    throw new Error(this.reason);
  }
  async start() {
    throw new Error(this.reason);
  }
  async stop() {}
  fileUrl() {
    return "";
  }
  dispose() {}
}

/** The transport for this backend. */
export function scenarioTransport(backend, models) {
  if (backend?.kind === "server") return new ServerScenarios(backend);
  if (backend?.kind === "wasm" && backend.e.wltemu_scenario_run) return new WasmScenarios(backend, models);
  return new Unavailable("This wltemu.wasm predates in-tab scenario runs; rebuild it, or use a local `wltemu serve`.");
}

const WIRE_MAX = 5000;

/** A `btc` or `rpc` step: an independent check of what the device said. */
function isCheck(source) {
  return /^\s*(btc|rpc)\s/.test(source);
}

/** An empty run, before its first message. */
export function newRun(path) {
  return {
    id: null,
    path,
    phase: "starting", // preparing | running | done
    model: null,
    image: null,
    seed: null,
    steps: [], // {index, line, source, state, atMs, error, passes}
    current: -1,
    log: [], // {kind: log|output|proc|error, text, proc?, atMs?}
    vars: [], // [name, value], in order of first appearance
    files: [], // {name, url, bytes}
    wire: [], // Trezor wire messages (src/drive/trezor/live.rs entries) + line
    checks: [], // btc / rpc results: {ok, text, error?, line}
    resumed: null, // {index, line, checkpoint, atMs}: resumed from a prefix state
    virtualMs: 0,
    speed: 0,
    entropy: null,
    done: null, // the `done` message
  };
}

/** Fold one run message into `run` (mutates it; returns it). */
export function applyEvent(run, m) {
  run.id ??= m.run;
  switch (m.event) {
    case "preparing":
      run.phase = "preparing";
      break;
    case "started":
      run.phase = "running";
      run.model = m.model;
      run.image = m.image;
      run.seed = m.seed;
      run.steps = m.steps.map((s) => ({ ...s, state: "pending", atMs: null, error: null, passes: 0 }));
      break;
    case "step": {
      const s = run.steps[m.index];
      if (!s) break;
      s.state = m.state;
      s.atMs = m.atMs;
      if (m.state === "running") run.current = m.index;
      else s.passes += 1;
      if (m.error) s.error = m.error;
      if (m.state === "failed" && isCheck(s.source)) run.checks.push({ ok: false, text: s.source, error: m.error, line: s.line });
      if (m.atMs > run.virtualMs) run.virtualMs = m.atMs;
      break;
    }
    case "resumed":
      // The steps up to the checkpoint were not run: their results are the
      // ones the run that kept the prefix state had.
      run.resumed = { index: m.index, line: m.line, checkpoint: m.checkpoint, atMs: m.atMs };
      for (const s of run.steps) if (s.index <= m.index) s.kept = true;
      break;
    case "variable": {
      const v = run.vars.find(([n]) => n === m.name);
      if (v) v[1] = m.value;
      else run.vars.push([m.name, m.value]);
      break;
    }
    case "log": {
      const check = /^(btc: |rpc \S+ -> )/.test(m.line);
      run.log.push({ kind: check ? "check" : "log", text: m.line, atMs: run.virtualMs });
      if (check) run.checks.push({ ok: true, text: m.line, line: run.steps[run.current]?.line });
      break;
    }
    case "wire":
      run.wire.push({ ...m.entry, line: run.steps[run.current]?.line });
      if (run.wire.length > WIRE_MAX) run.wire.splice(0, run.wire.length - WIRE_MAX);
      break;
    case "proc":
      run.log.push({ kind: "proc", proc: m.proc, text: `$ ${m.cmd}`, atMs: run.virtualMs });
      break;
    case "output": {
      // Host output arrives in chunks: continue the process's last line.
      const last = run.log.at(-1);
      if (last?.kind === "output" && last.proc === m.proc && !last.text.endsWith("\n")) last.text += m.text;
      else run.log.push({ kind: "output", proc: m.proc, text: m.text, atMs: run.virtualMs });
      break;
    }
    case "file": {
      const f = run.files.find((x) => x.name === m.name);
      if (f) Object.assign(f, { url: m.url, bytes: m.bytes, v: (f.v ?? 0) + 1 });
      else run.files.push({ name: m.name, url: m.url, bytes: m.bytes, v: 0 });
      break;
    }
    case "status":
      run.virtualMs = m.virtualMs;
      run.speed = m.speed;
      run.entropy = m.entropy;
      break;
    case "done":
      run.phase = "done";
      run.done = m;
      if (m.virtualMs !== undefined) run.virtualMs = m.virtualMs;
      if (m.error) run.log.push({ kind: "error", text: m.error, atMs: run.virtualMs });
      // A step that was under way when the run was stopped.
      for (const s of run.steps) if (s.state === "running") s.state = "failed";
      break;
  }
  return run;
}
