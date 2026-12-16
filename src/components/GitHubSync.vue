<script setup>
import { computed, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ArrowDown, ArrowUp, Check, CircleAlert, Cloud, ExternalLink, Eye, GitMerge, KeyRound, Laptop, Plug, RefreshCw, ShieldCheck, Trash2, X } from "@lucide/vue";
import AppSwitch from "./AppSwitch.vue";
import AppSelect from "./AppSelect.vue";

const props = defineProps({
  busy: Boolean,
  prepare: { type: Function, required: true },
  refresh: { type: Function, required: true },
});
const emit = defineEmits(["update:busy"]);
const repo = ref(localStorage.getItem("reqly.github.repo") || "");
const branch = ref(localStorage.getItem("reqly.github.branch") || "main");
const token = ref("");
const password = ref("");
const minPasswordLength = 16;
const passwordLength = computed(() => [...password.value].length);
const privatePreference = computed(() => {
  const name = repo.value.trim().toLowerCase();
  const refName = branch.value.trim();
  return name && refName ? `reqly.github.private.${JSON.stringify([name, refName])}` : "";
});
const syncPrivate = ref(false);
const saved = ref({ hasToken: false, hasKey: false });
const loadingCredentials = ref(false);
const credentialError = ref("");
const running = ref("");
const result = ref(null);
const choices = ref({});
const notice = ref("");
const error = ref("");
const kinds = { collections: "集合", groups: "分组", requests: "接口", environments: "环境", private: "私密变量", scripts: "脚本", proxy: "抓包规则" };
const conflicts = computed(() => result.value?.changes.filter(change => change.direction === "conflict") || []);
const ready = computed(() => !loadingCredentials.value && repo.value.trim() && branch.value.trim() && (token.value.trim() || saved.value.hasToken));
const validPassword = computed(() => password.value ? passwordLength.value >= minPasswordLength : saved.value.hasKey);
const resolved = computed(() => conflicts.value.every(change => choices.value[change.path]));
const conflictDeletions = computed(() => conflicts.value.filter(item =>
  (choices.value[item.path] === "local" && item.localDeleted)
  || (choices.value[item.path] === "remote" && item.remoteDeleted),
).length);

function chooseAllConflicts(side) {
  choices.value = Object.fromEntries(conflicts.value.map(item => [item.path, side]));
}

function clearPreview() {
  result.value = null;
  choices.value = {};
}

function resetResult() {
  clearPreview();
  notice.value = error.value = "";
}

function credentials(forget) {
  return invoke("github_sync_credentials", { repo: repo.value.trim(), branch: branch.value.trim(), forget });
}

function setSyncPrivate(enabled) {
  syncPrivate.value = enabled;
  resetResult();
  if (enabled) localStorage.setItem(privatePreference.value, "1");
  else localStorage.removeItem(privatePreference.value);
}

async function getToken() {
  try {
    await openUrl("https://github.com/settings/personal-access-tokens/new");
  } catch (reason) {
    error.value = reason?.message || String(reason);
  }
}

watch([repo, branch], ([name, refName], previous, onCleanup) => {
  resetResult();
  syncPrivate.value = !!privatePreference.value && localStorage.getItem(privatePreference.value) === "1";
  token.value = password.value = credentialError.value = "";
  saved.value = { hasToken: false, hasKey: false };
  loadingCredentials.value = false;
  if (!name.trim() || !refName.trim()) return;
  loadingCredentials.value = true;
  let current = true;
  const timer = setTimeout(async () => {
    try {
      const status = await credentials(false);
      if (current) saved.value = status;
    } catch (reason) {
      if (current) credentialError.value = reason?.message || String(reason);
    } finally {
      if (current) loadingCredentials.value = false;
    }
  }, previous.length ? 250 : 0);
  onCleanup(() => {
    current = false;
    clearTimeout(timer);
  });
}, { immediate: true });

function describe(change) {
  if (change.direction === "conflict") return "冲突";
  if (change.direction === "push") return change.localDeleted ? "删除远端" : "上传";
  return change.remoteDeleted ? "删除本地" : "拉取";
}

