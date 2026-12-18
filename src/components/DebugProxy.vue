<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from "vue";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { confirm, message } from "@tauri-apps/plugin-dialog";
import { ArrowLeftRight, ArrowUpRight, Check, FileInput, Funnel, Link2, List, MonitorCog, Network, Pencil, Play, Plus, QrCode, RefreshCw, Settings2, ShieldCheck, ShieldPlus, Square, Trash2, X } from "@lucide/vue";
import SidebarResizer from "./SidebarResizer.vue";
import AppSwitch from "./AppSwitch.vue";
import ListenerAddressList from "./ListenerAddressList.vue";
import MobileCertificate from "./MobileCertificate.vue";
import RequestWorkbench from "./RequestWorkbench.vue";
import RequestPane from "./RequestPane.vue";
import RequestDuration from "./RequestDuration.vue";
import ScriptEditor from "./ScriptEditor.vue";

const props = defineProps({
  desktop: Boolean,
  visible: Boolean,
  importingCapture: Boolean,
  theme: { type: String, default: "light" },
});
const emit = defineEmits(["create-request-from-url", "import-capture", "open-url"]);
const sidebarWidth = defineModel("sidebarWidth", { type: Number, required: true });
const editorHeight = defineModel("editorHeight", { type: Number, default: 430 });
const trafficWidth = defineModel("trafficWidth", { type: Number });
const trafficPanel = ref(null);
const trafficPanelWidth = ref(0);
const trafficMinWidth = 160;
const trafficMaxWidth = computed(() => Math.max(trafficMinWidth, trafficPanelWidth.value - 5 - 220));
const visibleTrafficWidth = computed({
  get: () => Math.min(trafficMaxWidth.value, Math.max(trafficMinWidth, trafficWidth.value ?? sidebarWidth.value)),
  set: (width) => { trafficWidth.value = width; },
});
watch(trafficPanel, (panel, _, onCleanup) => {
  if (!panel) return;
  const measure = () => { if (panel.clientWidth) trafficPanelWidth.value = panel.clientWidth; };
  measure();
  const observer = new ResizeObserver(measure);
  observer.observe(panel);
  onCleanup(() => observer.disconnect());
}, { flush: "post" });
const profiles = ref([]);
const captureLimit = 500;
const captures = ref([]);
const status = ref(null);
const port = ref(null);
const savedPort = ref(null);
const listenerAddresses = ref([]);
const addressDialog = ref(null);
const mobileCertificate = ref(null);
const loadingAddresses = ref("");
const addressDismissedByEsc = ref(false);
watch([() => status.value?.address, () => props.visible], () => addressDialog.value?.close());

async function openAddresses(mode) {
  const address = status.value?.address;
  if (!address || !props.visible || !addressDialog.value || addressDialog.value.open || loadingAddresses.value) return;
  loadingAddresses.value = mode;
  try {
    if (mode === "certificate") {
      mobileCertificate.value = await invoke("get_debug_proxy_mobile_certificate");
    } else {
      mobileCertificate.value = null;
      listenerAddresses.value = await invoke("get_listener_addresses", { port: Number(new URL(address).port || 80) });
    }
    await nextTick();
    if (props.visible && status.value?.address === address) addressDialog.value?.showModal();
  } catch (error) {
    showError(error);
  } finally {
    loadingAddresses.value = "";
  }
}
const configProfileId = ref("");
const captureId = ref("");
const filter = ref("");
const matchedOnly = ref(false);
const busy = ref(false);
const ready = ref(false);
const activeTab = ref("traffic");
const savingPort = ref(false);
const editingPort = ref(false);
const portInput = ref(null);
const systemProxySupported = ref(false);
const systemState = ref(null);
const applyingSystemProxy = ref(false);
const decryptAll = ref(false);
let systemReadVersion = 0;
async function refreshSystemState() {
  const version = ++systemReadVersion;
  if (!props.visible || applyingSystemProxy.value || !systemProxySupported.value || !savedPort.value) return;
  try {
    const state = await invoke("get_debug_proxy_system_state", { port: savedPort.value });
    if (!disposed && version === systemReadVersion) systemState.value = state;
  } catch (reason) {
    if (!disposed && version === systemReadVersion) {
      systemState.value = null;
      showError(reason);
    }
  }
}
watch(() => [props.visible, savedPort.value, !!status.value, systemProxySupported.value], refreshSystemState);
const certificateStatus = ref(null);
const profileSaveErrors = new Map();
const profile = computed(() => profiles.value.find(({ id }) => id === configProfileId.value));
const visibleCaptures = computed(() => {
  const query = filter.value.trim().toLowerCase();
  return captures.value.filter((item) => {
    if (matchedOnly.value && !item.ruleMatched) return false;
    return !query || `${item.method} ${item.url} ${item.status} ${item.profileName || ""} ${item.upstreamIp || ""}`.toLowerCase().includes(query);
  });
});
const selectedCapture = computed(() => visibleCaptures.value.find((item) => item.id === captureId.value && item.method !== "CONNECT"));
const capture = ref(null);
const loadingCapture = ref(false);
const requestTab = ref("params");
const captureRequestTabs = new Map();

