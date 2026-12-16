<script setup>
import { computed, nextTick, ref, useId, watch } from "vue";
import { Check, ChevronDown } from "@lucide/vue";

defineOptions({ inheritAttrs: false });
const props = defineProps({
  label: { type: String, required: true },
  options: { type: Array, required: true },
  placeholder: { type: String, default: "请选择" },
  disabled: Boolean,
});
const model = defineModel();
const id = useId();
const trigger = ref(null);
const menu = ref(null);
const target = ref(null);
const active = ref(-1);
const position = ref({});
const items = computed(() => props.options.map(option =>
  typeof option === "string" ? { value: option, label: option } : option,
));
const selected = computed(() => items.value.findIndex(item => item.value === model.value));
const current = computed(() => items.value[selected.value]);
let prefix = "";
let lastTyped = 0;

function optionStyle(item) {
  if (item?.backgroundColor) return { backgroundColor: item.backgroundColor, color: item.color };
}

function close() {
  target.value = null;
  prefix = "";
}

function select(index) {
  if (!items.value[index]) return;
  model.value = items.value[index].value;
  close();
}

function reveal() {
  menu.value?.children[active.value]?.scrollIntoView({ block: "nearest" });
}

async function open() {
  if (props.disabled || !items.value.length) return;
  const button = trigger.value;
  button.focus({ preventScroll: true });
  active.value = Math.max(0, selected.value);
  position.value = { visibility: "hidden", minWidth: `${button.offsetWidth}px`, maxHeight: "298px" };
  // Stay in the native dialog's top layer and inherit the surrounding theme.
  target.value = button.closest("dialog, .app-shell") || document.body;
  await nextTick();
  if (!menu.value) return;
  const rect = button.getBoundingClientRect();
  const gap = 5;
  const edge = 8;
  const below = window.innerHeight - rect.bottom - edge - gap;
  const above = rect.top - edge - gap;
  const flip = below < menu.value.offsetHeight && above > below;
  const left = Math.max(edge, rect.left);
  const width = Math.min(rect.width, window.innerWidth - 2 * edge);
  const alignRight = left + menu.value.offsetWidth > window.innerWidth - edge;
  position.value = {
    minWidth: `${width}px`,
    ...(alignRight ? { right: `${edge}px` } : { left: `${left}px`, maxWidth: `${Math.min(420, window.innerWidth - left - edge)}px` }),
    maxHeight: `${Math.min(298, flip ? above : below)}px`,
    ...(flip ? { bottom: `${window.innerHeight - rect.top + gap}px` } : { top: `${rect.bottom + gap}px` }),
  };
  await nextTick();
  reveal();
}

function keydown(event) {
  if (event.key === "Tab") return close();
  if (event.ctrlKey || event.metaKey || event.isComposing) return;
  const key = event.key;
  if (key === "Escape" && !target.value) return;
  const printable = key.length === 1 && key !== " " && !event.altKey;
  if (!printable && !["ArrowDown", "ArrowUp", "Home", "End", "Enter", " ", "Escape"].includes(key)) return;
  event.preventDefault();
  event.stopPropagation();
  if (key === "Escape") return close();
  if (key === "Enter" || key === " ") {
    if (event.repeat) return;
    if (target.value) select(active.value);
    else open();
    return;
  }
  if (!target.value) open();
  const count = items.value.length;
  if (key === "Home") active.value = 0;
  if (key === "End") active.value = count - 1;
  if (key === "ArrowDown") active.value = Math.min(active.value + 1, count - 1);
  if (key === "ArrowUp") active.value = Math.max(active.value - 1, 0);
  if (printable) {
    const now = Date.now();
    prefix = (now - lastTyped < 700 ? prefix : "") + key.toLowerCase();
    lastTyped = now;
    const match = items.value.findIndex(item => item.label.toLowerCase().startsWith(prefix));
    if (match !== -1) active.value = match;
  }
  nextTick(reveal);
}

watch(() => props.disabled || !items.value.length, disabled => { if (disabled) close(); });
watch(target, (parent, _, onCleanup) => {
  if (!parent) return;
  const dismiss = event => {
    if (!menu.value?.contains(event.target) && !trigger.value?.contains(event.target)) close();
  };
  document.addEventListener("pointerdown", dismiss, true);
  document.addEventListener("scroll", dismiss, true);
  window.addEventListener("resize", close);
  window.addEventListener("blur", close);
  onCleanup(() => {
    document.removeEventListener("pointerdown", dismiss, true);
    document.removeEventListener("scroll", dismiss, true);
    window.removeEventListener("resize", close);
    window.removeEventListener("blur", close);
  });
});
</script>

<template>
  <button
    ref="trigger" type="button" class="app-select" role="combobox" v-bind="$attrs"
    :class="{ 'has-option-color': current?.backgroundColor }" :style="optionStyle(current)"
    :aria-label="label" aria-haspopup="listbox" :aria-expanded="!!target"
    :aria-controls="target ? id : undefined"
    :aria-activedescendant="target ? `${id}-${active}` : undefined"
    :disabled="disabled || !items.length"
    @click="target ? close() : open()" @keydown="keydown" @blur="close"
  >
    <slot name="icon" />
    <span :class="current?.class" :title="current?.label">{{ current?.label ?? placeholder }}</span>
    <ChevronDown :size="14" aria-hidden="true" />
  </button>
  <Teleport v-if="target" :to="target">
    <div :id="id" ref="menu" role="listbox" class="app-select-menu" :aria-label="label" :style="position" @mousedown.prevent>
      <div
        v-for="(item, index) in items" :id="`${id}-${index}`" :key="item.value"
        class="app-select-option" role="option" :aria-selected="index === selected"
        :class="{ highlighted: index === active, 'has-option-color': item.backgroundColor }"
        :style="optionStyle(item)" :title="item.label"
        @pointermove="active = index" @click="select(index)"
      >
        <slot name="icon" />
        <span :class="item.class">{{ item.label }}</span>
        <Check v-if="index === selected" :size="15" aria-hidden="true" />
      </div>
    </div>
  </Teleport>
</template>
