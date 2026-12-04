// The page talks to the emulator through a *backend*, and there are two:
//
//   WasmBackend  wltemu compiled to wasm32, running in this tab (GitHub Pages)
//   WsBackend    a native `wltemu serve` on this machine, over a WebSocket
//
// Both expose the same async methods, which mirror src/wasm.rs one-for-one, so
// nothing above this file knows which one it has. docs/PLAN.md §4.

const utf8 = new TextDecoder();
const enc = new TextEncoder();

export class WasmBackend {
  kind = "wasm";

  constructor(instance) {
    this.e = instance.exports;
  }

  static async load(url = "./wltemu.wasm") {
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url}: HTTP ${res.status}`);
    const { instance } = await WebAssembly.instantiateStreaming(res, {});
    return new WasmBackend(instance);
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

  async open(modelId, bytes) {
    const id = enc.encode(modelId);
    const len = this.#withBytes(id, (ip, il) =>
      this.#withBytes(bytes, (bp, bl) => this.e.wltemu_open(ip, il, bp, bl)),
    );
    return JSON.parse(this.#result(len));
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

  entropy() {
    return JSON.parse(this.#result(this.e.wltemu_entropy()));
  }

  diag() {
    return this.#result(this.e.wltemu_diag());
  }
}

// `wltemu serve` speaks JSON requests {id, call, args} and answers {id, ok|error};
// image bytes travel as a binary message right before the request that uses
// them. Not implemented server-side yet (docs/PLAN.md phase 4); the client is
// here so the UI is written against both transports from the start.
export class WsBackend {
  kind = "server";
  #seq = 0;
  #pending = new Map();

  constructor(ws) {
    this.ws = ws;
    ws.addEventListener("message", (ev) => {
      if (typeof ev.data !== "string") return;
      const msg = JSON.parse(ev.data);
      const p = this.#pending.get(msg.id);
      if (!p) return;
      this.#pending.delete(msg.id);
      "error" in msg ? p.reject(new Error(msg.error)) : p.resolve(msg.ok);
    });
  }

  static connect(url) {
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(url);
      ws.binaryType = "arraybuffer";
      ws.onopen = () => resolve(new WsBackend(ws));
      ws.onerror = () => reject(new Error(`cannot reach ${url}`));
    });
  }

  #call(call, args = {}, bytes) {
    const id = ++this.#seq;
    if (bytes) this.ws.send(bytes);
    this.ws.send(JSON.stringify({ id, call, args }));
    return new Promise((resolve, reject) => this.#pending.set(id, { resolve, reject }));
  }

  version() { return this.#call("version"); }
  catalog() { return this.#call("catalog"); }
  inspect(bytes) { return this.#call("inspect", {}, bytes); }
  open(modelId, bytes) { return this.#call("open", { model: modelId }, bytes); }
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
