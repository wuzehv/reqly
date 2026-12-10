<script setup>
defineProps({ rows: { type: Array, required: true } });
</script>

<template>
  <div class="kv-editor">
    <div class="kv-head"><span></span><span>KEY</span><span>VALUE</span><span></span></div>
    <div v-for="(item, index) in rows" :key="item.id ?? index" class="kv-row">
      <slot :item="item" :index="index">
        <span></span><input :value="item.key" aria-label="键" readonly />
        <div class="kv-value-editor simple"><textarea :value="item.value" rows="1" aria-label="值" readonly></textarea></div>
      </slot>
    </div>
    <slot name="footer" />
  </div>
</template>
