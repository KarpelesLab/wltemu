<script setup>
import { onMounted, ref } from "vue";
import { bootCode, download, linkVersion, listVersions, needsBootCode, sourceLabel } from "../firmware/index.js";

const props = defineProps({ model: Object, backend: Object, onImage: Function });
const emit = defineEmits(["log"]);

// One list per firmware source the model has (vendor first, then e.g. CatCard).
// `remote`: listed, and fetched on demand, by the local server
// (`wltemu serve`, src/serve/firmware.rs) rather than by this page.
const sources = ref(
  props.model.firmware.map((src, index) => ({ src, index, title: sourceLabel(src), versions: [], error: "", loading: true, remote: false })),
);
const busy = ref("");
const report = ref(null);
const dragging = ref(false);

/**
 * The server's lists, when connected to one that fetches firmware: true if
 * it answered (a source that failed there shows its error). Otherwise the
 * page fetches for itself.
 */
async function serverLists() {
  if (!props.backend?.firmwareList) return false;
  let lists;
  try {
    lists = await props.backend.firmwareList(props.model.id);
  } catch (e) {
    emit("log", `the server does not fetch firmware (${e.message}); fetching in the browser`, "warn");
    return false;
  }
  sources.value.forEach((s, i) => {
    const l = lists[i] ?? { error: "the server listed nothing" };
    s.remote = true;
    s.error = l.error ?? "";
    s.versions = (l.versions ?? []).map((v) => ({ ...v, url: `server:${i}/${v.file}` }));
    for (const w of l.warnings ?? []) emit("log", `${s.title}: ${w}`, "warn");
    s.loading = false;
  });
  return true;
}

onMounted(async () => {
  if (!(await serverLists())) {
    await Promise.all(
      sources.value.map(async (s) => {
        try {
          s.versions = await listVersions(props.model, s.src);
        } catch (e) {
          s.error = e.message;
        } finally {
          s.loading = false;
        }
      }),
    );
  }
  // `?version=4.1.9` boots that published version (the first source that has
  // it, so the vendor's own before CatCard), so a link can open a running
  // device. Only listed, checksummed versions: never an arbitrary URL. A
  // plain Coldcard Mk4/Mk5/Q build opens as its release's factory build, as
  // the list steers (linkVersion), over the server's list or the page's own.
  const want = new URLSearchParams(location.search).get("version");
  if (!want) return;
  for (const s of sources.value) {
    const v = linkVersion(s.versions, want);
    if (!v) continue;
    if (v.label !== want) emit("log", `version ${want}: opening ${v.label}, which carries the bootloader the plain build needs in flash`, "info");
    else if (v.needsFactory) emit("log", `version ${want} carries no bootloader and this release has no factory build: it boots only on a bootloader a factory image left in flash`, "warn");
    return fetchVersion(s, v);
  }
  emit("log", `version ${want} is not published for ${props.model.name}`, "warn");
});

async function use(name, bytes, boot) {
  report.value = (await props.onImage({ name, bytes, boot })) ?? null;
}

