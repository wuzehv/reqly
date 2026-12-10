<script setup>
import { ref } from "vue";
import ResponseViewer from "./ResponseViewer.vue";

defineProps({
  response: Object,
  errorMessage: String,
  publicIp: Object,
  theme: String,
  captureView: Boolean,
});
const height = defineModel("height", { type: Number, default: 430 });
const tab = defineModel("tab", { type: String, default: "body" });
const fullscreen = defineModel("fullscreen", { type: Boolean, default: false });
defineEmits(["load-public-ip", "create-request-from-url", "open-url"]);
const container = ref(null);
const dragging = ref(null);

function resize(value) {
  height.value = Math.max(240, Math.min(container.value.clientHeight - 195, value));
}

function start(event) {
  if (event.button !== 0) return;
  dragging.value = event.pointerId;
  event.currentTarget.setPointerCapture(event.pointerId);
  event.preventDefault();
}

function move(event) {
  if (event.pointerId === dragging.value) resize(event.clientY - container.value.getBoundingClientRect().top);
}
</script>

<template>
  <section ref="container" class="request-workbench" :style="{ '--request-editor-height': `${height}px` }">
    <section class="request-editor"><slot /></section>
    <div
      class="request-resizer"
      role="separator"
      aria-label="调整请求与响应区域高度"
      aria-orientation="horizontal"
      :aria-valuenow="height"
      tabindex="0"
      title="拖动调整请求与响应区域高度，双击恢复"
      @pointerdown="start"
      @pointermove="move"
      @lostpointercapture="dragging = null"
      @dblclick="height = 430"
      @keydown.up.prevent="resize(height - 16)"
      @keydown.down.prevent="resize(height + 16)"
    ></div>
    <ResponseViewer
      v-model:tab="tab" v-model:fullscreen="fullscreen"
      :response="response" :error-message="errorMessage" :public-ip="publicIp" :theme="theme" :capture-view="captureView"
      @load-public-ip="$emit('load-public-ip')"
      @create-request-from-url="$emit('create-request-from-url', $event)"
      @open-url="$emit('open-url', $event)"
    />
  </section>
</template>
