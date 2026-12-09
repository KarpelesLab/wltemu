<script setup>
// Save states (src/wallet/state.rs): save the running wallet to a
// `.wltstate` file and to this browser's list, and continue from one later.
// A state belongs to one model and one firmware image; the emulator refuses
// it anywhere else, and this panel re-opens the image first when the
// browser kept it.
import { onMounted, ref, watch } from "vue";
import { allFiles, allImages, allPrefixes, allStates, clearPrefixes, deleteFile, deleteImage, deleteState, downloadBytes, estimate, getImage, getState, listStates, pruneImages, putImage, putState } from "../states.js";

const props = defineProps({
  model: Object,
  backend: Object,
  // A wallet is open (and so can be saved).
  live: Boolean,
  // The image the open wallet runs: `{name, bytes, boot}` when the page
  // holds its bytes, `{name, remote}` for a published one a local server
  // fetched (App.vue's onImage: the server fetches it again to re-open it).
  image: Object,
  // Open `{name, bytes, boot}` or `{name, remote}` as onImage does;
  // resolves true when it runs.
  reopen: Function,
});
const emit = defineEmits(["log", "loaded"]);

const saved = ref([]);
const name = ref("");
const busy = ref(false);
const dragging = ref(false);

async function refresh() {
  try {
    saved.value = await listStates(props.model.id);
  } catch (e) {
    saved.value = [];
    emit("log", `saved states: ${e.message}`, "warn");
  }
}
onMounted(async () => {
  await refresh();
  // Images an earlier page kept beside states since deleted.
  const n = await pruneImages().catch(() => 0);
  if (n) emit("log", `dropped ${n} firmware image(s) no saved state needs any more`);
});
watch(() => props.model.id, refresh);

// The storage view: everything this browser keeps for the page, all models.
const storage = ref(null);

async function refreshStorage() {
  if (!storage.value) return;
  try {
    const [states, images, prefixes, files, est] = await Promise.all([allStates(), allImages(), allPrefixes(), allFiles(), estimate()]);
    storage.value = { states, images, prefixes, files, est };
  } catch (e) {
    emit("log", `storage: ${e.message}`, "warn");
  }
}

async function toggleStorage() {
  storage.value = storage.value ? null : { states: [], images: [], prefixes: [], files: [], est: null };
  await refreshStorage();
}

async function forgetState(s) {
  await deleteState(s.id);
  await Promise.all([refresh(), refreshStorage()]);
}

async function forgetPrefixes() {
  const n = storage.value?.prefixes.length ?? 0;
  await clearPrefixes();
  emit("log", `dropped ${n} prefix state(s): scenario runs start from the beginning again`);
  await refreshStorage();
}

async function forgetFile(f) {
  await deleteFile(f.key);
  await refreshStorage();
}

async function forgetImage(i) {
  await deleteImage(i.image);
  await refreshStorage();
}

function kib(n) {
  return n >= 1 << 20 ? `${(n / (1 << 20)).toFixed(1)} MiB` : `${Math.max(1, Math.round(n / 1024))} KiB`;
}

function sum(list) {
  return list.reduce((n, x) => n + x.size, 0);
}

function stamp() {
  return new Date().toISOString().slice(0, 19).replace("T", " ");
}

function fileName(n) {
  return `${n.replace(/[^\w.-]+/g, "_")}.wltstate`;
}

async function save() {
  busy.value = true;
  try {
    const bytes = await props.backend.saveState();
    const info = await props.backend.stateInfo(bytes);
    const n = name.value.trim() || `${props.model.id} ${stamp()}`;
    downloadBytes(fileName(n), bytes);
    try {
      await putState({ name: n, model: info.model, image: info.image, bytes });
      if (props.image?.remote) await putImage({ image: info.image, name: props.image.name, bytes: null, boot: null, remote: { ...props.image.remote } });
      else if (props.image) await putImage({ image: info.image, name: props.image.name, bytes: props.image.bytes, boot: props.image.boot ?? null });
    } catch (e) {
      emit("log", `the state downloaded but this browser did not keep it: ${e.message}`, "warn");
    }
    emit("log", `saved state "${n}" (${bytes.length.toLocaleString()} bytes)`);
    name.value = "";
    await Promise.all([refresh(), refreshStorage()]);
  } catch (e) {
    emit("log", `save state: ${e.message}`, "error");
  } finally {
    busy.value = false;
  }
}

