<script setup>
import { computed, onMounted, ref } from "vue";
import { Archive, ArchiveRestore, Download, Eye, FileUp, RotateCw, Save, Trash2, X } from "@lucide/vue";
import { invoke } from "@tauri-apps/api/core";
import { open, save } from "@tauri-apps/plugin-dialog";
import { relaunch } from "@tauri-apps/plugin-process";

const props = defineProps({
  busy: Boolean,
  desktop: Boolean,
  prepare: { type: Function, required: true },
});
const emit = defineEmits(["update:busy"]);
const snapshots = ref([]);
const mode = ref("");
const source = ref(null);
const preview = ref(null);
const deleteTarget = ref(null);
const password = ref("");
const importPasswordError = ref("");
const notice = ref("");
const error = ref("");
const restartPending = ref(false);
const pendingAction = ref("");
const restarting = ref(false);
const isDev = import.meta.env.DEV;
const minPasswordLength = 8;
const passwordLength = computed(() => [...password.value].length);
const meetsExportPasswordLength = computed(() => passwordLength.value >= minPasswordLength);
const canSubmitPassword = computed(() => mode.value === "export" ? meetsExportPasswordLength.value : Boolean(password.value));
const filter = { name: "Reqly 迁移包", extensions: ["reqly-backup"] };

function command(action, args = {}) {
  return invoke("workspace_backup", { operation: { action, ...args } });
}

async function refresh() {
  snapshots.value = await command("list");
}

async function perform(action, work) {
  if (props.busy || pendingAction.value) return;
  pendingAction.value = action;
  emit("update:busy", true);
  notice.value = "";
  error.value = "";
  try {
    await work();
  } catch (reason) {
    const message = reason?.message || String(reason);
    if (action === "inspectImport") importPasswordError.value = message;
    else error.value = message;
  } finally {
    pendingAction.value = "";
    if (!restartPending.value) emit("update:busy", false);
  }
}

function resetForm(nextMode = "") {
  mode.value = nextMode;
  password.value = "";
  importPasswordError.value = "";
  source.value = null;
  preview.value = null;
  deleteTarget.value = null;
  error.value = "";
}

function dateOf(item) {
  const date = new Date(item.createdAt);
  const month = String(date.getMonth() + 1).padStart(2, "0");
  const day = String(date.getDate()).padStart(2, "0");
  const time = date.toLocaleTimeString("zh-CN", { hourCycle: "h23" });
  return `${date.getFullYear()}-${month}-${day} ${time}`;
}

function createSnapshot() {
  return perform("create", async () => {
    const result = await command("create", { session: await props.prepare() });
    await refresh();
    notice.value = result.missingAttachments.length
      ? `已创建快照，${result.missingAttachments.length} 个附件需要重新选择。`
      : "已创建工作区快照。";
  });
}

function exportBackup() {
  if (!meetsExportPasswordLength.value) return;
  return perform("export", async () => {
    const chosen = await save({ defaultPath: `Reqly-${new Date().toISOString().slice(0, 10)}.reqly-backup`, filters: [filter] });
    if (!chosen) return;
    const path = /\.reqly-backup$/i.test(chosen) ? chosen : `${chosen}.reqly-backup`;
    const result = await command("export", { path, password: password.value, session: await props.prepare() });
    resetForm();
    notice.value = result.missingAttachments.length
      ? `已导出迁移包，${result.missingAttachments.length} 个附件需要重新选择。`
      : "已导出加密迁移包。";
  });
}

function chooseImport() {
  return perform("chooseImport", async () => {
    const path = await open({ multiple: false, filters: [filter] });
    if (!path) return;
    resetForm("import");
    source.value = { path };
  });
}

function inspectSnapshot(id) {
  return perform(id, async () => {
    resetForm();
    source.value = { id };
    preview.value = await command("inspect", source.value);
  });
}

function confirmSnapshotDeletion(item) {
  resetForm();
  deleteTarget.value = item;
}

function deleteSnapshot() {
  const item = deleteTarget.value;
  if (!item) return;
  return perform("delete", async () => {
    try {
      await command("delete", { id: item.id });
    } catch (reason) {
      await refresh().catch(() => {});
      if (!snapshots.value.some((snapshot) => snapshot.id === item.id)) deleteTarget.value = null;
      throw reason;
    }
    snapshots.value = snapshots.value.filter((snapshot) => snapshot.id !== item.id);
    deleteTarget.value = null;
  });
}

function sourceArgs() {
  return source.value.path ? { ...source.value, password: password.value } : source.value;
}

function inspectImport() {
  if (!password.value) return;
  return perform("inspectImport", async () => {
    importPasswordError.value = "";
    preview.value = await command("inspect", sourceArgs());
  });
}

