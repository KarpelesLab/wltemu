// One in-tab scenario run (src/scenarios.js, WasmScenarios), in a worker of
// its own: the runner (src/wasm/scenarios.rs, the same as `wltemu serve`'s)
// is synchronous, so it gets a thread where blocking is fine and the page
// stays responsive.
//
// The page posts once: { module, files, image, boot, font, req }. The worker
// instantiates its own copy of the module, stages the inputs, and calls
// `wltemu_scenario_run`, which returns when the run is over. Meanwhile the
// module's `wltemu_host` imports post back to the page:
//
//   { type: "event", msg }                      a {"push":"run",...} message
//   { type: "frame", width, height, rgba }      the screen (RGBA8888)
//   { type: "file", name, bytes }               a file the scenario saved
//   { type: "end" } | { type: "crash", error }  the run returned / trapped
//
// An `rpc` step's POST is a synchronous XMLHttpRequest, which a worker may
// make. To stop a run the page terminates the worker.

const utf8 = new TextDecoder();
const enc = new TextEncoder();

self.onmessage = async ({ data }) => {
  const { module, files, image, boot, font, req } = data;
  let e = null;
  let pending = new Uint8Array(0);
  const bytes = (p, n) => new Uint8Array(e.memory.buffer, p, n);
  const text = (p, n) => utf8.decode(bytes(p, n));
  const host = {
    event: (p, n) => postMessage({ type: "event", msg: JSON.parse(text(p, n)) }),
    done: (p, n) => postMessage({ type: "event", msg: JSON.parse(text(p, n)) }),
    frame(p, n, width, height) {
      const rgba = new Uint8ClampedArray(n);
      rgba.set(bytes(p, n));
      postMessage({ type: "frame", width, height, rgba }, [rgba.buffer]);
    },
    file(np, nn, p, n) {
      const b = bytes(p, n).slice();
      postMessage({ type: "file", name: text(np, nn), bytes: b }, [b.buffer]);
    },
    now: () => performance.now(),
    post(p, n) {
      // {"url","headers":[[k,v]],"body"}: JSON-RPC to a node that answers
      // browsers (CORS), e.g. rpc.modchain.net.
      let ok = true;
      try {
        const r = JSON.parse(text(p, n));
        const x = new XMLHttpRequest();
        x.open("POST", r.url, false);
        x.setRequestHeader("Content-Type", "application/json");
        for (const [k, v] of r.headers) x.setRequestHeader(k, v);
        x.send(r.body);
        if (x.status === 0) throw new Error(`${r.url}: no answer (offline, or the node does not allow this page: CORS)`);
        pending = enc.encode(x.responseText);
      } catch (err) {
        ok = false;
        pending = enc.encode(err.message);
      }
      return ok ? pending.length : -(pending.length + 1);
    },
    take(p) {
      bytes(p, pending.length).set(pending);
    },
  };
  try {
    const inst = await WebAssembly.instantiate(module, { wltemu_host: host });
    e = inst.exports;
    const stage = (kind, name, data) => {
      const nb = enc.encode(name);
      const np = e.wltemu_alloc(nb.length);
      bytes(np, nb.length).set(nb);
      const dp = e.wltemu_alloc(data.length);
      bytes(dp, data.length).set(data);
      e.wltemu_stage(kind, np, nb.length, dp, data.length);
      e.wltemu_free(np, nb.length);
      e.wltemu_free(dp, data.length);
    };
    for (const [path, t] of Object.entries(files)) stage(0, path, enc.encode(t));
    stage(1, "", image);
    if (boot) stage(2, "", boot);
    if (font != null) stage(3, "", enc.encode(font));
    const r = enc.encode(JSON.stringify(req));
    const rp = e.wltemu_alloc(r.length);
    bytes(rp, r.length).set(r);
    e.wltemu_scenario_run(rp, r.length);
    postMessage({ type: "end" });
  } catch (err) {
    // A trap (a Rust panic is `unreachable` here) or a failed instantiation.
    postMessage({ type: "crash", error: `the run stopped: ${err.message}` });
  }
};