async function run(action) {
  if (props.busy || running.value) return;
  running.value = action;
  emit("update:busy", true);
  notice.value = error.value = "";
  try {
    if (action === "forget") {
      saved.value = await credentials(true);
      token.value = password.value = credentialError.value = "";
      clearPreview();
      notice.value = "已清除本机保存的访问令牌和同步密钥";
      return;
    }
    if (action !== "test") await props.prepare();
    const response = await invoke("github_sync", {
      options: {
        action, repo: repo.value.trim(), branch: branch.value.trim(), token: token.value.trim(),
        password: password.value,
        syncPrivate: syncPrivate.value,
        preview: result.value?.preview, choices: { ...choices.value },
      },
    });
    localStorage.setItem("reqly.github.repo", repo.value.trim());
    localStorage.setItem("reqly.github.branch", branch.value.trim());
    credentialError.value = response.credentialError || "";
    if (!credentialError.value) {
      saved.value = { hasToken: response.hasToken, hasKey: response.hasKey };
      token.value = password.value = "";
    }
    clearPreview();
    if (action === "test") {
      notice.value = response.initialized ? "已连接私有仓库，找到同步清单" : "已连接私有仓库，首次同步将创建加密清单";
    } else if (action === "preview") {
      result.value = response;
    } else {
      await props.refresh(response);
      const merged = response.mergedGenerated ? `，合并 ${response.mergedGenerated} 个重复分组` : "";
      notice.value = `同步完成，上传 ${response.pushed} 项，拉取 ${response.pulled} 项${merged} · ${response.commit.slice(0, 7)}`;
    }
  } catch (reason) {
    clearPreview();
    error.value = reason?.message || String(reason);
  } finally {
    running.value = "";
    emit("update:busy", false);
  }
}
</script>

<template>
  <div class="github-sync" :aria-busy="!!running">
    <div class="sync-fields">
      <label class="field"><span>GitHub 私有仓库</span><input v-model="repo" placeholder="用户名/仓库名" :disabled="busy" spellcheck="false" /></label>
      <label class="field"><span>分支</span><input v-model="branch" placeholder="main" :disabled="busy" spellcheck="false" /></label>
      <div class="field">
        <div class="token-heading">
          <label for="github-sync-token">访问令牌</label>
          <button type="button" class="dialog-button" :disabled="busy" title="仅授权同步仓库的 Contents 读写权限" @click="getToken">
            <ExternalLink :size="13" aria-hidden="true" />获取令牌
          </button>
        </div>
        <input id="github-sync-token" v-model="token" type="password" autocomplete="off" :placeholder="saved.hasToken ? '已保存，留空沿用' : '仅授权该仓库的 Contents 读写'" :disabled="busy" @input="resetResult" />
      </div>
      <label class="field"><span>同步密码</span><input v-model="password" type="password" autocomplete="new-password" :placeholder="saved.hasKey ? '已保存密钥，留空沿用' : `至少 ${minPasswordLength} 个字符`" :aria-invalid="!!password && !validPassword" :disabled="busy" @input="resetResult" /></label>
    </div>
    <p v-if="password && !validPassword" role="alert"><CircleAlert :size="14" />同步密码至少需要 {{ minPasswordLength }} 个字符，已输入 {{ passwordLength }} 个</p>
    <dl class="sync-info" aria-label="同步凭据说明">
      <dt><ShieldCheck :size="14" aria-hidden="true" />本机保存</dt>
      <dd>测试连接或预览成功后，本机会安全保存访问令牌和派生密钥</dd>
      <dt><KeyRound :size="14" aria-hidden="true" />更换令牌</dt>
      <dd>只需填写新令牌，同步密码可留空</dd>
      <dt><Laptop :size="14" aria-hidden="true" />其他设备</dt>
      <dd>首次配置时，请输入相同的同步密码</dd>
    </dl>
    <p v-if="credentialError" role="alert"><CircleAlert :size="14" />{{ credentialError }}</p>
    <div class="sync-options">
      <AppSwitch label="同步私密变量" :model-value="syncPrivate" :disabled="busy || !privatePreference"
        title="按环境单独加密。关闭后保留本机和仓库中已有的私密变量。" @update:model-value="setSyncPrivate" />
    </div>
    <div class="sync-actions">
      <button type="button" class="dialog-button" :disabled="busy || !ready || (!!password && !validPassword)" @click="run('test')">
        <span v-if="running === 'test'" class="spinner"></span><Plug v-else :size="14" />测试连接
      </button>
      <button type="button" class="dialog-button" :disabled="busy || !ready || !validPassword" @click="run('preview')">
        <span v-if="running === 'preview'" class="spinner"></span><Eye v-else :size="14" />预览同步
      </button>
      <button v-if="saved.hasToken || saved.hasKey || credentialError" type="button" class="dialog-button danger-outline" :disabled="busy || loadingCredentials" @click="run('forget')">
        <span v-if="running === 'forget'" class="spinner"></span><Trash2 v-else :size="14" />清除本机凭据
      </button>
    </div>
    <div v-if="result" class="sync-preview">
      <strong>{{ result.initialized ? "同步预览" : "首次同步 · 创建 reqly 目录" }}</strong>
      <p v-if="result.changes.length">{{ result.changes.length }} 项变更，{{ conflicts.length }} 项冲突</p>
      <p v-else-if="!result.mergedGenerated">两端数据一致</p>
      <p v-if="result.mergedGenerated">将合并 {{ result.mergedGenerated }} 个重复的「自动生成接口」分组，保留其中的接口和子分组</p>
      <div v-if="conflicts.length" class="sync-actions conflict-actions" role="group" aria-label="快速处理冲突">
        <button type="button" class="dialog-button" :disabled="busy" @click="chooseAllConflicts('local')">
          <Laptop :size="14" aria-hidden="true" />全部保留本地
        </button>
        <button type="button" class="dialog-button" :disabled="busy" @click="chooseAllConflicts('remote')">
          <Cloud :size="14" aria-hidden="true" />全部保留远端
        </button>
      </div>
      <p v-if="conflictDeletions" class="conflict-deletions" role="status">
        <Trash2 :size="14" aria-hidden="true" />确认同步后，{{ conflictDeletions }} 项冲突将按所选版本删除
      </p>
      <div v-if="result.changes.length" class="sync-list">
        <div v-for="item in result.changes" :key="item.path" class="sync-item">
          <span :class="{ warning: item.direction === 'conflict' || item.localDeleted && item.direction === 'push' || item.remoteDeleted && item.direction === 'pull' }">
            <GitMerge v-if="item.direction === 'conflict'" :size="13" />
            <ArrowUp v-else-if="item.direction === 'push'" :size="13" /><ArrowDown v-else :size="13" />
            {{ describe(item) }}
          </span>
          <span :title="`${item.name || '未命名'}\n${item.path}`">{{ kinds[item.path.split('/')[1]] }} · {{ item.name || "未命名" }}</span>
          <AppSelect v-if="item.direction === 'conflict'" v-model="choices[item.path]" :label="`处理冲突 ${item.name}`"
            placeholder="选择保留版本" :disabled="busy" :options="[
              { value: 'local', label: item.localDeleted ? '按本地删除' : '保留本地' },
              { value: 'remote', label: item.remoteDeleted ? '按远端删除' : `保留远端 · ${item.remoteName}` },
            ]" />
        </div>
      </div>
      <div class="sync-actions">
        <button type="button" class="dialog-button" :disabled="busy" @click="clearPreview"><X :size="14" />取消</button>
        <button type="button" class="primary-button" :disabled="busy || !resolved" @click="run('apply')">
          <span v-if="running === 'apply'" class="spinner"></span><RefreshCw v-else :size="14" />确认同步
        </button>
      </div>
    </div>
    <p v-if="notice" role="status"><Check :size="14" />{{ notice }}</p>
    <p v-if="error" role="alert"><CircleAlert :size="14" />{{ error }}</p>
  </div>