// Load `bytes`: on the open wallet if it fits, else on the image it was
// taken on, re-opened from this browser's copy.
async function load(bytes, label) {
  busy.value = true;
  try {
    const info = await props.backend.stateInfo(bytes);
    if (info.model !== props.model.id) {
      throw new Error(`it is a state of a ${info.model}; select that model first`);
    }
    if (info.fits !== true) {
      const img = await getImage(info.image).catch(() => null);
      if (!img) throw new Error(info.why ?? "open the firmware image it was taken on first");
      emit("log", `${label}: re-opening ${img.name}, the image it was taken on`);
      const again = img.remote ? { name: img.name, remote: img.remote } : { name: img.name, bytes: img.bytes, boot: img.boot ?? undefined };
      if (!(await props.reopen(again))) return;
    }
    await props.backend.loadState(bytes);
    emit("log", `continued from ${label}`);
    emit("loaded");
  } catch (e) {
    emit("log", `load state ${label}: ${e.message}`, "error");
  } finally {
    busy.value = false;
  }
}

async function loadSaved(s) {
  const full = await getState(s.id);
  if (full) await load(full.bytes, `"${s.name}"`);
}

async function downloadSaved(s) {
  const full = await getState(s.id);
  if (full) downloadBytes(fileName(s.name), full.bytes);
}

async function remove(s) {
  await deleteState(s.id);
  await Promise.all([refresh(), refreshStorage()]);
}

async function onFile(file) {
  if (file) await load(new Uint8Array(await file.arrayBuffer()), file.name);
}

function when(t) {
  return new Date(t).toLocaleString();
}
</script>

