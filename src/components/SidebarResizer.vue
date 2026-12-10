<script setup>
import { ref } from "vue";

const width = defineModel({ type: Number, required: true });
const props = defineProps({
  controls: { type: String, required: true },
  label: { type: String, required: true },
  minWidth: { type: Number, default: 220 },
  maxWidth: { type: Number, default: 520 },
});

const defaultWidth = 252;
const drag = ref(null);

function resize(value) {
  width.value = Math.min(props.maxWidth, Math.max(props.minWidth, Math.round(value)));
}

function start(event) {
  if (event.button !== 0 || drag.value) return;
  const handle = event.currentTarget;
  handle.focus({ preventScroll: true });
  handle.setPointerCapture(event.pointerId);
  drag.value = { pointerId: event.pointerId, x: event.clientX, width: width.value };
  event.preventDefault();
}

function move(event) {
  if (drag.value?.pointerId !== event.pointerId) return;
  resize(drag.value.width + event.clientX - drag.value.x);
}

function stop(event) {
  if (drag.value?.pointerId === event.pointerId) drag.value = null;
}

function resizeWithKeyboard(event) {
  const widths = {
    ArrowLeft: width.value - 16,
    ArrowRight: width.value + 16,
    Home: props.minWidth,
    End: props.maxWidth,
  };
  if (!Object.hasOwn(widths, event.key)) return;
  event.preventDefault();
  resize(widths[event.key]);
}
</script>

<template>
  <div
    class="sidebar-resizer"
    :class="{ 'sidebar-resizer-dragging': drag }"
    role="separator"
    :aria-label="label"
    aria-orientation="vertical"
    :aria-controls="controls"
    :aria-valuemin="minWidth"
    :aria-valuemax="maxWidth"
    :aria-valuenow="width"
    tabindex="0"
    title="拖动调整宽度，双击恢复"
    @pointerdown="start"
    @pointermove="move"
    @pointerup="stop"
    @pointercancel="stop"
    @lostpointercapture="stop"
    @dblclick="resize(defaultWidth)"
    @keydown="resizeWithKeyboard"
  ></div>
</template>
