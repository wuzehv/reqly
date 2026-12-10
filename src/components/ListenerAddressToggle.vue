<script setup>
import { Network } from "@lucide/vue";

defineProps({ expanded: Boolean, disabled: Boolean });
</script>

<template>
  <button type="button" class="setting-row-action" :aria-expanded="expanded" :disabled="disabled"
    :title="expanded ? '收起地址' : '查看所有地址'">
    <Network :size="14" aria-hidden="true" />
    <span>{{ expanded ? "收起" : "地址" }}</span>
  </button>
</template>
