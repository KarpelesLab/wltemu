// The page talks to the emulator through a *backend*, and there are two:
//
//   WasmBackend  wltemu compiled to wasm32, running in this tab (GitHub Pages)
//   WsBackend    a native `wltemu serve` on this machine, over a WebSocket
//
// Both expose the same async methods, which mirror src/wasm.rs one-for-one, so
// nothing above this file knows which one it has. docs/PLAN.md §4.

const utf8 = new TextDecoder();
const enc = new TextEncoder();

// The module's imports (`wltemu_host`, src/wasm/scenarios.rs) carry a
// scenario run's messages out of a worker's instance
// (src/scenario-worker.js). The interactive instance in this tab never runs
// a scenario, so here they only have to exist.
const NO_HOST = {
  wltemu_host: {
    event() {},
    done() {},
    frame() {},
    file() {},
    now: () => performance.now(),
    post: () => -1,
    take() {},
    prefix_keep() {},
  },
};

export class WasmBackend {
  kind = "wasm";

  constructor(instance, module, salt = null) {
    this.e = instance.exports;
    // Kept for scenario runs: a worker instantiates its own copy from it.
    this.module = module;
    // The build's identity (the FNV-1a 128 of the module's bytes): what
    // prefix state names are salted with, as the CLI salts them with its
    // executable's (src/wasm/scenarios.rs, wltemu_build_salt).
    this.salt = salt;
  }

  static async load(url = `./wltemu.wasm?v=${__WLTEMU_WASM_HASH__}`) {
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
    const copy = res.clone();
    const module = await WebAssembly.compileStreaming(res);
    const instance = await WebAssembly.instantiate(module, NO_HOST);
    const b = new WasmBackend(instance, module);
    if (b.e.wltemu_build_salt) {
      const bytes = new Uint8Array(await copy.arrayBuffer());
      b.salt = b.#withBytes(bytes, (p, n) => b.#result(b.e.wltemu_build_salt(p, n)));
    }
    return b;
  }

