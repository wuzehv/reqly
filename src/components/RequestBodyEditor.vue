<script setup>
import { Ban, Braces, FileDigit, FileJson, FileText, List, Table2 } from "@lucide/vue";
import ScriptEditor from "./ScriptEditor.vue";

defineProps({
  type: { type: String, required: true },
  theme: String,
  readOnly: Boolean,
});
const body = defineModel({ type: String, default: "" });
defineEmits(["select-type"]);
const types = [
  { id: "none", label: "None", title: "No Body", icon: Ban },
  { id: "json", label: "JSON", title: "application/json", icon: Braces },
  { id: "form", label: "URL Encoded", title: "application/x-www-form-urlencoded", icon: List },
  { id: "formdata", label: "Form Data", title: "multipart/form-data", icon: Table2 },
  { id: "text", label: "Text", title: "text/plain", icon: FileText },
  { id: "binary", label: "Binary", title: "Binary file", icon: FileDigit },
];
</script>

<template>
  <div class="body-editor">
    <div class="body-toolbar">
      <div class="segmented body-type-segmented" role="group" aria-label="请求体类型">
        <button v-for="option in types" :key="option.id" type="button" :title="option.title"
          :class="{ active: type === option.id }" :aria-pressed="type === option.id" :disabled="readOnly"
          @click="$emit('select-type', option.id)">
          <component :is="option.icon" :size="12" aria-hidden="true" />{{ option.label }}
        </button>
      </div>
      <slot name="actions" />
    </div>
    <slot name="before" />
    <slot v-if="type === 'form' || type === 'formdata'" name="form" />
    <slot v-else-if="type === 'binary'" name="binary" />
    <ScriptEditor v-else-if="type === 'json'" :key="theme" v-model="body" language="json" :read-only="readOnly" :theme="theme" />
    <slot v-else-if="type === 'text'" name="text"><textarea v-model="body" :readonly="readOnly" spellcheck="false" placeholder="请求体"></textarea></slot>
    <div v-else class="empty-editor"><FileJson :size="26" /><span>无请求体</span></div>
    <slot name="feedback" />
  </div>
</template>

<style scoped>
.body-type-segmented { max-width: 100%; overflow-x: auto; }
.body-type-segmented button { display: inline-flex; gap: 4px; align-items: center; }
.body-type-segmented button:disabled { cursor: default; }
.body-type-segmented button.active:disabled { opacity: 1; }
</style>