function selectCaptureRequestTab(tab) {
  if (capture.value && requestTab.value !== tab) {
    captureRequestTabs.set(capture.value.id, tab);
  }
  requestTab.value = tab;
}

watch(captures, (items) => {
  if (!captureRequestTabs.size) return;
  const ids = new Set(items.map(({ id }) => id));
  for (const id of captureRequestTabs.keys()) {
    if (!ids.has(id)) captureRequestTabs.delete(id);
  }
});

watch(() => selectedCapture.value?.id, async (id, _, onCleanup) => {
  let current = true;
  onCleanup(() => { current = false; });
  capture.value = null;
  loadingCapture.value = Boolean(id);
  if (!id) return;
  try {
    const detail = await invoke("load_debug_proxy_capture", { id });
    if (current) {
      requestTab.value = captureRequestTabs.get(id) ?? (detail.requestBody ? "body" : "params");
      capture.value = detail;
    }
  } catch (reason) {
    if (current) {
      captureId.value = "";
      showError(reason);
    }
  } finally {
    if (current) loadingCapture.value = false;
  }
});
const detailTab = ref("body");
const detailFullscreen = ref(false);
const captureParams = computed(() => {
  try {
    return [...new URL(capture.value.url).searchParams].map(([key, value]) => ({ key, value }));
  } catch {
    return [];
  }
});
const captureHeaders = computed(() => (capture.value?.requestHeaders || []).map(([key, value]) => ({ key, value })));
const captureResponse = computed(() => {
  const item = capture.value;
  if (!item) return null;
  const requestHeaders = item.requestHeaders || [];
  return {
    status: item.status,
    durationMs: item.durationMs,
    requestHeaders,
    headers: item.responseHeaders || [],
    body: item.responseBody ?? "",
    captureError: item.error || "",
    rawRequest: [
      `${item.method} ${item.url}`,
      ...requestHeaders.map(([name, value]) => `${name}: ${value}`),
      "",
      item.requestBody ?? "",
    ].join("\r\n"),
  };
});
watch(captureId, () => { detailFullscreen.value = false; });
let disposed = false;
let savedProfiles = [];
let profileWrites = Promise.resolve();
const profileTimers = new Map();
const unlisten = [];
const pendingErrors = new Set();
let dialogs = Promise.resolve();

function showError(reason) {
  const text = reason?.message || String(reason);
  if (disposed || pendingErrors.has(text)) return;
  pendingErrors.add(text);
  dialogs = dialogs.then(async () => {
    try {
      if (!disposed) await message(text, { title: "抓包代理", kind: "error" });
    } catch {
      if (!disposed) window.alert(text);
    } finally {
      pendingErrors.delete(text);
    }
  });
}

async function perform(callback) {
  if (busy.value) return;
  busy.value = true;
  try {
    await callback();
  } catch (reason) {
    showError(reason);
  } finally {
    busy.value = false;
  }
}

onMounted(async () => {
  if (!props.desktop) return;
  window.addEventListener("focus", refreshSystemState);
  await perform(async () => {
    const subscribe = async (event, callback) => {
      const stop = await listen(event, callback);
      if (disposed) stop();
      else unlisten.push(stop);
    };
    await subscribe("debug-proxy-captures", ({ payload }) => {
      if (payload.cleared) {
        captures.value = [];
        captureId.value = "";
        return;
      }
      const entries = payload.entries;
      const ids = new Set(entries.map(({ id }) => id));
      captures.value = [...entries.reverse(), ...captures.value.filter(({ id }) => !ids.has(id))].slice(0, captureLimit);
    });
    await subscribe("debug-proxy-error", ({ payload }) => showError(payload));
    await subscribe("debug-proxy-mcp-changed", () => {
      void queueProfileWrite(refreshProxyFromMcp).catch(showError);
    });
    await subscribe("debug-proxy-started", ({ payload }) => {
      if (!status.value) updateStatus(payload);
    });
    const saved = await invoke("load_debug_proxy");
    savedProfiles = structuredClone(saved.profiles);
    profiles.value = saved.profiles;
    status.value = saved.status || status.value;
    systemProxySupported.value = saved.systemProxySupported;
    decryptAll.value = Boolean(saved.decryptAll);
    port.value = saved.port;
    savedPort.value = saved.port;
    const loadedIds = new Set(saved.captures.map(({ id }) => id));
    captures.value = [...captures.value.filter(({ id }) => !loadedIds.has(id)), ...saved.captures.reverse()].slice(0, captureLimit);
    if (!status.value && saved.startupError) showError(saved.startupError);
    configProfileId.value = status.value?.profileId || profiles.value[0]?.id || "";
    ready.value = true;
    certificateStatus.value = await invoke("get_debug_proxy_certificate_status");
  });
});
onUnmounted(() => {
  disposed = true;
  window.removeEventListener("focus", refreshSystemState);
  profileTimers.forEach(clearTimeout);
  unlisten.forEach((stop) => stop());
});

