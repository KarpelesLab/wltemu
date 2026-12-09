<script setup>
import { computed, onMounted, ref, shallowRef, watch } from "vue";
import { connect } from "./backend.js";
import ModelList from "./components/ModelList.vue";
import DeviceFace from "./components/DeviceFace.vue";
import FirmwarePanel from "./components/FirmwarePanel.vue";
import HardwareSheet from "./components/HardwareSheet.vue";
import EntropyLeds from "./components/EntropyLeds.vue";
import ScenarioPanel from "./components/ScenarioPanel.vue";
import { ENGINE_NAMES } from "./scenarios.js";
import TrezorPanel from "./components/TrezorPanel.vue";
import StatePanel from "./components/StatePanel.vue";
import CameraPanel from "./components/CameraPanel.vue";

const backend = shallowRef(null);
const version = ref("");
const models = ref([]);
const selectedId = ref(new URLSearchParams(location.search).get("model") ?? "");
const log = ref([]);
const loadError = ref("");
// Which view: the interactive device, or end-to-end scenario runs.
const view = ref(new URLSearchParams(location.search).get("view") === "scenarios" ? "scenarios" : "device");
// Wallet::entropy counters, one per catalog entropy source; null while no
// machine runs. Polled per animation frame (wasm) or pushed (server).
const entropy = ref(null);
// The running machine: its latest frame, and how fast virtual time is going
// against the wall clock (the interpreter is slower than the devices).
const frame = shallowRef(null);
const running = ref(false);
const speed = ref(0);
let loop = 0;
// Bumped on every successful open: a wallet's Trezor host session ends with
// it, so the panel starts afresh.
const opened = ref(0);
const live = ref(false);
// The image the open wallet runs, when this page holds its bytes (for the
// save-state panel to keep beside the states taken on it).
const current = shallowRef(null);
// The engine the next wallet boots on, and the one the open wallet runs on
// (with why it differs, when the server fell back to the interpreter). A
// choice only a local server offers: the tab has the interpreter alone.
// docs/automation.md, "Engines".
const engines = ref(null);
const engine = ref("interp");
const engineNow = ref(null);
const engineNote = ref("");
const IN_TAB_ENGINE = "the in-browser build runs rsemu's interpreter: its JIT generates host code, which needs `wltemu serve` built with --features jit";

// One animation frame's worth of emulation: run in 1 ms slices of virtual
// time until ~12 ms of wall time is spent, then show what changed.
function tick() {
  const b = backend.value;
  const t0 = performance.now();
  let ran = 0;
  try {
    do {
      b.run(1000);
      ran += 1;
    } while (performance.now() - t0 < 12 && ran < 200);
  } catch (e) {
    say(`stopped: ${e.message}`, "error");
    stop();
    return;
  }
  const wall = performance.now() - t0;
  speed.value = speed.value * 0.9 + (ran / wall) * 0.1;
  const f = b.frame();
  if (!frame.value || f.generation !== frame.value.generation) frame.value = f;
  entropy.value = b.entropy();
  loop = requestAnimationFrame(tick);
}

// Run the opened machine. In the tab, this page's animation frames drive the
// emulator; a local server runs its own loop and pushes what changed.
function start() {
  running.value = true;
  speed.value = 0;
  if (backend.value.kind === "server") {
    backend.value.subscribe({
      frame: (f) => running.value && (frame.value = f),
      status: (s) => {
        if (running.value) speed.value = s.speed;
        if (s.engine) engineNow.value = s.engine;
        entropy.value = s.entropy;
      },
      stopped: (s) => running.value && (say(`stopped: ${s.error}`, "error"), stop()),
    });
  } else loop = requestAnimationFrame(tick);
}

async function stop() {
  cancelAnimationFrame(loop);
  backend.value?.pause?.();
  running.value = false;
  say(`halted: ${await backend.value.diag()}`, "muted");
}

// Run a stopped wallet on from where it halted (a local server keeps its
// loop paused until told otherwise).
function resume() {
  if (running.value || !live.value) return;
  backend.value.pause?.(false);
  start();
}

// Boot the image the page holds again, from reset: a fresh machine, as
// opening the same file again would make.
async function restart() {
  if (current.value) await onImage(current.value);
}

const model = computed(() => models.value.find((m) => m.id === selectedId.value) ?? null);
// Wallets that speak the Trezor wire protocol (OneKey's derives from it).
const speaksTrezor = computed(() => ["satoshilabs", "onekey"].includes(model.value?.vendor));

