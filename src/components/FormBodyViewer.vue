<script setup>
import { ref, watch } from "vue";
import RequestFormFields from "./RequestFormFields.vue";
import ResponseCodeViewer from "./ResponseCodeViewer.vue";
import { formType, parseFormBody } from "../services/bodyFormat.js";

const props = defineProps({
  body: { type: String, required: true },
  contentType: { type: String, required: true },
  theme: { type: String, default: "light" },
});
const rows = ref([]);
const invalid = ref(false);
watch(() => [props.body, props.contentType], async ([body, contentType], _, onCleanup) => {
  let current = true;
  onCleanup(() => { current = false; });
  invalid.value = false;
  rows.value = [];
  try {
    const parsed = await parseFormBody(body, contentType);
    if (current) rows.value = parsed;
  } catch {
    if (current) invalid.value = true;
  }
}, { immediate: true });
</script>

<template>
  <ResponseCodeViewer v-if="invalid" :content="body" language="text" :theme="theme" />
  <RequestFormFields v-else class="form-body-viewer" read-only :rows="rows" :multipart="formType(contentType) === 'multipart/form-data'" :theme="theme" />
</template>

<style scoped>
.form-body-viewer { min-height: 0; flex: 1; overflow: auto; }
</style>
