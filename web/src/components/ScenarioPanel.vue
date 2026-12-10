<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, ref, shallowRef, watch } from "vue";
import DeviceFace from "./DeviceFace.vue";
import EntropyLeds from "./EntropyLeds.vue";
import WireLog from "./WireLog.vue";
import { ENGINE_NAMES, applyEvent, newRun, scenarioTransport } from "../scenarios.js";
import { getFont, putFont, removeFont } from "../fonts.js";
import { deleteFile, getState, listStates } from "../states.js";

// End-to-end scenarios (`.wlt`, docs/automation.md) run from the page: pick
// one, start it, and watch the screen, each step, the log and what it
// collects. Where it runs is the transport's business (src/scenarios.js).

// `engine`: the device view's engine choice, shared (v-model:engine); a
// server run goes on it. `engines`: `{default, available, native}`.
const props = defineProps({ backend: Object, models: Array, engine: String, engines: Object });
const emit = defineEmits(["log", "update:engine"]);
const enginePick = computed({
  get: () => props.engine ?? "interp",
  set: (v) => emit("update:engine", v),
});

const t = scenarioTransport(props.backend, () => props.models);
const list = ref([]);
const listError = ref("");
const selected = ref(new URLSearchParams(location.search).get("scenario") ?? "");
const source = ref("");
const run = ref(null);
const frame = shallowRef(null);
const busy = ref(false);
// Options of the next run.
const image = ref("");
const upload = shallowRef(null);
const seed = ref("");
const pace = ref("0");
const stepsEl = ref(null);
// Glyph fonts this browser holds (in-tab runs): bumped when one is stored.
const fontsTick = ref(0);
const fontError = ref("");
const logEl = ref(null);
// The file a `state` header names (in-tab runs: the page has no files):
// `{label, bytes}`, picked from disk or from this browser's saved states.
const stateFile = shallowRef(null);
const savedStates = ref([]);
const stateError = ref("");
// The files the run reads that the page gathers (in-tab runs: includes the
// bundle lacks, headers' files, what the steps read; src/scenarios.js
// `needs`).
const needs = ref([]);
const needsError = ref("");
const needError = ref("");

const item = computed(() => list.value.find((s) => s.path === selected.value) ?? null);
const groups = computed(() => {
  const g = new Map();
  for (const s of list.value) {
    const i = s.path.lastIndexOf("/");
    const dir = i < 0 ? "" : s.path.slice(0, i);
    if (!g.has(dir)) g.set(dir, []);
    g.get(dir).push(s);
  }
  return [...g];
});
// The font the selected scenario reads the screen with, and whether this
// browser has it (in-tab runs only: the server reads its own disk).
const fontName = computed(() => (t.needsFont ? item.value?.font ?? null : null));
const fontStored = computed(() => fontsTick.value >= 0 && !!fontName.value && getFont(fontName.value) != null);
// The state the selected scenario starts from, when the page must supply it.
const stateName = computed(() => (t.needsFont ? item.value?.state ?? null : null));
const modelId = computed(() => run.value?.model ?? item.value?.model ?? null);
const model = computed(() => props.models.find((m) => m.id === modelId.value) ?? null);
const active = computed(() => run.value && run.value.phase !== "done");
const verdict = computed(() => {
  const d = run.value?.done;
  if (!d) return run.value ? run.value.phase : "";
  if (d.cancelled) return "stopped";
  return d.passed ? "passed" : "failed";
});
// The wire pane: for scenarios that talk to a Trezor, and runs that did.
const hasWire = computed(() => !!run.value?.wire.length || /^\s*trezor\s/m.test(source.value));
const stepCount = computed(() => {
  const s = run.value?.steps ?? [];
  return { done: s.filter((x) => x.state === "passed").length, all: s.length };
});
const report = computed(() => (run.value?.done?.report ? JSON.stringify(run.value.done.report, null, 2) : ""));
const reportUrl = computed(() =>
  report.value ? URL.createObjectURL(new Blob([report.value], { type: "application/json" })) : "",
);
watch(reportUrl, (_, old) => old && URL.revokeObjectURL(old));

function name(path) {
  return path.slice(path.lastIndexOf("/") + 1);
}

async function refresh() {
  listError.value = "";
  try {
    list.value = await t.list();
    if (!item.value && list.value.length) selected.value = list.value[0].path;
  } catch (e) {
    listError.value = e.message;
  }
}

