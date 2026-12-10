<script setup>
const props = defineProps({
  modelValue: Boolean,
  disabled: Boolean,
  label: { type: String, required: true },
  hideLabel: Boolean,
});
const emit = defineEmits(["update:modelValue"]);

function change(event) {
  const checked = event.target.checked;
  // The parent may wait for a settings write before accepting the change.
  event.target.checked = props.modelValue;
  emit("update:modelValue", checked);
}
</script>

<template>
  <label class="app-switch">
    <input type="checkbox" role="switch" :aria-label="label" :checked="modelValue" :disabled="disabled" @change="change" />
    <span class="switch-track" aria-hidden="true"></span>
    <span v-if="!hideLabel">{{ label }}</span>
  </label>
</template>

<style scoped>
.app-switch { position: relative; display: inline-flex; align-items: center; align-self: center; flex-shrink: 0; height: 30px; gap: 6px; padding: 0 3px; white-space: nowrap; color: var(--text); cursor: pointer; }
.app-switch input { position: absolute; width: 1px; height: 1px; margin: 0; opacity: 0; }
.switch-track { display: inline-flex; align-items: center; width: 26px; height: 15px; box-sizing: border-box; padding: 2px; border-radius: 9px; background: var(--muted); }
.switch-track::after { content: ""; width: 11px; height: 11px; border-radius: 50%; background: white; }
input:checked + .switch-track { background: var(--accent); }
input:checked + .switch-track::after { transform: translateX(11px); }
input:focus-visible + .switch-track { outline: 2px solid var(--accent); outline-offset: 2px; }
.app-switch:has(input:disabled) { opacity: .5; cursor: default; }
</style>
