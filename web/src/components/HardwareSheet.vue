<script setup>
defineProps({ model: Object });

// Catalog convention: a trailing "[?]" means not yet confirmed against a
// datasheet, BOM or board (src/catalog.rs).
const unsure = (s) => s.endsWith("[?]");
const clean = (s) => s.replace(/\s*\[\?\]$/, "");
</script>

<template>
  <section class="panel">
    <h3>Hardware</h3>
    <dl>
      <dt>MCU</dt>
      <dd><span :class="{ q: unsure(model.mcu.part) }">{{ clean(model.mcu.part) }}</span><small>{{ model.mcu.role }}</small></dd>
      <template v-if="model.secure.length">
        <dt>Secure</dt>
        <dd v-for="c in model.secure" :key="c.part"><span :class="{ q: unsure(c.part) }">{{ clean(c.part) }}</span><small>{{ c.role }}</small></dd>
      </template>
      <dt>Display</dt>
      <dd>
        <span :class="{ q: unsure(model.display.controller) }">{{ clean(model.display.controller) }}</span>
        <small>{{ model.display.width }}×{{ model.display.height }} {{ model.display.format }}</small>
      </dd>
      <template v-if="model.other.length">
        <dt>Board</dt>
        <dd v-for="c in model.other" :key="c.part"><span :class="{ q: unsure(c.part) }">{{ clean(c.part) }}</span><small>{{ c.role }}</small></dd>
      </template>
    </dl>
    <p class="legend dim"><span class="q">dotted</span> = not yet confirmed from a datasheet or board</p>
  </section>
</template>

<style scoped>
dl { margin: 0; display: grid; grid-template-columns: 64px 1fr; gap: 8px 10px; font-size: 13px; }
dt { color: var(--dim); font: 600 10px/20px var(--mono); letter-spacing: .1em; text-transform: uppercase; grid-column: 1; }
dd { margin: 0; grid-column: 2; display: flex; flex-direction: column; }
small { color: var(--dim); font-size: 11px; }
.q { text-decoration: underline dotted var(--warn); text-underline-offset: 3px; }
.legend { font-size: 11px; margin: 14px 0 0; }
</style>