</template>

<style scoped>
.github-sync { gap: var(--sync-gap); }
.github-sync, .sync-preview { display: grid; min-width: 0; font-size: 12px; }
.sync-fields { display: grid; grid-template-columns: minmax(0, 3fr) minmax(0, 2fr); align-items: end; gap: 10px; }
.sync-fields .field, .sync-fields input { min-width: 0; font-family: var(--font-sans); }
.token-heading { display: flex; align-items: center; justify-content: space-between; gap: 6px; }
.token-heading .dialog-button { height: 24px; min-width: 0; padding-inline: 7px; gap: 4px; }
.github-sync p { margin: 0; color: var(--muted); line-height: 1.6; overflow-wrap: anywhere; }
.sync-info { display: grid; grid-template-columns: max-content minmax(0, 1fr); gap: 8px 12px; margin: 0; padding: 10px 12px; border: 1px solid var(--line); border-radius: 5px; background: var(--panel); line-height: 1.6; }
.sync-info dt { display: flex; align-items: center; align-self: start; gap: 6px; color: var(--text); font-weight: 600; }
.sync-info dt svg { color: var(--muted); }
.sync-info dt:first-of-type svg { color: var(--status-success); }
.sync-info dd { margin: 0; color: var(--text); }
/* Offset the space around the 15px track inside AppSwitch's 30px click target. */
.sync-options { display: flex; margin-block: -7.5px; }
.sync-actions { display: flex; flex-wrap: wrap; gap: 8px; }
.sync-actions .primary-button { font: inherit; }
.conflict-actions .dialog-button { height: 28px; padding-inline: 9px; }
.sync-preview { border-top: 1px solid var(--line); padding-top: var(--sync-gap); gap: 10px; }
.sync-list { max-height: 260px; overflow: auto; }
.sync-item { display: flex; align-items: center; gap: 12px; min-height: 32px; border-bottom: 1px solid var(--line-soft); }
.sync-item > span:first-child, .github-sync p[role] { display: flex; align-items: center; gap: 5px; color: var(--status-success); }
.sync-item > span:nth-child(2) { flex: 1; min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
.sync-item :deep(.app-select) { max-width: 44%; height: 24px; padding-inline: 7px; }
.sync-item span.warning, .github-sync p[role="alert"], .github-sync p.conflict-deletions { color: var(--red); }
</style>
