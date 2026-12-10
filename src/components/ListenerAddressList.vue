<script setup>
import { onUnmounted, ref } from "vue";
import { Check, Copy } from "@lucide/vue";

defineProps({ addresses: { type: Array, required: true } });
const emit = defineEmits(["error"]);
const copied = ref("");
let reset;

async function copy(address) {
  try {
    await navigator.clipboard.writeText(address);
    copied.value = address;
    clearTimeout(reset);
    reset = setTimeout(() => { copied.value = ""; }, 1200);
  } catch (error) {
    emit("error", error);
  }
}

onUnmounted(() => clearTimeout(reset));
</script>

<template>
  <div class="mcp-address-list">
    <div v-for="address in addresses" :key="address" class="mcp-address-row">
      <code :title="address">{{ address }}</code>
      <button type="button" :title="copied === address ? '已复制' : '复制地址'" :aria-label="`复制 ${address}`" @click="copy(address)">
        <Check v-if="copied === address" :size="14" /><Copy v-else :size="14" />
      </button>
    </div>
  </div>
</template>