watch(
  selected,
  async (p) => {
    const u = new URL(location.href);
    if (p) u.searchParams.set("scenario", p);
    history.replaceState(null, "", u);
    source.value = "";
    stateFile.value = null;
    stateError.value = "";
    if (!p || !t.available) return;
    try {
      source.value = await t.source(p);
    } catch (e) {
      source.value = `# ${e.message}`;
    }
  },
  { immediate: true },
);

async function start() {
  if (!item.value || active.value) return;
  busy.value = true;
  const r = newRun(item.value.path);
  run.value = r;
  frame.value = null;
  const opts = { speed: Number(pace.value), seed: seed.value.trim() };
  if (t.kind === "server" && props.engines) opts.engine = enginePick.value;
  if (upload.value) opts.bytes = new Uint8Array(await upload.value.arrayBuffer());
  else if (image.value.trim()) opts.image = image.value.trim();
  if (stateFile.value) opts.state = { bytes: stateFile.value.bytes };
  try {
    await t.start(item.value.path, opts, {
      event: (m) => {
        applyEvent(run.value, m);
        if (m.event === "step" || m.event === "started") scrollTo(stepsEl, ".on");
        if (m.event === "log" || m.event === "output" || m.event === "proc") scrollTo(logEl);
        if (m.event === "done") {
          if (run.value.log.length > LOG_MAX) run.value.log.splice(0, run.value.log.length - LOG_MAX);
          emit("log", `${m.run ? `run ${m.run}: ` : ""}${item.value?.path ?? ""} ${verdict.value}`, m.passed ? "info" : "warn");
          // Glyphs on the final screen the font lacks: the runner's note
          // (src/drive/script.rs UnknownGlyphs::note), as `wltemu script` says it.
          if (m.unknownGlyphs?.note) emit("log", m.unknownGlyphs.note, "warn");
        }
      },
      frame: (f) => (frame.value = f),
    });
  } catch (e) {
    r.phase = "done";
    r.done = { passed: false, error: e.message };
    r.log.push({ kind: "error", text: e.message });
  } finally {
    busy.value = false;
  }
}

const LOG_MAX = 5000;

function stop() {
  t.stop();
}

function pick(ev) {
  upload.value = ev.target.files?.[0] ?? null;
}

function clearUpload() {
  upload.value = null;
}

async function scrollTo(el, sel) {
  await nextTick();
  const box = el.value;
  if (!box) return;
  const target = sel ? box.querySelector(sel) : null;
  if (target) target.scrollIntoView({ block: "nearest" });
  else box.scrollTop = box.scrollHeight;
}

function fileUrl(f) {
  return t.fileUrl(f);
}

// Store the picked file as the scenario's font, under the name it uses.
async function pickFont(ev) {
  const f = ev.target.files?.[0];
  ev.target.value = "";
  fontError.value = "";
  if (!f || !fontName.value) return;
  try {
    putFont(fontName.value, await f.text());
    emit("log", `glyph font ${fontName.value} stored in this browser (from ${f.name})`);
  } catch (e) {
    fontError.value = e.message;
  }
  fontsTick.value += 1;
}

// The states this browser keeps for the scenario's model (the Save state
// panel's list), offered for its `state` header.
watch(
  () => (stateName.value ? item.value?.model : null),
  async (m) => {
    savedStates.value = m ? await listStates(m).catch(() => []) : [];
  },
  { immediate: true },
);

async function pickState(ev) {
  const f = ev.target.files?.[0];
  ev.target.value = "";
  stateError.value = "";
  if (f) stateFile.value = { label: f.name, bytes: new Uint8Array(await f.arrayBuffer()) };
}

async function chooseSaved(ev) {
  const id = Number(ev.target.value);
  ev.target.value = "";
  stateError.value = "";
  if (!id) return;
  try {
    const s = await getState(id);
    if (s) stateFile.value = { label: `"${s.name}" (saved)`, bytes: s.bytes };
  } catch (e) {
    stateError.value = e.message;
  }
}

// What the selected scenario's run would read, for the image chosen.
async function refreshNeeds() {
  needsError.value = "";
  if (!t.needs || !item.value || item.value.error) {
    needs.value = [];
    return;
  }
  try {
    needs.value = await t.needs(item.value.path, upload.value ? "" : image.value.trim() || null);
  } catch (e) {
    needs.value = [];
    needsError.value = e.message;
  }
}
watch([() => item.value?.path, image, upload], refreshNeeds, { immediate: true });