function addProfile() {
  const id = crypto.randomUUID();
  profiles.value.push({ id, name: `配置 ${profiles.value.length + 1}`, rules: "" });
  configProfileId.value = id;
  activeTab.value = "config";
}

async function writeProfiles(items) {
  await invoke("save_debug_proxy_profiles", { profiles: items, expectedProfiles: savedProfiles });
  savedProfiles = items;
}

async function refreshProxyFromMcp() {
  const saved = await invoke("load_debug_proxy");
  if (disposed) return;
  const incoming = saved.profiles;
  const changed = (a, b) => !b || a.name.trim() !== b.name || a.rules !== b.rules;
  const drafts = [];
  for (const local of profiles.value) {
    const before = savedProfiles.find(item => item.id === local.id);
    if (!changed(local, before)) continue;
    const remote = incoming.find(item => item.id === local.id);
    if (!changed(local, remote)) continue;
    if (before && changed(before, remote)) {
      // A pending autosave must not overwrite an MCP edit or recreate a deleted profile.
      cancelProfileTimer(local.id);
      profileSaveErrors.delete(local.id);
      const id = crypto.randomUUID();
      drafts.push({ ...local, id, name: `${local.name}（本地草稿）` });
      if (configProfileId.value === local.id) configProfileId.value = id;
      showError("MCP 已修改或删除同一配置。你的编辑已保留为本地草稿，继续编辑即可保存。");
    } else {
      drafts.push(local);
    }
  }
  savedProfiles = structuredClone(incoming);
  profiles.value = incoming.map(item => drafts.find(d => d.id === item.id) ?? item)
    .concat(drafts.filter(d => !incoming.some(item => item.id === d.id)));
  if (!profile.value || (saved.status?.profileId && saved.status.profileId !== status.value?.profileId
    && !drafts.some(item => item.id === configProfileId.value))) {
    configProfileId.value = saved.status?.profileId || profiles.value[0]?.id || "";
  }
  updateStatus(saved.status);
  await refreshSystemState();
}

function queueProfileWrite(task) {
  const write = profileWrites.then(task);
  profileWrites = write.catch(() => {});
  return write;
}

async function syncProfile(id) {
  const item = profiles.value.find((item) => item.id === id);
  if (!item) return;
  const { name, rules } = item;
  const config = { id, name: name.trim(), rules };
  const saved = savedProfiles.find((item) => item.id === id);
  if (!saved || saved.name !== config.name || saved.rules !== rules) {
    await writeProfiles(saved ? savedProfiles.map((item) => item.id === id ? config : item) : [...savedProfiles, config]);
  }
  profileSaveErrors.delete(id);
}

function cancelProfileTimer(id) {
  clearTimeout(profileTimers.get(id));
  profileTimers.delete(id);
}

async function flushProfiles() {
  if (busy.value || savingPort.value) throw new Error("请等待抓包配置保存完成");
  const pending = [...profileTimers.keys()];
  pending.forEach(cancelProfileTimer);
  await profileWrites;
  for (const id of new Set([...pending, ...profileSaveErrors.keys()])) {
    await queueProfileWrite(() => syncProfile(id));
  }
}

function replaceProfiles(items) {
  savedProfiles = structuredClone(items);
  profiles.value = items;
  if (!profile.value) configProfileId.value = items[0]?.id || "";
  if (status.value && !items.some(item => item.id === status.value.profileId)) status.value.profileId = "";
}

defineExpose({ flushProfiles, replaceProfiles });

function scheduleProfileSave(id) {
  cancelProfileTimer(id);
  profileTimers.set(id, setTimeout(() => {
    profileTimers.delete(id);
    void queueProfileWrite(async () => {
      const item = profiles.value.find((item) => item.id === id);
      if (!item) return;
      try {
        await syncProfile(id);
      } catch (reason) {
        const text = reason?.message || String(reason);
        if (profileSaveErrors.get(id) !== text) showError(text);
        profileSaveErrors.set(id, text);
      }
    });
  }, 350));
}

function activateConfig(id) {
  configProfileId.value = id;
  cancelProfileTimer(id);
  return perform(() => queueProfileWrite(async () => {
    await syncProfile(id);
    if (status.value?.profileId !== id) {
      updateStatus(await invoke("start_debug_proxy", { profileId: id }));
    }
  }));
}

function updateStatus(next) {
  status.value = next;
}

async function savePort() {
  if (port.value === savedPort.value) return;
  if (!Number.isInteger(port.value) || port.value < 1 || port.value > 65535) {
    throw new Error("监听端口须为 1 至 65535");
  }
  savingPort.value = true;
  try {
    const next = await invoke("save_debug_proxy_port", { port: port.value });
    savedPort.value = port.value;
    updateStatus(next);
  } finally {
    savingPort.value = false;
  }
}

function editPort() {
  port.value = savedPort.value;
  editingPort.value = true;
  nextTick(() => {
    portInput.value?.focus();
    portInput.value?.select();
  });
}

function cancelPortEdit() {
  if (savingPort.value) return;
  editingPort.value = false;
  port.value = savedPort.value;
}

function commitPort() {
  if (!editingPort.value) return;
  return perform(async () => {
    await savePort();
    editingPort.value = false;
  });
}

