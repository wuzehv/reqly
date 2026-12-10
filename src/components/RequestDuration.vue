<script setup>
import { Clock3 } from "@lucide/vue";

defineProps({ milliseconds: Number });
</script>

<template>
  <span v-if="milliseconds != null" class="request-duration" :title="`耗时 ${milliseconds} ms`">
    <Clock3 :size="13" aria-hidden="true" />{{ milliseconds }} ms
  </span>
</template>

<style scoped>
.request-duration { display: inline-flex; align-items: center; gap: 4px; white-space: nowrap; font-variant-numeric: tabular-nums; }
</style>