async function pickNeed(n, ev) {
  const f = ev.target.files?.[0];
  ev.target.value = "";
  needError.value = "";
  if (!f) return;
  try {
    await t.chooseFile(n, new Uint8Array(await f.arrayBuffer()), f.name);
    emit("log", `${n.name}: ${f.name} kept in this browser (${n.key})`);
  } catch (e) {
    needError.value = e.message;
  }
  // An include brings its headers and steps: list again.
  if (n.use === "include") await refresh();
  await refreshNeeds();
}

async function forgetNeed(n) {
  await deleteFile(n.key).catch(() => {});
  if (n.use === "include") await refresh();
  await refreshNeeds();
}

// What a file box says reads the file.
function needWhat(n) {
  if (n.use === "upload") return `trezor upload (line ${n.line})`;
  if (n.line != null) return `${n.use} (line ${n.line})`;
  return n.use;
}

function forgetFont() {
  removeFont(fontName.value);
  fontsTick.value += 1;
}

onMounted(refresh);
onBeforeUnmount(() => {
  if (active.value) t.stop();
  t.dispose();
});
</script>

<template>
  <main class="grid">
    <nav class="rail">
      <div class="rail-head">
        <span class="vendor">scenarios</span>
        <button class="mini" title="list again" @click="refresh">↻</button>
      </div>
      <p v-if="!t.available" class="dim note">{{ t.reason }}</p>
      <p v-else-if="t.kind === 'wasm'" class="dim note">The repository's scenarios, run in this tab. Those marked <span class="tagm">host</span> need a local <code>wltemu serve</code>.</p>
      <p v-if="listError" class="note bad">{{ listError }}</p>
      <div v-for="[dir, items] in groups" :key="dir" class="group">
        <div v-if="dir" class="vendor">{{ dir }}</div>
        <button
          v-for="s in items"
          :key="s.path"
          class="item"
          :class="{ on: s.path === selected, broken: s.error }"
          :title="s.error || s.title || s.path"
          @click="selected = s.path"
        >
          <span class="name">{{ name(s.path) }}</span>
          <span v-if="s.hostSteps" class="tagm" title="uses host commands or a bridge">host</span>
          <span v-if="s.error" class="tagm bad">error</span>
        </button>
      </div>
    </nav>

    <section class="stage">
      <template v-if="item">
        <div class="stage-head">
          <h1>{{ item.title || name(item.path) }}</h1>
          <span class="dim mono">{{ item.path }}</span>
          <div class="actions">
            <span v-if="active && run.speed" class="mono rate" title="virtual time per wall-clock time">×{{ run.speed.toFixed(2) }}</span>
            <button v-if="active" class="stop" @click="stop">stop</button>
            <button v-else class="go" :disabled="busy || !t.available || !!item.error || (t.kind === 'wasm' && item.hostSteps)" @click="start">run</button>
            <span v-if="run" class="verdict" :data-v="verdict">{{ verdict }}</span>
          </div>
        </div>

        <div class="opts">
          <label>image
            <input v-model="image" class="mono" :placeholder="item.image ?? 'fw:<version>'" :disabled="!!upload || active" spellcheck="false" />
          </label>
          <label class="file">
            <span v-if="!upload">or upload…</span>
            <span v-else class="mono">{{ upload.name }}</span>
            <input type="file" :disabled="active" @change="pick" />
          </label>
          <button v-if="upload" class="mini" title="use the scenario's image" @click="clearUpload">✕</button>
          <label>seed <input v-model="seed" class="mono seed" placeholder="scenario's" :disabled="active" spellcheck="false" /></label>
          <label v-if="t.kind === 'server' && engines">engine
            <select
              v-model="enginePick"
              class="engine-pick"
              :disabled="active"
              title="the engine the run's Cortex-M cores run on (the run is the same on both; the JIT is faster). The device view's choice too"
            >
              <option v-for="(label, id) in ENGINE_NAMES" :key="id" :value="id" :disabled="!engines.available.includes(id)">
                {{ label }}{{ engines.available.includes(id) ? "" : " (not in this build)" }}
              </option>
            </select>
          </label>
          <label>pace
            <select v-model="pace" :disabled="active">
              <option value="0">flat out</option>
              <option value="1">device (×1)</option>
              <option value="0.5">×0.5</option>
            </select>
          </label>
        </div>

        <div v-if="fontName" class="fontbox" :class="{ missing: !fontStored }">
          <span>glyph font <code>{{ fontName }}</code>:</span>
          <template v-if="fontStored">
            <span class="ok">in this browser</span>
            <label class="file">replace…<input type="file" accept=".glyphs,text/plain" :disabled="active" @change="pickFont" /></label>
            <button class="mini" title="forget it" :disabled="active" @click="forgetFont">✕</button>
          </template>
          <template v-else>
            <span class="bad">needed, not in this browser</span>
            <label class="file pick">choose the file…<input type="file" accept=".glyphs,text/plain" :disabled="active" @change="pickFont" /></label>
            <span class="dim">The scenario reads the screen with it. Fonts are learned from renders of the vendor's fonts (<code>wltemu glyphs learn</code>), so the page does not ship them; yours stays in this browser.</span>
          </template>
          <span v-if="fontError" class="bad">{{ fontError }}</span>
        </div>
        <div v-if="stateName" class="fontbox statebox" :class="{ missing: !stateFile }">
          <span>starts from the state <code>{{ stateName }}</code>:</span>
          <template v-if="stateFile">
            <span class="ok mono">{{ stateFile.label }}</span>
            <button class="mini" title="choose another" :disabled="active" @click="stateFile = null">✕</button>
          </template>
          <template v-else>
            <label class="file pick">choose the file…<input type="file" accept=".wltstate" :disabled="active" @change="pickState" /></label>
            <select v-if="savedStates.length" class="saved" :disabled="active" @change="chooseSaved">
              <option value="">or one saved in this browser…</option>
              <option v-for="s in savedStates" :key="s.id" :value="s.id">{{ s.name }}</option>
            </select>
            <span class="dim">The page has no files: pick the <code>.wltstate</code> (written by <code>state save</code>, or the Save state panel).</span>
          </template>
          <span v-if="stateError" class="bad">{{ stateError }}</span>
        </div>
        <div v-for="n in needs" :key="n.key" class="fontbox needbox" :data-need="n.name" :class="{ missing: !n.stored && !n.published && !n.url && !n.dynamic }">
          <span>{{ needWhat(n) }} <code>{{ n.name }}</code><template v-if="n.file"> ({{ n.file }})</template>:</span>
          <template v-if="n.dynamic">
            <span class="dim">named by a variable set while the run goes: known only when the step runs, so the page cannot gather it (the step reads it from the bundle).</span>
          </template>
          <template v-else-if="n.stored">
            <span class="ok mono">{{ n.stored }}</span>
            <label class="file">replace…<input type="file" :disabled="active" @change="pickNeed(n, $event)" /></label>
            <button class="mini" title="forget it" :disabled="active" @click="forgetNeed(n)">✕</button>
          </template>
          <template v-else>
            <span v-if="n.published || n.url">fetched when the run starts</span>
            <span v-else class="bad">needed, not in this browser</span>
            <label class="file pick">{{ n.published || n.url ? "or choose the file…" : "choose the file…" }}<input type="file" :disabled="active" @change="pickNeed(n, $event)" /></label>
            <span class="dim">{{ n.published ? "The model's published image, fetched and checked as the firmware panel does it." : n.url ? `Fetched from ${n.url}${n.sha256 ? " and checked against its pinned SHA-256" : ""}; a host that does not allow this page (CORS) needs the file chosen instead.` : "The page has no files: choose it." }} A file chosen stays in this browser.</span>
          </template>
        </div>
        <span v-if="needError" class="bad">{{ needError }}</span>
        <p v-if="needsError" class="note bad needs-error">{{ needsError }}</p>
        <p v-if="t.kind === 'wasm' && item.hostSteps" class="note bad">This scenario starts host tools or opens a bridge: run it with a local <code>wltemu serve</code> or <code>wltemu script</code>.</p>

        <p v-if="item.error" class="note bad mono">{{ item.error }}</p>

        <template v-if="model">
          <DeviceFace :model="model" :frame="frame" class="watch" />
          <EntropyLeds v-if="run?.entropy" :key="model.id" :sources="model.entropy" :counts="run.entropy" />
        </template>
        <p v-else-if="modelId" class="dim">{{ modelId }}: not in this build's catalog</p>

        <div v-if="run" class="progress mono dim">
          <span>{{ run.phase === "preparing" || run.phase === "starting" ? "preparing (fetching firmware, booting)…" : `${stepCount.done}/${stepCount.all} steps` }}</span>
          <span>{{ (run.virtualMs / 1000).toFixed(2) }} s virtual</span>
          <span v-if="run.resumed" class="resumed" :title="`the steps up to line ${run.resumed.line} were not run: their results are the ones the run that kept the prefix state had`">resumed from checkpoint {{ run.resumed.checkpoint }} at {{ (run.resumed.atMs / 1000).toFixed(2) }} s</span>
          <span v-if="run.image">image {{ run.image }}</span>
          <span v-if="run.seed">seed {{ run.seed }}</span>
          <span
            v-if="run.engine"
            class="engine-ran"
            :class="{ fallback: run.engine.note }"
            :data-engine="run.engine.running"
            :title="run.engine.note ? `the ${ENGINE_NAMES[run.engine.asked]} was asked for; not available: ${run.engine.note}` : 'the engine the run\'s cores ran on'"
          >on {{ ENGINE_NAMES[run.engine.running] }}</span>
          <span v-if="run.done?.wallMs !== undefined">{{ (run.done.wallMs / 1000).toFixed(1) }} s wall</span>
        </div>

        <div v-if="run?.steps.length" class="runbody" :class="{ split: hasWire }">
        <ol ref="stepsEl" class="steps mono">
          <li v-for="s in run.steps" :key="s.index" :data-s="s.state" :class="{ on: s.index === run.current && active, kept: s.kept }">
            <span class="mark"></span>
            <span class="ln">{{ s.line }}</span>
            <span class="src">{{ s.source }}<span v-if="s.passes > 1" class="dim"> ×{{ s.passes }}</span></span>
            <span class="at">{{ s.atMs !== null ? `${s.atMs} ms` : "" }}</span>
            <div v-if="s.error" class="err">{{ s.error }}</div>
          </li>
        </ol>
        <div v-if="hasWire" class="wirepane">
          <div class="sub">trezor wire · {{ run.wire.length }}</div>
          <WireLog :entries="run.wire" lines class="wirelog" />
        </div>
        </div>
      </template>
      <p v-else-if="t.available && !list.length && !listError" class="dim">No scenarios.<template v-if="t.kind === 'server'"> Start the server with <code>--scenarios DIR</code>.</template></p>
    </section>

    <aside class="side">
      <div class="panel">
        <h3>log</h3>
        <div ref="logEl" class="console tall">
          <div v-if="!run?.log.length" class="line muted">host output, <code>show</code> and <code>diag</code> lines appear here</div>
          <div v-for="(l, i) in run?.log ?? []" :key="i" class="line" :class="l.kind">
            <span v-if="l.proc" class="t">[{{ l.proc }}]</span>{{ l.text }}
          </div>
        </div>
      </div>

      <div class="panel">
        <h3>data</h3>
        <template v-if="run?.checks.length">
          <div class="sub">checks</div>
          <ul class="checks mono">
            <li v-for="(c, i) in run.checks" :key="i" :class="c.ok ? 'ok' : 'bad'">
              <span class="mark">{{ c.ok ? "✓" : "✗" }}</span>
              <span v-if="c.line" class="ln">{{ c.line }}</span>
              <span class="txt">{{ c.text }}<span v-if="c.error" class="err"><br />{{ c.error }}</span></span>
            </li>
          </ul>
        </template>
        <div class="sub">variables</div>
        <table v-if="run?.vars.length" class="vars mono">
          <tr v-for="[n, v] in run.vars" :key="n"><td>{{ n }}</td><td>{{ v }}</td></tr>
        </table>
        <p v-else class="dim">none yet (<code>capture</code>, <code>env</code>)</p>

        <div class="sub">files</div>
        <div v-if="run?.files.length" class="files">
          <a v-for="f in run.files" :key="f.name" :href="fileUrl(f)" target="_blank" rel="noopener" class="file" :title="`${f.name}, ${f.bytes} bytes`">
            <img v-if="f.name.endsWith('.png')" :src="fileUrl(f)" :alt="f.name" />
            <span class="mono">{{ f.name }}</span>
          </a>
        </div>
        <p v-else class="dim">none yet (<code>png</code>, <code>card get</code>)</p>

        <template v-if="run?.done">
          <div class="sub">report</div>
          <p class="verdict-line"><span class="verdict" :data-v="verdict">{{ verdict }}</span>
            <span v-if="run.done.finalHash" class="dim mono">final screen {{ run.done.finalHash }}</span></p>
          <p v-if="run.done.failure" class="mono failure">line {{ run.done.failure.line }}: {{ run.done.failure.source }}<br /><span class="err">{{ run.done.failure.error }}</span></p>
          <p v-else-if="run.done.error" class="mono failure err">{{ run.done.error }}</p>
          <details v-if="report">
            <summary>report.json <a :href="reportUrl" :download="`${name(run.path)}.report.json`" @click.stop>download</a></summary>
            <pre class="json">{{ report }}</pre>
          </details>
        </template>
      </div>

      <div v-if="source" class="panel">
        <details>
          <summary><h3 class="inline">source</h3></summary>
          <pre class="json">{{ source }}</pre>
        </details>
      </div>
    </aside>
  </main>
