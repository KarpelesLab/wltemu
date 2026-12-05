<script setup>
import { computed } from "vue";
import { displayFields, utf8 } from "../trezor.js";

// A decoded message's fields as a tree (src/drive/trezor/live.rs, "fields
// out"): name, value, sub-messages indented. Paths are folded, bytes that
// read as text show it beside the hex.

const props = defineProps({ fields: Array });
const rows = computed(() => displayFields(props.fields ?? []));

function text(hex) {
  const t = utf8(hex);
  return t && t.length ? t : null;
}
</script>

<template>
  <ul class="tree">
    <li v-for="(f, i) in rows" :key="i">
      <span class="k">{{ f.name }}</span>
      <template v-if="f.type === 'message'">
        <span v-if="!f.value.length" class="dim">{}</span>
        <FieldTree v-else :fields="f.value" />
      </template>
      <span v-else-if="f.type === 'bytes'" class="v bytes">
        <span v-if="text(f.value)" class="str">"{{ text(f.value) }}"</span>
        <span class="hex" :title="`${f.value.length / 2} bytes`">{{ f.value || "(empty)" }}</span>
      </span>
      <span v-else-if="f.type === 'enum'" class="v en">{{ f.value ?? f.number }}<span v-if="f.value" class="dim"> ={{ f.number }}</span></span>
      <span v-else-if="f.type === 'string'" class="v str">"{{ f.value }}"</span>
      <span v-else class="v" :class="f.type">{{ f.value }}</span>
    </li>
    <li v-if="!rows.length" class="dim">no fields</li>
  </ul>
</template>

<style scoped>
.tree { list-style: none; margin: 0; padding: 0 0 0 12px; font: 11px/1.6 var(--mono); }
.tree .tree { border-left: 1px solid var(--line); margin-left: 2px; }
li { word-break: break-all; }
.k { color: #8fb4ff; margin-right: 8px; }
.k::after { content: ":"; color: var(--dim); }
.str { color: #b5e08a; }
.en { color: #e0a6ff; }
.bool { color: var(--accent); }
.path { color: var(--accent); }
.hex { color: #9aa3b4; }
.bytes .str { margin-right: 8px; }
</style>