function say(text, kind = "info") {
  log.value.unshift({ at: new Date().toLocaleTimeString(), text, kind });
  log.value.length = Math.min(log.value.length, 200);
}

onMounted(async () => {
  try {
    backend.value = await connect();
    version.value = await backend.value.version();
    engines.value = await backend.value.engines();
    engine.value = engines.value.default;
    models.value = await backend.value.catalog();
    if (!model.value) selectedId.value = models.value[0]?.id ?? "";
    say(`wltemu ${version.value} — ${backend.value.kind === "wasm" ? "running in this tab (wasm)" : "connected to local server"}`);
  } catch (e) {
    loadError.value = e.message;
  }
});

// Development aid only, stripped from production builds: `?entropy-demo`
// drives the indicators with synthetic counters so the component can be
// worked on before any board boots.
if (import.meta.env.DEV && new URLSearchParams(location.search).has("entropy-demo")) {
  import("./dev/entropy-demo.js").then((m) => m.start(() => model.value, (c) => (entropy.value = c)));
}

watch(selectedId, (id) => {
  if (running.value) stop();
  backend.value?.close?.();
  live.value = false;
  frame.value = null;
  entropy.value = null;
  const u = new URL(location.href);
  u.searchParams.set("model", id);
  history.replaceState(null, "", u);
});

// The scenarios view owns the screen while it is shown: the interactive
// machine stops, as it would for another model.
watch(view, (v) => {
  if (v === "scenarios") {
    if (running.value) stop();
    backend.value?.close?.();
    live.value = false;
    frame.value = null;
    entropy.value = null;
  }
  const u = new URL(location.href);
  if (v === "scenarios") u.searchParams.set("view", v);
  else u.searchParams.delete("view");
  history.replaceState(null, "", u);
});

// `remote`: a published image the local server fetches and holds
// (FirmwarePanel, `firmwareFetch`): `{source, file, bootloader}`, and
// `staged`, the server's answer when the panel has just fetched it, with
// its size and `inspect` report; it boots there. Without `staged` (a
// restart, a save state's image re-opened) the server fetches it again,
// from its cache.
async function onImage({ name, bytes, boot, remote, staged }) {
  if (!model.value) return;
  if (remote && !staged) {
    if (!backend.value.firmwareFetch) {
      say(`${name}: a local wltemu server fetched this image; open it there, or upload it`, "error");
      return { error: "fetched by a server" };
    }
    try {
      staged = await backend.value.firmwareFetch(model.value.id, remote.source, remote.file, remote.bootloader);
    } catch (e) {
      say(`${name}: ${e.message}`, "error");
      return { error: e.message };
    }
  }
  say(`${name}: ${(staged?.size ?? bytes.length).toLocaleString()} bytes`);
  const report = staged ? staged.report : await backend.value.inspect(bytes);
  if (report.error) {
    say(`${name}: ${report.error}`, "error");
    return report;
  }
  if (running.value) stop();
  const opts = { engine: engine.value };
  const res = staged ? await backend.value.openStaged(model.value.id, opts) : await backend.value.open(model.value.id, bytes, boot, opts);
  current.value = remote ? { name, remote } : { name, bytes, boot };
  if (res.error) {
    live.value = false;
    current.value = null;
    say(`${model.value.name}: ${res.error}`, res.error.startsWith("not implemented") ? "warn" : "error");
  } else {
    say(`${model.value.name}: running ${name}${res.boot === "kept" ? " on the bootloader already in flash" : res.boot === "direct" ? " (direct boot)" : ""}`);
    showEngine(res);
    opened.value += 1;
    live.value = true;
    start();
  }
  return report;
}

// What an `open` or `loadState` answer says about the engine in effect.
function showEngine(res) {
  engineNow.value = res.engine ?? "interp";
  engineNote.value = res.engineNote ?? "";
  if (res.engineNote) say(`engine: the interpreter runs it; not available: ${res.engineNote}`, "warn");
}

// Another engine chosen while a wallet runs on a local server: it goes on
// from where it is on that engine (a save state, loaded back on it: the run
// is the same on both). Otherwise the choice waits for the next boot.
async function onEngine() {
  if (!live.value || backend.value.kind !== "server") return;
  try {
    const bytes = await backend.value.saveState();
    const res = await backend.value.loadState(bytes, { engine: engine.value });
    showEngine(res);
    say(`now on the ${ENGINE_NAMES[res.engine]}`);
    opened.value += 1;
  } catch (e) {
    say(`engine: ${e.message}; the ${ENGINE_NAMES[engine.value]} applies from the next boot`, "warn");
  }
}