</template>

<style scoped>
.rail-head { display: flex; justify-content: space-between; align-items: center; padding: 0 0 8px; }
.vendor { font: 600 11px/1 var(--mono); letter-spacing: .12em; text-transform: uppercase; color: var(--dim); padding: 0 10px 8px; }
.rail-head .vendor { padding-bottom: 0; }
.group { margin-bottom: 14px; }
.item { display: flex; align-items: center; gap: 6px; width: 100%; text-align: left; padding: 6px 10px; border-radius: 6px; }
.item .name { flex: 1; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.item:hover { background: var(--raise); }
.item.on { background: var(--raise); box-shadow: inset 2px 0 0 var(--accent); }
.item.broken .name { color: var(--dim); text-decoration: line-through; }
.tagm { font: 600 9px/1 var(--mono); letter-spacing: .08em; text-transform: uppercase; padding: 3px 5px; border-radius: 3px; border: 1px solid var(--line); color: var(--dim); }
.tagm.bad, .bad { color: var(--bad); }
.note { font-size: 12px; padding: 0 10px; }
.mini { padding: 2px 7px; border-radius: 4px; color: var(--dim); }
.mini:hover { color: var(--fg); background: var(--raise); }

.actions { margin-left: auto; display: flex; align-items: baseline; gap: 10px; }
.rate { font-size: 12px; color: var(--accent); }
.go { font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; padding: 5px 10px; border-radius: 4px; background: var(--accent); color: #000; }
.verdict { font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; padding: 5px 8px; border-radius: 4px; background: var(--raise); color: var(--dim); }
.verdict[data-v="passed"] { color: var(--ok); }
.verdict[data-v="failed"] { color: var(--bad); }
.verdict[data-v="running"], .verdict[data-v="preparing"] { color: var(--accent); }

.fontbox { display: flex; flex-wrap: wrap; gap: 6px 10px; align-items: baseline; align-self: stretch; font-size: 12px; padding: 8px 10px; border: 1px solid var(--line); border-radius: 6px; }
.fontbox.missing { border-color: #ff5c5c55; background: #ff5c5c0d; }
.fontbox .ok { color: var(--ok); }
.fontbox .file { position: relative; cursor: pointer; text-decoration: underline dotted; color: var(--accent); }
.fontbox .file input { position: absolute; inset: 0; opacity: 0; width: 100%; cursor: pointer; }
.fontbox .dim { flex-basis: 100%; }
.opts { display: flex; flex-wrap: wrap; gap: 10px 16px; align-items: center; align-self: stretch; font-size: 12px; color: var(--dim); }
.opts label { display: flex; align-items: center; gap: 6px; }
.opts input, .opts select { background: var(--raise); border: 1px solid var(--line); border-radius: 4px; color: var(--fg); padding: 4px 6px; font-size: 12px; }
.opts input { width: 170px; }
.opts input.seed { width: 120px; }
.opts .file { position: relative; cursor: pointer; text-decoration: underline dotted; }
.opts .file input { position: absolute; inset: 0; opacity: 0; width: 100%; cursor: pointer; }

.watch :deep(.keypad), .watch :deep(.buttons), .watch :deep(.keyboard) { pointer-events: none; opacity: .55; }
.progress .resumed { color: var(--accent); }
.progress .engine-ran[data-engine="jit"] { color: var(--accent); }
.progress .engine-ran.fallback { color: var(--warn); }
.steps li.kept .src { opacity: .7; }
.steps li.kept .mark { opacity: .55; }
.statebox select { background: var(--raise); border: 1px solid var(--line); border-radius: 4px; color: var(--fg); padding: 3px 6px; font-size: 12px; }
.progress { display: flex; flex-wrap: wrap; gap: 6px 18px; align-self: stretch; font-size: 12px; }

.runbody { align-self: stretch; display: grid; grid-template-columns: 1fr; gap: 14px; }
.runbody.split { grid-template-columns: minmax(0, 1fr) minmax(0, 1fr); }
@media (max-width: 1400px) { .runbody.split { grid-template-columns: 1fr; } }
.wirepane { display: flex; flex-direction: column; min-width: 0; }
.wirepane .sub { margin: 0 0 6px; font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--dim); }
.wirelog { max-height: 360px; }
.checks { list-style: none; margin: 0; padding: 0; font-size: 12px; }
.checks li { display: grid; grid-template-columns: 14px auto 1fr; gap: 6px; padding: 5px 8px; margin-bottom: 4px; border-radius: 5px; word-break: break-word; }
.checks li.ok { background: #3ccf8e12; border: 1px solid #3ccf8e40; }
.checks li.bad { background: #ff5c5c12; border: 1px solid #ff5c5c55; }
.checks .ok .mark { color: var(--ok); }
.checks .bad .mark { color: var(--bad); }
.checks .ln { color: #4b5263; }
.checks .err { color: var(--bad); }
.console .check { color: var(--ok); }
.steps { align-self: stretch; list-style: none; margin: 0; padding: 0; max-height: 360px; overflow: auto; border: 1px solid var(--line); border-radius: 8px; font-size: 12px; }
.steps li { display: grid; grid-template-columns: 14px 34px 1fr auto; gap: 8px; align-items: baseline; padding: 4px 10px; border-bottom: 1px solid #1a1e26; }
.steps li:last-child { border-bottom: 0; }
.steps li.on { background: #ffb20012; }
.steps .ln { color: #4b5263; text-align: right; }
.steps .src { white-space: pre-wrap; word-break: break-word; }
.steps .at { color: var(--dim); }
.steps .mark { width: 8px; height: 8px; border-radius: 50%; background: var(--line); align-self: center; }
.steps [data-s="running"] .mark { background: var(--accent); box-shadow: 0 0 6px var(--accent); }
.steps [data-s="passed"] .mark { background: var(--ok); }
.steps [data-s="failed"] .mark { background: var(--bad); }
.steps [data-s="pending"] .src { color: var(--dim); }
.steps .err, .err { grid-column: 3 / 5; color: var(--bad); white-space: pre-wrap; word-break: break-word; }

.console.tall { max-height: 320px; min-height: 120px; white-space: pre-wrap; word-break: break-word; }
.console .output { color: #b9c2d3; }
.console .proc { color: var(--accent); }

.vars { width: 100%; border-collapse: collapse; font-size: 12px; }
.vars td { padding: 3px 6px; border-bottom: 1px solid var(--line); vertical-align: top; word-break: break-all; }
.vars td:first-child { color: var(--accent); white-space: nowrap; word-break: normal; }
.files { display: grid; grid-template-columns: repeat(auto-fill, minmax(130px, 1fr)); gap: 10px; }
.files .file { display: flex; flex-direction: column; gap: 4px; text-decoration: none; font-size: 11px; color: var(--dim); }
.files img { width: 100%; image-rendering: pixelated; border: 1px solid var(--line); border-radius: 4px; background: #000; }
.verdict-line { display: flex; gap: 10px; align-items: center; }
.failure { font-size: 12px; }
details summary { cursor: pointer; font-size: 12px; color: var(--dim); }
details summary a { margin-left: 8px; color: var(--accent); }
h3.inline { display: inline; }
.json { max-height: 320px; overflow: auto; font: 11px/1.5 var(--mono); background: #08090c; border: 1px solid var(--line); border-radius: 6px; padding: 8px; white-space: pre-wrap; word-break: break-word; }
</style>
