<script setup>
import { computed } from "vue";
import { Braces, Code2, List, ListTree } from "@lucide/vue";
import AppSelect from "./AppSelect.vue";
import ResponseCodeViewer from "./ResponseCodeViewer.vue";
import RequestFields from "./RequestFields.vue";
import RequestBodyEditor from "./RequestBodyEditor.vue";
import FormBodyViewer from "./FormBodyViewer.vue";
import { formatJson, formType } from "../services/bodyFormat.js";

const props = defineProps({
  method: { type: String, required: true },
  url: { type: String, required: true },
  tab: { type: String, required: true },
  params: { type: Array, required: true },
  headers: { type: Array, required: true },
  readOnly: Boolean,
  body: { type: String, default: "" },
  theme: { type: String, default: "light" },
});
defineEmits(["update:method", "update:url", "update:tab", "send"]);
const methods = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];
const methodOptions = computed(() => (methods.includes(props.method) ? methods : [...methods, props.method])
  .map(method => ({ value: method, label: method, class: `method-${method.toLowerCase()}` })));
const tabs = [
  { id: "params", label: "参数", icon: ListTree },
  { id: "headers", label: "请求头", icon: List },
  { id: "body", label: "Body", icon: Braces },
  { id: "post", label: "Post Script", icon: Code2 },
];
const visibleTabs = computed(() => props.readOnly ? tabs.slice(0, 3) : tabs);
const rows = computed(() => props.tab === "params" ? props.params : props.headers);
const count = (items) => props.readOnly ? items.length : items.filter((item) => item.enabled && item.key).length;
const contentType = computed(() => props.headers.find((item) => item.key.toLowerCase() === "content-type")?.value || "");
const formattedJson = computed(() => /json/i.test(contentType.value) || /^\s*[[{]/.test(props.body) ? formatJson(props.body) : null);
const language = computed(() => formattedJson.value !== null ? "json" : /html/i.test(contentType.value) ? "html" : /xml/i.test(contentType.value) ? "xml" : "text");
const bodyType = computed(() => {
  const form = formType(contentType.value);
  if (form) return form === "multipart/form-data" ? "formdata" : "form";
  if (!props.body) return "none";
  if (formattedJson.value !== null || /json/i.test(contentType.value)) return "json";
  if (props.body.startsWith("[二进制内容 · Base64]\n") || /application\/octet-stream/i.test(contentType.value)) return "binary";
  return "text";
});
</script>

<template>
  <div class="url-bar" :class="{ 'capture-url-bar': readOnly, 'capture-url-actions': readOnly && $slots.actions }">
    <span v-if="readOnly" class="method-select captured-method" :class="`method-${method.toLowerCase()}`" aria-label="请求方法">{{ method }}</span>
    <AppSelect v-else :model-value="method" label="请求方法" class="method-select"
      :options="methodOptions" @update:model-value="$emit('update:method', $event)" />
    <input :value="url" :readonly="readOnly" aria-label="请求地址" class="url-input" placeholder="https://api.example.com/users" @input="$emit('update:url', $event.target.value)" @keydown.enter="!readOnly && $emit('send')" />
    <slot name="actions" />
  </div>
  <nav class="tabs" aria-label="请求配置">
    <button v-for="item in visibleTabs" :key="item.id" type="button" :class="{ active: tab === item.id }" @click="$emit('update:tab', item.id)">
      <component :is="item.icon" :size="13" aria-hidden="true" />{{ item.label }}
      <span v-if="item.id === 'params'" class="tab-count">{{ count(params) }}</span>
      <span v-if="item.id === 'headers'" class="tab-count">{{ count(headers) }}</span>
    </button>
  </nav>
  <div class="request-panel">
    <slot>
      <RequestBodyEditor v-if="tab === 'body'" read-only :type="bodyType" :model-value="formattedJson ?? body" :theme="theme">
        <template #form><FormBodyViewer :body="body" :content-type="contentType" :theme="theme" /></template>
        <template #binary><ResponseCodeViewer :content="body" language="text" :theme="theme" /></template>
        <template #text><ResponseCodeViewer :key="`${theme}-${language}`" :content="body" :language="language" :theme="theme" /></template>
      </RequestBodyEditor>
      <RequestFields v-else :rows="rows" />
    </slot>
  </div>
</template>

<style scoped>
.url-bar.capture-url-bar { grid-template-columns: minmax(76px, 104px) minmax(0, 1fr); }
.url-bar.capture-url-actions { grid-template-columns: minmax(0, 76px) minmax(0, 1fr) auto; padding-inline: 12px; }
.capture-url-actions .url-input { border-inline-end: 0; }
.capture-url-actions > :slotted(.send-button) { border-radius: 0 5px 5px 0; padding-inline: 10px; white-space: nowrap; }
.captured-method { display: flex; align-items: center; width: max-content; min-width: 100%; cursor: text; }
</style>
