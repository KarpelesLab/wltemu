<script setup>
import { onBeforeUnmount, ref, watch } from "vue";

// One indicator per TRNG on the board (catalog `entropy`, in Wallet::entropy
// order). The LED flashes green when its counters move between two readings:
//
//   solid flash   bytes were *delivered* to the firmware (an RNG data-register
//                 read, an SE's random-number response)
//   ring flash    the chip consumed randomness *internally* (an SE generating
//                 a key or a signing nonce): caused by the firmware, never seen
//                 by it
//
// `counts` is null while no machine runs. Counters only go up; a machine
// rebuilt from scratch starts them at zero again, which is treated as a reset.

const props = defineProps({ sources: Array, counts: Array });

const HOLD_MS = 160;
const leds = ref(props.sources.map(() => ({ delivered: 0, internal: 0, draws: 0, litOut: 0, litIn: 0 })));
let prev = null;
let timer = 0;

function fmt(n) {
  return n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(1)} KiB` : `${(n / 1048576).toFixed(1)} MiB`;
}

watch(
  () => props.counts,
  (now) => {
    if (!now) {
      prev = null;
      return;
    }
    const t = performance.now();
    now.forEach((c, i) => {
      const p = prev?.[i];
      const led = leds.value[i];
      if (!led) return;
      const reset = !p || c.draws < p.draws;
      if (!reset && c.delivered > p.delivered) led.litOut = t + HOLD_MS;
      if (!reset && c.internal > p.internal) led.litIn = t + HOLD_MS;
      led.delivered = c.delivered;
      led.internal = c.internal;
      led.draws = c.draws;
    });
    prev = now.map((c) => ({ ...c }));
    // Let the flashes expire even if no new reading arrives.
    clearTimeout(timer);
    timer = setTimeout(() => (leds.value = [...leds.value]), HOLD_MS + 10);
  },
);

onBeforeUnmount(() => clearTimeout(timer));

const clean = (s) => s.replace(/\s*\[\?\]$/, "");
const lit = (until) => until > performance.now();
</script>

<template>
  <section class="entropy" :class="{ idle: !counts }">
    <div class="head">
      <span>Entropy</span>
      <span class="dim">{{ counts ? "TRNG activity" : "no machine running" }}</span>
    </div>
    <div class="row">
      <div v-for="(s, i) in sources" :key="s.part" class="src" :title="`${clean(s.part)} — ${s.role}`">
        <span class="led" :class="{ out: lit(leds[i].litOut), in: lit(leds[i].litIn) }"></span>
        <div class="txt">
          <span class="name">{{ clean(s.part) }}</span>
          <span v-if="!counts" class="dim mono">idle</span>
          <span v-else class="dim mono">
            {{ fmt(leds[i].delivered) }} out<template v-if="leds[i].internal"> · {{ fmt(leds[i].internal) }} internal</template>
            · {{ leds[i].draws }} draws
          </span>
        </div>
      </div>
    </div>
  </section>
</template>

<style scoped>
.entropy { align-self: stretch; padding: 12px 14px; border: 1px solid var(--line); border-radius: 8px; background: var(--panel); }
.head { display: flex; justify-content: space-between; margin-bottom: 10px; font: 600 10px/1 var(--mono); letter-spacing: .12em; text-transform: uppercase; color: var(--dim); }
.head .dim { letter-spacing: .04em; text-transform: none; font-weight: 400; }
.row { display: flex; flex-wrap: wrap; gap: 10px 26px; }
.src { display: flex; align-items: center; gap: 10px; }
.txt { display: flex; flex-direction: column; line-height: 1.3; }
.name { font-size: 13px; }
.txt .dim { font-size: 11px; }
.led {
  flex: none; width: 12px; height: 12px; border-radius: 50%;
  background: #12301f; box-shadow: inset 0 1px 2px #000a, 0 0 0 1px #0a1a11;
  transition: background 220ms ease-out, box-shadow 220ms ease-out;
}
.led.out { background: #3cff8f; box-shadow: 0 0 10px 2px #3cff8faa, 0 0 0 1px #1d7a46; transition: none; }
.led.in { box-shadow: 0 0 0 2px #3cff8f, 0 0 8px 1px #3cff8f88; transition: none; }
.led.out.in { box-shadow: 0 0 0 2px #b6ffd5, 0 0 12px 3px #3cff8faa; }
.idle .led { background: #1a1d24; box-shadow: inset 0 1px 2px #000a, 0 0 0 1px #2a2f3a; }
</style>
