<script setup>
import { computed, onBeforeUnmount, onMounted, reactive, ref, shallowRef, watch } from "vue";
import FieldForm from "./FieldForm.vue";
import WireLog from "./WireLog.vue";
import { PATHS, TrezorHost, emptyState, gist, scriptTypeFor, stateFrom, toFields } from "../trezor.js";

// The Trezor host: what trezorctl does over USB, done from the page on the
// running wallet (src/drive/trezor/live.rs). Start a session, pick any wire
// message, fill its fields in a form built from the schema, send it, and
// watch both directions; the device keeps running and takes button presses
// and touches as usual meanwhile.

const props = defineProps({ backend: Object });
const emit = defineEmits(["log"]);

const schema = shallowRef(null);
const error = ref("");
const state = ref({ session: false, autoAck: true, passphrase: null });
const entries = ref([]);
const autoAck = ref(true);
const usePass = ref(false);
const passphrase = ref("");
const msgName = ref("GetFeatures");
const form = ref({});
const sending = ref(false);
// Quick actions.
const path = ref("m/84'/0'/0'/0/0");
const show = ref(true);
const message = ref("hello from wltemu");
const coin = ref("Bitcoin");

const MAX = 3000;
const host = new TrezorHost(props.backend, {
  onEntries(list, reset) {
    if (reset) entries.value = [];
    entries.value.push(...list);
    if (entries.value.length > MAX) entries.value.splice(0, entries.value.length - MAX);
  },
  onState(h) {
    state.value = { session: !!h.session, autoAck: h.autoAck ?? true, passphrase: h.passphrase ?? null };
  },
});

const def = computed(() => schema.value?.msg(msgName.value) ?? null);
const isWire = computed(() => def.value && def.value.wireId !== null);
const last = computed(() => {
  for (let i = entries.value.length - 1; i >= 0; i--) {
    const e = entries.value[i];
    if (e.dir === "in" && !e.auto) return e;
  }
  return null;
});
const scriptType = computed(() => scriptTypeFor(path.value));

// A history entry being edited: its fields fill the form of its message.
let pending = null;
watch(msgName, (n) => {
  if (!schema.value?.msg(n)) return;
  form.value = reactive(pending ?? emptyState(schema.value, n));
  pending = null;
});

async function guard(fn) {
  error.value = "";
  try {
    return await fn();
  } catch (e) {
    error.value = e.message;
  }
}

onMounted(() =>
  guard(async () => {
    schema.value = await host.schema();
    form.value = reactive(emptyState(schema.value, msgName.value));
    await host.reload();
  }),
);
onBeforeUnmount(() => host.dispose());

function opts() {
  return { autoAck: autoAck.value, passphrase: usePass.value ? passphrase.value : null };
}
const start = () => guard(() => host.start(opts()));
const stop = () => guard(() => host.stop());
// Settings apply to a running session at once.
watch([autoAck, usePass, passphrase], () => state.value.session && start());

async function send(name, fields) {
  sending.value = true;
  try {
    await guard(async () => {
      if (!state.value.session) await host.start(opts());
      await host.send(name, fields);
    });
  } finally {
    sending.value = false;
  }
}

function sendForm() {
  let fields;
  try {
    fields = toFields(schema.value, msgName.value, form.value);
  } catch (e) {
    error.value = e.message;
    return;
  }
  send(msgName.value, fields);
}

function edit(e) {
  if (!schema.value.msg(e.name)) return;
  const st = stateFrom(schema.value, e.name, e.fields);
  if (msgName.value === e.name) form.value = reactive(st);
  else {
    pending = st;
    msgName.value = e.name;
  }
}

const has = (m, f) => !!schema.value?.msg(m)?.fields.some((x) => x.name === f);
function quick(kind) {
  const base = { address_n: path.value };
  switch (kind) {
    case "Initialize":
    case "GetFeatures":
      return send(kind, {});
    case "GetAddress":
      return send("GetAddress", { ...base, coin_name: coin.value, script_type: scriptType.value, show_display: show.value });
    case "GetPublicKey": {
      // An account-level key: the path up to the account.
      const acct = path.value.split("/").slice(0, 4).join("/");
      const f = { address_n: acct, coin_name: coin.value, script_type: scriptType.value, show_display: show.value };
      if (!has("GetPublicKey", "script_type")) delete f.script_type;
      return send("GetPublicKey", f);
    }
    case "SignMessage":
      return send("SignMessage", { ...base, coin_name: coin.value, script_type: scriptType.value, message: { text: message.value } });
  }
}

function clear() {
  entries.value = [];
}
</script>