<template>
  <section class="panel states">
    <div class="head">
      <h3>Save state</h3>
      <button class="ghost" :class="{ on: storage }" title="what this browser keeps: states and firmware images" @click="toggleStorage">storage</button>
    </div>
    <div class="row">
      <input v-model="name" class="name" :placeholder="`${model.id} <time>`" :disabled="!live || busy" @keydown.enter="save" />
      <button class="act" :disabled="!live || busy" @click="save">save</button>
    </div>
    <p v-if="!live" class="dim note">Boot a firmware image to save its state.</p>

    <label
      class="drop"
      :class="{ over: dragging }"
      @dragover.prevent="dragging = true"
      @dragleave="dragging = false"
      @drop.prevent="dragging = false; onFile($event.dataTransfer.files[0])"
    >
      <input type="file" accept=".wltstate" hidden @change="onFile($event.target.files[0]); $event.target.value = ''" />
      load a <code>.wltstate</code> file
    </label>

    <template v-if="saved.length">
      <div class="sub">kept in this browser</div>
      <ul class="list">
        <li v-for="s in saved" :key="s.id">
          <div class="what">
            <span class="n">{{ s.name }}</span>
            <span class="dim mono">{{ when(s.created) }} · {{ (s.size / 1024).toFixed(0) }} KiB</span>
          </div>
          <button class="act" :disabled="busy" title="continue from this state" @click="loadSaved(s)">load</button>
          <button class="ghost" title="download the .wltstate file" @click="downloadSaved(s)">↓</button>
          <button class="ghost" title="forget it" @click="remove(s)">×</button>
        </li>
      </ul>
    </template>

    <div v-if="storage" class="storage">
      <div class="sub">kept in this browser, all models</div>
      <p class="dim note">
        {{ storage.states.length }} state(s), {{ kib(sum(storage.states)) }} · {{ storage.images.length }} image(s), {{ kib(sum(storage.images)) }}
        <template v-if="storage.est"> · the browser counts {{ kib(storage.est.usage) }} of {{ kib(storage.est.quota) }} for this page</template>
      </p>
      <ul class="states">
        <li v-for="s in storage.states" :key="s.id">
          <div class="what">
            <span class="n">{{ s.name }}</span>
            <span class="dim mono">{{ s.model }} · {{ kib(s.size) }}</span>
          </div>
          <button class="ghost del" title="delete this state" @click="forgetState(s)">×</button>
        </li>
      </ul>
      <div class="sub">firmware images kept for them</div>
      <p v-if="!storage.images.length" class="dim note">none</p>
      <ul class="images">
        <li v-for="i in storage.images" :key="i.image">
          <div class="what">
            <span class="n">{{ i.name }}</span>
            <span class="dim mono">{{ i.remote ? "fetched by the server" : kib(i.size) }} · {{ i.refs }} state(s)</span>
          </div>
          <button class="ghost del" :title="i.refs ? 'delete it: its states then load only while it is open' : 'delete it'" @click="forgetImage(i)">×</button>
        </li>
      </ul>
      <div class="sub">prefix states of scenario runs</div>
      <div class="prefixes">
        <p class="dim note">
          <template v-if="storage.prefixes.length">{{ storage.prefixes.length }} kept, {{ kib(sum(storage.prefixes)) }}: runs that reach a <code>checkpoint</code> another run kept resume there</template>
          <template v-else>none (kept at a scenario's <code>checkpoint</code>)</template>
        </p>
        <button v-if="storage.prefixes.length" class="ghost clear" title="forget them: the next runs start from the beginning" @click="forgetPrefixes">clear</button>
      </div>
      <div class="sub">files chosen for scenario runs</div>
      <p v-if="!storage.files.length" class="dim note">none (images, resource packages, includes, the files steps read)</p>
      <ul class="files">
        <li v-for="f in storage.files" :key="f.key">
          <div class="what">
            <span class="n">{{ f.label }}</span>
            <span class="dim mono">{{ f.key }} · {{ kib(f.size) }}</span>
          </div>
          <button class="ghost del" title="forget it: the run fetches it, or asks for it again" @click="forgetFile(f)">×</button>
        </li>
      </ul>
    </div>
  </section>
</template>

<style scoped>
.row { display: flex; gap: 6px; }
.name { flex: 1; min-width: 0; background: var(--raise); border: 1px solid var(--line); border-radius: 5px; color: var(--fg); font: 12px var(--mono); padding: 6px 8px; }
.act { font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; padding: 6px 10px; border-radius: 5px; border: 1px solid var(--line); color: var(--accent); }
.act:hover:not(:disabled) { border-color: var(--accent); }
.act:disabled { opacity: .45; cursor: default; }
.note { margin: 8px 0 0; font-size: 12px; }
.drop { display: block; margin-top: 10px; padding: 10px; text-align: center; font-size: 12px; color: var(--dim); border: 1px dashed var(--line); border-radius: 6px; cursor: pointer; }
.drop.over, .drop:hover { color: var(--fg); border-color: var(--accent); }
.list { list-style: none; margin: 0; padding: 0; }
.list li { display: flex; align-items: center; gap: 6px; padding: 6px 0; border-top: 1px solid var(--line); }
.what { flex: 1; min-width: 0; display: flex; flex-direction: column; }
.what .n { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.what .mono { font-size: 11px; }
.ghost { color: var(--dim); padding: 4px 6px; }
.ghost:hover, .ghost.on { color: var(--fg); }
.head { display: flex; justify-content: space-between; align-items: baseline; }
.head h3 { margin-bottom: 12px; }
.head .ghost { font: 10px var(--mono); letter-spacing: .08em; text-transform: uppercase; }
.prefixes { display: flex; align-items: baseline; gap: 6px; }
.prefixes .note { flex: 1; }
.prefixes .clear { font: 10px var(--mono); letter-spacing: .08em; text-transform: uppercase; }
.storage ul { list-style: none; margin: 0; padding: 0; }
.storage li { display: flex; align-items: center; gap: 6px; padding: 5px 0; border-top: 1px solid var(--line); font-size: 12px; }
</style>
