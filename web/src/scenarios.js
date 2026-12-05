// Scenario runs (`.wlt` files, docs/automation.md), behind a *transport* so
// the panel does not care where they run:
//
//   ServerScenarios  `wltemu serve` runs them natively, with host tools, and
//                    streams the screen and progress over its WebSocket
//   Unavailable      the browser-only build: nothing to run yet. Scenarios
//                    without host steps (`hostSteps: false` in the listing)
//                    could later run in the tab on the wasm build, as a third
//                    transport with the same shape.
//
// A transport has `kind`, `available`, `reason` (when not available), and
//   list()                    -> [{path, title, model, image, steps, hostSteps, error}]
//   source(path)              -> the scenario's text
//   start(path, opts, sink)   -> the run id; opts {image, bytes, seed, speed};
//                                then sink.event(msg) for each run message
//                                and sink.frame(f) for each screen
//   stop()                    -> ask the run to stop (it ends with `done`)
//   url(path)                 -> an absolute URL for a run file's `url`
//
// The run messages are the server's `{"push":"run",...}` pushes, documented
// in docs/automation.md (`wire` among them: each Trezor message the run's
// session sends or receives); `newRun` / `applyEvent` fold them into what the
// panel shows, whichever transport produced them.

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

  url(path) {
    return new URL(path, this.b.httpBase).href;
  }

  dispose() {
    for (const off of this.#off) off();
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
  url(path) {
    return path;
  }
  dispose() {}
}

/** The transport for this backend. */
export function scenarioTransport(backend) {
  if (backend?.kind === "server") return new ServerScenarios(backend);
  return new Unavailable(
    "Scenario runs need a local `wltemu serve`: the scenarios, their firmware and host tools live on your machine. Running scenarios without host steps in this tab is planned.",
  );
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