async function restart() {
  if (restarting.value) return;
  restarting.value = true;
  error.value = "";
  try {
    await relaunch();
  } catch (reason) {
    error.value = `请手动重启 Reqly 以完成恢复。${reason?.message || reason}`;
  } finally {
    restarting.value = false;
  }
}

function restore() {
  return perform("restore", async () => {
    await command("restore", { ...sourceArgs(), fingerprint: preview.value.fingerprint, session: await props.prepare() });
    restartPending.value = true;
    resetForm();
    if (!isDev) await restart();
  });
}

onMounted(() => {
  if (props.desktop) void perform("list", refresh);
});
</script>

<template>
  <div v-if="desktop" class="workspace-backups">
    <template v-if="restartPending">
      <p v-if="isDev" role="status">已保存回滚快照。请关闭开发窗口，重新运行 <span class="backup-dev-command">npm run tauri -- dev</span> 以打开恢复后的工作区。</p>
      <p v-else role="status">已保存当前工作区的回滚快照。重启后将打开备份中的工作区。</p>
      <button v-if="!isDev" type="button" class="primary-button" :disabled="restarting" @click="restart">
        <span v-if="restarting" class="backup-spinner" aria-hidden="true"></span>
        <RotateCw v-else :size="14" aria-hidden="true" />
        {{ restarting ? "正在重启…" : "重启 Reqly" }}
      </button>
    </template>
    <template v-else>
      <div class="backup-actions">
        <button type="button" class="dialog-button" :disabled="busy" @click="createSnapshot">
          <span v-if="pendingAction === 'create'" class="backup-spinner" aria-hidden="true"></span>
          <Archive v-else :size="14" aria-hidden="true" />
          {{ pendingAction === "create" ? "正在创建…" : "创建快照" }}
        </button>
        <button type="button" class="dialog-button" :disabled="busy" @click="resetForm('export')">
          <Download :size="14" aria-hidden="true" />导出迁移包
        </button>
        <button type="button" class="dialog-button" :disabled="busy" @click="chooseImport">
          <span v-if="pendingAction === 'chooseImport'" class="backup-spinner" aria-hidden="true"></span>
          <FileUp v-else :size="14" aria-hidden="true" />
          {{ pendingAction === "chooseImport" ? "正在选择…" : "导入迁移包" }}
        </button>
      </div>
      <form v-if="mode && !preview" class="backup-panel" @submit.prevent="mode === 'export' ? exportBackup() : inspectImport()">
        <label class="field">
          <span>{{ mode === "export" ? "设置迁移包密码" : "迁移包密码" }}</span>
          <input
            v-model="password"
            type="password"
            :autocomplete="mode === 'export' ? 'new-password' : 'off'"
            :disabled="busy"
            :aria-describedby="importPasswordError ? 'backup-password-error' : 'backup-password-hint'"
            :aria-invalid="Boolean(importPasswordError)"
            required
            @input="importPasswordError = ''"
          />
        </label>
        <p v-if="mode === 'export'" id="backup-password-hint" class="backup-password-hint">
          <span>至少 {{ minPasswordLength }} 个字符。</span>
          <span v-if="meetsExportPasswordLength" class="backup-password-valid">已达到最低长度</span>
          <span v-else>{{ passwordLength }} / {{ minPasswordLength }}</span>
        </p>
        <p v-else-if="importPasswordError" id="backup-password-error" class="backup-error" role="alert">{{ importPasswordError }}</p>
        <p v-else id="backup-password-hint">请输入导出迁移包时设置的密码。</p>
        <div class="backup-actions">
          <button type="submit" class="primary-button" :disabled="busy || !canSubmitPassword">
            <span v-if="pendingAction === 'export' || pendingAction === 'inspectImport'" class="backup-spinner" aria-hidden="true"></span>
            <Save v-else-if="mode === 'export'" :size="14" aria-hidden="true" />
            <Eye v-else :size="14" aria-hidden="true" />
            <template v-if="mode === 'export'">{{ pendingAction === "export" ? "正在导出…" : "保存加密文件" }}</template>
            <template v-else>{{ pendingAction === "inspectImport" ? "正在验证…" : "预览迁移包" }}</template>
          </button>
          <button type="button" class="dialog-button" :disabled="busy" @click="resetForm()">
            <X :size="14" aria-hidden="true" />取消
          </button>
        </div>
      </form>
      <div v-if="preview" class="backup-panel">
        <strong>恢复 {{ dateOf(preview) }} 的工作区</strong>
        <p>Reqly {{ preview.appVersion }} · {{ preview.collections }} 个集合 · {{ preview.requests }} 个接口 · {{ preview.attachmentCount }} 个附件</p>
        <p>代理{{ preview.proxyEnabled ? "开启" : "关闭" }} · MCP {{ preview.mcpEnabled ? `开启，端口 ${preview.mcpPort}` : "关闭" }}</p>
        <details v-if="preview.missingAttachments.length">
          <summary>{{ preview.missingAttachments.length }} 个附件需要重新选择</summary>
          <ul><li v-for="path in preview.missingAttachments" :key="path">{{ path }}</li></ul>
        </details>
        <p>确认后会自动为当前工作区创建回滚快照。快照保存成功后才会覆盖工作区。{{ isDev ? "开发版需要重新启动开发服务。" : "应用将自动重启。" }}</p>
        <div class="backup-actions">
          <button type="button" class="dialog-button danger-confirm" :disabled="busy" @click="restore">
            <span v-if="pendingAction === 'restore'" class="backup-spinner" aria-hidden="true"></span>
            <ArchiveRestore v-else :size="14" aria-hidden="true" />
            {{ pendingAction === "restore" ? "正在备份并恢复…" : "确认恢复" }}
          </button>
          <button type="button" class="dialog-button" :disabled="busy" @click="resetForm()">
            <X :size="14" aria-hidden="true" />取消
          </button>
        </div>
      </div>
      <div v-if="snapshots.length" class="backup-list">
        <div v-for="item in snapshots" :key="item.id" class="backup-row">
          <div><strong>{{ dateOf(item) }}</strong><span>{{ item.rollback ? "回滚快照 · " : "" }}{{ item.requests }} 个接口</span></div>
          <div class="backup-actions">
            <button type="button" class="dialog-button" :disabled="busy" @click="inspectSnapshot(item.id)">
              <span v-if="pendingAction === item.id" class="backup-spinner" aria-hidden="true"></span>
              <ArchiveRestore v-else :size="14" aria-hidden="true" />
              {{ pendingAction === item.id ? "正在读取…" : "恢复" }}
            </button>
            <button type="button" class="dialog-button danger-outline" :disabled="busy" @click="confirmSnapshotDeletion(item)">
              <Trash2 :size="14" aria-hidden="true" />删除
            </button>
          </div>
          <div v-if="deleteTarget?.id === item.id" class="backup-panel backup-delete-confirm" role="group" aria-label="删除快照确认">
            <p>永久删除这份{{ item.rollback ? "回滚快照" : "本地快照" }}？</p>
            <div class="backup-actions">
              <button type="button" class="dialog-button danger-confirm" :disabled="busy" @click="deleteSnapshot">
                <span v-if="pendingAction === 'delete'" class="backup-spinner" aria-hidden="true"></span>
                <Trash2 v-else :size="14" aria-hidden="true" />
                {{ pendingAction === "delete" ? "正在删除…" : "确认删除" }}
              </button>
              <button type="button" class="dialog-button" :disabled="busy" @click="resetForm()">
                <X :size="14" aria-hidden="true" />取消
              </button>
            </div>
          </div>
        </div>
      </div>
      <p v-else-if="!busy">还没有本地快照。</p>
      <p v-if="busy" role="status">正在处理备份…</p>
      <p v-else-if="notice" role="status">{{ notice }}</p>
    </template>
    <p v-if="error" class="backup-error" role="alert">{{ error }}</p>
  </div>
  <p v-else class="workspace-backups">工作区快照和迁移可在 Reqly 桌面端使用。</p>