<template>
  <section class="trezor">
    <header class="head">
      <h2>trezor host</h2>
      <span class="state" :class="{ on: state.session }">{{ state.session ? "session open" : "no session" }}</span>
      <label class="opt" title="answer ButtonRequest with ButtonAck by itself; the device then waits for its own button"><input v-model="autoAck" type="checkbox" /> auto ButtonAck</label>
      <label class="opt" title="answer PassphraseRequest with this passphrase"><input v-model="usePass" type="checkbox" /> passphrase</label>
      <input v-if="usePass" v-model="passphrase" class="pass mono" placeholder="(empty)" spellcheck="false" />
      <span class="grow"></span>
      <button v-if="!state.session" class="go" @click="start">start session</button>
      <button v-else class="stop" @click="stop">end session</button>
    </header>
    <p v-if="error" class="err mono">{{ error }}</p>

    <div class="cols">
      <div class="compose">
        <div class="sub">quick</div>
        <div class="quick">
          <button class="act" :disabled="sending" @click="quick('Initialize')">Initialize</button>
          <button class="act" :disabled="sending" @click="quick('GetFeatures')">GetFeatures</button>
        </div>
        <div class="qform">
          <label>path</label>
          <div class="pathrow">
            <input v-model="path" class="mono" spellcheck="false" />
            <select class="presets" @change="path = $event.target.value; $event.target.value = ''">
              <option value="">paths…</option>
              <option v-for="[p, d] in PATHS" :key="p" :value="p">{{ p }} — {{ d }}</option>
            </select>
          </div>
          <label>coin</label>
          <div class="pathrow">
            <input v-model="coin" class="mono" spellcheck="false" />
            <span class="dim mono st" title="from the path's purpose">{{ scriptType }}</span>
          </div>
          <label>show</label>
          <label class="opt"><input v-model="show" type="checkbox" /> on the device</label>
        </div>
        <div class="quick">
          <button class="act" :disabled="sending" @click="quick('GetAddress')">GetAddress</button>
          <button class="act" :disabled="sending" title="the account key: the path's first three levels" @click="quick('GetPublicKey')">GetPublicKey</button>
        </div>
        <div class="qform">
          <label>message</label>
          <input v-model="message" class="mono" spellcheck="false" />
        </div>
        <div class="quick">
          <button class="act" :disabled="sending" @click="quick('SignMessage')">SignMessage</button>
        </div>

        <div class="sub">any message</div>
        <div v-if="schema" class="picker">
          <input v-model="msgName" class="mono" list="trezor-wire-messages" spellcheck="false" placeholder="message name" />
          <datalist id="trezor-wire-messages">
            <option v-for="m in schema.wire" :key="m.name" :value="m.name">#{{ m.wireId }}</option>
          </datalist>
          <span v-if="def" class="dim mono">#{{ def.wireId ?? "—" }}</span>
          <button class="go" :disabled="sending || !isWire" @click="sendForm">send</button>
        </div>
        <p v-if="schema && !def" class="dim">{{ schema.wire.length }} wire messages; type to search.</p>
        <p v-else-if="def && !isWire" class="dim">{{ msgName }} only travels inside another message.</p>
        <FieldForm v-if="def && form" :key="msgName" :schema="schema" :msg="msgName" :state="form" />
      </div>

      <div class="history">
        <div class="sub hrow">
          <span>wire · {{ entries.length }}</span>
          <button class="mini" @click="clear">clear</button>
        </div>
        <div v-if="last && gist(last)" class="answer" :class="{ fail: last.name === 'Failure' }">
          <span class="dim">{{ last.name }}</span>
          <span class="mono">{{ gist(last) }}</span>
        </div>
        <WireLog :entries="entries" editable class="log" @edit="edit" />
      </div>
    </div>
  </section>
</template>

<style scoped>
.trezor { align-self: stretch; border: 1px solid var(--line); border-radius: 10px; background: var(--panel); padding: 14px 16px; }
.head { display: flex; flex-wrap: wrap; align-items: center; gap: 8px 14px; font-size: 12px; }
.head h2 { margin: 0; font: 600 11px/1 var(--mono); letter-spacing: .12em; text-transform: uppercase; color: var(--dim); }
.state { font: 600 10px/1 var(--mono); letter-spacing: .08em; text-transform: uppercase; padding: 4px 7px; border-radius: 4px; background: var(--raise); color: var(--dim); }
.state.on { color: var(--ok); }
.opt { display: inline-flex; align-items: center; gap: 5px; color: var(--dim); }
.pass { width: 140px; }
.grow { flex: 1; }
.go { font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; padding: 6px 10px; border-radius: 4px; background: var(--accent); color: #000; }
.err { color: var(--bad); font-size: 12px; margin: 8px 0 0; white-space: pre-wrap; }
.cols { display: grid; grid-template-columns: minmax(280px, 1fr) minmax(300px, 1.2fr); gap: 18px; margin-top: 12px; }
@media (max-width: 1300px) { .cols { grid-template-columns: 1fr; } }
.sub { margin: 10px 0 6px; font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--dim); }
.compose .sub:first-child, .history .sub:first-child { margin-top: 0; }
.quick { display: flex; flex-wrap: wrap; gap: 6px; margin: 6px 0; }
.act { padding: 5px 10px; border-radius: 5px; border: 1px solid var(--line); background: var(--raise); font: 12px var(--mono); }
.act:hover { border-color: var(--accent); }
.qform { display: grid; grid-template-columns: 70px 1fr; gap: 6px 10px; align-items: center; font-size: 12px; color: var(--dim); }
.pathrow, .picker { display: flex; gap: 6px; align-items: center; }
.picker { margin-bottom: 10px; }
.st { font-size: 11px; white-space: nowrap; }
input:not([type]), input.mono, select { width: 100%; background: var(--raise); border: 1px solid var(--line); border-radius: 4px; color: var(--fg); padding: 4px 6px; font: 12px var(--mono); }
.presets { width: 92px !important; flex: none; }
.hrow { display: flex; justify-content: space-between; align-items: center; }
.mini { padding: 2px 7px; border-radius: 4px; color: var(--dim); border: 1px solid var(--line); font: 11px var(--mono); }
.answer { display: flex; flex-direction: column; gap: 2px; padding: 8px 10px; margin-bottom: 8px; border-radius: 6px; border: 1px solid #3ccf8e44; background: #3ccf8e0d; font-size: 12px; word-break: break-all; }
.answer.fail { border-color: #ff5c5c55; background: #ff5c5c0d; color: var(--bad); }
.log { max-height: 520px; }
</style>
