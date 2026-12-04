<script setup>
import { onMounted, ref } from "vue";
import { download, listVersions } from "../firmware.js";

const props = defineProps({ model: Object, onImage: Function });
const emit = defineEmits(["log"]);

const versions = ref([]);
const listError = ref("");
const loading = ref(true);
const busy = ref("");
const report = ref(null);
const dragging = ref(false);

onMounted(async () => {
  try {
    versions.value = await listVersions(props.model);
  } catch (e) {
    listError.value = e.message;
  } finally {
    loading.value = false;
  }
});

async function use(name, bytes) {
  report.value = (await props.onImage({ name, bytes })) ?? null;
}

async function fetchVersion(v) {
  if (!v.browser) {
    window.open(v.url, "_blank", "noopener");
    emit("log", `${v.label}: this source cannot be fetched by the page — drop the downloaded file here`, "warn");
    return;
  }
  busy.value = v.label;
  try {
    await use(`${props.model.internal} ${v.label}`, await download(v.url));
  } catch (e) {
    emit("log", `${v.label}: ${e.message}`, "error");
  } finally {
    busy.value = "";
  }
}

async function onFile(file) {
  if (file) await use(file.name, new Uint8Array(await file.arrayBuffer()));
}

function hex(n) {
  return "0x" + n.toString(16).padStart(8, "0");
}
</script>

<template>
  <section class="panel">
    <h3>Firmware</h3>

    <label
      class="drop"
      :class="{ over: dragging }"
      @dragover.prevent="dragging = true"
      @dragleave="dragging = false"
      @drop.prevent="dragging = false; onFile($event.dataTransfer.files[0])"
    >
      <input type="file" hidden @change="onFile($event.target.files[0])" />
      Drop an image here, or <u>choose a file</u>
      <span class="dim">.dfu · .bin — stays in your browser</span>
    </label>

    <div v-if="report && !report.error" class="report mono">
      <template v-if="report.format === 'dfuse'">
        DfuSe · {{ report.elements.length }} element(s)
        <div v-for="(e, i) in report.elements" :key="i" class="dim">{{ hex(e.address) }} · {{ e.size.toLocaleString() }} B</div>
      </template>
      <template v-else>
        {{ report.magic }} ({{ report.shape }}) · {{ report.version ?? "no version" }} · {{ report.model ?? "untagged" }}
        <div class="dim">code {{ report.codeLen.toLocaleString() }} B at +{{ report.codeOffset }}</div>
      </template>
    </div>

    <div class="sub">Published versions</div>
    <div v-if="loading" class="dim">loading…</div>
    <div v-else-if="listError" class="err">{{ listError }}</div>
    <div v-else-if="!versions.length" class="dim">none found</div>
    <ul v-else class="versions">
      <li v-for="v in versions" :key="v.url">
        <button :disabled="!!busy" @click="fetchVersion(v)">
          <span class="mono">{{ v.label }}</span>
          <span class="dim">{{ busy === v.label ? "fetching…" : v.date || v.note || "" }}</span>
          <span v-if="!v.browser" class="ext" title="opens the download; then drop the file above">↗</span>
        </button>
      </li>
    </ul>
  </section>
</template>

<style scoped>
.drop { display: flex; flex-direction: column; gap: 4px; padding: 16px; border: 1px dashed var(--line); border-radius: 8px; cursor: pointer; text-align: center; font-size: 13px; }
.drop.over, .drop:hover { border-color: var(--accent); background: #ffb2000a; }
.drop .dim { font-size: 11px; }
.report { margin-top: 10px; padding: 10px; border-radius: 6px; background: var(--raise); font-size: 12px; line-height: 1.6; }
.versions { list-style: none; margin: 0; padding: 0; max-height: 340px; overflow: auto; }
.versions button { display: flex; width: 100%; gap: 10px; align-items: baseline; padding: 5px 8px; border-radius: 5px; color: var(--fg); text-align: left; }
.versions button:hover:not(:disabled) { background: var(--raise); }
.versions .dim { margin-left: auto; font-size: 11px; }
.ext { color: var(--accent); }
.err { color: var(--bad); font-size: 12px; }
</style>
