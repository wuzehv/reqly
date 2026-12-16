<script setup>
import { Lock, Unlock } from "@lucide/vue";

defineProps({ compact: Boolean });
const isPrivate = defineModel({ type: Boolean, required: true });
</script>

<template>
  <button
    type="button"
    class="variable-privacy"
    :class="[isPrivate ? 'primary-button' : 'dialog-button', { compact }]"
    :aria-label="compact ? '隐私变量' : undefined"
    :aria-pressed="isPrivate"
    :title="isPrivate ? '隐私变量，点击设为公开' : '公开变量，点击设为隐私'"
    @click="isPrivate = !isPrivate"
  >
    <component :is="isPrivate ? Lock : Unlock" :size="13" aria-hidden="true" />
    <span v-if="!compact">{{ isPrivate ? "隐私" : "公开" }}</span>
  </button>
</template>
