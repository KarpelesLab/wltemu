<script setup>
import { computed, onMounted, ref, watch } from "vue";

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

const QWERTY = ["1234567890", "qwertyuiop", "asdfghjkl", "zxcvbnm"];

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
        <button v-for="(k, i) in inp.labels" :key="i" class="key" :class="{ wide: k === 'ok' || k === 'x' }" @pointerdown="key(i, true)" @pointerup="key(i, false)" @pointerleave="key(i, false)">{{ k === "x" ? "✕" : k === "ok" ? "✓" : k }}</button>
      </div>
      <div v-else-if="inp.kind === 'buttons'" class="buttons">
        <button v-for="(k, i) in inp.labels" :key="i" class="key" @pointerdown="key(i, true)" @pointerup="key(i, false)" @pointerleave="key(i, false)">{{ k }}</button>
      </div>
      <div v-else-if="inp.kind === 'keyboard'" class="keyboard">
        <div v-for="row in QWERTY" :key="row" class="row">
          <button v-for="ch in row" :key="ch" class="key sm" @pointerdown="emit('input', { kind: 'key', code: ch.codePointAt(0), down: true })" @pointerup="emit('input', { kind: 'key', code: ch.codePointAt(0), down: false })">{{ ch }}</button>
        </div>
        <div class="row">
          <button class="key sm wide" @pointerdown="emit('input', { kind: 'key', code: 0x1b, down: true })" @pointerup="emit('input', { kind: 'key', code: 0x1b, down: false })">cancel</button>
          <button class="key sm space" @pointerdown="emit('input', { kind: 'key', code: 0x20, down: true })" @pointerup="emit('input', { kind: 'key', code: 0x20, down: false })">space</button>
          <button class="key sm wide" @pointerdown="emit('input', { kind: 'key', code: 0x0d, down: true })" @pointerup="emit('input', { kind: 'key', code: 0x0d, down: false })">enter</button>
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
.hint { font: 12px var(--mono); }
</style>
