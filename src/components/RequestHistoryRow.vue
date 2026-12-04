<script setup>
import { ChevronDown, ChevronRight, CircleX, Clock3 } from "@lucide/vue";

defineProps({
  expanded: Boolean,
  entries: Array,
  selectedId: String,
  deletingIds: Set,
});
defineEmits(["toggle", "select", "delete"]);

const timeFormat = new Intl.DateTimeFormat("zh-CN", { timeStyle: "medium", hourCycle: "h23" });
const dateFormat = new Intl.DateTimeFormat("zh-CN", { month: "numeric", day: "numeric" });
const fullDateFormat = new Intl.DateTimeFormat("zh-CN", { dateStyle: "medium", timeStyle: "medium", hourCycle: "h23" });

function dayLabel(timestamp) {
  const date = new Date(timestamp);
  const today = new Date();
  if (date.toDateString() === today.toDateString()) return "今天";
  return date.getFullYear() === today.getFullYear() ? dateFormat.format(date) : date.toLocaleDateString("zh-CN");
}

function statusTone(entry) {
  const status = entry.response?.status;
  if (entry.error || status >= 400) return "error";
  if (status >= 300) return "redirect";
  if (status >= 200) return "ok";
  return "neutral";
}
</script>

<template>
  <div class="request-history-node">
    <button
      type="button"
      class="request-history-toggle"
      aria-label="请求历史"
      title="请求历史"
      :aria-expanded="expanded"
      @click="$emit('toggle')"
    >
      <ChevronDown v-if="expanded" :size="13" />
      <ChevronRight v-else :size="13" />
    </button>
    <slot />
    <div v-if="expanded" class="request-history-list">
      <div v-if="!entries?.length" class="history-empty" role="status">
        <Clock3 :size="12" />
        {{ entries ? "暂无历史记录" : "正在读取历史记录…" }}
      </div>
      <div v-for="entry in entries" :key="entry.id" class="history-entry-row" :class="{ active: selectedId === entry.id }">
        <button
          type="button"
          class="history-entry"
          :aria-current="selectedId === entry.id ? 'true' : undefined"
          :title="fullDateFormat.format(entry.createdAt)"
          @click="$emit('select', entry)"
        >
          <Clock3 class="history-entry-icon" :size="12" />
          <span class="history-time">
            <span class="history-day">{{ dayLabel(entry.createdAt) }}</span>
            <span>{{ timeFormat.format(entry.createdAt) }}</span>
          </span>
          <span class="history-status" :data-tone="statusTone(entry)">
            {{ entry.error ? "失败" : entry.response?.status ?? "—" }}
          </span>
        </button>
        <button
          type="button"
          class="history-entry-delete"
          :disabled="deletingIds?.has(entry.id)"
          :aria-label="`删除 ${fullDateFormat.format(entry.createdAt)} 的历史记录`"
          title="删除此条历史"
          @click.stop="$emit('delete', entry)"
        ><CircleX :size="13" /></button>
      </div>
    </div>
  </div>
</template>

<style scoped>
.request-history-node { position: relative; padding-left: 17px; }
.request-history-toggle { position: absolute; inset: 0 auto auto 0; width: 17px; height: 32px; display: grid; place-items: center; padding: 0; border: 0; border-radius: 4px; color: var(--muted); background: transparent; cursor: pointer; }
.archive-list .request-history-toggle { height: 28px; }
.request-history-toggle:hover { background: var(--panel-soft); color: var(--text); }
.request-history-list {
  display: grid;
  gap: 2px;
  margin: 2px 0 5px 7px;
  padding-left: 7px;
  border-left: 1px solid var(--line);
  font: 12px var(--font-sans);
}

.history-entry-row {
  display: grid;
  grid-template-columns: minmax(0, 1fr) 22px;
  align-items: center;
  padding-right: 3px;
  border: 1px solid transparent;
  border-radius: 5px;
}
.history-entry {
  display: grid;
  grid-template-columns: 12px minmax(0, 1fr) auto;
  align-items: center;
  gap: 6px;
  min-height: 28px;
  padding: 3px 4px 3px 7px;
  border: 0;
  border-radius: 4px;
  color: var(--text);
  background: transparent;
  text-align: left;
  cursor: pointer;
}

.history-entry-row:hover { background: var(--panel-soft); }
.history-entry-row.active {
  border-color: color-mix(in srgb, var(--accent) 32%, transparent);
  background: color-mix(in srgb, var(--accent) 11%, var(--panel));
}
.history-entry-icon, .history-day { color: var(--muted); }
.history-entry-row.active .history-entry-icon { color: var(--accent); }
.history-entry-delete {
  display: grid;
  place-items: center;
  width: 22px;
  height: 22px;
  padding: 0;
  border: 0;
  border-radius: 4px;
  color: var(--muted);
  background: transparent;
  cursor: pointer;
}
.history-entry-delete:hover, .history-entry-delete:focus-visible {
  color: var(--red);
  background: color-mix(in srgb, var(--red) 12%, transparent);
}
.history-entry-delete:disabled { opacity: .5; cursor: wait; }
.history-time {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
}
.history-day { margin-right: 5px; }
.history-status {
  --status-color: var(--muted);
  min-width: 29px;
  padding: 1px 4px;
  border-radius: 4px;
  background: color-mix(in srgb, var(--status-color) 12%, transparent);
  color: var(--status-color);
  font-size: 11px;
  font-weight: 600;
  line-height: 16px;
  text-align: center;
}
.history-status[data-tone="ok"] { --status-color: var(--green); }
.history-status[data-tone="redirect"] { --status-color: var(--yellow); }
.history-status[data-tone="error"] { --status-color: var(--red); }
.history-empty {
  display: flex;
  align-items: center;
  gap: 6px;
  min-height: 28px;
  padding: 3px 7px;
  color: var(--muted);
}
</style>