</template>

<style scoped>
.workspace-backups { display: grid; gap: 10px; color: var(--text); font-size: 12px; }
.workspace-backups p { margin: 0; color: var(--muted); line-height: 1.6; overflow-wrap: anywhere; }
.backup-actions, .backup-row { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; }
.backup-panel, .backup-list { display: grid; gap: 8px; padding: 9px; border: 1px solid var(--line); border-radius: 5px; background: var(--panel); }
.backup-panel ul { max-height: 120px; overflow: auto; overflow-wrap: anywhere; }
.backup-row { justify-content: space-between; }
.backup-row + .backup-row { border-top: 1px solid var(--line); padding-top: 8px; }
.backup-row > div:first-child { display: grid; gap: 2px; }
.backup-delete-confirm { flex: 1 0 100%; }
.backup-row span { color: var(--muted); }
.workspace-backups .backup-error { color: var(--red); }
.backup-dev-command { color: var(--text); font-weight: 600; }
.backup-password-hint { display: flex; flex-wrap: wrap; justify-content: space-between; gap: 4px 8px; }
.backup-password-valid { color: var(--status-success, var(--green)); }
.workspace-backups .dialog-button { display: inline-flex; align-items: center; justify-content: center; gap: 6px; }
.workspace-backups .primary-button { padding-inline: 12px; }
.workspace-backups button:disabled { opacity: .5; cursor: default; }
.backup-spinner { width: 12px; height: 12px; flex: 0 0 auto; border: 2px solid color-mix(in srgb, currentColor 30%, transparent); border-top-color: currentColor; border-radius: 50%; animation: backup-spin .75s linear infinite; }
@keyframes backup-spin { to { transform: rotate(360deg); } }
@media (prefers-reduced-motion: reduce) {
  .backup-spinner { animation: none; }
}
</style>