async function fetchVersion(s, v) {
  const title = s.title;
  busy.value = v.url;
  // A release that needs its stock boot code boots on what `bootloader auto`
  // means for it, as in a scenario: the bootloader a Model T release's
  // manifest names, a KeepKey's bootstrap, bootloader and variant.
  const needsBoot = needsBootCode(props.model, s.src);
  try {
    if (s.remote) {
      // The server downloads into its cache, checks, and keeps the bytes for
      // `openStaged`: nothing travels through this page.
      const r = await props.backend.firmwareFetch(props.model.id, s.index, v.file, needsBoot);
      emit("log", `${title} ${r.label}${r.note ? ` (${r.note})` : ""}: ${r.verified ? "SHA-256 verified" : "no published checksum, unverified"} (fetched by the server)`, r.verified ? "info" : "warn");
      if (r.boot) {
        if (props.model.vendor === "keepkey") emit("log", `${r.boot.file}: KeepKey's boot code for ${r.label} (SHA-256 verified)`, "info");
        else if (r.boot.verified) emit("log", `${r.boot.file}: the stock bootloader (SHA-256 verified)`, "info");
        else emit("log", `${r.boot.file}: the bootloader ${r.label} names (unverified: no published checksum)`, "warn");
      }
      const remote = { source: s.index, file: v.file, bootloader: needsBoot };
      report.value = (await props.onImage({ name: `${title} ${r.label}`, remote, staged: r })) ?? null;
      return;
    }
    const bytes = await download(v);
    emit("log", `${title} ${v.label}${v.note ? ` (${v.note})` : ""}: ${v.sha256 ? "SHA-256 verified" : "no published checksum, unverified"}`, v.sha256 ? "info" : "warn");
    let boot;
    if (needsBoot && (props.model.vendor === "keepkey" || props.backend?.bootloaderAuto)) {
      boot = await bootCode(props.model, v, props.backend, (text, level) => emit("log", text, level));
    }
    await use(`${title} ${v.label}`, bytes, boot);
  } catch (e) {
    emit("log", `${v.label}: ${e.message}`, "error");
  } finally {
    busy.value = "";
  }
}

// An image that carries no bootloader runs on the one an earlier image of
// this model left in flash, as on a device (wallet::BootMemory); ticked, it
// boots directly instead.
const direct = ref(false);