function toggleSystemProxy() {
  return perform(async () => {
    if (systemState.value === null) return;
    applyingSystemProxy.value = true;
    systemReadVersion++;
    try {
      const next = await invoke("set_debug_proxy_system", { enabled: !systemState.value });
      updateStatus(next);
      systemState.value = next.systemProxy;
    } finally {
      applyingSystemProxy.value = false;
      void refreshSystemState();
    }
  });
}

function setDecryption(enabled) {
  return perform(async () => {
    await invoke("set_debug_proxy_decryption", { enabled });
    decryptAll.value = enabled;
  });
}

async function stop() {
  await profileWrites;
  await invoke("stop_debug_proxy");
  updateStatus(null);
}

function deleteProfile() {
  return perform(async () => {
    const id = profile.value.id;
    const remaining = profiles.value.filter((item) => item.id !== id);
    cancelProfileTimer(id);
    await profileWrites;
    if (savedProfiles.some((item) => item.id === id)) {
      await queueProfileWrite(() => writeProfiles(savedProfiles.filter((item) => item.id !== id)));
    }
    if (status.value?.profileId === id) updateStatus((await invoke("load_debug_proxy")).status);
    profileSaveErrors.delete(id);
    profiles.value = remaining;
    configProfileId.value = remaining[0]?.id || "";
  });
}

function installCertificate() {
  return perform(async () => {
    certificateStatus.value = await invoke("install_debug_proxy_certificate");
  });
}

function upgradeCertificate() {
  return perform(async () => {
    const fromMobile = !!mobileCertificate.value;
    const canInstall = !!certificateStatus.value?.store;
    const agreed = await confirm(
      [
        canInstall ? "Reqly 会生成新根证书并安装到当前系统，请在系统提示时授权。" : "当前系统需手动安装更新后的根证书。",
        "更新会替换证书和密钥，自动启动或重启监听并刷新二维码。手机需要重新扫码安装。",
      ].join("\n\n"),
      { title: "更新 Reqly 根证书", kind: "warning", okLabel: canInstall ? "更新并安装" : "更新根证书", cancelLabel: "取消" },
    );
    if (!agreed) return;
    await profileWrites;
    const profileId = savedProfiles.find(item => item.id === configProfileId.value)?.id ?? null;
    const next = await invoke("upgrade_debug_proxy_certificate", { profileId });
    updateStatus(next);
    certificateStatus.value = { ...certificateStatus.value, legacy: false, installed: canInstall };
    await nextTick();
    if (fromMobile && addressDialog.value?.open) {
      try {
        const refreshed = await invoke("get_debug_proxy_mobile_certificate");
        if (addressDialog.value?.open && mobileCertificate.value) mobileCertificate.value = refreshed;
      } catch (error) {
        addressDialog.value?.close();
        throw error;
      }
    } else if (!fromMobile) {
      await openAddresses("certificate");
    }
  });
}

function clearCaptures() {
  return perform(() => invoke("clear_debug_proxy_captures"));
}

</script>

