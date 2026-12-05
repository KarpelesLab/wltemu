<script setup>
import { computed } from "vue";
import { PATHS, emptyField, emptyState } from "../trezor.js";

// A form for one message, generated from the schema (src/drive/trezor/
// live.rs, `schema`): a control per field by type, enums as dropdowns,
// repeated fields as lists, a BIP-32 path box for repeated integers,
// sub-messages as nested forms. Edits the state object it is given
// (src/trezor.js, "forms"); an empty control leaves the field out.

const props = defineProps({ schema: Object, msg: String, state: Object, depth: { type: Number, default: 0 } });
const def = computed(() => props.schema.msg(props.msg));

function values(f) {
  return props.schema.en(f.ref)?.values ?? [];
}
function add(f) {
  props.state[f.name].push(f.type === "message" ? emptyState(props.schema, f.ref) : emptyField(f, true));
}
function remove(f, i) {
  props.state[f.name].splice(i, 1);
}
function setMsg(f, on) {
  props.state[f.name] = on ? emptyState(props.schema, f.ref) : null;
}
function isPath(f) {
  return f.repeated && (f.type === "uint" || f.type === "sint");
}
function kind(f) {
  return f.type === "message" ? f.ref : f.type === "enum" ? f.ref : f.type;
}
</script>

<template>
  <div class="form" :class="{ nested: depth > 0 }">
    <p v-if="!def?.fields.length" class="dim none">no fields</p>
    <div v-for="f in def?.fields ?? []" :key="f.name" class="field" :class="{ wide: f.type === 'message' || (f.repeated && !isPath(f)) }">
      <label class="name" :title="`field ${f.tag}: ${f.repeated ? 'repeated ' : ''}${kind(f)}`">
        {{ f.name }}<span class="ty">{{ f.repeated ? "[]" : "" }} {{ kind(f) }}</span>
      </label>

      <!-- A repeated integer: a BIP-32 path or a list of numbers. -->
      <div v-if="isPath(f)" class="ctl path">
        <input v-model="state[f.name]" class="mono" :placeholder="f.name.endsWith('address_n') ? `m/84'/0'/0'/0/0` : '1, 2, 3'" spellcheck="false" />
        <select v-if="f.name.endsWith('address_n')" class="presets" title="common paths" @change="state[f.name] = $event.target.value; $event.target.value = ''">
          <option value="">paths…</option>
          <option v-for="[p, d] in PATHS" :key="p" :value="p">{{ p }} — {{ d }}</option>
        </select>
      </div>

      <!-- Other repeated fields: a list. -->
      <div v-else-if="f.repeated" class="ctl list">
        <div v-for="(_, i) in state[f.name]" :key="i" class="item">
          <FieldForm v-if="f.type === 'message'" :schema="schema" :msg="f.ref" :state="state[f.name][i]" :depth="depth + 1" />
          <select v-else-if="f.type === 'enum'" v-model="state[f.name][i]">
            <option value="">—</option>
            <option v-for="[n, v] in values(f)" :key="n" :value="n">{{ n }} ({{ v }})</option>
          </select>
          <template v-else-if="f.type === 'bytes'">
            <input v-model="state[f.name][i].v" class="mono" :placeholder="state[f.name][i].hex ? 'hex' : 'text'" spellcheck="false" />
            <button class="mini" :class="{ on: state[f.name][i].hex }" title="hex or text" @click="state[f.name][i].hex = !state[f.name][i].hex">hex</button>
          </template>
          <select v-else-if="f.type === 'bool'" v-model="state[f.name][i]">
            <option value="">—</option><option value="true">true</option><option value="false">false</option>
          </select>
          <input v-else v-model="state[f.name][i]" class="mono" spellcheck="false" />
          <button class="mini" title="remove" @click="remove(f, i)">✕</button>
        </div>
        <button class="mini add" @click="add(f)">+ {{ f.type === "message" ? f.ref : "item" }}</button>
      </div>

      <div v-else-if="f.type === 'message'" class="ctl">
        <template v-if="state[f.name]">
          <button class="mini" title="leave it out" @click="setMsg(f, false)">✕ {{ f.ref }}</button>
          <FieldForm :schema="schema" :msg="f.ref" :state="state[f.name]" :depth="depth + 1" />
        </template>
        <button v-else class="mini add" @click="setMsg(f, true)">+ {{ f.ref }}</button>
      </div>

      <select v-else-if="f.type === 'enum'" v-model="state[f.name]" class="ctl">
        <option value="">—</option>
        <option v-for="[n, v] in values(f)" :key="n" :value="n">{{ n }} ({{ v }})</option>
      </select>

      <select v-else-if="f.type === 'bool'" v-model="state[f.name]" class="ctl">
        <option value="">—</option><option value="true">true</option><option value="false">false</option>
      </select>

      <div v-else-if="f.type === 'bytes'" class="ctl bytes">
        <textarea v-model="state[f.name].v" class="mono" rows="1" :placeholder="state[f.name].hex ? 'hex' : 'text (sent as UTF-8)'" spellcheck="false"></textarea>
        <button class="mini" :class="{ on: state[f.name].hex }" title="hex or text" @click="state[f.name].hex = !state[f.name].hex">hex</button>
      </div>

      <input v-else v-model="state[f.name]" class="ctl mono" :inputmode="f.type === 'string' ? 'text' : 'numeric'" spellcheck="false" />
    </div>
  </div>
</template>

<style scoped>
.form { display: grid; grid-template-columns: minmax(120px, 34%) 1fr; gap: 6px 10px; align-items: start; font-size: 12px; }
.form.nested { margin-top: 6px; padding: 8px 0 4px 10px; border-left: 2px solid var(--line); }
.field { display: contents; }
.none { grid-column: 1 / 3; margin: 0; }
.name { padding-top: 5px; font: 12px var(--mono); color: #8fb4ff; overflow-wrap: anywhere; }
.ty { display: block; color: #4b5263; font-size: 10px; }
.ctl { min-width: 0; }
input, select, textarea { width: 100%; background: var(--raise); border: 1px solid var(--line); border-radius: 4px; color: var(--fg); padding: 4px 6px; font: 12px var(--mono); }
textarea { resize: vertical; min-height: 26px; }
.path { display: flex; gap: 6px; }
.path .presets { width: 92px; flex: none; }
.bytes, .item { display: flex; gap: 6px; align-items: start; }
.list { display: flex; flex-direction: column; gap: 6px; }
.item > .form { flex: 1; }
.mini { flex: none; padding: 3px 7px; border-radius: 4px; color: var(--dim); border: 1px solid var(--line); font: 11px var(--mono); }
.mini:hover { color: var(--fg); }
.mini.on { color: var(--accent); border-color: #ffb20066; }
.add { align-self: flex-start; color: var(--accent); }
</style>
