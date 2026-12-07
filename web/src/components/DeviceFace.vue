<script setup>
import { computed, onMounted, ref, watch } from "vue";
import { COLDCARD_NUMPAD_ARROWS, COLDCARD_Q } from "../keyboards.js";

// The device as the user holds it: the screen at its native resolution
// (scaled by whole pixels, never smoothed) and the controls the catalog lists.
// Until a board runs, the screen shows an idle card drawn here.

const props = defineProps({ model: Object, frame: Object });
const emit = defineEmits(["input"]);
const canvas = ref(null);

const d = computed(() => props.model.display);
const scale = computed(() => {
  const max = d.value.width >= 400 || d.value.height >= 400 ? 1 : d.value.width > 200 ? 2 : 3;
  return Math.max(1, Math.min(max, Math.floor(560 / d.value.width)));
});

// Arrow legends engraved on a Coldcard numpad (5 up, 7 left, 8 down, 9 right).
const arrows = computed(() => (props.model.vendor === "coinkite" ? COLDCARD_NUMPAD_ARROWS : {}));
const Q = COLDCARD_Q;

function code(c, down) {
  emit("input", { kind: "key", code: c, down });
}

function idle() {
  const c = canvas.value;
  if (!c) return;
  const { width: w, height: h, format } = d.value;
  c.width = w;
  c.height = h;
  const g = c.getContext("2d");
  const mono = format === "mono";
  g.fillStyle = mono ? "#000" : "#0b0d12";
  g.fillRect(0, 0, w, h);
  g.fillStyle = mono ? "#e8f4ff" : "#8a93a6";
  g.textAlign = "center";
  g.textBaseline = "middle";
  // Fit the longer line ("load firmware to boot", 21 cells) in 85% of the
  // width at ~0.6 em per monospace cell, and never more than an eighth of
  // the height.
  const cells = Math.max(props.model.name.length, 21);
  const px = Math.max(8, Math.round(Math.min(h / 8, (w * 0.85) / (cells * 0.6))));
  g.font = `${px}px ui-monospace, monospace`;
  g.fillText(props.model.name, w / 2, h / 2 - px * 0.7);
  g.font = `${Math.max(7, Math.round(px * 0.6))}px ui-monospace, monospace`;
  g.fillText("load firmware to boot", w / 2, h / 2 + px * 0.7);
  if (mono) {
    // An OLED is one bit per pixel: threshold the antialiased text so the
    // idle card looks like the panel will.
    const img = g.getImageData(0, 0, w, h);
    for (let i = 0; i < img.data.length; i += 4) {
      const on = img.data[i] > 110;
      img.data[i] = on ? 0xe8 : 0;
      img.data[i + 1] = on ? 0xf4 : 0;
      img.data[i + 2] = on ? 0xff : 0;
    }
    g.putImageData(img, 0, 0);
  }
}

onMounted(idle);
watch(() => props.model.id, idle, { flush: "post" });

// A running machine's frame replaces the idle card.
watch(
  () => props.frame,
  (f) => {
    const c = canvas.value;
    if (!c) return;
    if (!f) return idle();
    if (c.width !== f.width || c.height !== f.height) {
      c.width = f.width;
      c.height = f.height;
    }
    c.getContext("2d").putImageData(new ImageData(f.rgba, f.width, f.height), 0, 0);
  },
  { flush: "post" },
);

// Keys are held while the pointer is down, so a long press is a long press.
function key(index, down) {
  emit("input", { kind: "button", index, down });
}

// Two-button devices (Trezor Model One, Ledger Nano S) confirm with both
// buttons pressed together, which one pointer cannot do on two keys.
function bothOf(inp) {
  return inp.labels.includes("left") && inp.labels.includes("right");
}
function both(inp, down) {
  key(inp.labels.indexOf("left"), down);
  key(inp.labels.indexOf("right"), down);
}
function touch(ev, down) {
  if (!props.model.input.some((i) => i.kind === "touch")) return;
  const r = canvas.value.getBoundingClientRect();
  const x = Math.floor(((ev.clientX - r.left) / r.width) * d.value.width);
  const y = Math.floor(((ev.clientY - r.top) / r.height) * d.value.height);
  emit("input", { kind: "touch", x, y, down });
}
</script>