<template>
  <p v-if="!desktop" class="debug-muted">抓包代理可在 Reqly 桌面端使用。</p>
  <div v-else class="debug-proxy" :aria-busy="busy" :class="{ 'address-esc-return': addressDismissedByEsc }" @keydown.tab.capture="addressDismissedByEsc = false">
    <header v-if="ready" class="debug-toolbar">
      <div class="setting-status-row debug-status debug-toolbar-group" :class="{ running: status || savingPort }" role="status">
        <input
          v-if="editingPort"
          ref="portInput"
          v-model.number="port"
          class="debug-port-input"
          type="number"
          min="1"
          max="65535"
          aria-label="监听端口"
          :disabled="savingPort"
          @blur="commitPort"
          @keydown.enter.prevent.stop="commitPort"
          @keydown.esc.prevent.stop="cancelPortEdit"
        />
        <button v-else type="button" class="debug-port-action" :title="`编辑监听端口 ${savedPort}`" :disabled="busy" @click="editPort">
          <code>{{ status ? status.address.replace(/^http:\/\//, "") : `:${savedPort}` }}</code>
          <Pencil :size="12" aria-hidden="true" />
        </button>
        <span class="debug-listener-state">
          <span class="setting-status-dot" aria-hidden="true"></span>
          <strong>{{ savingPort ? "正在保存" : status ? "运行中" : "已停止" }}</strong>
        </span>
        <button v-if="status" type="button" class="icon-button listener-control listener-stop" title="停止监听" aria-label="停止监听" :disabled="busy" @click="perform(stop)"><Square :size="16" fill="currentColor" aria-hidden="true" /></button>
        <button v-else type="button" class="icon-button listener-control listener-start" title="启动监听" aria-label="启动监听" :disabled="busy" @click="perform(async () => updateStatus(await invoke('start_debug_proxy', { profileId: configProfileId || null })))"><Play :size="16" fill="currentColor" aria-hidden="true" /></button>
        <button type="button" class="dialog-button debug-address-trigger" aria-haspopup="dialog" aria-controls="proxy-address-dialog" :aria-busy="loadingAddresses === 'addresses'" :disabled="busy || !status" @click="openAddresses('addresses')">
          <span v-if="loadingAddresses === 'addresses'" class="spinner" aria-hidden="true"></span>
          <Link2 v-else :size="14" aria-hidden="true" /><span>查看地址</span>
        </button>
      </div>
      <div v-if="systemProxySupported" class="debug-bar debug-toolbar-group" role="group" aria-label="代理操作">
        <button v-if="systemProxySupported" type="button" class="dialog-button" :class="{ 'danger-outline': systemState }" :disabled="busy || !status || systemState === null" :aria-pressed="!!systemState" @click="toggleSystemProxy">
          <MonitorCog :size="14" aria-hidden="true" />{{ applyingSystemProxy ? "正在应用…" : systemState ? "关闭系统代理" : "设为系统代理" }}
        </button>
      </div>
      <div class="debug-bar debug-toolbar-group" role="group" aria-label="HTTPS 解包">
        <button v-if="!status && certificateStatus?.legacy" type="button" class="dialog-button" :disabled="busy" @click="upgradeCertificate">
          <RefreshCw :size="14" aria-hidden="true" />更新根证书
        </button>
        <button v-if="certificateStatus?.store !== null" type="button" class="dialog-button" :disabled="busy || certificateStatus?.installed" :title="certificateStatus?.store" @click="installCertificate">
          <ShieldCheck v-if="certificateStatus?.installed" :size="14" aria-hidden="true" />
          <ShieldPlus v-else :size="14" aria-hidden="true" />
          {{ certificateStatus?.installed ? "根证书已安装" : "安装根证书" }}
        </button>
        <button type="button" class="dialog-button debug-address-trigger" aria-haspopup="dialog" aria-controls="proxy-address-dialog"
          :aria-busy="loadingAddresses === 'certificate'" :disabled="busy || !status"
          :title="status ? '手机扫码安装根证书' : '请先启动监听'" @click="openAddresses('certificate')">
          <span v-if="loadingAddresses === 'certificate'" class="spinner" aria-hidden="true"></span>
          <QrCode v-else :size="14" aria-hidden="true" />手机扫码
        </button>
        <AppSwitch :model-value="decryptAll" :disabled="busy" label="解包全部 HTTPS"
          title="切换后立即生效。关闭时仅解包规则匹配的域名，受影响的连接需重新建立。" @update:model-value="setDecryption" />
      </div>
      <nav class="debug-toolbar-group" aria-label="抓包代理页面">
        <div class="tabs debug-tabs">
          <button type="button" :class="{ active: activeTab === 'config' }" :aria-pressed="activeTab === 'config'" @click="activeTab = 'config'"><Settings2 :size="14" aria-hidden="true" />配置管理</button>
          <button type="button" :class="{ active: activeTab === 'traffic' }" :aria-pressed="activeTab === 'traffic'" @click="activeTab = 'traffic'"><List :size="14" aria-hidden="true" />抓包记录</button>
        </div>
      </nav>
    </header>
    <dialog id="proxy-address-dialog" ref="addressDialog" class="debug-address-dialog" aria-labelledby="proxy-address-title" @cancel="addressDismissedByEsc = true" @close="mobileCertificate = null">
      <header>
        <h3 id="proxy-address-title">{{ mobileCertificate ? "手机安装根证书" : "代理地址" }}</h3>
        <button type="button" class="dialog-button danger-outline" autofocus @click="addressDialog.close()"><X :size="14" aria-hidden="true" /><span>关闭</span></button>
      </header>
      <MobileCertificate v-if="mobileCertificate" :certificate="mobileCertificate" :busy="busy" @upgrade="upgradeCertificate" @error="showError" />
      <ListenerAddressList v-else-if="listenerAddresses.length" :addresses="listenerAddresses" @error="showError" />
      <p v-else role="status">暂无可用地址</p>
    </dialog>
    <div v-if="ready && activeTab === 'config'" class="debug-flow workspace-split" :style="{ '--sidebar-width': `${sidebarWidth}px` }">
      <section id="debug-config-list" class="debug-card debug-list debug-config-list" aria-label="代理配置列表">
        <div class="debug-bar">
          <button type="button" class="dialog-button" :disabled="busy || profiles.length >= 30" @click="addProfile"><Plus :size="14" aria-hidden="true" />新建配置</button>
          <span id="debug-profile-hint" class="debug-profile-hint">
            <span><Pencil :size="12" aria-hidden="true" />单击编辑</span>
            <span><Play :size="12" aria-hidden="true" />双击启用</span>
          </span>
        </div>
        <div class="debug-traffic debug-profile-list">
          <button v-for="item in profiles" :key="item.id" type="button" class="debug-profile-row" :aria-pressed="configProfileId === item.id" aria-describedby="debug-profile-hint" :disabled="busy" @click="configProfileId = item.id" @dblclick="activateConfig(item.id)" @keydown.enter.prevent="activateConfig(item.id)">
            <Network :size="14" aria-hidden="true" />
            <span :title="item.name">{{ item.name }}</span>
            <Check v-if="status?.profileId === item.id" class="debug-active-profile" :size="15" aria-label="当前启用" />
          </button>
          <p v-if="!profiles.length" class="debug-muted">暂无配置</p>
        </div>
      </section>
      <SidebarResizer v-model="sidebarWidth" controls="debug-config-list" label="调整配置列表宽度" />
      <section class="debug-card debug-detail debug-config" aria-label="配置详情">
        <template v-if="profile">
          <header class="debug-config-header">
            <label class="field"><span>配置名称</span><input v-model="profile.name" :disabled="busy" @input="scheduleProfileSave(profile.id)" /></label>
            <button type="button" class="dialog-button danger-outline" :disabled="busy" @click="deleteProfile"><Trash2 :size="14" aria-hidden="true" />删除配置</button>
          </header>
          <div class="debug-rules" :inert="busy">
            <strong>转发规则</strong>
            <ScriptEditor :key="`${profile.id}-${theme}`" :model-value="profile.rules" :theme="theme" language="proxy-rules" :show-toolbar="false" @update:model-value="profile.rules = $event; scheduleProfileSave(profile.id)" />
          </div>
          <p id="debug-rules-format" class="debug-muted">每行一条，空格或 Tab 分隔。域名和 IP 可交换顺序，裸 IP 默认转发到 HTTP 80。支持 # 整行注释和空格后的行尾注释。</p>
        </template>
        <p v-else class="debug-muted debug-select-hint">选择一套配置查看或编辑。</p>
      </section>
    </div>
    <div v-else-if="ready" ref="trafficPanel" class="debug-flow workspace-split"
      :class="{ 'capture-placeholders-aligned': !visibleCaptures.length && !capture }"
      :style="{ '--sidebar-width': `${visibleTrafficWidth}px`, '--sidebar-min-width': `${trafficMinWidth}px` }">
      <section id="debug-traffic-list" class="debug-card debug-list" aria-label="抓包记录">
        <div class="debug-bar debug-captures">
          <input v-model="filter" type="search" placeholder="搜索抓包记录" aria-label="搜索抓包记录" />
          <AppSwitch v-model="matchedOnly" label="仅显示命中" />
          <button type="button" class="dialog-button danger-outline" :disabled="busy || !captures.length" @click="clearCaptures"><Trash2 :size="14" aria-hidden="true" />清空记录</button>
        </div>
        <div v-if="visibleCaptures.length" class="debug-traffic">
          <button v-for="item in visibleCaptures" :key="item.id" type="button" class="debug-traffic-row" :disabled="item.method === 'CONNECT'" :aria-pressed="captureId === item.id" :title="item.url" @click="captureId = item.id">
            <span class="debug-traffic-line"><ArrowUpRight :size="13" aria-hidden="true" /><strong class="debug-method">{{ item.method }}</strong><span class="debug-url">{{ item.url }}</span><strong :class="{ 'debug-error': item.status >= 400 }">{{ item.status }}</strong></span>
            <span class="debug-route-line">
              <span v-if="item.ruleMatched" class="debug-rule-hit">命中规则</span>
              <span v-else-if="item.ruleMatched != null">直连</span>
              <span v-if="item.upstreamIp" :title="`上游 IP ${item.upstreamIp}`">{{ item.upstreamIp }}</span>
              <span v-if="item.downgraded" class="debug-downgrade">HTTPS → HTTP</span>
              <RequestDuration class="capture-duration" :milliseconds="item.durationMs" />
            </span>
          </button>
        </div>
        <div v-else class="no-selection capture-placeholder capture-list-placeholder" role="status">
          <span class="capture-placeholder-icon" aria-hidden="true">
            <component :is="captures.length ? Funnel : List" :size="24" :stroke-width="1.6" />
          </span>
          <div class="capture-list-copy">
            <strong>{{ captures.length ? "没有符合筛选条件的记录" : "暂无抓包记录" }}</strong>
            <span v-if="captures.length">{{ filter.trim() ? "试试其他搜索关键词" : "关闭「仅显示命中」可查看其他记录" }}</span>
            <span v-else>{{ status ? "等待请求经过抓包代理" : "启动监听后即可抓包" }}</span>
          </div>
        </div>
      </section>
      <SidebarResizer v-model="visibleTrafficWidth" :min-width="trafficMinWidth" :max-width="trafficMaxWidth" controls="debug-traffic-list" label="调整抓包列表宽度" />
      <RequestWorkbench v-if="capture"
        class="debug-capture-workbench" aria-label="抓包详情"
        v-model:height="editorHeight" v-model:tab="detailTab" v-model:fullscreen="detailFullscreen"
        capture-view :response="captureResponse" :theme="theme"
        @create-request-from-url="emit('create-request-from-url', $event)"
        @open-url="emit('open-url', $event)"
      >
            <RequestPane
              read-only
              :tab="requestTab"
              @update:tab="selectCaptureRequestTab"
              :method="capture.method"
              :url="capture.url"
              :params="captureParams"
              :headers="captureHeaders"
              :body="capture.requestBody || ''"
              :theme="theme"
            >
              <template #actions>
                <button type="button" class="send-button" title="添加到自动生成接口" :disabled="importingCapture" @click="emit('import-capture', capture)">
                  <span v-if="importingCapture" class="spinner" aria-hidden="true"></span>
                  <FileInput v-else :size="17" aria-hidden="true" />{{ importingCapture ? "添加中…" : "添加接口" }}
                </button>
              </template>
            </RequestPane>
      </RequestWorkbench>
      <div v-else class="no-selection capture-placeholder" role="status">
        <span class="capture-placeholder-icon" aria-hidden="true">
          <span v-if="loadingCapture" class="spinner"></span>
          <ArrowLeftRight v-else :size="24" :stroke-width="1.6" />
        </span>
        <strong>{{ loadingCapture ? "正在读取报文…" : "请求与响应" }}</strong>
        <span v-if="!loadingCapture">从左侧选择一条抓包记录，查看报文详情</span>
      </div>
    </div>
  </div>
</template>

<style scoped>
.debug-proxy { display: flex; flex-direction: column; height: 100%; min-height: 0; font: 12px var(--font-sans); }
.debug-toolbar { display: flex; align-items: center; flex: 0 0 auto; padding: 7px 12px; overflow-x: auto; border-bottom: 1px solid var(--line); background: var(--panel); }
.debug-toolbar .debug-toolbar-group { flex: 0 0 auto; flex-wrap: nowrap; align-items: center; white-space: nowrap; }
.debug-toolbar-group + .debug-toolbar-group { position: relative; margin-left: 10px; padding-left: 11px; }
.debug-toolbar-group + .debug-toolbar-group::before { content: ""; position: absolute; left: 0; top: 50%; height: 16px; border-left: 1px solid var(--line); transform: translateY(-50%); }
.debug-toolbar :is(.dialog-button, .primary-button), .debug-address-dialog .dialog-button { height: 30px; min-width: 0; padding-inline: 9px; }
.address-esc-return .debug-address-trigger:focus-visible,
.address-esc-return .debug-address-dialog .dialog-button:focus-visible {
  outline: none;
}
.debug-proxy > p { padding: 0 14px; }
.debug-address-dialog { width: min(420px, 90vw); max-height: 75vh; margin: auto; padding: 16px; overflow: auto; border: 1px solid var(--line); border-radius: 7px; background: var(--panel); color: var(--text); font: inherit; }
.debug-address-dialog::backdrop { background: rgb(0 0 0 / 36%); }
.debug-address-dialog header { display: flex; align-items: center; justify-content: space-between; gap: 12px; }
.debug-address-dialog h3 { margin: 0; }
.debug-address-dialog > p { padding-top: 10px; color: var(--muted); }
.debug-proxy p { margin: 0; }
.debug-muted { color: var(--muted); }
.debug-error { color: var(--red); overflow-wrap: anywhere; }
.debug-bar { display: flex; flex-wrap: wrap; align-items: end; gap: 6px; }
.debug-bar :is(select, input) { min-width: 0; }
.debug-captures { align-items: center; }
.debug-captures > input[type="search"] { flex: 1 1 100px; }
.debug-bar :is(select, input[type="search"]) {
  height: 32px;
  border: 1px solid var(--line);
  border-radius: 4px;
  padding: 0 8px;
  color: var(--text);
  background: var(--panel);
}
.debug-port-action { display: inline-flex; align-items: center; gap: 5px; padding: 2px 4px; border: 0; border-radius: 4px; color: inherit; background: transparent; cursor: pointer; }
.debug-port-action:hover { background: var(--panel-soft); }
.debug-port-input { width: 72px; height: 23px; padding: 0 4px; border: 1px solid var(--line); border-radius: 4px; color: var(--text); background: var(--panel); }
.debug-card { display: grid; gap: 8px; min-width: 0; border: 1px solid var(--line); border-radius: 5px; padding: 8px; background: var(--panel); }
.debug-card.debug-list, .debug-card.debug-config { padding: 12px; border: 0; border-radius: 0; }
.debug-config-list > .debug-bar { align-items: center; justify-content: space-between; flex-wrap: wrap; gap: 8px; padding-bottom: 8px; border-bottom: 1px solid var(--line-soft); }
.debug-profile-hint { display: inline-flex; align-items: center; gap: 8px; color: var(--muted); }
.debug-profile-hint > span { display: inline-flex; align-items: center; gap: 4px; white-space: nowrap; }
.debug-profile-hint > span + span { padding-inline-start: 8px; border-inline-start: 1px solid var(--line); }
.debug-profile-hint .lucide-pencil { color: var(--accent); }
.debug-profile-hint .lucide-play { color: var(--status-success); }
.debug-config-header { display: flex; align-items: end; justify-content: space-between; gap: 12px; padding-bottom: 12px; border-bottom: 1px solid var(--line-soft); }
.debug-config-header .field { flex: 1; min-width: 0; max-width: 400px; }
.debug-config-header .field input { font-family: var(--font-sans); }
.debug-rules { display: flex; flex-direction: column; flex: 1; min-height: 120px; gap: 8px; }
.debug-rules > strong { color: var(--text); }
.debug-listener-state { display: inline-flex; align-items: center; gap: 6px; }
.listener-control { width: 24px; height: 24px; padding: 0; }
.listener-control.listener-start { color: var(--status-success); }
.listener-control.listener-stop { color: var(--red); }
.debug-toolbar .debug-status { flex: 0 0 auto; height: 32px; min-height: 0; padding: 0; border: 0; background: transparent; white-space: nowrap; }
.debug-status code { margin-left: 0; color: var(--text); font-variant-numeric: tabular-nums; }
.debug-tabs { height: 30px; gap: 14px; padding: 0; border: 0; }
.debug-tabs button { font-size: 12px; }
.debug-toolbar button:disabled { opacity: .5; cursor: default; }
.debug-bar .dialog-button { display: inline-flex; align-items: center; justify-content: center; gap: 5px; }
.debug-flow { flex: 1; min-height: 0; grid-template-rows: minmax(0, 1fr); }
.debug-list { min-height: 0; overflow: hidden; grid-template-rows: auto minmax(0, 1fr); }
.debug-traffic { display: flex; flex-direction: column; min-height: 0; overflow-y: auto; }
.debug-traffic > button { flex-shrink: 0; }
.debug-traffic-row { display: grid; gap: 4px; padding: 6px 7px; border: 0; border-bottom: 1px solid var(--line-soft); background: transparent; color: var(--text); text-align: left; cursor: pointer; }
.debug-traffic-line { display: grid; grid-template-columns: 13px auto minmax(0,1fr) auto; align-items: center; gap: 5px; }
.debug-route-line { display: flex; align-items: center; flex-wrap: wrap; gap: 3px 6px; padding-left: 18px; color: var(--muted); font-size: 11px; }
.debug-rule-hit, .debug-downgrade { padding: 1px 4px; border-radius: 3px; }
.debug-rule-hit { background: color-mix(in srgb,var(--status-success) 12%,transparent); color: var(--status-success); }
.debug-downgrade { background: color-mix(in srgb,var(--yellow) 12%,transparent); color: var(--yellow); }
.debug-traffic-row:disabled, .debug-traffic-row:disabled .debug-method, .debug-traffic-row:disabled .debug-error { color: var(--muted); cursor: default; }
.debug-traffic-row:disabled { opacity: .65; }
.debug-traffic-row:hover:enabled, .debug-traffic-row[aria-pressed="true"] { background: var(--panel-soft); }
.debug-profile-row { display: flex; align-items: center; gap: 8px; padding: 8px; border: 0; border-radius: 4px; background: transparent; color: var(--text); text-align: left; cursor: pointer; }
.debug-profile-row:hover { background: var(--panel-soft); }
.debug-profile-row[aria-pressed="true"] { background: color-mix(in srgb, var(--accent) 12%, var(--panel)); box-shadow: inset 2px 0 var(--accent); }
.debug-profile-row span { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.debug-active-profile { flex-shrink: 0; margin-left: auto; color: var(--status-success); }
.debug-url { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.debug-route-line > span { overflow-wrap: anywhere; }
.capture-duration { margin-inline-start: auto; }
.debug-method { color: var(--accent); }
.debug-detail { display: flex; flex-direction: column; min-height: 0; overflow: auto; }
.request-workbench.debug-capture-workbench { min-width: 0; }
.capture-placeholder { min-width: 0; padding: 20px; text-align: center; }
.capture-placeholder-icon { display: grid; place-items: center; width: 48px; height: 48px; margin-bottom: 3px; border-radius: 12px; color: var(--accent); background: color-mix(in srgb, var(--accent) 9%, var(--panel)); }
.capture-placeholders-aligned {
  grid-template-rows: minmax(0, 1fr) auto auto auto minmax(0, 1fr);
  row-gap: 9px;
}
.capture-placeholders-aligned > :is(.debug-list, .sidebar-resizer, .capture-placeholder) {
  grid-row: 1 / -1;
}
.capture-placeholders-aligned > .debug-list {
  grid-template-rows: subgrid;
  row-gap: normal;
}
.capture-placeholders-aligned .debug-captures {
  grid-row: 1;
  align-self: start;
}
.capture-placeholders-aligned .capture-placeholder {
  display: grid;
  grid-template-rows: subgrid;
  justify-content: stretch;
  justify-items: center;
  align-items: start;
}
.capture-list-placeholder { padding: 0; }
.capture-list-copy { display: flex; flex-direction: column; gap: 9px; }
.capture-placeholders-aligned .capture-list-placeholder { grid-row: 2 / 5; }
.capture-placeholders-aligned .capture-list-copy { grid-row: 2 / 4; justify-self: stretch; contain: size; }
.capture-placeholders-aligned > .capture-placeholder { grid-column: 3; }
.capture-placeholders-aligned > .capture-placeholder > :nth-child(1) { grid-row: 2; }
.capture-placeholders-aligned > .capture-placeholder > :nth-child(2) { grid-row: 3; }
.capture-placeholders-aligned > .capture-placeholder > :nth-child(3) { grid-row: 4; }
.debug-select-hint { margin: auto; align-self: center; }
</style>
