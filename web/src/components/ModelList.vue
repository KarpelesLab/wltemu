<script setup>
import { computed } from "vue";

const props = defineProps({ models: Array, modelValue: String });
const emit = defineEmits(["update:modelValue"]);

const groups = computed(() => {
  const g = new Map();
  for (const m of props.models) {
    if (!g.has(m.vendorName)) g.set(m.vendorName, []);
    g.get(m.vendorName).push(m);
  }
  return [...g];
});
</script>

<template>
  <nav>
    <div v-for="[vendor, list] in groups" :key="vendor" class="group">
      <div class="vendor">{{ vendor }}</div>
      <button
        v-for="m in list"
        :key="m.id"
        class="item"
        :class="{ on: m.id === modelValue }"
        @click="emit('update:modelValue', m.id)"
      >
        <span class="name">{{ m.name }}</span>
        <span class="dot" :data-s="m.status" :title="m.status"></span>
      </button>
    </div>
  </nav>
</template>

<style scoped>
.group { margin-bottom: 18px; }
.vendor { font: 600 11px/1 var(--mono); letter-spacing: .12em; text-transform: uppercase; color: var(--dim); padding: 0 10px 8px; }
.item { display: flex; align-items: center; justify-content: space-between; width: 100%; text-align: left; padding: 7px 10px; border-radius: 6px; color: var(--fg); }
.item:hover { background: var(--raise); }
.item.on { background: var(--raise); box-shadow: inset 2px 0 0 var(--accent); }
.dot { width: 7px; height: 7px; border-radius: 50%; background: var(--line); }
.dot[data-s="boots"] { background: var(--warn); }
.dot[data-s="runs"], .dot[data-s="verified"] { background: var(--ok); }
</style>