// The save-state panel re-opens the image a state was taken on.
async function reopen(img) {
  await onImage(img);
  return live.value;
}

// A state was loaded: the wallet goes on from it, on the engine it ran on.
// A Trezor host session stopped with the state it belonged to, so the panel
// starts afresh.
function onStateLoaded() {
  opened.value += 1;
  live.value = true;
  backend.value.pause?.(false);
  if (!running.value) start();
}

function onInput(ev) {
  if (running.value) backend.value.input(ev);
}
</script>

<template>
  <div class="shell">
    <header class="bar">
      <div class="brand">
        <span class="logo">wlt<b>emu</b></span>
        <span class="tag">hardware wallet emulator</span>
      </div>
      <div class="views">
        <button :class="{ on: view === 'device' }" @click="view = 'device'">device</button>
        <button :class="{ on: view === 'scenarios' }" @click="view = 'scenarios'">scenarios</button>
      </div>
      <div class="meta">
        <span v-if="backend" class="pill" :class="backend.kind">{{ backend.kind === "wasm" ? "in-browser" : "local server" }}</span>
        <span v-if="version" class="dim">v{{ version }}</span>
        <a class="dim" href="https://github.com/rsemu/wltemu" target="_blank" rel="noopener">source</a>
      </div>
    </header>

    <div v-if="loadError" class="fatal">
      <h2>The emulator did not load</h2>
      <p>{{ loadError }}</p>
      <p class="dim">Building locally? <code>wltemu.wasm</code> goes in <code>web/public/</code> — see web/README.md.</p>
    </div>

    <ScenarioPanel v-else-if="view === 'scenarios' && backend" v-model:engine="engine" :backend="backend" :models="models" :engines="engines" @log="say" />

    <main v-else class="grid">
      <ModelList class="rail" :models="models" v-model="selectedId" />

      <section class="stage">
        <template v-if="model">
          <div class="stage-head">
            <h1>{{ model.name }}</h1>
            <span class="dim mono">{{ model.internal }} · {{ model.year }}</span>
            <span v-if="running" class="speed mono" title="virtual time per wall-clock time">×{{ speed.toFixed(2) }}</span>
            <button v-if="running" class="stop" @click="stop">stop</button>
            <button v-else-if="live" class="run" title="run on from where it halted" @click="resume">run</button>
            <button v-if="current" class="run" title="boot the same image again, from reset" @click="restart">restart</button>
            <span class="status" :data-s="model.status">{{ model.status }}</span>
            <span class="engine mono">
              <select
                v-if="backend?.kind === 'server' && engines"
                v-model="engine"
                class="engine-pick"
                title="the engine the wallet's Cortex-M cores run on (the run is the same on both; the JIT is faster)"
                @change="onEngine"
              >
                <option v-for="(label, id) in ENGINE_NAMES" :key="id" :value="id" :disabled="!engines.available.includes(id)">
                  {{ label }}{{ engines.available.includes(id) ? "" : " (not in this build)" }}
                </option>
              </select>
              <span v-else class="engine-now" data-engine="interp" :title="IN_TAB_ENGINE">interpreter</span>
              <span
                v-if="backend?.kind === 'server' && live && engineNow"
                class="engine-now"
                :class="{ fallback: engineNote }"
                :data-engine="engineNow"
                :title="engineNote || 'the engine the open wallet runs on'"
              >on {{ ENGINE_NAMES[engineNow] }}</span>
            </span>
          </div>
          <DeviceFace :model="model" :frame="frame" @input="onInput" />
          <EntropyLeds :key="model.id" :sources="model.entropy" :counts="entropy" />
          <CameraPanel v-if="live" :key="model.id" :model="model" :backend="backend" @log="say" />
          <TrezorPanel v-if="live && speaksTrezor" :key="opened" :backend="backend" @log="say" />
          <div class="console">
            <div v-for="(l, i) in log" :key="i" class="line" :class="l.kind">
              <span class="t">{{ l.at }}</span>{{ l.text }}
            </div>
          </div>
        </template>
      </section>

      <aside class="side">
        <template v-if="model">
          <FirmwarePanel :model="model" :backend="backend" :key="model.id" :on-image="onImage" @log="say" />
          <StatePanel :model="model" :backend="backend" :live="live" :image="current" :reopen="reopen" @log="say" @loaded="onStateLoaded" />
          <HardwareSheet :model="model" />
        </template>
      </aside>
    </main>
  </div>
</template>