// Several files at once are one image, concatenated in the order given: a
// Ledger Nano S takes its images that way (its MCU flash, its SE user
// flash, optionally the ST31 ROM and system area) and the board tells them
// apart by their shape (src/wallet/ledger.rs).
async function onFiles(list) {
  const files = [...(list ?? [])];
  if (!files.length) return;
  const parts = await Promise.all(files.map(async (f) => new Uint8Array(await f.arrayBuffer())));
  const bytes = new Uint8Array(parts.reduce((n, p) => n + p.length, 0));
  parts.reduce((at, p) => (bytes.set(p, at), at + p.length), 0);
  await use(files.map((f) => f.name).join(" + "), bytes, direct.value ? new Uint8Array(0) : undefined);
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
      @drop.prevent="dragging = false; onFiles($event.dataTransfer.files)"
    >
      <input type="file" hidden multiple @change="onFiles($event.target.files); $event.target.value = ''" />
      Drop an image here, or <u>choose a file</u>
      <span v-if="model.vendor === 'ledger'" class="dim">drop all images at once: MCU flash and SE user flash (+ ST31 ROM, system area) — stays in your browser</span>
      <span v-else class="dim">.dfu · .bin — stays in your browser</span>
    </label>
    <p v-if="!sources.length" class="dim">Nothing is published to fetch for this model: its firmware is closed, so it runs only images you supply.</p>
    <label v-if="model.vendor !== 'ledger'" class="dim" title="An image without a bootloader otherwise runs on the bootloader an earlier image left in flash">
      <input type="checkbox" v-model="direct" /> boot directly (no bootloader kept in flash)
    </label>

    <div v-if="report && !report.error" class="report mono">
      <template v-if="report.format === 'dfuse'">
        DfuSe · {{ report.elements.length }} element(s)
        <div v-for="(e, i) in report.elements" :key="i" class="dim">{{ hex(e.address) }} · {{ e.size.toLocaleString() }} B</div>
      </template>
      <template v-else-if="report.format === 'ledger-nanos'">
        Ledger Nano S images
        <div class="dim">MCU flash {{ report.mcuFlash ? report.mcuFlash.toLocaleString() + " B" : "missing" }} · SE user flash {{ report.seFlash ? report.seFlash.toLocaleString() + " B" : "missing" }}</div>
        <div class="dim">ST31 ROM {{ report.st31Rom ? "given" : "stand-in" }} · system area {{ report.st31Sys ? "given" : "stand-in" }}</div>
      </template>
      <template v-else-if="report.format === 'trezor'">
        {{ report.magic }} ({{ report.shape }}) · {{ report.version ?? "no version" }} · {{ report.model ?? "untagged" }}
        <div class="dim">code {{ report.codeLen.toLocaleString() }} B at +{{ report.codeOffset }}</div>
      </template>
      <template v-else-if="report.format === 'keepkey'">
        KeepKey{{ report.updater ? " updater" : "" }} · {{ report.version ?? "no version" }}
        <div class="dim">code {{ report.codeLen.toLocaleString() }} B at +{{ report.codeOffset }}</div>
      </template>
      <template v-else-if="report.format === 'passport'">
        Passport · {{ report.version }} · {{ report.date }}
        <div class="dim">code {{ report.codeLen.toLocaleString() }} B</div>
      </template>
      <template v-else-if="report.format === 'krux'">
        Krux {{ report.kind === "kfpkg" ? "kfpkg" : `release ${report.version}` }}
        <div v-if="report.boards" class="dim">{{ report.boards.join(" · ") }}</div>
      </template>
      <template v-else-if="report.format === 'bitbox02'">
        BitBox02 application · {{ report.signed ? "signed" : "unsigned" }}
        <div class="dim">code {{ report.appLen.toLocaleString() }} B</div>
      </template>
      <template v-else-if="report.format === 'specter-initial'">
        Specter DIY initial firmware
        <div class="dim">{{ report.size.toLocaleString() }} B</div>
      </template>
      <template v-else>{{ report.format }}</template>
    </div>

    <template v-for="s in sources" :key="s.title">
      <div class="sub">{{ s.title }}</div>
      <div v-if="s.loading" class="dim">loading…</div>
      <div v-else-if="s.error" class="err">{{ s.error }}</div>
      <div v-else-if="!s.versions.length" class="dim">none published</div>
      <ul v-else class="versions">
        <li v-for="v in s.versions" :key="v.url">
          <button :disabled="!!busy" @click="fetchVersion(s, v)">
            <span class="mono">{{ v.label }}</span>
            <span v-if="v.note" class="note">{{ v.note }}</span>
            <span
              v-if="v.needsFactory"
              class="needs"
              title="The application only, without its bootloader: open a (factory) build first (this release's, listed just above it, where it has one); this one then boots on the bootloader that left in flash"
            >needs factory image first</span>
            <span class="dim">{{ busy === v.url ? "fetching…" : v.date }}</span>
            <span v-if="!v.sha256" class="unv" title="the source publishes no checksum">unverified</span>
          </button>
        </li>
      </ul>
    </template>
  </section>
</template>

<style scoped>
.drop { display: flex; flex-direction: column; gap: 4px; padding: 16px; border: 1px dashed var(--line); border-radius: 8px; cursor: pointer; text-align: center; font-size: 13px; }
.drop.over, .drop:hover { border-color: var(--accent); background: #ffb2000a; }
.drop .dim { font-size: 11px; }
.report { margin-top: 10px; padding: 10px; border-radius: 6px; background: var(--raise); font-size: 12px; line-height: 1.6; }
.versions { list-style: none; margin: 0; padding: 0; max-height: 340px; overflow: auto; }
.versions .mono { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; min-width: 0; }
.versions .dim, .versions .unv { flex: none; white-space: nowrap; }
/* A long note ("bootloader 2.1.16") gives way before the row overflows. */
.versions .note { flex: 0 1 auto; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.versions button { display: flex; width: 100%; gap: 10px; align-items: baseline; padding: 5px 8px; border-radius: 5px; color: var(--fg); text-align: left; }
.versions button:hover:not(:disabled) { background: var(--raise); }
.versions .dim { margin-left: auto; font-size: 11px; }
.note { font: 10px var(--mono); color: var(--accent); }
.unv { font: 10px var(--mono); color: var(--warn); opacity: .7; }
.needs { flex: 0 1 auto; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font: 10px var(--mono); color: var(--warn); }
.versions { max-height: 260px; }
.err { color: var(--bad); font-size: 12px; }
</style>
