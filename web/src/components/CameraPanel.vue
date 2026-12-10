<script setup>
import { computed, ref } from "vue";

// What the device's lens sees. Two kinds of board:
//
//   camera   an image sensor the firmware reads frames from (Passport,
//            Krux): the page puts a picture in front of it, a QR code it
//            draws from text (`Wallet::camera_qr`), at reading distance or
//            held close (a dense code filling the view, `QrDistance`), or an
//            image file (`Wallet::camera`), until it is taken away
//   scanner  a QR scanner module that hands the firmware the decoded text
//            (Specter DIY's GM65, the Coldcard Q's): the page gives it the
//            text (`Wallet::show_code`); a picture is decoded here first
//
// Which kind comes from the catalog's chips. The emulator answers with an
// error when a board does not model its lens, and that error is shown.

const props = defineProps({ model: Object, backend: Object });
const emit = defineEmits(["log"]);

const chips = computed(() => [...(props.model.other ?? []), ...(props.model.secure ?? [])]);
const kind = computed(() => {
  if (chips.value.some((c) => /scanner|barcode/i.test(c.part) || /scanner|barcode/i.test(c.role))) return "scanner";
  if (chips.value.some((c) => /camera/i.test(c.part) || /camera/i.test(c.role))) return "camera";
  return null;
});

const text = ref("");
// How far from the lens the code of text is held: "normal" or "close".
const distance = ref("normal");
const busy = ref(false);
const showing = ref("");
// The largest picture handed over: a phone photo is far bigger than any
// wallet's sensor frame (VGA), and every pixel crosses into the emulator.
const MAX_W = 1280;
const MAX_H = 960;

async function guard(fn) {
  busy.value = true;
  try {
    await fn();
  } catch (e) {
    emit("log", `${kind.value}: ${e.message}`, "error");
  } finally {
    busy.value = false;
  }
}

function brief(t) {
  return t.length > 48 ? `${t.slice(0, 45)}…` : t;
}

const showText = () =>
  guard(async () => {
    const t = text.value;
    if (!t) return;
    if (kind.value === "scanner") {
      await props.backend.showCode(t);
      emit("log", `scanner: read "${brief(t)}"`);
    } else {
      const d = distance.value;
      await props.backend.cameraQr(t, d);
      const close = d === "close" ? ", held close" : "";
      showing.value = `QR${d === "close" ? " (close)" : ""}: ${brief(t)}`;
      emit("log", `camera: a QR code of "${brief(t)}" (${new TextEncoder().encode(t).length} bytes${close})`);
    }
  });

const takeAway = () =>
  guard(async () => {
    await props.backend.cameraQr("");
    showing.value = "";
    emit("log", "camera: nothing in front of the lens");
  });

/** The picture in `file` as `{width, height, rgb}`, scaled down to fit MAX_W x MAX_H. */
async function pixels(file) {
  const bmp = await createImageBitmap(file);
  const k = Math.min(1, MAX_W / bmp.width, MAX_H / bmp.height);
  const width = Math.max(1, Math.round(bmp.width * k));
  const height = Math.max(1, Math.round(bmp.height * k));
  const c = new OffscreenCanvas(width, height);
  const g = c.getContext("2d");
  g.drawImage(bmp, 0, 0, width, height);
  const rgba = g.getImageData(0, 0, width, height).data;
  const rgb = new Uint8Array(width * height * 3);
  for (let i = 0, o = 0; i < rgba.length; i += 4, o += 3) {
    rgb[o] = rgba[i];
    rgb[o + 1] = rgba[i + 1];
    rgb[o + 2] = rgba[i + 2];
  }
  return { width, height, rgb };
}

const onFile = (file) =>
  guard(async () => {
    if (!file) return;
    if (kind.value === "scanner") {
      // The module decodes; so does the page, then hands over the text.
      if (typeof BarcodeDetector === "undefined") throw new Error("this browser cannot read QR codes from pictures; paste the text instead");
      const codes = await new BarcodeDetector({ formats: ["qr_code"] }).detect(await createImageBitmap(file));
      if (!codes.length) throw new Error(`${file.name}: no QR code found`);
      await props.backend.showCode(codes[0].rawValue);
      emit("log", `scanner: read "${brief(codes[0].rawValue)}" from ${file.name}`);
      return;
    }
    const { width, height, rgb } = await pixels(file);
    await props.backend.cameraImage(width, height, rgb);
    showing.value = file.name;
    emit("log", `camera: ${file.name} (${width} × ${height})`);
  });
</script>

<template>
  <section v-if="kind" class="lens">
    <span class="label">{{ kind === "scanner" ? "QR scanner" : "camera" }}</span>
    <input
      v-model="text"
      class="qrtext mono"
      :placeholder="kind === 'scanner' ? 'text the scanner reads' : 'text to show as a QR code'"
      spellcheck="false"
      @keydown.enter="showText"
    />
    <select
      v-if="kind === 'camera'"
      v-model="distance"
      class="distance mono"
      title="how far from the lens the code is held: at reading distance, or close, filling the view's height as a person holds a dense code"
    >
      <option value="normal">normal</option>
      <option value="close">close</option>
    </select>
    <button class="act" :disabled="busy || !text" @click="showText">{{ kind === "scanner" ? "scan" : "show as QR" }}</button>
    <label class="act file" :title="kind === 'scanner' ? 'a picture with a QR code in it' : 'a picture to hold in front of the lens'">
      image…
      <input type="file" accept="image/*" hidden :disabled="busy" @change="onFile($event.target.files[0]); $event.target.value = ''" />
    </label>
    <button v-if="kind === 'camera'" class="act" :disabled="busy" title="take it away: the lens sees nothing" @click="takeAway">nothing</button>
    <span v-if="showing" class="dim mono now" :title="showing">{{ showing }}</span>
  </section>
</template>

<style scoped>
.lens { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; align-self: stretch; max-width: 720px; margin: 0 auto; font-size: 12px; }
.label { font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; color: var(--dim); }
.qrtext { flex: 1; min-width: 160px; background: var(--raise); border: 1px solid var(--line); border-radius: 5px; color: var(--fg); padding: 5px 8px; font: 12px var(--mono); }
.distance { background: var(--raise); border: 1px solid var(--line); border-radius: 5px; color: var(--fg); padding: 4px 6px; font: 12px var(--mono); }
.act { font: 600 10px/1 var(--mono); letter-spacing: .1em; text-transform: uppercase; padding: 6px 10px; border-radius: 5px; border: 1px solid var(--line); color: var(--accent); cursor: pointer; }
.act:hover:not(:disabled) { border-color: var(--accent); }
.act:disabled { opacity: .45; cursor: default; }
.now { max-width: 200px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
</style>