  // Views are made fresh from memory.buffer every time: a memory that grows
  // detaches old views, and any call can grow it.
  #result(len) {
    const ptr = this.e.wltemu_result_ptr();
    return utf8.decode(new Uint8Array(this.e.memory.buffer, ptr, len));
  }

  #withBytes(bytes, fn) {
    const ptr = this.e.wltemu_alloc(bytes.length);
    new Uint8Array(this.e.memory.buffer, ptr, bytes.length).set(bytes);
    try {
      return fn(ptr, bytes.length);
    } finally {
      this.e.wltemu_free(ptr, bytes.length);
    }
  }

  async version() {
    return this.#result(this.e.wltemu_version());
  }

  async catalog() {
    return JSON.parse(this.#result(this.e.wltemu_catalog()));
  }

  async inspect(bytes) {
    return JSON.parse(this.#withBytes(bytes, (p, n) => this.#result(this.e.wltemu_inspect(p, n))));
  }

  /**
   * The engines this backend runs wallets on: `{default, available, native}`.
   * The tab has the interpreter only: rsemu's JIT generates host code, which
   * a browser cannot run (`wltemu serve` built with `--features jit` can).
   */
  async engines() {
    return { default: "interp", available: ["interp"], native: false };
  }

  /**
   * Boot `bytes` on `modelId`; `boot`, if given, is the bootloader to run it
   * on. Answers `{ok, boot, engine, engineAsked, engineNote?}` or `{error}`;
   * a fourth argument, `{engine}`, is ignored here (the interpreter).
   */
  async open(modelId, bytes, boot) {
    const id = enc.encode(modelId);
    const len = this.#withBytes(id, (ip, il) =>
      this.#withBytes(bytes, (bp, bl) =>
        boot
          ? this.#withBytes(boot, (op, ol) => this.e.wltemu_open_boot(ip, il, bp, bl, op, ol))
          : this.e.wltemu_open(ip, il, bp, bl),
      ),
    );
    return JSON.parse(this.#result(len));
  }

  /**
   * The scenarios tab's questions (src/wasm/scenarios.rs `call`):
   * `{call: "list", bundle}` -> listings, `{call: "bootloader", model, note}`
   * -> the path `bootloader auto` means in Trezor's data tree.
   */
  scenarioCall(req) {
    if (!this.e.wltemu_scenario) throw new Error("this wltemu.wasm predates in-tab scenario runs; rebuild it");
    const r = JSON.parse(this.#withBytes(enc.encode(JSON.stringify(req)), (p, n) => this.#result(this.e.wltemu_scenario(p, n))));
    if ("error" in r) throw new Error(r.error);
    return r.ok;
  }

  /** The file of Trezor's data tree `bootloader auto` means for a release with listing note `note`. */
  async bootloaderAuto(modelId, note) {
    return this.scenarioCall({ call: "bootloader", model: modelId, note });
  }

  /**
   * Make the unpublished Trezor bootloader `version` that `bootloaderAuto`
   * answered `{derived}` for: the release that installs it (`installer`,
   * its image) run over `base` (`wltemu_derive_bootloader`), in a worker
   * with its own instance, so the page stays responsive and the session
   * here is not touched. Resolves to the bootloader's bytes.
   */
  deriveBootloader(modelId, version, installer, base) {
    if (!this.e.wltemu_derive_bootloader) return Promise.reject(new Error("this wltemu.wasm cannot make bootloaders; rebuild it"));
    return new Promise((resolve, reject) => {
      const w = new Worker(new URL("./derive-worker.js", import.meta.url), { type: "module" });
      w.onmessage = ({ data }) => {
        w.terminate();
        if (data.bytes) resolve(data.bytes);
        else reject(new Error(data.error));
      };
      w.onerror = (ev) => {
        w.terminate();
        reject(new Error(ev.message || "the worker failed"));
      };
      w.postMessage({ module: this.module, model: modelId, version, installer, base });
    });
  }

  // -- the running session (one at a time) ----------------------------------

  close() {
    this.e.wltemu_close();
  }

  /** Run for `us` of virtual time; throws with the emulator's message. */
  run(us) {
    if (!this.e.wltemu_run(us)) {
      const n = this.e.wltemu_result_len();
      throw new Error(n ? JSON.parse(this.#result(n)).error : "no session");
    }
  }

  /** `{ width, height, generation, rgba }`, rgba copied out of the module. */
  frame() {
    const generation = this.e.wltemu_frame();
    const size = this.e.wltemu_frame_size();
    const width = size >>> 16;
    const height = size & 0xffff;
    const ptr = this.e.wltemu_result_ptr();
    const rgba = new Uint8ClampedArray(this.e.memory.buffer.slice(ptr, ptr + width * height * 4));
    return { width, height, generation, rgba };
  }

  /** `{ kind: "button", index, down }` | `{ kind: "key", code, down }` | `{ kind: "touch", x, y, down }` */
  input(ev) {
    const d = ev.down ? 1 : 0;
    if (ev.kind === "button") this.e.wltemu_input(0, ev.index, 0, d);
    else if (ev.kind === "key") this.e.wltemu_input(1, ev.code, 0, d);
    else this.e.wltemu_input(2, ev.x, ev.y, d);
  }

  /**
   * Hold a QR code of `text` in front of the camera (`""`: take it away),
   * at `distance`: "normal" (reading distance) or "close" (filling the
   * view's height, as a dense code is held; `Wallet::camera_qr`).
   */
  cameraQr(text, distance = "normal") {
    if (!this.e.wltemu_camera_qr_at) throw new Error("this wltemu.wasm predates the QR distance; rebuild it");
    const d = { normal: 0, close: 1 }[distance];
    if (d === undefined) throw new Error(`the distance is "normal" or "close", not ${JSON.stringify(distance)}`);
    const r = JSON.parse(this.#withBytes(enc.encode(text), (p, n) => this.#result(this.e.wltemu_camera_qr_at(p, n, d))));
    if (r !== null) throw new Error(r);
  }

  /** Hold a picture in front of the camera: `pixels` grey or RGB, `width` x `height`. */
  cameraImage(width, height, pixels) {
    if (!this.e.wltemu_camera_image) throw new Error("this wltemu.wasm predates camera pictures; rebuild it");
    const r = JSON.parse(this.#withBytes(pixels, (p, n) => this.#result(this.e.wltemu_camera_image(width, height, p, n))));
    if (r !== null) throw new Error(r);
  }

  /** Hold a code reading `text` in front of the QR scanner (`Wallet::show_code`). */
  showCode(text) {
    if (!this.e.wltemu_show_code) throw new Error("this wltemu.wasm has no QR scanner input; rebuild it");
    const r = JSON.parse(this.#withBytes(enc.encode(text), (p, n) => this.#result(this.e.wltemu_show_code(p, n))));
    if (r !== null && r !== undefined) throw new Error(typeof r === "string" ? r : r.error ?? JSON.stringify(r));
  }

  entropy() {
    return JSON.parse(this.#result(this.e.wltemu_entropy()));
  }

  diag() {
    return this.#result(this.e.wltemu_diag());
  }

  // -- save states (src/wallet/state.rs) -------------------------------------

  /** The session's `.wltstate` bytes; throws with the reason it cannot save. */
  async saveState() {
    if (!this.e.wltemu_save_state) throw new Error("this wltemu.wasm predates save states; rebuild it");
    const ok = this.e.wltemu_save_state();
    const len = this.e.wltemu_result_len();
    if (!ok) throw new Error(JSON.parse(this.#result(len)).error);
    const ptr = this.e.wltemu_result_ptr();
    return new Uint8Array(this.e.memory.buffer.slice(ptr, ptr + len));
  }

  /**
   * Continue the session from `.wltstate` bytes; throws if they are refused.
   * (`{engine}`, the server's second argument, means nothing here.)
   */
  async loadState(bytes) {
    if (!this.e.wltemu_load_state) throw new Error("this wltemu.wasm predates save states; rebuild it");
    const r = JSON.parse(this.#withBytes(bytes, (p, n) => this.#result(this.e.wltemu_load_state(p, n))));
    if ("error" in r) throw new Error(r.error);
  }

  /** `{model, image, wltemu, rsemu, sections, fits, why?}` of `.wltstate` bytes. */
  async stateInfo(bytes) {
    if (!this.e.wltemu_state_info) throw new Error("this wltemu.wasm predates save states; rebuild it");
    const r = JSON.parse(this.#withBytes(bytes, (p, n) => this.#result(this.e.wltemu_state_info(p, n))));
    if ("error" in r) throw new Error(r.error);
    return r.ok;
  }

  // -- the Trezor host panel (src/drive/trezor/live.rs) ----------------------

  /**
   * `trezorSchema`, `trezorStart {autoAck, passphrase}`, `trezorStop`,
   * `trezorSend {name, fields}`, `trezorHistory {from}`: the server's call
   * names, answered here by `wltemu_trezor` in the tab.
   */
  async trezor(call, args = {}) {
    if (!this.e.wltemu_trezor) throw new Error("this wltemu.wasm predates the Trezor host panel; rebuild it");
    const name = call.replace(/^trezor/, "").toLowerCase();
    const req = enc.encode(JSON.stringify({ call: name, args }));
    const r = JSON.parse(this.#withBytes(req, (p, n) => this.#result(this.e.wltemu_trezor(p, n))));
    if ("error" in r) throw new Error(r.error);
    return r.ok;
  }
}

// `wltemu serve` (src/serve/): the same calls as JSON requests {id, call, args},
// answered {id, ok|error}; image bytes travel as a binary message right before
// the request that uses them. The server owns the run loop: it runs the
// emulator natively and pushes the screen (binary dirty rectangles), status
// ({push: "status", speed, entropy, ...}) and failures ({push: "stopped"}).
// src/serve/session.rs documents the wire format.
export class WsBackend {
  kind = "server";
  #seq = 0;
  #pending = new Map();
  #handlers = {};
  #listeners = new Map();
  #frame = null;
  // The last save state the server sent (binary type 2), for `saveState`.
  #state = null;
  // The last bootloader `deriveBootloader` made (binary type 3).
  #derived = null;

  constructor(ws) {
    this.ws = ws;
    // Run files (screenshots a scenario saved) are served over HTTP by the
    // same server: /runs/<id>/<name>.
    const u = new URL(ws.url);
    u.protocol = u.protocol === "wss:" ? "https:" : "http:";
    u.pathname = "/";
    this.httpBase = u.href;
    ws.addEventListener("message", (ev) => {
      if (typeof ev.data !== "string") return this.#screen(ev.data);
      const msg = JSON.parse(ev.data);
      if (msg.push) return this.#emit(msg.push, msg);
      const p = this.#pending.get(msg.id);
      if (!p) return;
      this.#pending.delete(msg.id);
      "error" in msg ? p.reject(new Error(msg.error)) : p.resolve(msg.ok);
    });
    ws.addEventListener("close", () => {
      for (const p of this.#pending.values()) p.reject(new Error("connection to wltemu serve lost"));
      this.#pending.clear();
      this.#emit("stopped", { error: "connection to wltemu serve lost" });
    });
  }

  #emit(push, msg) {
    this.#handlers[push]?.(msg);
    for (const fn of this.#listeners.get(push) ?? []) fn(msg);
  }

  static connect(url) {
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(url);
      ws.binaryType = "arraybuffer";
      ws.onopen = () => resolve(new WsBackend(ws));
      ws.onerror = () => reject(new Error(`cannot reach ${url}`));
    });
  }

  // A screen update: patch the dirty rectangle into the kept frame, then hand
  // the page a new frame object (same pixels buffer) so it redraws.
  #screen(buf) {
    const v = new DataView(buf);
    if (v.getUint8(0) === 2) {
      this.#state = new Uint8Array(buf.slice(4));
      return;
    }
    if (v.getUint8(0) === 3) {
      this.#derived = new Uint8Array(buf.slice(4));
      return;
    }
    if (v.getUint8(0) !== 1) return;
    const [width, height, x, y, w, h] = [8, 10, 12, 14, 16, 18].map((o) => v.getUint16(o, true));
    const old = this.#frame;
    const rgba = old && old.width === width && old.height === height ? old.rgba : new Uint8ClampedArray(width * height * 4);
    const src = new Uint8ClampedArray(buf, 20);
    for (let r = 0; r < h; r++) rgba.set(src.subarray(r * w * 4, (r + 1) * w * 4), ((y + r) * width + x) * 4);
    this.#frame = { width, height, generation: v.getUint32(4, true), rgba };
    this.#emit("frame", this.#frame);
  }

  #send(call, args = {}) {
    this.ws.send(JSON.stringify({ call, args }));
  }

  #call(call, args = {}, bytes) {
    const id = ++this.#seq;
    if (bytes) this.ws.send(bytes);
    this.ws.send(JSON.stringify({ id, call, args }));
    return new Promise((resolve, reject) => this.#pending.set(id, { resolve, reject }));
  }

  /** Receive pushes: `{ frame(f), status(s), stopped(s) }`. */
  subscribe(handlers) {
    this.#handlers = handlers;
  }

  /** Also receive one kind of push (`frame`, `run`, ...); returns the undo. */
  on(push, fn) {
    if (!this.#listeners.has(push)) this.#listeners.set(push, new Set());
    this.#listeners.get(push).add(fn);
    return () => this.#listeners.get(push).delete(fn);
  }

  // -- scenario runs (src/serve/run.rs; docs/automation.md) -----------------

  /** `[{path, title, model, image, steps, hostSteps, error}]` */
  scenarios() { return this.#call("scenarios"); }
  /** The scenario's text. */
  scenarioSource(path) { return this.#call("scenario", { path }); }
  /**
   * Start a run: `{run: id}`. Options: `image` ("fw:<version>"), `bytes`
   * (an image to upload instead), `seed` (a decimal string), `speed`
   * (0 = flat out, 1 = the device's own pace), `engine` ("interp" | "jit";
   * absent: the server's `--engine`, else the scenario's `engine` header).
   * Progress arrives as `run` pushes (`started` and `done` say which engine
   * ran: `engine`, `engineAsked`, `engineNote`), the screen as `frame`
   * pushes.
   */
  runScenario(path, { image, bytes, seed, speed, engine } = {}) {
    const args = { path, speed: speed ?? 0, ...(engine && { engine }) };
    if (bytes) args.upload = true;
    else if (image) args.image = image;
    if (seed !== undefined && seed !== "") args.seed = String(seed);
    return this.#call("runScenario", args, bytes);
  }
  stopScenario() { return this.#call("stopScenario"); }

  version() { return this.#call("version"); }
  catalog() { return this.#call("catalog"); }
  bootloaderAuto(modelId, note) { return this.#call("bootloaderAuto", { model: modelId, note }); }
  /**
   * As WasmBackend.deriveBootloader, made by the server from the files the
   * page fetched (for a page whose server fetches no firmware itself):
   * `installer` then `base` travel as one binary message, the bootloader
   * comes back as one before the answer.
   */
  async deriveBootloader(modelId, version, installer, base) {
    const both = new Uint8Array(installer.length + base.length);
    both.set(installer);
    both.set(base, installer.length);
    this.#derived = null;
    await this.#call("deriveBootloader", { model: modelId, version, installer: installer.length }, both);
    const b = this.#derived;
    this.#derived = null;
    if (!b) throw new Error("the server sent no bootloader");
    return b;
  }
  inspect(bytes) { return this.#call("inspect", {}, bytes); }
  /**
   * `{default, available, native}`: the server's engine (`--engine`), the
   * ones it can run (`jit` only in a build with the `jit` feature), and
   * whether this host has a code generator for the JIT.
   */
  engines() { return this.#call("engines"); }
  /**
   * As WasmBackend.open: `boot` travels in front of the image, `boot: n` says
   * where it ends. `engine` ("interp" | "jit"; absent: the server's) picks
   * the engine; the answer says which one runs it (`engine`, `engineNote`).
   */
  open(modelId, bytes, boot, { engine } = {}) {
    const args = { model: modelId, ...(engine && { engine }) };
    if (!boot) return this.#call("open", args, bytes);
    const both = new Uint8Array(boot.length + bytes.length);
    both.set(boot);
    both.set(bytes, boot.length);
    return this.#call("open", { ...args, boot: boot.length }, both);
  }

  // -- published firmware, fetched by the server (src/serve/firmware.rs) ----
  //
  // The server downloads into its firmware cache with `wltemu fw`'s checks,
  // so the browser never reaches the internet; the bytes stay there, staged
  // for `openStaged`. A server started without it answers with an error, and
  // the page fetches for itself.

  /**
   * One entry per source of the model's catalog `firmware`, in order:
   * `{versions: [{file, label, date, sha256|null, note}], warnings}` or `{error}`.
   */
  firmwareList(modelId) { return this.#call("firmwareList", { model: modelId }); }
  /**
   * Fetch (or take from the cache) and check one listed image, and with
   * `bootloader` the stock bootloader its listing names; stage them:
   * `{name, label, file, size, sha256, verified, note, boot, report}`.
   */
  firmwareFetch(modelId, source, file, bootloader = false) {
    return this.#call("firmwareFetch", { model: modelId, source, file, bootloader });
  }
  /** Boot what `firmwareFetch` staged, as `open` answers. */
  openStaged(modelId, { engine } = {}) { return this.#call("open", { model: modelId, staged: true, ...(engine && { engine }) }); }

  close() {
    this.#frame = null;
    this.#send("close");
  }

  /** Stop or resume the server's run loop. */
  pause(paused = true) { this.#send("pause", { paused }); }
  /** Virtual time per wall time: 1 = the device's own pace, 0 = flat out. */
  speed(factor) { this.#send("speed", { factor }); }
  /** Explicit stepping, for scripts; the page leaves the clock to the server. */
  run(us) { return this.#call("run", { us }); }
  /** The last pushed frame. */
  frame() { return this.#frame; }
  input(ev) { this.#send("input", ev); }
  /** As WasmBackend.cameraQr. */
  cameraQr(text, distance = "normal") { return this.#call("camera", text ? { qr: text, distance } : {}); }
  /** As WasmBackend.cameraImage: the pixels travel as the binary message before the call. */
  cameraImage(width, height, pixels) { return this.#call("camera", { image: { width, height } }, pixels); }
  /** As WasmBackend.showCode. */
  showCode(text) { return this.#call("showCode", { code: text }); }
  entropy() { return this.#call("entropy"); }
  diag() { return this.#call("diag"); }
  /** As WasmBackend.saveState: the file arrives as a binary message before the answer. */
  async saveState() {
    this.#state = null;
    await this.#call("saveState");
    const s = this.#state;
    this.#state = null;
    if (!s) throw new Error("the server sent no state");
    return s;
  }
  /**
   * As WasmBackend.loadState. A paused server stays paused: `pause(false)`
   * runs it on. With `engine`, the wallet continues on that engine (the
   * server re-opens its image there); answers `{loaded, engine, engineAsked,
   * engineNote?}`.
   */
  loadState(bytes, { engine } = {}) { return this.#call("loadState", engine ? { engine } : {}, bytes); }
  stateInfo(bytes) { return this.#call("stateInfo", {}, bytes); }
  /** The Trezor host panel's calls; new history arrives as `trezor` pushes. */
  trezor(call, args = {}) { return this.#call(call, args); }
}

// Pick the backend. `wltemu serve` injects `window.WLTEMU_SERVER` (its own
// WebSocket URL) into the page it hosts; `?server=ws://...` points any copy of
// the page at a server by hand. Otherwise the emulator runs in the tab.
export async function connect() {
  const server = new URLSearchParams(location.search).get("server") ?? window.WLTEMU_SERVER;
  if (server) {
    try {
      return await WsBackend.connect(server);
    } catch (e) {
      console.warn(e.message, "— falling back to wasm");
    }
  }
  return WasmBackend.load();
}
