<script setup>
import { Plus, X } from "@lucide/vue";
import AppSelect from "./AppSelect.vue";
import ScriptEditor from "./ScriptEditor.vue";
import { isStructuredJson } from "../services/bodyFormat.js";

defineProps({
  rows: { type: Array, required: true },
  multipart: Boolean,
  readOnly: Boolean,
  theme: String,
  rowValue: { type: Function, default: (item) => item.value },
  jsonRow: { type: Function, default: (item) => isStructuredJson(item.value) },
  valueClass: Function,
});
defineEmits(["edit-value", "edit-json", "remove", "add"]);
</script>

<template>
  <div class="kv-editor form-editor">
    <div class="kv-head" :class="{ 'formdata-layout': multipart }">
      <span></span><span v-if="multipart">TYPE</span><span>KEY</span><span>VALUE</span><span></span>
    </div>
    <div v-for="(item, index) in rows" :key="item.id ?? index" class="kv-row" :class="{ 'formdata-layout': multipart }">
      <span v-if="readOnly"></span>
      <input v-else v-model="item.enabled" type="checkbox" aria-label="启用" />
      <span v-if="multipart && readOnly" class="formdata-type">{{ item.type === 'file' ? 'File' : 'Text' }}</span>
      <AppSelect v-else-if="multipart" v-model="item.type" class="formdata-type" label="字段类型"
        :options="[{ value: 'text', label: 'Text' }, { value: 'file', label: 'File' }]" />
      <input :value="item.key" :data-row-key="item.id" :readonly="readOnly" aria-label="字段名" placeholder="字段名" @input="item.key = $event.target.value" />
      <div class="kv-value-editor" :class="[{ json: jsonRow(item) }, valueClass?.(item)]">
        <slot v-if="multipart && item.type === 'file' && $slots.file" name="file" :item="item" />
        <div v-else-if="jsonRow(item)" class="form-json">
          <ScriptEditor :key="theme" :model-value="rowValue(item)" language="json" :theme="theme" :read-only="readOnly" @update:model-value="$emit('edit-json', item, $event)" />
        </div>
        <textarea v-else :value="rowValue(item)" :readonly="readOnly" rows="1" aria-label="字段值" placeholder="字段值" @input="$emit('edit-value', item, $event.target.value)"></textarea>
      </div>
      <button v-if="!readOnly" type="button" class="row-action" title="删除" @click="$emit('remove', index)"><X :size="14" /></button>
    </div>
    <button v-if="!readOnly" type="button" class="add-row" @click="$emit('add')"><Plus :size="14" />添加字段</button>
  </div>
</template>

<style scoped>
.form-json { min-width: 0; }
.form-json :deep(.script-editor-host) { flex: auto; }
.form-json :deep(.script-editor-host .cm-editor),
.form-json :deep(.cm-editor .cm-scroller) { height: auto; }
.form-json :deep(.cm-editor .cm-scroller) { max-height: 65vh; }
.form-json :deep(.cm-editor .cm-content) { padding-bottom: calc(8px + 2lh); }
</style>