<template>
  <div class="device" :class="model.vendor">
    <div class="bezel">
      <canvas
        ref="canvas"
        class="screen"
        :class="{ touch: model.input.some((i) => i.kind === 'touch') }"
        :style="{ width: d.width * scale + 'px', height: d.height * scale + 'px' }"
        @pointerdown="touch($event, true)"
        @pointerup="touch($event, false)"
      ></canvas>
    </div>

    <template v-for="(inp, n) in model.input" :key="n">
      <div v-if="inp.kind === 'keypad'" class="keypad">
        <button v-for="(k, i) in inp.labels" :key="i" class="key" :class="{ wide: k === 'ok' || k === 'x', cancel: k === 'x', confirm: k === 'ok' }" @pointerdown="key(i, true)" @pointerup="key(i, false)" @pointerleave="key(i, false)"><span v-if="arrows[k]" class="arrow" :class="arrows[k]"></span>{{ k === "x" ? "✕" : k === "ok" ? "✓" : k }}</button>
      </div>
      <div v-else-if="inp.kind === 'buttons'" class="buttons">
        <button v-for="(k, i) in inp.labels" :key="i" class="key" @pointerdown="key(i, true)" @pointerup="key(i, false)" @pointerleave="key(i, false)">{{ k }}</button>
        <button v-if="bothOf(inp)" class="key" title="both buttons at once" @pointerdown="both(inp, true)" @pointerup="both(inp, false)" @pointerleave="both(inp, false)">both</button>
      </div>
      <div v-else-if="inp.kind === 'keyboard'" class="keyboard">
        <div class="cluster">
          <div class="fn">
            <div v-for="(r, ri) in Q.cluster.left" :key="ri" class="row">
              <button v-for="k in r" :key="k.code" class="key sm fnk" :title="k.title" @pointerdown="code(k.code, true)" @pointerup="code(k.code, false)" @pointerleave="code(k.code, false)">{{ k.label }}</button>
            </div>
          </div>
          <div class="dpad">
            <button v-for="(k, dir) in Q.cluster.pad" :key="dir" class="key sm" :class="dir" :title="dir" @pointerdown="code(k.code, true)" @pointerup="code(k.code, false)" @pointerleave="code(k.code, false)">{{ k.label }}</button>
          </div>
          <div class="fn">
            <button v-for="k in Q.cluster.right" :key="k.code" class="key sm wide2" @pointerdown="code(k.code, true)" @pointerup="code(k.code, false)" @pointerleave="code(k.code, false)">{{ k.label }}</button>
          </div>
        </div>
        <div v-for="(r, ri) in Q.rows" :key="ri" class="row">
          <button v-for="k in r" :key="k.code" class="key sm" :style="k.w ? { minWidth: k.w * 30 + (k.w - 1) * 5 + 'px' } : null" :title="k.title" @pointerdown="code(k.code, true)" @pointerup="code(k.code, false)" @pointerleave="code(k.code, false)">
            <span v-if="k.alt" class="alt">{{ k.alt }}</span>{{ k.label }}
          </button>
        </div>
      </div>
      <div v-else-if="inp.kind === 'touch'" class="hint dim">touch panel: click the screen</div>
    </template>
  </div>
</template>

<style scoped>
.device {
  display: inline-flex; flex-direction: column; align-items: center; gap: 22px;
  padding: 28px 30px 30px; border-radius: 22px;
  background: linear-gradient(160deg, #2a2d34, #17191e 60%);
  box-shadow: 0 1px 0 #ffffff14 inset, 0 30px 60px -20px #000c, 0 0 0 1px #000;
}
.device.coinkite { background: linear-gradient(160deg, #3b3f46, #1f2227 60%); }
.device.satoshilabs { background: linear-gradient(160deg, #24262b, #0f1013 60%); }
.device.onekey { background: linear-gradient(160deg, #1d2a22, #0e1511 60%); }
.bezel { padding: 12px; border-radius: 8px; background: #050608; box-shadow: 0 0 0 1px #000, 0 1px 0 #ffffff10; }
.screen { display: block; image-rendering: pixelated; }
.screen.touch { cursor: crosshair; }
.keypad { display: grid; grid-template-columns: repeat(3, 58px); gap: 10px; }
.buttons { display: flex; gap: 14px; }
.keyboard { display: flex; flex-direction: column; gap: 6px; align-items: center; }
.row { display: flex; gap: 5px; }
.key {
  height: 42px; min-width: 58px; border-radius: 8px; font: 600 15px var(--mono); color: #d9dde6;
  background: linear-gradient(#3a3e47, #2b2e35); box-shadow: 0 2px 0 #000, 0 1px 0 #ffffff1a inset;
}
.key:active { transform: translateY(2px); box-shadow: 0 0 0 #000; }
.key.sm { height: 32px; min-width: 30px; font-size: 12px; }
.key.space { min-width: 160px; }
.key.wide { min-width: 58px; }
.key.cancel { color: #ff6b6b; }
.key.confirm { color: #8fe388; }
.hint { font: 12px var(--mono); }
.key { position: relative; }
/* Numpad arrow legends: a small chevron on the side the arrow points. */
.arrow { position: absolute; width: 6px; height: 6px; border: solid #d9dde6; border-width: 0 0 2px 2px; opacity: .85; }
.arrow.up { top: 5px; left: 50%; transform: translateX(-50%) rotate(135deg); }
.arrow.down { bottom: 5px; left: 50%; transform: translateX(-50%) rotate(-45deg); }
.arrow.left { left: 9px; top: 50%; transform: translateY(-50%) rotate(45deg); }
.arrow.right { right: 9px; top: 50%; transform: translateY(-50%) rotate(-135deg); }
.cluster { display: flex; gap: 10px; align-items: center; margin-bottom: 6px; }
.fn { display: flex; flex-direction: column; gap: 5px; }
.fnk { font-size: 10px; }
.wide2 { min-width: 78px; }
.dpad { display: grid; grid-template-columns: 34px 34px 34px; grid-template-rows: 26px 26px 26px; gap: 2px; }
.dpad .key { min-width: 0; height: auto; font-size: 10px; }
.dpad .up { grid-area: 1 / 2; }
.dpad .left { grid-area: 2 / 1; }
.dpad .right { grid-area: 2 / 3; }
.dpad .down { grid-area: 3 / 2; }
.alt { position: absolute; top: 1px; right: 3px; font-size: 8px; color: #b9a46a; }
</style>
