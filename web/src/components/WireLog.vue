<script setup>
import { nextTick, ref, watch } from "vue";
import FieldTree from "./FieldTree.vue";
import { brief, gist } from "../trezor.js";

// Trezor wire traffic, both ways, as it happens: one row per message
// (direction, virtual time, name, the session's own answers marked `auto`),
// its fields as a tree when opened. The scenario view and the Trezor host
// panel show the same thing.

const props = defineProps({
  entries: Array,
  // Label a row with the scenario line that caused it, when known.
  lines: { type: Boolean, default: false },
  // Offer "edit" on sent messages.
  editable: { type: Boolean, default: false },
});
const emit = defineEmits(["edit"]);
const open = ref(new Set());
const box = ref(null);
const follow = ref(true);

function toggle(i) {
  const s = new Set(open.value);
  s.has(i) ? s.delete(i) : s.add(i);
  open.value = s;
}

function ms(ns) {
  return (ns / 1e6).toFixed(ns < 1e10 ? 1 : 0);
}

function onScroll() {
  const b = box.value;
  follow.value = b.scrollTop + b.clientHeight >= b.scrollHeight - 8;
}

watch(
  () => props.entries?.length,
  async () => {
    if (!follow.value) return;
    await nextTick();
    if (box.value) box.value.scrollTop = box.value.scrollHeight;
  },
);
</script>

<template>
  <div ref="box" class="wire" @scroll="onScroll">
    <div v-if="!entries?.length" class="empty dim">no messages yet</div>
    <div v-for="e in entries" :key="e.index" class="msg" :class="[e.dir, { auto: e.auto, fail: e.name === 'Failure', open: open.has(e.index) }]">
      <button class="row" @click="toggle(e.index)">
        <span class="dir">{{ e.dir === "out" ? "→" : "←" }}</span>
        <span class="at">{{ ms(e.atNs) }}</span>
        <span class="name">{{ e.name }}</span>
        <span v-if="e.auto" class="tag">auto</span>
        <span v-if="lines && e.line" class="tag ln">line {{ e.line }}</span>
        <span class="gist">{{ gist(e) || brief(e.fields) }}</span>
      </button>
      <div v-if="open.has(e.index)" class="body">
        <FieldTree :fields="e.fields" />
        <div class="foot">
          <span class="dim">wire type {{ e.wireId }}</span>
          <button v-if="editable && e.dir === 'out'" class="mini" @click="emit('edit', e)">edit &amp; resend</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.wire { overflow: auto; border: 1px solid var(--line); border-radius: 8px; background: #08090c; font: 12px/1.5 var(--mono); min-height: 120px; }
.empty { padding: 10px 12px; }
.msg { border-bottom: 1px solid #1a1e26; }
.row { display: flex; gap: 8px; align-items: baseline; width: 100%; text-align: left; padding: 4px 10px; }
.dir { width: 14px; flex: none; }
.at { width: 64px; flex: none; }
.name, .tag { flex: none; }
.gist { flex: 1; min-width: 0; }
.row:hover { background: var(--raise); }
.dir { font-weight: 700; }
.out .dir { color: #8fb4ff; }
.in .dir { color: var(--ok); }
.at { color: #4b5263; text-align: right; }
.name { font-weight: 600; }
.auto .name { color: var(--dim); font-weight: 400; }
.fail .name, .fail .gist { color: var(--bad); }
.tag { font: 600 9px/1 var(--mono); letter-spacing: .08em; text-transform: uppercase; padding: 3px 5px; border-radius: 3px; border: 1px solid var(--line); color: var(--dim); }
.tag.ln { color: var(--accent); border-color: #ffb20044; }
.gist { color: var(--dim); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.open .gist { white-space: normal; word-break: break-all; }
.body { padding: 2px 10px 8px 36px; }
.foot { display: flex; justify-content: space-between; align-items: center; margin-top: 4px; font-size: 11px; }
.mini { padding: 2px 7px; border-radius: 4px; color: var(--accent); border: 1px solid var(--line); font-size: 11px; }
</style>
