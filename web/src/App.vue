<script setup>
import { computed, onMounted, ref, shallowRef, watch } from "vue";
import { connect } from "./backend.js";
import ModelList from "./components/ModelList.vue";
import DeviceFace from "./components/DeviceFace.vue";
import FirmwarePanel from "./components/FirmwarePanel.vue";
import HardwareSheet from "./components/HardwareSheet.vue";
import EntropyLeds from "./components/EntropyLeds.vue";

const backend = shallowRef(null);
const version = ref("");
const models = ref([]);
const selectedId = ref(new URLSearchParams(location.search).get("model") ?? "");
const log = ref([]);
const loadError = ref("");
// Wallet::entropy counters, one per catalog entropy source; null while no
// machine runs. Polled once per animation frame by the run loop.
const entropy = ref(null);

const model = computed(() => models.value.find((m) => m.id === selectedId.value) ?? null);

function say(text, kind = "info") {
  log.value.unshift({ at: new Date().toLocaleTimeString(), text, kind });
  log.value.length = Math.min(log.value.length, 200);
}

onMounted(async () => {
  try {
    backend.value = await connect();
    version.value = await backend.value.version();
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
  entropy.value = null;
  const u = new URL(location.href);
  u.searchParams.set("model", id);
  history.replaceState(null, "", u);
});

async function onImage({ name, bytes }) {
  if (!model.value) return;
  say(`${name}: ${bytes.length.toLocaleString()} bytes`);
  const report = await backend.value.inspect(bytes);
  if (report.error) {
    say(`${name}: ${report.error}`, "error");
    return report;
  }
  const res = await backend.value.open(model.value.id, bytes);
  if (res.error) say(`${model.value.name}: ${res.error}`, res.error.startsWith("not implemented") ? "warn" : "error");
  else say(`${model.value.name}: running`);
  return report;
}

function onInput(ev) {
  say(`input ${ev} — no machine running yet`, "muted");
}
</script>

<template>
  <div class="shell">
    <header class="bar">
      <div class="brand">
        <span class="logo">wlt<b>emu</b></span>
        <span class="tag">hardware wallet emulator</span>
      </div>
      <div class="meta">
        <span v-if="backend" class="pill" :class="backend.kind">{{ backend.kind === "wasm" ? "in-browser" : "local server" }}</span>
        <span v-if="version" class="dim">v{{ version }}</span>
        <a class="dim" href="https://github.com/KarpelesLab/wltemu" target="_blank" rel="noopener">source</a>
      </div>
    </header>

    <div v-if="loadError" class="fatal">
      <h2>The emulator did not load</h2>
      <p>{{ loadError }}</p>
      <p class="dim">Building locally? <code>wltemu.wasm</code> goes in <code>web/public/</code> — see web/README.md.</p>
    </div>

    <main v-else class="grid">
      <ModelList class="rail" :models="models" v-model="selectedId" />

      <section class="stage">
        <template v-if="model">
          <div class="stage-head">
            <h1>{{ model.name }}</h1>
            <span class="dim mono">{{ model.internal }} · {{ model.year }}</span>
            <span class="status" :data-s="model.status">{{ model.status }}</span>
          </div>
          <DeviceFace :model="model" @input="onInput" />
          <EntropyLeds :key="model.id" :sources="model.entropy" :counts="entropy" />
          <div class="console">
            <div v-for="(l, i) in log" :key="i" class="line" :class="l.kind">
              <span class="t">{{ l.at }}</span>{{ l.text }}
            </div>
          </div>
        </template>
      </section>

      <aside class="side">
        <template v-if="model">
          <FirmwarePanel :model="model" :key="model.id" :on-image="onImage" @log="say" />
          <HardwareSheet :model="model" />
        </template>
      </aside>
    </main>
  </div>
</template>
