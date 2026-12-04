<script setup>
import { computed, nextTick, onBeforeUnmount, onMounted, reactive, ref, toRaw, watch } from "vue";
import { getVersion } from "@tauri-apps/api/app";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { check } from "@tauri-apps/plugin-updater";
import { relaunch } from "@tauri-apps/plugin-process";
import ResponseViewer from "./components/ResponseViewer.vue";
import ScriptEditor from "./components/ScriptEditor.vue";
import WorkspaceBackups from "./components/WorkspaceBackups.vue";
import RequestHistoryRow from "./components/RequestHistoryRow.vue";
import { captureHistoryParameters, historyRequestData, readBrowserHistory, readBrowserHistoryEntry, saveBrowserHistory, clearBrowserHistory, deleteBrowserHistoryEntry } from "./services/requestHistory.js";
import {
  AlertTriangle,
  Archive,
  ArchiveRestore,
  Check,
  ChevronDown,
  ChevronRight,
  ChevronsUp,
  ClipboardPaste,
  Code2,
  Copy,
  CopyPlus,
  Download,
  Ellipsis,
  FileJson,
  FileInput,
  FileUp,
  Folder,
  FolderPlus,
  GripVertical,
  List,
  ListX,
  Lock,
  Moon,
  Network,
  Pencil,
  Pin,
  Plus,
  RefreshCw,
  Save,
  Search,
  Send,
  Server,
  Settings2,
  Sparkles,
  Sun,
  Terminal,
  Trash2,
  Unlock,
  X,
} from "@lucide/vue";

const uid = () => crypto.randomUUID();
function importedProfileName(name, profiles) {
  const existingNames = new Set(profiles.map((profile) => profile.name));
  let candidate;
  do {
    const number = crypto.getRandomValues(new Uint32Array(1))[0] % 1000000;
    candidate = `${name} (${String(number).padStart(6, "0")})`;
  } while (existingNames.has(candidate));
  return candidate;
}
const cloneData = (value) => JSON.parse(JSON.stringify(toRaw(value)));
const pair = (key = "", value = "") => ({ id: uid(), key, value, enabled: true });
const environmentVariable = (key = "", value = "", isPrivate = true) => ({ ...pair(key, value), isPrivate });
const formDataPair = (key = "", value = "") => ({ ...pair(key, value), type: "text" });
const defaultPreScript = "// 发送集合内的请求前运行\n// pm.environment.set(\"token\", \"your-token\");";
const defaultPreScriptTemplate = "// 使用无引号占位符，分组可将其绑定到环境变量或固定值";
const defaultPostScript = "// 收到响应后运行\n// if (pm.response.code === 401) { /* 刷新凭证 */ }";
const legacyBatchData = "[\n  {\n    \"id\": 1\n  },\n  {\n    \"id\": 2\n  }\n]";
const SIDEBAR_MIN_WIDTH = 220;
const SIDEBAR_COMPACT_WIDTH = 340;
const SIDEBAR_HIDE_COUNT_WIDTH = 400;
const themeColors = ["#d65f35", "#3276c3", "#27805f", "#7654b5", "#b94b68"];
const commonRequestHeaders = [
  "Accept",
  "Accept-Encoding",
  "Accept-Language",
  "Authorization",
  "Cache-Control",
  "Content-MD5",
  "Content-Type",
  "Cookie",
  "If-Match",
  "If-Modified-Since",
  "If-None-Match",
  "Origin",
  "Referer",
  "User-Agent",
  "X-Api-Key",
  "X-Nonce",
  "X-Request-Id",
  "X-Requested-With",
  "X-Signature",
  "X-Timestamp",
];
const commonRequestHeaderValues = {
  accept: ["application/json", "text/plain", "application/xml", "text/html", "*/*"],
  "accept-encoding": ["gzip, deflate, br", "gzip, deflate", "identity"],
  "accept-language": ["zh-CN,zh;q=0.9", "en-US,en;q=0.9", "th-TH,th;q=0.9,en;q=0.8"],
  authorization: ["Bearer ", "Basic "],
  "cache-control": ["no-cache", "no-store", "max-age=0", "public, max-age=3600"],
  "content-type": ["application/json", "application/x-www-form-urlencoded", "multipart/form-data", "text/plain", "application/xml", "application/octet-stream"],
  "if-match": ["*"],
  "if-none-match": ["*"],
  "x-requested-with": ["XMLHttpRequest"],
};
const mcpTools = [
  { name: "reqly_list_collections", description: "列出集合、子分组和请求" },
  { name: "reqly_list_environments", description: "列出环境和当前环境" },
  { name: "reqly_list_environment_variables", description: "列出环境中的公开变量" },
  { name: "reqly_create_environment_variable", description: "新增公开或隐私环境变量" },
  { name: "reqly_update_environment_variable", description: "修改公开环境变量" },
  { name: "reqly_switch_environment", description: "切换工作区当前环境" },
  { name: "reqly_create_collection", description: "创建一级集合" },
  { name: "reqly_create_subgroup", description: "创建二级分组" },
  { name: "reqly_create_request", description: "创建请求、Post Script 和批量数据" },
  { name: "reqly_update_request", description: "修改已保存的请求和批量数据" },
  { name: "reqly_delete_request", description: "永久删除请求" },
  { name: "reqly_list_script_templates", description: "列出 Pre Script 模板" },
  { name: "reqly_create_script_template", description: "创建 Pre Script 模板" },
  { name: "reqly_update_script_template", description: "更新 Pre Script 模板" },
  { name: "reqly_bind_script_template", description: "绑定模板和占位符" },
  { name: "reqly_run_request", description: "运行已保存的请求" },
];
const makeRequest = (name = "新请求", url = "") => ({
  id: uid(),
  name,
  method: "GET",
  url,
  params: [pair()],
  headers: [pair("Accept", "application/json")],
  bodyType: "none",
  body: "",
  bodies: { json: "", text: "", binary: "" },
  bodyEnvironmentValues: { json: {}, text: {}, binary: {} },
  formBody: [pair()],
  formData: [formDataPair()],
  postScript: defaultPostScript,
  batchData: "",
  batchPlaceholderNames: [],
  cookieMode: "inherit",
  pinned: false,
});

const defaultWorkspace = () => {
  const request = makeRequest("示例请求", "https://httpbin.org/get");
  const environmentId = uid();
  return {
    collections: [{ id: uid(), name: "我的接口", expanded: true, cookiePolicy: "environment", preScriptProfileId: "", preScriptPlaceholders: [], requests: [request], requestCount: 1, requestsLoaded: true, groups: [] }],
    preScriptProfiles: [],
    selectedRequestId: request.id,
    variables: [],
    environments: [{ id: environmentId, name: "Default", color: "#ffffff", isDefault: true, variables: [environmentVariable("baseUrl", "https://httpbin.org", false)] }],
    activeEnvironmentId: environmentId,
    proxy: { enabled: false, url: "http://127.0.0.1:7890", username: "", password: "" },
    mcp: { enabled: true, port: 3765 },
    appearance: { mode: "light", accent: themeColors[0], sidebarWidth: 252, requestEditorHeight: 430, consoleHeight: 300, settingsWidth: 520, templateListWidth: 220 },
  };
};

const workspace = reactive(defaultWorkspace());
const sidebarCompact = computed(() => (workspace.appearance.sidebarWidth || 252) < SIDEBAR_COMPACT_WIDTH);
const sidebarHideCounts = computed(() => (workspace.appearance.sidebarWidth || 252) < SIDEBAR_HIDE_COUNT_WIDTH);
const ready = ref(false);
const startupError = ref("");
const openRequestIds = ref([]);
const visibleRequestIds = ref([]);
const recentRequestIds = ref([]);
const requestTabSwitcher = ref(null);
const requestTabSwitcherList = ref(null);
const requestTabsElement = ref(null);
const requestTabsAvailableWidth = ref(832);
const requestTabMenuOpen = ref(false);
const requestTabSearch = ref("");
const activeTab = ref("params");
const responseTab = ref("body");
const response = ref(null);
const responseFullscreen = ref(false);
const publicIpState = reactive({ loading: false, address: "", provider: "", error: "" });
const sendingRequestIds = reactive(new Set());
const sending = computed(() => sendingRequestIds.has(editorRequest.value?.id));
const saveState = ref("saved");
const settingsOpen = ref(false);
const environmentMenuOpen = ref(false);
const batchEnvironmentMenuOpen = ref(false);
const settingsEnvironmentId = ref(workspace.activeEnvironmentId);
const mcpRuntime = reactive({ running: false, port: null, applying: false, error: "" });
const mcpAddresses = ref([]);
const mcpAddressesOpen = ref(false);
const copiedMcpAddress = ref("");
const artifactImportInput = ref(null);
const importingArtifact = ref(false);
const importProgress = reactive({ open: false, percent: 0, label: "" });
const searchText = ref("");
const errorMessage = ref("");
const bodyFormatError = ref("");
const formImportOpen = ref(false);
const formImportText = ref("");
const formImportMode = ref("auto");
const formImportStrategy = ref("replace");
const formImportError = ref("");
const curlImportOpen = ref(false);
const curlImportText = ref("");
const curlImportError = ref("");
const curlImporting = ref(false);
const curlImportTargetId = ref("");
const curlImportTargetSearch = ref("");
const curlImportTargetMenuOpen = ref(false);
const batchOpen = ref(false);
const batchRunning = ref(false);
const batchStopping = ref(false);
const batchError = ref("");
const batchResults = ref([]);
const batchPlaceholders = ref([]);
const selectedBatchResultId = ref("");
const batchResponseTab = ref("body");
const batchResponseFullscreen = ref(false);
const batchProgress = reactive({ current: 0, total: 0 });
const batchDialogSize = reactive({ width: 0, height: 0 });
const editingCollectionId = ref("");
const sidebarActionMenuKey = ref("");
const draggedRequest = ref(null);
const requestDropTarget = reactive({ id: "", position: "" });
const scriptCollectionId = ref("");
const scriptTemplateManagerOpen = ref(false);
const selectedPreScriptProfileId = ref("");
const templateManagerRef = ref(null);
const placeholderVariableSearch = reactive({});
const activePlaceholderVariableMenu = ref("");
const placeholderVariableMenuPosition = reactive({ top: 0, left: 0, width: 0 });
const activeHeaderSuggestionRow = ref("");
const headerSuggestionMenuPosition = reactive({ top: 0, left: 0, width: 0 });
const activeHeaderValueSuggestionRow = ref("");
const headerValueSuggestionMenuPosition = reactive({ top: 0, left: 0, width: 0 });
const scriptLogs = ref([]);
const consoleOpen = ref(false);
const consoleUnread = ref(0);
const variableDraftKey = ref("");
const variableDraftValue = ref("");
const variableDraftIsPrivate = ref(true);
const pendingInitialVariableTargets = new Map();
const environmentDraftName = ref("");
const subNamespaceParent = ref("");
const subNamespaceDraft = ref("");
const collapsedNamespaces = reactive({});
const collapsedSettings = reactive({ theme: true, accent: true, mcp: true, proxy: true, variables: false, backups: true, about: true });
const appVersion = ref("");
const updaterState = reactive({
  checking: false,
  available: false,
  version: "",
  notes: "",
  downloading: false,
  downloaded: false,
  progress: 0,
  error: "",
  checked: false,
});
const dismissedUpdateVersion = ref("");
let pendingUpdate = null;
let updateCheckTimer;
let lastUpdateCheckAt = 0;
const confirmDialog = reactive({
  open: false,
  title: "",
  message: "",
  confirmLabel: "确认",
  cancelLabel: "取消",
  resolve: null,
});
const resizingSidebar = ref(false);
const resizingRequest = ref(false);
const resizingConsole = ref(false);
const resizingSettings = ref(false);
const resizingTemplateList = ref(false);
const requestSessions = new Map();
const expandedHistory = reactive(new Set());
const historyByRequest = reactive(new Map());
const historyLoadTokens = new Map();
const historyClears = reactive(new Map());
const historyClearTimes = new Map();
const deletingHistoryIds = reactive(new Set());
let openingHistory = null;
const selectedHistory = ref(null);
const historyDraft = ref(null);
const historyResult = ref(null);
const historyError = ref("");
const historyRequestTab = ref("params");
const historyResponseTab = ref("body");
const restoredTabSummaries = new Map();
const requestDetails = reactive(new Map());
const loadingRequestGroups = reactive(new Set());
const requestGroupLoadPromises = new Map();
const requestSearchResults = ref([]);
const jsonValueEditors = reactive({});
const noticeMessage = ref("");
let saveTimer;
let noticeTimer;
let importProgressTimer;
const requestSaveTimers = new Map();
const dirtyRequestDetails = new Map();
let workspaceWriteQueue = Promise.resolve();
const backupBusy = ref(false);
let stopWorkspaceListener;
let stopRequestDetailListener;
let stopRequestDeletedListener;
let stopMcpRequestListener;
let stopArtifactProgressListener;
let mcpRequestQueue = Promise.resolve();
let requestSelectionVersion = 0;
let requestSearchTimer;
let suppressWorkspaceSave = 0;
let workspaceSyncVersion = 0;

function appendConsole(entry) {
  scriptLogs.value.push({
    id: uid(),
    time: new Date().toLocaleTimeString([], { hour12: false }),
    requestName: selectedRequest.value?.name || "Workspace",
    ...entry,
  });
  if (scriptLogs.value.length > 500) scriptLogs.value.splice(0, scriptLogs.value.length - 500);
  if (!consoleOpen.value) consoleUnread.value = Math.min(99, consoleUnread.value + 1);
}

function toggleConsole() {
  consoleOpen.value = !consoleOpen.value;
  if (consoleOpen.value) consoleUnread.value = 0;
}

function askConfirm({ title, message, confirmLabel = "确认", cancelLabel = "取消" }) {
  if (confirmDialog.resolve) confirmDialog.resolve(false);
  confirmDialog.title = title;
  confirmDialog.message = message;
  confirmDialog.confirmLabel = confirmLabel;
  confirmDialog.cancelLabel = cancelLabel;
  confirmDialog.open = true;
  return new Promise((resolve) => {
    confirmDialog.resolve = resolve;
    nextTick(() => document.querySelector(".confirm-dialog .danger-confirm")?.focus());
  });
}

function resolveConfirm(result) {
  if (!confirmDialog.open) return;
  confirmDialog.open = false;
  const resolve = confirmDialog.resolve;
  confirmDialog.resolve = null;
  resolve?.(result);
}

const isTauri = () => Boolean(window.__TAURI_INTERNALS__);
const isWindows = () => /Windows/i.test(navigator.userAgent);
const supportsAutoUpdate = () => isTauri() && /(Windows|Macintosh|Mac OS X)/i.test(navigator.userAgent);
const updaterSupported = computed(supportsAutoUpdate);
const updateNoticeVisible = computed(() =>
  updaterState.available
  && !updaterState.downloaded
  && updaterState.version !== dismissedUpdateVersion.value,
);
const updaterStatusText = computed(() => {
  if (!updaterSupported.value) return "当前平台暂不支持自动更新";
  if (updaterState.checking) return "正在检查更新";
  if (updaterState.downloading) return `正在下载 ${updaterState.progress}%`;
  if (updaterState.available) return `发现新版本 v${updaterState.version}`;
  if (updaterState.error) return "更新检查失败";
  if (updaterState.checked) return "已是最新版本";
  return "尚未检查更新";
});

async function checkForUpdates(silent = false) {
  if (!supportsAutoUpdate() || updaterState.checking || updaterState.downloading) return;
  lastUpdateCheckAt = Date.now();
  updaterState.checking = true;
  updaterState.error = "";
  updaterState.checked = false;
  try {
    const update = await check();
    if (pendingUpdate && pendingUpdate !== update) {
      await pendingUpdate.close();
    }
    pendingUpdate = update;
    if (update) {
      updaterState.available = true;
      updaterState.version = update.version;
      updaterState.notes = update.body || "";
      if (!silent) showNotice(`发现新版本 v${update.version}`);
    } else {
      updaterState.available = false;
      updaterState.version = "";
      updaterState.notes = "";
      if (!silent) showNotice("当前已是最新版本");
    }
    updaterState.checked = true;
  } catch (error) {
    updaterState.error = String(error?.message || error);
    if (!silent) showNotice(`检查更新失败：${updaterState.error}`);
  } finally {
    updaterState.checking = false;
  }
}

const UPDATE_CHECK_INTERVAL = 4 * 60 * 60 * 1000;
const SETTINGS_BACKDROP_SAFE_WIDTH = 160;
const UPDATE_FOCUS_THROTTLE = 15 * 60 * 1000;

async function automaticallyCheckForUpdates(force = false) {
  if (!supportsAutoUpdate()) return;
  if (!force && Date.now() - lastUpdateCheckAt < UPDATE_FOCUS_THROTTLE) return;
  await checkForUpdates(true);
}

function handleUpdateFocus() {
  if (document.visibilityState === "visible") void automaticallyCheckForUpdates();
}

function startAutomaticUpdateChecks() {
  if (!supportsAutoUpdate()) return;
  window.addEventListener("focus", handleUpdateFocus);
  document.addEventListener("visibilitychange", handleUpdateFocus);
  updateCheckTimer = window.setInterval(() => void automaticallyCheckForUpdates(true), UPDATE_CHECK_INTERVAL);
}

function openSettings() {
  environmentMenuOpen.value = false;
  requestTabMenuOpen.value = false;
  settingsEnvironmentId.value = workspace.activeEnvironmentId;
  settingsOpen.value = true;
}

function closeSettingsFromBackdrop(event) {
  if (backupBusy.value) return;
  if (event.target !== event.currentTarget) return;
  const panel = event.currentTarget.querySelector(".settings-panel");
  if (!panel || event.clientX >= panel.getBoundingClientRect().left - SETTINGS_BACKDROP_SAFE_WIDTH) return;
  settingsOpen.value = false;
}

function sidebarMenuOpen(type, id) {
  return sidebarActionMenuKey.value === `${type}:${id}`;
}

function toggleSidebarMenu(event, type, id) {
  event.stopPropagation();
  const key = `${type}:${id}`;
  sidebarActionMenuKey.value = sidebarActionMenuKey.value === key ? "" : key;
}

function closeSidebarMenu() {
  sidebarActionMenuKey.value = "";
}

function openUpdateSettings() {
  openSettings();
  collapsedSettings.about = false;
  nextTick(() => document.querySelector(".about-section")?.scrollIntoView({ block: "center" }));
}
async function downloadAndInstallUpdate() {
  if (!pendingUpdate || updaterState.checking || updaterState.downloading) return;
  updaterState.downloading = true;
  updaterState.downloaded = false;
  updaterState.error = "";
  updaterState.progress = 0;
  let contentLength = 0;
  let downloadedBytes = 0;
  try {
    await pendingUpdate.downloadAndInstall((event) => {
      if (event.event === "Started") {
        contentLength = event.data.contentLength || 0;
        downloadedBytes = 0;
        updaterState.progress = 0;
      } else if (event.event === "Progress") {
        downloadedBytes += event.data.chunkLength;
        updaterState.progress = contentLength
          ? Math.min(100, Math.round((downloadedBytes / contentLength) * 100))
          : 0;
      } else if (event.event === "Finished") {
        updaterState.progress = 100;
      }
    });
    updaterState.downloaded = true;
    if (!isWindows()) await relaunch();
  } catch (error) {
    updaterState.downloaded = false;
    updaterState.error = String(error?.message || error);
    showNotice(`更新失败：${updaterState.error}`);
  } finally {
    updaterState.downloading = false;
  }
}

async function initializeUpdater() {
  if (!isTauri()) return;
  try {
    appVersion.value = await getVersion();
  } catch (error) {
    updaterState.error = `读取版本失败：${String(error?.message || error)}`;
  }
  if (supportsAutoUpdate()) await automaticallyCheckForUpdates(true);
}

const requestContainers = (collection) => [collection, ...(collection.groups || [])];
const collectionRequests = (collection) => requestContainers(collection).flatMap((group) => group.requests || []);
const collectionRequestCount = (collection) => requestContainers(collection).reduce((total, group) => total + Number(group.requestCount || group.requests?.length || 0), 0);

function findRequestLocation(requestId) {
  for (const collection of workspace.collections) {
    for (const group of requestContainers(collection)) {
      const request = group.requests.find((item) => item.id === requestId);
      if (request) return { collection, group, request };
    }
  }
  return null;
}

function resolveRequestGroup(group) {
  for (const collection of workspace.collections) {
    if (collection.id === group.id) return collection;
    const child = (collection.groups || []).find((item) => item.id === group.id);
    if (child) return child;
  }
  return group;
}

function findRequestGroupById(groupId) {
  for (const collection of workspace.collections) {
    if (collection.id === groupId) return { collection, group: collection };
    const group = (collection.groups || []).find((item) => item.id === groupId);
    if (group) return { collection, group };
  }
  return null;
}

async function loadGroupRequests(group) {
  if (!group || group.requestsLoaded || !isTauri()) return;
  const pendingLoad = requestGroupLoadPromises.get(group.id);
  if (pendingLoad) return pendingLoad;
  loadingRequestGroups.add(group.id);
  const load = (async () => {
    const requests = await invoke("load_group_requests", { groupId: group.id });
    suppressWorkspaceSave += 1;
    try {
      group.requests = requests;
      group.requestsLoaded = true;
      group.requestCount = requests.length;
      await nextTick();
    } finally {
      suppressWorkspaceSave = Math.max(0, suppressWorkspaceSave - 1);
    }
  })();
  requestGroupLoadPromises.set(group.id, load);
  try {
    await load;
  } finally {
    if (requestGroupLoadPromises.get(group.id) === load) requestGroupLoadPromises.delete(group.id);
    loadingRequestGroups.delete(group.id);
  }
}

async function unloadGroupRequests(group) {
  if (!isTauri() || !group?.requestsLoaded || selectedRequestGroup.value?.id === group.id) return;
  await persist();
  suppressWorkspaceSave += 1;
  try {
    group.requests = [];
    group.requestsLoaded = false;
    await nextTick();
  } finally {
    suppressWorkspaceSave = Math.max(0, suppressWorkspaceSave - 1);
  }
}

async function ensureRequestVisible(requestId) {
  let location = findRequestLocation(requestId);
  if (location || !isTauri()) return location;
  const located = await invoke("locate_request", { requestId });
  if (!located) return null;
  const container = findRequestGroupById(located.containerId);
  if (!container) return null;
  container.collection.expanded = true;
  container.group.expanded = true;
  await loadGroupRequests(container.group);
  return findRequestLocation(requestId);
}

async function toggleCollection(collection) {
  collection.expanded = !collection.expanded;
  if (collection.expanded) await loadGroupRequests(collection);
  else {
    await unloadGroupRequests(collection);
    for (const group of collection.groups || []) await unloadGroupRequests(group);
  }
}

async function toggleSubgroup(group) {
  group.expanded = !group.expanded;
  if (group.expanded) await loadGroupRequests(group);
  else await unloadGroupRequests(group);
}

function toggleCollectionFromRow(event, collection) {
  if (event.target.closest(".row-action, input")) return;
  toggleCollection(collection);
}

function toggleSubgroupFromRow(event, group) {
  if (event.target.closest(".row-action, input")) return;
  toggleSubgroup(group);
}

async function collapseAllCollections() {
  searchText.value = "";
  if (isTauri()) await persist();
  suppressWorkspaceSave += 1;
  try {
    for (const collection of workspace.collections) {
      collection.expanded = false;
      for (const group of collection.groups || []) group.expanded = false;
      if (!isTauri()) continue;
      for (const group of requestContainers(collection)) {
        if (!group.requestsLoaded || selectedRequestGroup.value?.id === group.id) continue;
        group.requests = [];
        group.requestsLoaded = false;
      }
    }
    await nextTick();
  } finally {
    suppressWorkspaceSave = Math.max(0, suppressWorkspaceSave - 1);
  }
  await persist();
}

function requestSummary(request) {
  return {
    id: request.id,
    name: request.name,
    method: request.method,
    url: request.url,
    archived: Boolean(request.archived),
    pinned: Boolean(request.pinned),
  };
}

function normalizeRequest(request, inheritedPostScript = defaultPostScript) {
  request.archived ??= false;
  request.pinned ??= false;
  request.params ||= [pair()];
  request.headers ||= [pair()];
  request.bodyType ||= "none";
  request.body ||= "";
  normalizeRequestBodyStorage(request);
  request.formBody ||= [pair()];
  request.formData ||= [formDataPair()];
  request.formData.forEach((item) => (item.type ||= "text"));
  request.postScript ??= inheritedPostScript || defaultPostScript;
  request.batchData ??= "";
  request.batchPlaceholderNames ??= [];
  request.cookieMode = ["inherit", "disabled", "manual"].includes(request.cookieMode) ? request.cookieMode : "inherit";
  return request;
}

function rawBodyType(bodyType) {
  return ["json", "text", "binary"].includes(bodyType) ? bodyType : "";
}

function normalizeRequestBodyStorage(request) {
  const currentType = rawBodyType(request.bodyType);
  const bodies = request.bodies && typeof request.bodies === "object" && !Array.isArray(request.bodies)
    ? request.bodies
    : {};
  bodies.json ??= "";
  bodies.text ??= "";
  bodies.binary ??= "";
  if (currentType) bodies[currentType] = String(request.body ?? bodies[currentType] ?? "");
  request.bodies = bodies;

  const source = request.bodyEnvironmentValues;
  const nested = source && typeof source === "object" && !Array.isArray(source)
    && (["json", "text", "binary"].some((type) => source[type] && typeof source[type] === "object" && !Array.isArray(source[type])));
  if (nested) {
    source.json ||= {};
    source.text ||= {};
    source.binary ||= {};
    request.bodyEnvironmentValues = source;
  } else {
    request.bodyEnvironmentValues = { json: {}, text: {}, binary: {} };
    if (currentType && source && typeof source === "object" && !Array.isArray(source)) {
      request.bodyEnvironmentValues[currentType] = source;
    }
  }
  request.body = currentType ? bodies[currentType] : String(request.body || "");
}

function cacheRequestDetail(request) {
  requestDetails.delete(request.id);
  requestDetails.set(request.id, request);
  while (requestDetails.size > 50) {
    const protectedIds = new Set([request.id, workspace.selectedRequestId]);
    const oldestId = [...requestDetails.keys()].find((id) => !protectedIds.has(id));
    if (!oldestId) break;
    requestDetails.delete(oldestId);
  }
  return request;
}

async function loadRequestDetail(requestId) {
  if (!requestId || requestDetails.has(requestId)) return requestDetails.get(requestId) || null;
  if (!isTauri()) {
    const request = findRequestLocation(requestId)?.request;
    return request?.params ? request : null;
  }
  const request = await invoke("load_request", { requestId });
  if (!request) return null;
  return cacheRequestDetail(normalizeRequest(request));
}

const selectedRequestLocation = computed(() => findRequestLocation(workspace.selectedRequestId));
const selectedRequest = computed(() =>
  requestDetails.get(workspace.selectedRequestId)
    || (selectedRequestLocation.value?.request?.params ? selectedRequestLocation.value.request : null),
);
const REQUEST_TAB_MIN_WIDTH = 120;
const REQUEST_TAB_MAX_WIDTH = 270;
const REQUEST_TAB_FIXED_WIDTH = 90;
const requestTabTextWidthCache = new Map();
let requestTabMeasureContext = null;

function requestTabWidth(name) {
  if (!requestTabTextWidthCache.has(name)) {
    if (!requestTabMeasureContext && typeof document !== "undefined") {
      requestTabMeasureContext = document.createElement("canvas").getContext("2d");
      if (requestTabMeasureContext) requestTabMeasureContext.font = "600 12px system-ui, sans-serif";
    }
    const textWidth = requestTabMeasureContext?.measureText(name).width || name.length * 12;
    requestTabTextWidthCache.set(name, Math.min(REQUEST_TAB_MAX_WIDTH, Math.max(REQUEST_TAB_MIN_WIDTH, Math.ceil(textWidth) + REQUEST_TAB_FIXED_WIDTH)));
  }
  return requestTabTextWidthCache.get(name);
}

function requestTabData(id) {
  const request = requestDetails.get(id) || findRequestLocation(id)?.request || restoredTabSummaries.get(id);
  const name = request?.name || "加载中…";
  return {
    id,
    name,
    method: request?.method || "",
    archived: Boolean(request?.archived),
    width: requestTabWidth(name),
  };
}
const openRequestTabs = computed(() => openRequestIds.value.map(requestTabData));
const visibleRequestTabs = computed(() => visibleRequestIds.value.map(requestTabData));
const requestTabSwitcherTabs = computed(() => requestTabSwitcher.value?.ids.map(requestTabData) || []);
const filteredOpenRequestTabs = computed(() => {
  const query = requestTabSearch.value.trim().toLowerCase();
  if (!query) return openRequestTabs.value;
  return openRequestTabs.value.filter((tab) => `${tab.method} ${tab.name}`.toLowerCase().includes(query));
});
const hasWorkspaceRequests = computed(() => workspace.collections.some((collection) => collectionRequestCount(collection) > 0));
const activeRequestBody = computed({
  get: () => editorRequest.value ? requestBodyValue(editorRequest.value) : "",
  set: (value) => {
    if (editorRequest.value) setRequestBodyValue(editorRequest.value, value);
  },
});

const selectedCollection = computed(() => selectedRequestLocation.value?.collection || null);
const selectedRequestGroup = computed(() => selectedRequestLocation.value?.group || null);
const displayedRequestId = computed(() => selectedHistory.value?.requestId || workspace.selectedRequestId);
const displayedRequestLocation = computed(() => selectedHistory.value
  ? findRequestLocation(displayedRequestId.value)
  : selectedRequestLocation.value);
const displayedRequestTab = computed(() => selectedHistory.value ? historyRequestTab.value : activeTab.value);
const editorRequestGroup = computed(() => displayedRequestLocation.value?.group);
const editorCollection = computed(() => displayedRequestLocation.value?.collection);
const editorRequest = computed(() => selectedHistory.value ? historyDraft.value : selectedRequest.value);
const editorResponse = computed(() => selectedHistory.value ? historyResult.value : response.value);
const editorResponseTab = computed({
  get: () => selectedHistory.value ? historyResponseTab.value : responseTab.value,
  set: (value) => {
    if (selectedHistory.value) historyResponseTab.value = value;
    else responseTab.value = value;
  },
});
const requestConfigTabs = [
  { id: "params", label: "参数" },
  { id: "headers", label: "请求头" },
  { id: "body", label: "Body" },
  { id: "post", label: "Post Script" },
];

const curlImportTargets = computed(() => generatedCollectionsLast(workspace.collections).flatMap((collection) => [
  { id: collection.id, label: collection.name, kind: "一级集合" },
  ...(collection.groups || []).map((group) => ({
    id: group.id,
    label: `${collection.name} / ${group.name}`,
    kind: "二级分组",
  })),
]));
const curlImportTargetName = computed(() => {
  return curlImportTargets.value.find((target) => target.id === curlImportTargetId.value)?.label || "我的接口";
});
const filteredCurlImportTargets = computed(() => {
  const query = curlImportTargetSearch.value.trim();
  if (!query) return curlImportTargets.value;
  return curlImportTargets.value
    .filter((target) => fuzzyVariableMatch(target.label, query))
    .sort((left, right) => {
      const normalized = query.toLowerCase();
      const leftLabel = left.label.toLowerCase();
      const rightLabel = right.label.toLowerCase();
      const leftRank = leftLabel.startsWith(normalized) ? 0 : leftLabel.includes(normalized) ? 1 : 2;
      const rightRank = rightLabel.startsWith(normalized) ? 0 : rightLabel.includes(normalized) ? 1 : 2;
      return leftRank - rightRank || left.label.length - right.label.length || left.label.localeCompare(right.label);
    });
});

const scriptGroupLocation = computed(() => findRequestGroupById(scriptCollectionId.value));
const scriptCollection = computed(() =>
  scriptGroupLocation.value?.group || null,
);

function preScriptProfile(profileId) {
  return workspace.preScriptProfiles.find((profile) => profile.id === profileId) || null;
}

function effectivePreScriptProfileId(group) {
  if (!group) return "";
  return parentCollectionForGroup(group)?.preScriptProfileId || "";
}

function effectivePreScriptProfile(group) {
  return preScriptProfile(effectivePreScriptProfileId(group));
}

const selectedPreScriptProfile = computed(() => preScriptProfile(selectedPreScriptProfileId.value));
const activePreScriptProfile = computed(() => effectivePreScriptProfile(scriptCollection.value));
const activePreScriptPlaceholders = computed(() => preScriptPlaceholderNames(activePreScriptProfile.value));
const selectedPreScriptProfileGroups = computed(() => {
  const profileId = selectedPreScriptProfile.value?.id;
  if (!profileId) return [];
  return workspace.collections.filter((collection) => collection.preScriptProfileId === profileId).map((collection) => collection.name);
});

const filteredCollections = computed(() => {
  const query = searchText.value.trim().toLowerCase();
  if (!query) return generatedCollectionsLast(workspace.collections);
  if (isTauri()) {
    const byContainer = new Map();
    for (const request of requestSearchResults.value) {
      if (!byContainer.has(request.containerId)) byContainer.set(request.containerId, []);
      byContainer.get(request.containerId).push(request);
    }
    return generatedCollectionsLast(workspace.collections.map((collection) => ({
      ...collection,
      expanded: true,
      requests: byContainer.get(collection.id) || [],
      groups: (collection.groups || []).map((group) => ({
        ...group,
        expanded: true,
        requests: byContainer.get(group.id) || [],
      })).filter((group) => group.name.toLowerCase().includes(query) || group.requests.length),
    })).filter((collection) => collection.name.toLowerCase().includes(query) || collection.requests.length || collection.groups.length));
  }
  return generatedCollectionsLast(workspace.collections
    .map((collection) => {
      const collectionMatches = collection.name.toLowerCase().includes(query);
      const requests = collectionMatches ? collection.requests : collection.requests.filter(
        (request) => request.name.toLowerCase().includes(query) || request.url.toLowerCase().includes(query),
      );
      const groups = (collection.groups || []).map((group) => {
        const groupMatches = group.name.toLowerCase().includes(query);
        const groupRequests = collectionMatches || groupMatches ? group.requests : group.requests.filter(
          (request) => request.name.toLowerCase().includes(query) || request.url.toLowerCase().includes(query),
        );
        return { ...group, expanded: true, requests: groupRequests };
      }).filter((group) => collectionMatches || group.name.toLowerCase().includes(query) || group.requests.length);
      return { ...collection, expanded: true, requests, groups };
    })
    .filter((collection) => collection.name.toLowerCase().includes(query) || collection.requests.length || collection.groups.length));
});

const activeRequests = (collection) => collection.requests
  .filter((request) => !request.archived)
  .sort((left, right) => Number(Boolean(right.pinned)) - Number(Boolean(left.pinned)));
const archivedRequests = (collection) => collection.requests.filter((request) => request.archived);

const activeEnvironment = computed(() =>
  workspace.environments.find((environment) => environment.id === workspace.activeEnvironmentId)
    || workspace.environments[0],
);
const activeEnvironmentVariables = computed(() => activeEnvironment.value?.variables || []);
const defaultEnvironment = computed(() => workspace.environments.find((environment) => environment.isDefault) || workspace.environments[0]);
const activeEnvironmentIsDefault = computed(() => activeEnvironment.value?.id === defaultEnvironment.value?.id);
const settingsEnvironment = computed(() =>
  workspace.environments.find((environment) => environment.id === settingsEnvironmentId.value)
    || activeEnvironment.value,
);
const settingsEnvironmentVariables = computed(() => settingsEnvironment.value?.variables || []);

function environmentTextColor(color) {
  const match = /^#([0-9a-f]{6})$/i.exec(color || "");
  if (!match) return "#263139";
  const value = Number.parseInt(match[1], 16);
  const red = (value >> 16) & 255;
  const green = (value >> 8) & 255;
  const blue = value & 255;
  return (red * 299 + green * 587 + blue * 114) / 1000 >= 155 ? "#263139" : "#ffffff";
}

function environmentVariables(environmentId = workspace.activeEnvironmentId) {
  const environment = workspace.environments.find((item) => item.id === environmentId);
  if (!environment) throw new Error(`未找到环境：${environmentId}`);
  return environment.variables;
}

function hasEnvironmentValue(item, environmentId = workspace.activeEnvironmentId) {
  return !workspace.environments.find((environment) => environment.id === environmentId)?.isDefault
    && Object.prototype.hasOwnProperty.call(item.environmentValues || {}, environmentId);
}

function requestValue(item, environmentId = workspace.activeEnvironmentId) {
  return hasEnvironmentValue(item, environmentId) ? item.environmentValues[environmentId] : item.value;
}

function setRequestValue(item, value, environmentId = workspace.activeEnvironmentId) {
  const environment = workspace.environments.find((candidate) => candidate.id === environmentId);
  if (!environment || environment.isDefault || selectedHistory.value) {
    item.value = value;
    return;
  }
  item.environmentValues ||= {};
  item.environmentValues[environmentId] = value;
}

function hasBodyEnvironmentValue(request, environmentId = workspace.activeEnvironmentId) {
  const type = rawBodyType(request.bodyType);
  return !workspace.environments.find((environment) => environment.id === environmentId)?.isDefault
    && Boolean(type)
    && Object.prototype.hasOwnProperty.call(request.bodyEnvironmentValues?.[type] || {}, environmentId);
}

function requestBodyValue(request, environmentId = workspace.activeEnvironmentId) {
  const type = rawBodyType(request.bodyType);
  if (!type) return request.body || "";
  return hasBodyEnvironmentValue(request, environmentId)
    ? request.bodyEnvironmentValues[type][environmentId]
    : request.bodies?.[type] || "";
}

function initialRequestTab(request) {
  if (!request) return "params";
  const enabledRows = (rows) => (rows || []).filter((item) => item.enabled && item.key?.trim());
  const hasBody = request.bodyType === "form"
    ? enabledRows(request.formBody).length > 0
    : request.bodyType === "formdata"
      ? enabledRows(request.formData).some((item) => item.type !== "file" || requestValue(item)?.trim())
      : Boolean(rawBodyType(request.bodyType) && requestBodyValue(request)?.trim());
  if (hasBody) return "body";
  if (enabledRows(request.params).length) return "params";

  const hasCustomHeaders = enabledRows(request.headers).some((item) =>
    item.key.trim().toLowerCase() !== "accept"
    || requestValue(item)?.trim().toLowerCase() !== "application/json",
  );
  if (hasCustomHeaders || (request.cookieMode && request.cookieMode !== "inherit")) return "headers";

  const script = request.postScript?.trim();
  if (script && script !== defaultPostScript.trim()) return "post";
  return "params";
}

function setRequestBodyValue(request, value, environmentId = workspace.activeEnvironmentId) {
  const type = rawBodyType(request.bodyType);
  if (!type) {
    request.body = value;
    return;
  }
  const environment = workspace.environments.find((candidate) => candidate.id === environmentId);
  if (!environment || environment.isDefault || request === historyDraft.value) {
    request.bodies ||= { json: "", text: "", binary: "" };
    request.bodies[type] = value;
    request.body = value;
    return;
  }
  request.bodyEnvironmentValues ||= { json: {}, text: {}, binary: {} };
  request.bodyEnvironmentValues[type] ||= {};
  request.bodyEnvironmentValues[type][environmentId] = value;
}

function selectBodyType(request, bodyType) {
  const previousType = rawBodyType(request.bodyType);
  if (previousType) {
    request.bodies ||= { json: "", text: "", binary: "" };
    request.bodies[previousType] = request.body;
  }
  request.bodyType = bodyType;
  const nextType = rawBodyType(bodyType);
  request.body = nextType ? request.bodies?.[nextType] || "" : "";
  bodyFormatError.value = "";
  focusBodyEditor(bodyType);
}

function focusBodyEditor(bodyType) {
  nextTick(() => {
    const editor = document.querySelector(".body-editor");
    if (!editor) return;
    if (bodyType === "json") editor.querySelector(".cm-content")?.focus();
    else if (bodyType === "text") editor.querySelector(":scope > textarea")?.focus();
    else if (bodyType === "form" || bodyType === "formdata") editor.querySelector("[data-row-key]")?.focus();
    else if (bodyType === "binary") editor.querySelector(".binary-file-editor button")?.focus();
  });
}

function selectRequestTab(tabId) {
  if (selectedHistory.value) {
    historyRequestTab.value = tabId;
  } else {
    activeTab.value = tabId;
    const id = workspace.selectedRequestId;
    if (id) {
      const session = requestSessions.get(id) || {};
      requestSessions.set(id, { ...session, activeTab: tabId });
    }
  }
  if (tabId === "body") {
    focusBodyEditor(editorRequest.value?.bodyType);
    return;
  }
  nextTick(() => {
    const panel = document.querySelector(".request-panel");
    if (!panel) return;
    if (tabId === "params" || tabId === "headers") panel.querySelector("[data-row-key]")?.focus();
    else if (tabId === "post") panel.querySelector(".request-script-editor .cm-content")?.focus();
  });
}

function selectedFileName(path) {
  return String(path || "").split(/[\\/]/).filter(Boolean).at(-1) || "未选择文件";
}

function inferredContentType(path) {
  const extension = selectedFileName(path).split(".").at(-1)?.toLowerCase();
  return ({
    txt: "text/plain", csv: "text/csv", html: "text/html", xml: "application/xml",
    json: "application/json", pdf: "application/pdf", zip: "application/zip",
    gz: "application/gzip", tar: "application/x-tar", png: "image/png",
    jpg: "image/jpeg", jpeg: "image/jpeg", gif: "image/gif", webp: "image/webp",
    svg: "image/svg+xml", mp3: "audio/mpeg", wav: "audio/wav", mp4: "video/mp4",
  })[extension] || "application/octet-stream";
}

async function chooseUploadFile() {
  if (!isTauri()) {
    showNotice("文件上传仅支持 Reqly 桌面端");
    return "";
  }
  const { open } = await import("@tauri-apps/plugin-dialog");
  const path = await open({ multiple: false, directory: false });
  return typeof path === "string" ? path : "";
}

async function selectBinaryFile(request) {
  const path = await chooseUploadFile();
  if (path) setRequestBodyValue(request, path);
}

async function selectFormDataFile(item) {
  const path = await chooseUploadFile();
  if (!path) return;
  item.type = "file";
  setRequestValue(item, path);
}

function applyRequestEnvironment(request, environmentId = workspace.activeEnvironmentId) {
  const output = cloneData(request);
  for (const field of ["params", "headers", "formBody", "formData"]) {
    for (const item of output[field] || []) item.value = requestValue(item, environmentId);
  }
  output.body = requestBodyValue(output, environmentId);
  return output;
}

const variableHierarchy = computed(() => {
  const roots = [];
  const groups = new Map();
  for (const variable of settingsEnvironmentVariables.value) {
    if (!variable.key && variable.namespace) {
      const namespaceParts = variable.namespace.split(".");
      if (!groups.has(namespaceParts[0])) {
        groups.set(namespaceParts[0], { name: namespaceParts[0], path: namespaceParts[0], variables: [], groups: new Map() });
      }
      const draftGroup = groups.get(namespaceParts[0]);
      if (namespaceParts.length === 1) {
        draftGroup.variables.push(variable);
      } else {
        if (!draftGroup.groups.has(namespaceParts[1])) {
          draftGroup.groups.set(namespaceParts[1], { name: namespaceParts[1], path: variable.namespace, variables: [] });
        }
        draftGroup.groups.get(namespaceParts[1]).variables.push(variable);
      }
      continue;
    }
    const parts = variable.key.split(".");
    if (parts.length === 1 || parts.length > 3 || parts.some((part) => !part)) {
      roots.push(variable);
      continue;
    }
    if (!groups.has(parts[0])) {
      groups.set(parts[0], { name: parts[0], path: parts[0], variables: [], groups: new Map() });
    }
    const group = groups.get(parts[0]);
    if (parts.length === 2) {
      group.variables.push(variable);
      continue;
    }
    if (!group.groups.has(parts[1])) {
      group.groups.set(parts[1], { name: parts[1], path: `${parts[0]}.${parts[1]}`, variables: [] });
    }
    group.groups.get(parts[1]).variables.push(variable);
  }
  return {
    roots,
    groups: [...groups.values()].map((group) => ({ ...group, groups: [...group.groups.values()] })),
  };
});

const methodClass = (method) => `method-${method.toLowerCase()}`;
const sidebarNameParts = (value) => String(value || "").split(/([A-Z][A-Z0-9_-]*[A-Z0-9])/g).filter(Boolean);
const isSidebarCapsPart = (value) => /^[A-Z][A-Z0-9_-]*[A-Z0-9]$/.test(value);
function isGeneratedCollection(collection) {
  return collection.generatedSource === "response-url" || collection.name === "自动生成接口";
}

function generatedCollectionsLast(collections) {
  return [...collections].sort((left, right) =>
    Number(isGeneratedCollection(left)) - Number(isGeneratedCollection(right)));
}

const selectedBatchResult = computed(() =>
  batchResults.value.find((item) => item.id === selectedBatchResultId.value) || null,
);

function addCollection() {
  const collection = { id: uid(), name: `新集合 ${workspace.collections.length + 1}`, expanded: true, cookiePolicy: "environment", preScriptProfileId: "", preScriptPlaceholders: [], requests: [], requestCount: 0, requestsLoaded: true, groups: [] };
  workspace.collections.push(collection);
  beginRenameCollection(collection);
}

function temporaryRequestName(url) {
  try {
    const parsed = new URL(url);
    const segment = parsed.pathname.split("/").filter(Boolean).at(-1);
    return segment ? decodeURIComponent(segment).slice(0, 80) : parsed.hostname;
  } catch {
    return "临时请求";
  }
}

async function createTemporaryRequestFromUrl(url) {
  let parsed;
  try {
    parsed = new URL(url);
    if (!["http:", "https:"].includes(parsed.protocol)) throw new Error("仅支持 HTTP/HTTPS URL");
  } catch (error) {
    showNotice(`无法创建接口：${formatError(error)}`);
    return;
  }
  const collectionName = "自动生成接口";
  let collection = workspace.collections.find((item) => item.generatedSource === "response-url" || item.name === collectionName);
  if (!collection) {
    collection = {
      id: uid(),
      name: collectionName,
      expanded: true,
      archiveExpanded: false,
      generatedSource: "response-url",
      cookiePolicy: "environment",
      preScriptProfileId: "",
      preScriptPlaceholders: [],
      requests: [],
      requestCount: 0,
      requestsLoaded: true,
      groups: [],
    };
    workspace.collections.push(collection);
  } else if (isTauri() && !collection.requestsLoaded) {
    await loadGroupRequests(collection);
  }
  const baseName = temporaryRequestName(url);
  const existingNames = new Set(collection.requests.map((request) => request.name));
  let requestName = baseName;
  let suffix = 2;
  while (existingNames.has(requestName)) requestName = `${baseName} ${suffix++}`;
  const request = makeRequest(requestName, url);
  syncParamsFromUrl(request);
  if (isTauri()) {
    cacheRequestDetail(request);
    collection.requests.push(requestSummary(request));
  } else {
    collection.requests.push(request);
  }
  collection.requestCount = collection.requests.length;
  collection.expanded = true;
  await changeSelectedRequest(request.id);
  showNotice(`已添加到“${collectionName}”：${request.name}`);
}

async function openResponseUrl(url) {
  try {
    if (isTauri()) {
      const { openUrl } = await import("@tauri-apps/plugin-opener");
      await openUrl(url);
    } else {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  } catch (error) {
    showNotice(`打开链接失败：${formatError(error)}`);
  }
}

function addSubgroup(collection) {
  const target = workspace.collections.find((item) => item.id === collection.id);
  if (!target) return;
  const group = { id: uid(), name: `新分组 ${(target.groups || []).length + 1}`, expanded: true, archiveExpanded: false, requests: [], requestCount: 0, requestsLoaded: true };
  target.groups ||= [];
  target.groups.push(group);
  target.expanded = true;
  beginRenameCollection(group);
}

async function removeSubgroup(collection, group) {
  const target = workspace.collections.find((item) => item.id === collection.id);
  const actual = target?.groups?.find((item) => item.id === group.id);
  if (!actual) return;
  const confirmed = await askConfirm({
    title: "删除二级分组",
    message: `将删除“${actual.name}”及其中所有请求，此操作无法撤销。`,
    confirmLabel: "删除分组",
  });
  if (!confirmed) return;
  const requestIds = actual.requests.map((request) => request.id);
  target.groups = target.groups.filter((item) => item.id !== actual.id);
  const nextOpenRequestId = removeOpenRequestTabs(requestIds);
  if (requestIds.includes(workspace.selectedRequestId)) selectFirstRequest(nextOpenRequestId);
  requestIds.forEach((id) => {
    requestSessions.delete(id);
    forgetRequestHistory(id);
    restoredTabSummaries.delete(id);
    dirtyRequestDetails.delete(id);
    clearTimeout(requestSaveTimers.get(id));
    requestSaveTimers.delete(id);
    requestDetails.delete(id);
  });
}

function beginRenameCollection(collection) {
  editingCollectionId.value = collection.id;
  nextTick(() => {
    const input = document.querySelector(`[data-collection-edit="${collection.id}"]`);
    input?.focus();
    input?.select();
  });
}

function finishRenameCollection(collection) {
  collection.name = collection.name.trim() || "未命名集合";
  editingCollectionId.value = "";
}

function openCollectionScript(collection) {
  saveCurrentRequestSession();
  scriptTemplateManagerOpen.value = false;
  scriptCollectionId.value = collection.id;
}

function openPreScriptTemplateManager() {
  saveCurrentRequestSession();
  scriptCollectionId.value = "";
  scriptTemplateManagerOpen.value = true;
  if (!preScriptProfile(selectedPreScriptProfileId.value)) {
    selectedPreScriptProfileId.value = workspace.preScriptProfiles[0]?.id || "";
  }
  nextTick(() => {
    if (!templateManagerRef.value) return;
    const available = templateManagerRef.value.getBoundingClientRect().width;
    workspace.appearance.templateListWidth = Math.min(
      workspace.appearance.templateListWidth || 220,
      Math.max(150, available - 320),
    );
  });
}

function createPreScriptProfile() {
  const profile = {
    id: uid(),
    name: `Pre Script 模板 ${workspace.preScriptProfiles.length + 1}`,
    script: defaultPreScriptTemplate,
  };
  workspace.preScriptProfiles.push(profile);
  selectedPreScriptProfileId.value = profile.id;
  nextTick(() => document.querySelector(".profile-name-input")?.select());
}

async function removePreScriptProfile(profile) {
  if (!profile) return;
  const references = workspace.collections.filter((collection) => collection.preScriptProfileId === profile.id);
  const confirmed = await askConfirm({
    title: "删除 Pre Script 模板",
    message: references.length
      ? `“${profile.name}”正被 ${references.length} 个分组使用。删除后这些分组将不再使用该模板。`
      : `将删除“${profile.name}”，此操作无法撤销。`,
    confirmLabel: "删除方案",
  });
  if (!confirmed) return;
  for (const group of references) group.preScriptProfileId = "";
  workspace.preScriptProfiles = workspace.preScriptProfiles.filter((item) => item.id !== profile.id);
  if (selectedPreScriptProfileId.value === profile.id) {
    selectedPreScriptProfileId.value = workspace.preScriptProfiles[0]?.id || "";
  }
}

function transformPreScriptPlaceholders(script, resolve) {
  let output = "";
  let state = "code";
  let quote = "";
  for (let index = 0; index < script.length;) {
    const pair = script.slice(index, index + 2);
    if (state === "line-comment") {
      output += script[index];
      if (script[index] === "\n") state = "code";
      index += 1;
      continue;
    }
    if (state === "block-comment") {
      output += script[index];
      if (pair === "*/") {
        output += "/";
        index += 2;
        state = "code";
      } else index += 1;
      continue;
    }
    if (state === "string") {
      if (script[index] === "\\") {
        output += script.slice(index, index + 2);
        index += 2;
        continue;
      }
      if (script[index] === quote) {
        output += script[index];
        index += 1;
        state = "code";
        continue;
      }
    } else {
      if (pair === "//") {
        output += pair;
        index += 2;
        state = "line-comment";
        continue;
      }
      if (pair === "/*") {
        output += pair;
        index += 2;
        state = "block-comment";
        continue;
      }
      if (["\"", "'", "`"].includes(script[index])) {
        quote = script[index];
        state = "string";
        output += script[index];
        index += 1;
        continue;
      }
    }
    if (pair === "{{") {
      const end = script.indexOf("}}", index + 2);
      if (end >= 0) {
        const name = script.slice(index + 2, end).trim();
        if (name) {
          const value = String(resolve(name) ?? "");
          let replacement = JSON.stringify(value);
          if (state === "string") {
            replacement = replacement.slice(1, -1);
            if (quote === "'") replacement = replacement.replaceAll("'", "\\'");
            if (quote === "`") replacement = replacement.replaceAll("`", "\\`").replaceAll("${", "\\${");
          }
          output += replacement;
          index = end + 2;
          continue;
        }
      }
    }
    output += script[index];
    index += 1;
  }
  return output;
}

function preScriptPlaceholderNames(profile) {
  if (!profile?.script) return [];
  const names = new Set();
  transformPreScriptPlaceholders(profile.script, (name) => {
    names.add(name);
    return "";
  });
  return [...names];
}

function ensurePreScriptPlaceholder(group, name) {
  group.preScriptPlaceholders ||= [];
  let binding = group.preScriptPlaceholders.find((item) => item.name === name);
  if (!binding) {
    binding = { id: uid(), name, sourceType: "variable", source: name };
    group.preScriptPlaceholders.push(binding);
  }
  return binding;
}

function placeholderSearchKey(group, name) {
  return `${group.id}:${name}`;
}

function fuzzyVariableMatch(value, query) {
  const candidate = value.toLowerCase();
  return query.toLowerCase().trim().split(/\s+/).filter(Boolean).every((term) => {
    let cursor = 0;
    for (const character of term) {
      cursor = candidate.indexOf(character, cursor);
      if (cursor < 0) return false;
      cursor += 1;
    }
    return true;
  });
}

function headerSuggestions(value) {
  const query = String(value || "").trim();
  return commonRequestHeaders
    .filter((header) => !query || fuzzyVariableMatch(header, query))
    .sort((left, right) => {
      const normalized = query.toLowerCase();
      const leftRank = left.toLowerCase().startsWith(normalized) ? 0 : left.toLowerCase().includes(normalized) ? 1 : 2;
      const rightRank = right.toLowerCase().startsWith(normalized) ? 0 : right.toLowerCase().includes(normalized) ? 1 : 2;
      return leftRank - rightRank || left.localeCompare(right);
    });
}

function openHeaderSuggestions(item, event) {
  activeHeaderValueSuggestionRow.value = "";
  activeHeaderSuggestionRow.value = item.id;
  const bounds = event.currentTarget.getBoundingClientRect();
  const menuHeight = 196;
  headerSuggestionMenuPosition.top = window.innerHeight - bounds.bottom >= menuHeight
    ? bounds.bottom + 3
    : Math.max(6, bounds.top - menuHeight - 3);
  headerSuggestionMenuPosition.left = bounds.left;
  headerSuggestionMenuPosition.width = bounds.width;
}

function headerValueSuggestions(item) {
  const values = commonRequestHeaderValues[String(item.key || "").trim().toLowerCase()] || [];
  const query = String(requestValue(item) || "").trim();
  return values.filter((value) => !query || fuzzyVariableMatch(value, query));
}

function openHeaderValueSuggestions(item, event) {
  activeHeaderSuggestionRow.value = "";
  if (!commonRequestHeaderValues[String(item.key || "").trim().toLowerCase()]) {
    activeHeaderValueSuggestionRow.value = "";
    return;
  }
  activeHeaderValueSuggestionRow.value = item.id;
  const bounds = event.currentTarget.getBoundingClientRect();
  const menuHeight = 196;
  headerValueSuggestionMenuPosition.top = window.innerHeight - bounds.bottom >= menuHeight
    ? bounds.bottom + 3
    : Math.max(6, bounds.top - menuHeight - 3);
  headerValueSuggestionMenuPosition.left = bounds.left;
  headerValueSuggestionMenuPosition.width = bounds.width;
}

function selectHeaderValueSuggestion(item, value) {
  setRequestValue(item, value);
  activeHeaderValueSuggestionRow.value = "";
}

function closeHeaderValueSuggestions(item) {
  window.setTimeout(() => {
    if (activeHeaderValueSuggestionRow.value === item.id) activeHeaderValueSuggestionRow.value = "";
  }, 100);
}

function handleHeaderValueSuggestionEnter(item, event) {
  if (activeHeaderValueSuggestionRow.value !== item.id) return;
  const [first] = headerValueSuggestions(item);
  if (!first) return;
  event.preventDefault();
  selectHeaderValueSuggestion(item, first);
}

function selectHeaderSuggestion(item, value) {
  item.key = value;
  activeHeaderSuggestionRow.value = "";
}

function selectFirstHeaderSuggestion(item) {
  const [first] = headerSuggestions(item.key);
  if (first) selectHeaderSuggestion(item, first);
}

function handleHeaderSuggestionEnter(item, event) {
  if (activeTab.value !== "headers" || activeHeaderSuggestionRow.value !== item.id) return;
  event.preventDefault();
  selectFirstHeaderSuggestion(item);
}

function closeHeaderSuggestions(item) {
  window.setTimeout(() => {
    if (activeHeaderSuggestionRow.value === item.id) activeHeaderSuggestionRow.value = "";
  }, 100);
}

function placeholderVariableOptions(group, name) {
  const binding = ensurePreScriptPlaceholder(group, name);
  const key = placeholderSearchKey(group, name);
  const query = placeholderVariableSearch[key] ?? binding.source;
  const values = [...new Set(activeEnvironmentVariables.value.filter((item) => item.enabled && item.key).map((item) => item.key))];
  return values
    .filter((value) => fuzzyVariableMatch(value, query))
    .sort((left, right) => {
      const normalized = query.toLowerCase();
      const leftRank = left.toLowerCase().startsWith(normalized) ? 0 : left.toLowerCase().includes(normalized) ? 1 : 2;
      const rightRank = right.toLowerCase().startsWith(normalized) ? 0 : right.toLowerCase().includes(normalized) ? 1 : 2;
      return leftRank - rightRank || left.length - right.length || left.localeCompare(right);
    });
}

function openPlaceholderVariableMenu(group, name, event) {
  const key = placeholderSearchKey(group, name);
  placeholderVariableSearch[key] = ensurePreScriptPlaceholder(group, name).source;
  activePlaceholderVariableMenu.value = key;
  const bounds = event.currentTarget.getBoundingClientRect();
  const menuHeight = 196;
  placeholderVariableMenuPosition.top = window.innerHeight - bounds.bottom >= menuHeight
    ? bounds.bottom + 3
    : Math.max(6, bounds.top - menuHeight - 3);
  placeholderVariableMenuPosition.left = bounds.left;
  placeholderVariableMenuPosition.width = bounds.width;
  event.currentTarget.select();
}

function selectPlaceholderVariable(group, name, value) {
  const key = placeholderSearchKey(group, name);
  ensurePreScriptPlaceholder(group, name).source = value;
  placeholderVariableSearch[key] = value;
  activePlaceholderVariableMenu.value = "";
}

function selectFirstPlaceholderVariable(group, name) {
  const [first] = placeholderVariableOptions(group, name);
  if (first) selectPlaceholderVariable(group, name, first);
}

function closePlaceholderVariableMenu(key) {
  window.setTimeout(() => {
    if (activePlaceholderVariableMenu.value === key) activePlaceholderVariableMenu.value = "";
  }, 100);
}

async function removeCollection(collection) {
  const confirmed = await askConfirm({
    title: "删除集合",
    message: `将删除“${collection.name}”及其中所有请求，此操作无法撤销。`,
    confirmLabel: "删除集合",
  });
  if (!confirmed) return;
  const removedRequestIds = collectionRequests(collection).map((request) => request.id);
  workspace.collections = workspace.collections.filter((item) => item.id !== collection.id);
  const { wasSelected, nextOpenRequestId } = purgeDeletedRequestState(removedRequestIds);
  if (wasSelected) {
    clearSelectedRequestView(false);
    selectFirstRequest(nextOpenRequestId);
  }
}

async function addRequest(group) {
  if (!group) return;
  group = resolveRequestGroup(group);
  if (!group) return;
  if (isTauri() && !group.requestsLoaded) {
    try {
      await loadGroupRequests(group);
    } catch (error) {
      showNotice(`加载分组失败：${formatError(error)}`);
      return;
    }
  }
  let previousRequest = activeRequests(group).at(-1);
  const parent = parentCollectionForGroup(group);
  if (!previousRequest && parent?.id !== group.id) {
    if (isTauri() && !parent.requestsLoaded) {
      try {
        await loadGroupRequests(parent);
      } catch (error) {
        showNotice(`加载一级分组失败：${formatError(error)}`);
        return;
      }
    }
    previousRequest = activeRequests(parent).at(-1);
  }
  const request = makeRequest("新请求", previousRequest?.url || "");
  if (previousRequest) {
    request.method = previousRequest.method;
    syncParamsFromUrl(request);
  }
  if (isTauri()) {
    cacheRequestDetail(request);
    group.requests.push(requestSummary(request));
  } else {
    group.requests.push(request);
  }
  group.requestCount = group.requests.length;
  group.expanded = true;
  await changeSelectedRequest(request.id);
  await nextTick();
  const nameInput = document.querySelector(".request-name");
  nameInput?.focus();
  nameInput?.select();
}

async function archiveRequest(group, request) {
  const target = resolveRequestGroup(group);
  const targetRequest = target?.requests.find((item) => item.id === request.id);
  if (!targetRequest) return;
  targetRequest.archived = true;
  if (requestDetails.has(request.id)) requestDetails.get(request.id).archived = true;
  target.archiveExpanded = true;
}

async function duplicateRequest(group, request) {
  const target = resolveRequestGroup(group);
  if (!target) return;
  if (isTauri() && !target.requestsLoaded) {
    try {
      await loadGroupRequests(target);
    } catch (error) {
      showNotice(`加载分组失败：${formatError(error)}`);
      return;
    }
  }
  const source = await loadRequestDetail(request.id);
  const clone = { ...cloneData(source), id: uid(), name: `${request.name} 副本` };
  for (const field of ["params", "headers", "formBody", "formData"]) {
    clone[field] = (clone[field] || []).map((item) => ({ ...item, id: uid() }));
  }
  if (isTauri()) {
    cacheRequestDetail(clone);
    target.requests.push(requestSummary(clone));
  } else {
    target.requests.push(clone);
  }
  target.requestCount = target.requests.length;
  target.expanded = true;
  await changeSelectedRequest(clone.id);
  await nextTick();
  const nameInput = document.querySelector(".request-name");
  nameInput?.focus();
  nameInput?.select();
}

function restoreRequest(group, request) {
  const target = resolveRequestGroup(group);
  const targetRequest = target?.requests.find((item) => item.id === request.id);
  if (targetRequest) {
    targetRequest.archived = false;
    if (requestDetails.has(request.id)) requestDetails.get(request.id).archived = false;
  }
}

function toggleArchive(group) {
  const target = resolveRequestGroup(group);
  if (target) target.archiveExpanded = !target.archiveExpanded;
}

async function removeRequest(group, request) {
  group = resolveRequestGroup(group);
  const confirmed = await askConfirm({
    title: "删除请求",
    message: `将永久删除请求“${request.name}”。`,
    confirmLabel: "删除请求",
  });
  if (!confirmed) return;
  group.requests = group.requests.filter((item) => item.id !== request.id);
  group.requestCount = group.requests.length;
  const { wasSelected, nextOpenRequestId } = purgeDeletedRequestState([request.id]);
  if (wasSelected) {
    clearSelectedRequestView(false);
    selectFirstRequest(nextOpenRequestId);
  }
}

function startRequestDrag(event, group, request) {
  if (event.button !== 0 || request.pinned) return;
  event.preventDefault();
  event.stopPropagation();
  const target = resolveRequestGroup(group);
  if (!target) return;
  const source = target.requests.find((item) => item.id === request.id);
  if (!source || source.archived) return;
  event.currentTarget.setPointerCapture?.(event.pointerId);
  draggedRequest.value = { groupId: target.id, requestId: source.id, pinned: Boolean(source.pinned) };
  document.body.classList.add("dragging-request", "request-drag-blocked");
  window.addEventListener("pointermove", updateRequestDropTarget);
  window.addEventListener("pointerup", finishRequestDrag);
  window.addEventListener("pointercancel", cancelRequestDrag);
}

function updateRequestDropTarget(event) {
  const dragging = draggedRequest.value;
  if (!dragging) return;
  event.preventDefault();
  const row = document.elementFromPoint(event.clientX, event.clientY)?.closest(".request-item[data-request-id]");
  const target = row ? findRequestGroupById(row.dataset.groupId)?.group : null;
  const targetRequest = target?.requests.find((item) => item.id === row?.dataset.requestId);
  if (!targetRequest || dragging.groupId !== target.id || dragging.requestId === targetRequest.id || dragging.pinned !== Boolean(targetRequest.pinned)) {
    document.body.classList.add("request-drag-blocked");
    requestDropTarget.id = "";
    requestDropTarget.position = "";
    return;
  }
  document.body.classList.remove("request-drag-blocked");
  const bounds = row.getBoundingClientRect();
  requestDropTarget.id = targetRequest.id;
  requestDropTarget.position = event.clientY < bounds.top + bounds.height / 2 ? "before" : "after";
}

function finishRequestDrag() {
  const dragging = draggedRequest.value;
  const target = dragging ? findRequestGroupById(dragging.groupId)?.group : null;
  if (target && requestDropTarget.id) {
    const sourceIndex = target.requests.findIndex((item) => item.id === dragging.requestId);
    if (sourceIndex >= 0) {
      const [source] = target.requests.splice(sourceIndex, 1);
      const targetIndex = target.requests.findIndex((item) => item.id === requestDropTarget.id);
      if (targetIndex < 0) target.requests.splice(sourceIndex, 0, source);
      else target.requests.splice(targetIndex + (requestDropTarget.position === "after" ? 1 : 0), 0, source);
    }
  }
  cancelRequestDrag();
}

function cancelRequestDrag() {
  document.body.classList.remove("dragging-request", "request-drag-blocked");
  window.removeEventListener("pointermove", updateRequestDropTarget);
  window.removeEventListener("pointerup", finishRequestDrag);
  window.removeEventListener("pointercancel", cancelRequestDrag);
  draggedRequest.value = null;
  requestDropTarget.id = "";
  requestDropTarget.position = "";
}

function togglePinRequest(group, request) {
  const target = resolveRequestGroup(group)?.requests.find((item) => item.id === request.id);
  if (target) {
    target.pinned = !target.pinned;
    if (requestDetails.has(request.id)) requestDetails.get(request.id).pinned = target.pinned;
  }
}

function selectFirstRequest(preferredId = "") {
  const requests = workspace.collections.flatMap(collectionRequests);
  changeSelectedRequest(preferredId || requests.find((request) => !request.archived)?.id || requests[0]?.id || "");
}

function selectRequest(request) {
  changeSelectedRequest(request.id);
}

async function refreshRequestHistory(requestId) {
  const token = Symbol();
  historyLoadTokens.set(requestId, token);
  try {
    const entries = isTauri()
      ? await invoke("load_request_history", { requestId })
      : await readBrowserHistory(requestId);
    if (historyLoadTokens.get(requestId) === token) historyByRequest.set(requestId, entries);
  } catch {
    if (historyLoadTokens.get(requestId) === token) {
      historyByRequest.delete(requestId);
      expandedHistory.delete(requestId);
      showNotice("历史记录读取失败，请重新展开");
    }
  } finally {
    if (historyLoadTokens.get(requestId) === token) historyLoadTokens.delete(requestId);
  }
}

function toggleRequestHistory(requestId) {
  if (expandedHistory.delete(requestId)) {
    historyLoadTokens.delete(requestId);
    historyByRequest.delete(requestId);
    return;
  }
  expandedHistory.add(requestId);
  void refreshRequestHistory(requestId);
}

async function showRequestHistory({ requestId, id }) {
  if (deletingHistoryIds.has(id) || historyClears.has(requestId)) return;
  const selectionVersion = ++requestSelectionVersion;
  const selection = { requestId, id };
  openingHistory = selection;
  let entry;
  let request;
  try {
    entry = isTauri()
      ? await invoke("load_request_history_entry", { id })
      : await readBrowserHistoryEntry(requestId, id);
    request = await loadRequestDetail(requestId);
    if (selectionVersion !== requestSelectionVersion || openingHistory !== selection) return;
    if (!entry || !request) throw new Error("历史记录不存在");
  } catch {
    if (selectionVersion === requestSelectionVersion) showNotice("历史记录读取失败");
    return;
  } finally {
    if (openingHistory === selection) openingHistory = null;
  }
  if (!findRequestLocation(requestId)) return;
  scriptCollectionId.value = "";
  scriptTemplateManagerOpen.value = false;
  batchOpen.value = false;
  responseFullscreen.value = false;
  if (!selectedHistory.value) {
    historyRequestTab.value = activeTab.value;
    historyResponseTab.value = responseTab.value;
  }
  activeHeaderSuggestionRow.value = "";
  activeHeaderValueSuggestionRow.value = "";
  formImportOpen.value = false;
  bodyFormatError.value = "";
  const data = historyRequestData(entry.request);
  const draft = { ...cloneData(request), ...data, id: uid() };
  if (data.bodyType && rawBodyType(data.bodyType)) {
    draft.bodies[data.bodyType] = data.body;
    delete draft.bodyEnvironmentValues?.[data.bodyType];
  }
  for (const key of ["params", "headers", "formBody", "formData"]) {
    draft[key] = draft[key]?.length
      ? draft[key].map((item) => ({ ...item, id: uid() }))
      : [key === "formData" ? formDataPair() : pair()];
  }
  historyDraft.value = draft;
  const { rawRequest, requestHeaders, ...result } = entry.response || {};
  historyResult.value = entry.response ? {
    headers: [],
    body: "此历史记录未保存响应体",
    ...result,
  } : null;
  historyError.value = entry.error || entry.snapshotError || "";
  selectedHistory.value = entry;
  if (entry.request?.version !== 3) showNotice("旧记录使用当前接口参数重新发送");
}

function clearHistoryEditor() {
  selectedHistory.value = null;
  historyDraft.value = null;
  historyResult.value = null;
  historyError.value = "";
}

function forgetRequestHistory(id) {
  expandedHistory.delete(id);
  historyLoadTokens.delete(id);
  historyByRequest.delete(id);
  if (selectedHistory.value?.requestId === id) clearHistoryEditor();
  if (!isTauri()) {
    void clearBrowserHistory(id).catch(() => showNotice("本地历史记录清理失败"));
  }
}

async function clearInterfaceHistory(requestId, requestName) {
  if (!requestId || historyClears.has(requestId)) return;
  const confirmed = await askConfirm({
    title: "清空历史",
    message: `清空「${requestName}」的所有请求历史？此操作无法撤销。`,
    confirmLabel: "清空历史",
  });
  if (!confirmed || !findRequestLocation(requestId) || historyClears.has(requestId)) return;
  const cutoff = Date.now();
  const removal = isTauri()
    ? queueWorkspaceWrite("clear_request_history", { requestId })
    : clearBrowserHistory(requestId);
  historyClears.set(requestId, removal);
  try {
    await removal;
    if (openingHistory?.requestId === requestId) openingHistory = null;
    historyClearTimes.set(requestId, cutoff);
    historyLoadTokens.delete(requestId);
    historyByRequest.set(requestId, []);
    if (selectedHistory.value?.requestId === requestId) clearHistoryEditor();
    showNotice("已清空历史");
  } catch {
    showNotice("历史记录清空失败");
  } finally {
    historyClears.delete(requestId);
  }
}

async function deleteHistoryEntry({ requestId, id }) {
  if (deletingHistoryIds.has(id) || historyClears.has(requestId)) return;
  deletingHistoryIds.add(id);
  try {
    if (isTauri()) await queueWorkspaceWrite("delete_request_history_entry", { requestId, id });
    else await deleteBrowserHistoryEntry(requestId, id);
    if (openingHistory?.id === id) openingHistory = null;
    if (selectedHistory.value?.id === id) clearHistoryEditor();
    if (expandedHistory.has(requestId)) {
      const entries = historyByRequest.get(requestId);
      if (entries) historyByRequest.set(requestId, entries.filter((entry) => entry.id !== id));
      void refreshRequestHistory(requestId);
    }
  } catch {
    showNotice("历史记录删除失败");
  } finally {
    deletingHistoryIds.delete(id);
  }
}

async function storeRequestHistory(entry) {
  await historyClears.get(entry.requestId)?.catch(() => {});
  if (entry.createdAt <= (historyClearTimes.get(entry.requestId) ?? -1)) return;
  if (isTauri()) {
    let saved = await queueWorkspaceWrite("save_request_history", { entry });
    if (!saved && findRequestLocation(entry.requestId)) {
      // A new request can run before the debounced workspace save creates its index row.
      await persist(true);
      saved = await queueWorkspaceWrite("save_request_history", { entry });
      if (!saved && findRequestLocation(entry.requestId)) throw new Error("接口尚未保存");
    }
  } else {
    if (!findRequestLocation(entry.requestId)) return;
    await saveBrowserHistory(entry);
  }
  if (expandedHistory.has(entry.requestId)) void refreshRequestHistory(entry.requestId);
}

const OPEN_REQUEST_LIMIT = 50;
let requestTabsResizeObserver = null;

function trimVisibleRequestTabs(protectedId = workspace.selectedRequestId) {
  const totalWidth = () => visibleRequestIds.value.reduce((width, id) => width + requestTabData(id).width, 0);
  while (visibleRequestIds.value.length > 1 && totalWidth() > requestTabsAvailableWidth.value) {
    const oldestRemovableIndex = visibleRequestIds.value.findIndex((id) => id !== protectedId);
    visibleRequestIds.value.splice(oldestRemovableIndex >= 0 ? oldestRemovableIndex : 0, 1);
  }
}

function addVisibleRequestTab(id) {
  if (!id || visibleRequestIds.value.includes(id)) return;
  visibleRequestIds.value.push(id);
  trimVisibleRequestTabs(id);
}

function addOpenRequestTab(id) {
  if (!id) return;
  if (!openRequestIds.value.includes(id)) {
    openRequestIds.value.push(id);
    if (openRequestIds.value.length > OPEN_REQUEST_LIMIT) {
      const expiredIds = openRequestIds.value.splice(0, openRequestIds.value.length - OPEN_REQUEST_LIMIT);
      const expired = new Set(expiredIds);
      visibleRequestIds.value = visibleRequestIds.value.filter((requestId) => !expired.has(requestId));
    }
  }
  addVisibleRequestTab(id);
}

function removeOpenRequestTabs(requestIds) {
  const removed = new Set(requestIds);
  const selectedIndex = openRequestIds.value.indexOf(workspace.selectedRequestId);
  openRequestIds.value = openRequestIds.value.filter((id) => !removed.has(id));
  visibleRequestIds.value = visibleRequestIds.value.filter((id) => !removed.has(id));
  return openRequestIds.value[Math.min(Math.max(0, selectedIndex), openRequestIds.value.length - 1)] || "";
}

function purgeDeletedRequestState(requestIds) {
  const removed = new Set(requestIds.filter(Boolean));
  const wasSelected = removed.has(workspace.selectedRequestId);
  const nextOpenRequestId = removeOpenRequestTabs([...removed]);
  for (const id of removed) {
    requestSessions.delete(id);
    forgetRequestHistory(id);
    dirtyRequestDetails.delete(id);
    requestDetails.delete(id);
    sendingRequestIds.delete(id);
    const timer = requestSaveTimers.get(id);
    if (timer) clearTimeout(timer);
    requestSaveTimers.delete(id);
  }
  if (!openRequestIds.value.length) {
    requestTabMenuOpen.value = false;
    requestTabSearch.value = "";
  }
  return { wasSelected, nextOpenRequestId };
}

function toggleRequestTabMenu() {
  requestTabMenuOpen.value = !requestTabMenuOpen.value;
  if (requestTabMenuOpen.value) {
    requestTabSearch.value = "";
    nextTick(() => document.querySelector(".request-tab-search input")?.focus());
  }
}

function selectManagedRequestTab(id) {
  requestTabMenuOpen.value = false;
  changeSelectedRequest(id);
}

function closeOtherRequestTabs(id = workspace.selectedRequestId) {
  if (!id || !openRequestIds.value.includes(id)) return;
  openRequestIds.value = [id];
  visibleRequestIds.value = [id];
  requestTabMenuOpen.value = false;
}

function closeAllRequestTabs() {
  openRequestIds.value = [];
  visibleRequestIds.value = [];
  requestTabMenuOpen.value = false;
  requestTabSearch.value = "";
  clearSelectedRequestView();
}

function updateRequestTabsAvailableWidth(width) {
  const availableWidth = Math.max(1, Math.floor(width));
  if (availableWidth === requestTabsAvailableWidth.value) return;
  requestTabsAvailableWidth.value = availableWidth;
  trimVisibleRequestTabs();
}

function clearSelectedRequestView(saveSession = true) {
  if (saveSession) saveCurrentRequestSession();
  requestSelectionVersion += 1;
  clearHistoryEditor();
  workspace.selectedRequestId = "";
  response.value = null;
  errorMessage.value = "";
  responseFullscreen.value = false;
  batchResponseFullscreen.value = false;
  batchResults.value = [];
  selectedBatchResultId.value = "";
  bodyFormatError.value = "";
  requestTabMenuOpen.value = false;
}

async function closeRequestTab(id) {
  const openIndex = openRequestIds.value.indexOf(id);
  if (openIndex < 0) return;
  const visibleIndex = visibleRequestIds.value.indexOf(id);
  const wasSelected = workspace.selectedRequestId === id;
  openRequestIds.value.splice(openIndex, 1);
  if (visibleIndex >= 0) visibleRequestIds.value.splice(visibleIndex, 1);
  if (!wasSelected) return;
  const nextId = visibleRequestIds.value[Math.min(Math.max(0, visibleIndex), visibleRequestIds.value.length - 1)]
    || openRequestIds.value[Math.min(Math.max(0, openIndex), openRequestIds.value.length - 1)]
    || "";
  if (nextId) await changeSelectedRequest(nextId);
  else clearSelectedRequestView();
}

function switchRequestTab(offset) {
  const ids = visibleRequestIds.value;
  if (ids.length < 2) return;
  const currentIndex = Math.max(0, ids.indexOf(workspace.selectedRequestId));
  const nextIndex = (currentIndex + offset + ids.length) % ids.length;
  changeSelectedRequest(ids[nextIndex]);
}

function stepRequestTabSwitcher(offset, modifier) {
  if (!requestTabSwitcher.value) {
    const openIds = new Set(openRequestIds.value);
    const orderedIds = new Set([
      workspace.selectedRequestId,
      ...recentRequestIds.value,
      ...openRequestIds.value,
    ]);
    const ids = [...orderedIds].filter((id) => openIds.has(id));
    if (ids.length < 2) return;
    requestTabSwitcher.value = { ids, index: 0, modifier };
    requestTabMenuOpen.value = false;
  }
  const switcher = requestTabSwitcher.value;
  switcher.index = (switcher.index + offset + switcher.ids.length) % switcher.ids.length;
}

function cancelRequestTabSwitcher() {
  requestTabSwitcher.value = null;
}

function confirmRequestTabSwitcher() {
  const switcher = requestTabSwitcher.value;
  cancelRequestTabSwitcher();
  const id = switcher?.ids[switcher.index];
  if (id && openRequestIds.value.includes(id) && id !== workspace.selectedRequestId) {
    void changeSelectedRequest(id);
  }
}

function switchRequestTabByIndex(index) {
  const id = visibleRequestIds.value[index];
  if (id) changeSelectedRequest(id);
}

function saveCurrentRequestSession() {
  const id = workspace.selectedRequestId;
  if (!id) return;
  requestSessions.set(id, {
    ...requestSessions.get(id),
    response: response.value,
    errorMessage: errorMessage.value,
    responseTab: responseTab.value,
    batchResults: batchResults.value,
    selectedBatchResultId: selectedBatchResultId.value,
    batchResponseTab: batchResponseTab.value,
  });
}

async function changeSelectedRequest(id) {
  const selectionVersion = ++requestSelectionVersion;
  if (selectedHistory.value) {
    clearHistoryEditor();
    bodyFormatError.value = "";
    formImportOpen.value = false;
    responseFullscreen.value = false;
  }
  scriptCollectionId.value = "";
  scriptTemplateManagerOpen.value = false;
  batchOpen.value = false;
  if (!id) {
    clearSelectedRequestView();
    return;
  }
  if (id === workspace.selectedRequestId && selectedRequest.value) {
    addOpenRequestTab(id);
    return;
  }
  const location = await ensureRequestVisible(id);
  const request = await loadRequestDetail(id);
  if (selectionVersion !== requestSelectionVersion) return;
  if (!location || !request || !findRequestLocation(id)) {
    const { wasSelected } = purgeDeletedRequestState([id]);
    if (wasSelected) clearSelectedRequestView(false);
    return;
  }
  addOpenRequestTab(id);
  saveCurrentRequestSession();
  batchResults.value = [];
  selectedBatchResultId.value = "";
  responseFullscreen.value = false;
  batchResponseFullscreen.value = false;
  bodyFormatError.value = "";
  formImportOpen.value = false;
  formImportText.value = "";
  formImportError.value = "";
  workspace.selectedRequestId = id;
  const session = requestSessions.get(id);
  response.value = session?.response || null;
  errorMessage.value = session?.errorMessage || "";
  responseTab.value = session?.responseTab || "body";
  batchResults.value = session?.batchResults || [];
  selectedBatchResultId.value = session?.selectedBatchResultId || batchResults.value.at(-1)?.id || "";
  batchResponseTab.value = session?.batchResponseTab || "body";
}

function addRow(rows) {
  const item = pair();
  rows.push(item);
  nextTick(() => document.querySelector(`[data-row-key="${item.id}"]`)?.focus());
}

function addFormDataRow(request) {
  const item = formDataPair();
  request.formData.push(item);
  nextTick(() => document.querySelector(`[data-row-key="${item.id}"]`)?.focus());
}

function isStructuredJson(value) {
  if (!value?.trim()) return false;
  try {
    const parsed = JSON.parse(value);
    return parsed !== null && typeof parsed === "object";
  } catch {
    return false;
  }
}

function usesJsonEditor(item) {
  return Boolean(jsonValueEditors[item.id]) || isStructuredJson(requestValue(item));
}

function updateJsonValue(item, value, request) {
  jsonValueEditors[item.id] = true;
  setRequestValue(item, value);
  if (request) syncUrlFromParams(request);
}

function decodeFormComponent(value) {
  return decodeURIComponent(value.replaceAll("+", " "));
}

function parseFormImport() {
  formImportError.value = "";
  let source = formImportText.value.trim();
  if (!source) return [];
  let decode = formImportMode.value === "encoded"
    || (formImportMode.value === "auto" && (/%[0-9a-f]{2}/i.test(source) || source.includes("+")));

  try {
    if (decode && !source.includes("=") && /%3d/i.test(source)) {
      source = decodeFormComponent(source);
      decode = false;
    }
    if (source.startsWith("{")) {
      const object = JSON.parse(source);
      if (!object || Array.isArray(object) || typeof object !== "object") {
        throw new Error("JSON 必须是键值对象");
      }
      return Object.entries(object).map(([key, value]) => pair(key, typeof value === "object" ? JSON.stringify(value) : String(value ?? "")));
    }

    return source
      .replaceAll("\r", "")
      .split(/[&\n]/)
      .map((part) => part.trim())
      .filter(Boolean)
      .map((part) => {
        const separator = part.indexOf("=");
        const rawKey = separator < 0 ? part : part.slice(0, separator);
        const rawValue = separator < 0 ? "" : part.slice(separator + 1);
        return pair(decode ? decodeFormComponent(rawKey) : rawKey, decode ? decodeFormComponent(rawValue) : rawValue);
      })
      .filter((item) => item.key);
  } catch (error) {
    formImportError.value = formatError(error);
    return [];
  }
}

function importFormData() {
  const rows = parseFormImport();
  if (!rows.length) {
    if (!formImportError.value) formImportError.value = "没有解析到有效字段";
    return;
  }
  const request = editorRequest.value;
  const target = request.bodyType === "form" ? request.formBody : request.formData;
  if (request.bodyType === "formdata") rows.forEach((item) => (item.type = "text"));
  if (formImportStrategy.value === "replace") target.splice(0, target.length, ...rows);
  else target.push(...rows);
  formImportText.value = "";
  formImportOpen.value = false;
}

function clearFormData() {
  const request = editorRequest.value;
  const target = request.bodyType === "form" ? request.formBody : request.formData;
  target.splice(0, target.length, request.bodyType === "formdata" ? formDataPair() : pair());
  formImportError.value = "";
}

function removeRow(rows, index) {
  const [removed] = rows.splice(index, 1);
  if (removed) delete jsonValueEditors[removed.id];
  if (!rows.length) rows.push(pair());
}

function encodeQueryPart(value) {
  return encodeURIComponent(value)
    .replace(/%7B%7B/gi, "{{")
    .replace(/%7D%7D/gi, "}}");
}

function syncUrlFromParams(request) {
  const hashIndex = request.url.indexOf("#");
  const hash = hashIndex >= 0 ? request.url.slice(hashIndex) : "";
  const withoutHash = hashIndex >= 0 ? request.url.slice(0, hashIndex) : request.url;
  const base = withoutHash.split("?")[0];
  const query = request.params
    .filter((item) => item.enabled && item.key)
    .map((item) => `${encodeQueryPart(item.key)}=${encodeQueryPart(item.value)}`)
    .join("&");
  request.url = `${base}${query ? `?${query}` : ""}${hash}`;
}

function syncParamsFromUrl(request) {
  const query = request.url.split("#")[0].split("?")[1];
  if (query === undefined) {
    request.params = [pair()];
    return;
  }
  const parsed = [...new URLSearchParams(query).entries()].map(([key, value]) => pair(key, value));
  request.params = parsed.length ? parsed : [pair()];
}

function normalizeWorkspace(saved) {
  saved.mcp ||= { enabled: true, port: 3765 };
  saved.mcp.enabled ??= true;
  saved.mcp.port ||= 3765;
  saved.appearance ||= { mode: "light", accent: themeColors[0] };
  saved.appearance.mode ||= "light";
  saved.appearance.sidebarWidth = Math.max(SIDEBAR_MIN_WIDTH, saved.appearance.sidebarWidth || 252);
  saved.appearance.requestEditorHeight ||= 430;
  saved.appearance.consoleHeight ||= 300;
  saved.appearance.settingsWidth ||= 520;
  saved.appearance.templateListWidth ||= 220;
  saved.variables ||= [];
  if (!Array.isArray(saved.environments) || !saved.environments.length) {
    const environmentId = uid();
    saved.environments = [{ id: environmentId, name: "Default", color: "#ffffff", isDefault: true, variables: saved.variables }];
    saved.variables = [];
    saved.activeEnvironmentId = environmentId;
  }
  saved.environments = saved.environments
    .filter((environment) => environment && typeof environment === "object")
    .map((environment, index) => ({
      id: environment.id || uid(),
      name: environment.name?.trim() || `环境 ${index + 1}`,
      color: environment.color || "#ffffff",
      isDefault: Boolean(environment.isDefault),
      variables: Array.isArray(environment.variables)
        ? environment.variables
          .filter((variable) => variable && typeof variable === "object")
          .map((variable) => ({ ...variable, isPrivate: Boolean(variable.isPrivate) }))
        : [],
    }));
  if (!saved.environments.length) {
    const environmentId = uid();
    saved.environments.push({ id: environmentId, name: "Default", color: "#ffffff", isDefault: true, variables: [environmentVariable()] });
  }
  const defaultEnvironment = saved.environments.find((environment) => environment.isDefault) || saved.environments[0];
  saved.environments.forEach((environment) => (environment.isDefault = environment.id === defaultEnvironment.id));
  defaultEnvironment.name = "Default";
  defaultEnvironment.color = "#ffffff";
  if (!saved.environments.some((environment) => environment.id === saved.activeEnvironmentId)) {
    saved.activeEnvironmentId = saved.environments[0].id;
  }
  const legacyPreScriptWorkspace = !Array.isArray(saved.preScriptProfiles);
  saved.preScriptProfiles ||= [];
  saved.preScriptProfiles = saved.preScriptProfiles
    .filter((profile) => profile && typeof profile === "object")
    .map((profile, index) => ({
      id: profile.id || uid(),
      name: profile.name?.trim() || `Pre Script 模板 ${index + 1}`,
      script: typeof profile.script === "string" ? profile.script : defaultPreScript,
    }));
  const registerLegacyProfile = (script, name) => {
    if (!script?.trim() || script.trim() === defaultPreScript.trim()) return "";
    const existing = saved.preScriptProfiles.find((profile) => profile.script?.trim() === script.trim());
    if (existing) return existing.id;
    const profile = { id: uid(), name: `${name} Pre Script`, script };
    saved.preScriptProfiles.push(profile);
    return profile.id;
  };
  const normalizePlaceholders = (container) => {
    const source = container.preScriptPlaceholders
      || (container.preScriptReplacements
        ? container.preScriptReplacements.map((replacement) => ({ name: replacement.target, sourceType: replacement.sourceType, source: replacement.source }))
        : (container.preScriptVariables || []).map((variable) => ({ name: variable.key, sourceType: "literal", source: variable.value })));
    container.preScriptPlaceholders = source.filter((binding) => binding.name).map((binding) => ({
      id: binding.id || uid(),
      name: binding.name,
      sourceType: binding.sourceType === "literal" ? "literal" : "variable",
      source: binding.source ?? binding.name,
    }));
    delete container.preScriptReplacements;
    delete container.preScriptVariables;
  };
  const resolveBinding = (container, fallback) => {
    if (container.preScriptBinding === "inherit") return "inherit";
    if (container.preScriptBinding === "") return "";
    const embeddedScript = container.preScriptProfile?.script;
    if (typeof embeddedScript === "string") {
      const baseName = container.preScriptProfile.name || `${container.name} Pre Script`;
      const profile = { id: uid(), name: importedProfileName(baseName, saved.preScriptProfiles), script: embeddedScript };
      saved.preScriptProfiles.push(profile);
      return profile.id;
    }
    if (preScriptProfileFrom(saved, container.preScriptProfileId)) return container.preScriptProfileId;
    return registerLegacyProfile(container.preScript, container.name) || fallback;
  };
  saved.collections.forEach((collection) => {
    collection.expanded ??= true;
    collection.archiveExpanded ??= false;
    collection.cookiePolicy = ["environment", "isolated", "disabled"].includes(collection.cookiePolicy) ? collection.cookiePolicy : "environment";
    collection.requests ||= [];
    collection.requestCount ??= collection.requests.length;
    collection.requestsLoaded ??= !isTauri();
    collection.preScriptProfileId = resolveBinding(collection, "");
    if (!collection.preScriptProfileId && legacyPreScriptWorkspace) {
      collection.preScriptProfileId = registerLegacyProfile(
        collectionRequests(collection).find((request) => request.preScript)?.preScript,
        collection.name,
      );
    }
    normalizePlaceholders(collection);
    delete collection.preScript;
    delete collection.preScriptBinding;
    delete collection.preScriptProfile;
    collection.groups ||= [];
    collection.groups.forEach((group) => {
      group.expanded ??= true;
      group.archiveExpanded ??= false;
      group.requests ||= [];
      group.requestCount ??= group.requests.length;
      group.requestsLoaded ??= !isTauri();
      delete group.preScriptProfileId;
      delete group.preScriptPlaceholders;
      delete group.preScriptReplacements;
      delete group.preScriptVariables;
      delete group.preScript;
      delete group.preScriptBinding;
      delete group.preScriptProfile;
    });
    const inheritedPostScript = collection.postScript;
    collectionRequests(collection).forEach((request) => {
      if (request.params || request.bodyType) normalizeRequest(request, inheritedPostScript);
      else {
        request.archived ??= false;
        request.pinned ??= false;
      }
      delete request.preScript;
    });
    delete collection.postScript;
  });
  return saved;
}

function preScriptProfileFrom(workspaceData, profileId) {
  return workspaceData.preScriptProfiles?.find((profile) => profile.id === profileId) || null;
}

async function applyMcpConfig() {
  mcpRuntime.error = "";
  mcpAddressesOpen.value = false;
  const port = Number(workspace.mcp.port);
  if (!Number.isInteger(port) || port < 1024 || port > 65535) {
    mcpRuntime.error = "端口必须是 1024 到 65535 之间的整数";
    return;
  }
  if (!isTauri()) {
    mcpRuntime.error = "MCP 服务仅在桌面应用中可用";
    return;
  }
  mcpRuntime.applying = true;
  try {
    const status = await invoke("configure_mcp", { enabled: workspace.mcp.enabled, port });
    mcpRuntime.running = status.running;
    mcpRuntime.port = status.port;
  } catch (error) {
    mcpRuntime.running = false;
    workspace.mcp.enabled = false;
    mcpRuntime.error = formatError(error);
  } finally {
    mcpRuntime.applying = false;
  }
}

async function toggleMcpAddresses() {
  if (mcpAddressesOpen.value) {
    mcpAddressesOpen.value = false;
    return;
  }
  mcpRuntime.error = "";
  if (!isTauri()) {
    mcpRuntime.error = "MCP 地址仅在桌面应用中可用";
    return;
  }
  try {
    mcpAddresses.value = await invoke("get_mcp_addresses", { port: Number(workspace.mcp.port) });
    mcpAddressesOpen.value = true;
  } catch (error) {
    mcpRuntime.error = formatError(error);
  }
}

async function copyMcpAddress(address) {
  await navigator.clipboard.writeText(address);
  copiedMcpAddress.value = address;
  window.setTimeout(() => {
    if (copiedMcpAddress.value === address) copiedMcpAddress.value = "";
  }, 1200);
}

async function downloadArtifact(format, data, name) {
  const payload = { format, version: 1, exportedAt: new Date().toISOString(), data: cloneData(data) };
  const content = JSON.stringify(payload, null, 2);
  const filename = `${name.replace(/[\\/:*?"<>|]/g, "-")}.reqly.json`;
  if (isTauri()) {
    const { save } = await import("@tauri-apps/plugin-dialog");
    const path = await save({
      defaultPath: filename,
      filters: [{ name: "Reqly JSON", extensions: ["json"] }],
    });
    if (!path) {
      showNotice("已取消导出");
      return;
    }
    await invoke("write_export_file", { path, content });
    showNotice(`导出成功：${path}`);
    return;
  }
  const url = URL.createObjectURL(new Blob([content], { type: "application/json" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 0);
  showNotice(`已导出：${filename}`);
}

async function exportCollection(collection) {
  const source = workspace.collections.find((item) => item.id === collection.id) || collection;
  try {
    const exported = cloneData(source);
    for (const group of requestContainers(exported)) {
      group.requests = await Promise.all(group.requests.map(async (request) => cloneData(await loadRequestDetail(request.id) || request)));
    }
    const directProfile = preScriptProfile(source.preScriptProfileId);
    exported.preScriptBinding = source.preScriptProfileId || "";
    exported.preScriptProfile = directProfile ? cloneData(directProfile) : null;
    exported.preScript = directProfile?.script || "";
    delete exported.preScriptProfileId;
    await downloadArtifact("reqly-collection", exported, source.name);
  } catch (error) {
    showNotice(`导出失败：${formatError(error)}`);
  }
}

async function exportSubgroup(group) {
  const source = resolveRequestGroup(group);
  try {
    const exported = cloneData(source);
    exported.requests = await Promise.all(exported.requests.map(async (request) => cloneData(await loadRequestDetail(request.id) || request)));
    delete exported.preScriptProfileId;
    delete exported.preScriptPlaceholders;
    await downloadArtifact("reqly-subgroup", exported, source.name);
  } catch (error) {
    showNotice(`导出失败：${formatError(error)}`);
  }
}

async function chooseImportPreScriptStrategy(conflict) {
  if (!conflict) return "create";
  const useExisting = await askConfirm({
    title: "发现同名 Pre Script 模板",
    message: `工作区已存在“${conflict.profileName}”。使用现有模板不会修改其脚本内容；新增副本会创建带随机编号的新模板。`,
    confirmLabel: "使用现有",
    cancelLabel: "新增副本",
  });
  return useExisting ? "reuse" : "create";
}

function browserImportPreScriptConflict(payload) {
  if (payload?.format !== "reqly-collection") return null;
  const profileName = payload.data?.preScriptProfile?.name?.trim();
  if (!profileName) return null;
  const existing = workspace.preScriptProfiles.find((profile) => profile.name === profileName);
  return existing ? { profileName, templateId: existing.id } : null;
}

function openCurlImport(targetId = "") {
  const explicitTargetId = typeof targetId === "string" ? targetId : "";
  const currentTargetId = selectedRequestGroup.value?.id || "";
  const rememberedTargetId = findRequestGroupById(curlImportTargetId.value)?.group.id || "";
  curlImportTargetId.value = findRequestGroupById(explicitTargetId)?.group.id
    || currentTargetId
    || rememberedTargetId
    || workspace.collections[0]?.id
    || "";
  curlImportText.value = "";
  curlImportError.value = "";
  curlImportTargetSearch.value = "";
  curlImportTargetMenuOpen.value = false;
  curlImportOpen.value = true;
  nextTick(() => document.querySelector(".curl-import-text")?.focus());
}

function closeCurlImport() {
  if (curlImporting.value) return;
  curlImportOpen.value = false;
  curlImportError.value = "";
  curlImportTargetMenuOpen.value = false;
}

function openCurlImportTargetMenu() {
  if (curlImporting.value) return;
  curlImportTargetSearch.value = "";
  curlImportTargetMenuOpen.value = true;
  nextTick(() => document.querySelector(".curl-import-target-search input")?.focus());
}

function toggleCurlImportTargetMenu() {
  if (curlImportTargetMenuOpen.value) {
    curlImportTargetMenuOpen.value = false;
    return;
  }
  openCurlImportTargetMenu();
}

function closeCurlImportTargetMenu(event) {
  const container = event?.currentTarget;
  if (event.relatedTarget instanceof Node && container?.contains(event.relatedTarget)) return;
  window.setTimeout(() => {
    if (container?.contains(document.activeElement)) return;
    curlImportTargetMenuOpen.value = false;
  }, 0);
}

function selectCurlImportTarget(targetId) {
  curlImportTargetId.value = targetId;
  curlImportTargetSearch.value = "";
  curlImportTargetMenuOpen.value = false;
}

function selectFirstCurlImportTarget() {
  const [target] = filteredCurlImportTargets.value;
  if (target) selectCurlImportTarget(target.id);
}

function curlRequestName(method, url) {
  try {
    const parsed = new URL(url);
    const leaf = parsed.pathname.split("/").filter(Boolean).at(-1);
    return leaf || parsed.hostname;
  } catch {
    return `${method} 请求`;
  }
}

function basicAuthorization(user, password) {
  const bytes = new TextEncoder().encode(`${user}:${password}`);
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return `Basic ${btoa(binary)}`;
}

function curlValue(value) {
  if (value === null || value === undefined) return "";
  if (typeof value === "string") return value;
  return JSON.stringify(value);
}

function curlFormPairs(postData, data) {
  if (postData?.params?.length) {
    return postData.params.map((item) => pair(item.name || "", item.value || ""));
  }
  if (data && typeof data === "object" && !Array.isArray(data)) {
    return Object.entries(data).map(([key, value]) => pair(key, curlValue(value)));
  }
  const raw = postData?.text ?? (typeof data === "string" ? data : "");
  if (!raw) return [pair()];
  const entries = [...new URLSearchParams(raw).entries()];
  return entries.length ? entries.map(([key, value]) => pair(key, value)) : [pair()];
}

function requestFromCurl(parsed, harEntry) {
  const method = String(parsed.method || harEntry?.request?.method || "GET").toUpperCase();
  const url = parsed.raw_url || parsed.url || harEntry?.request?.url;
  if (!url) throw new Error("cURL 中没有有效的请求地址");
  const request = makeRequest(curlRequestName(method, url), url);
  request.method = method;
  syncParamsFromUrl(request);

  const ignoredHeaders = new Set(["host", "content-length", "transfer-encoding"]);
  request.headers = Object.entries(parsed.headers || {})
    .filter(([key, value]) => value !== null && !ignoredHeaders.has(key.toLowerCase()))
    .map(([key, value]) => pair(key, curlValue(value)));
  const headerNames = new Set(request.headers.map((item) => item.key.toLowerCase()));
  if (parsed.auth && !headerNames.has("authorization")) {
    request.headers.push(pair("Authorization", basicAuthorization(parsed.auth.user || "", parsed.auth.password || "")));
    headerNames.add("authorization");
  }
  if (parsed.cookies && Object.keys(parsed.cookies).length && !headerNames.has("cookie")) {
    request.headers.push(pair("Cookie", Object.entries(parsed.cookies).map(([key, value]) => `${key}=${value}`).join("; ")));
  }
  if (!request.headers.length) request.headers.push(pair("Accept", "application/json"));

  const contentType = request.headers
    .find((item) => item.key.toLowerCase() === "content-type")
    ?.value.toLowerCase() || "";
  const postData = harEntry?.request?.postData;
  const files = Object.entries(parsed.files || {});
  const formEncoded = contentType.includes("x-www-form-urlencoded")
    || postData?.mimeType?.includes("x-www-form-urlencoded");
  if (files.length) {
    request.bodyType = "formdata";
    request.formData = [
      ...Object.entries(parsed.data || {}).map(([key, value]) => formDataPair(key, curlValue(value))),
      ...files.map(([key, value]) => ({ ...formDataPair(key, value), type: "file" })),
    ];
  } else if (formEncoded) {
    request.bodyType = "form";
    request.formBody = curlFormPairs(postData, parsed.data);
  } else if (postData?.text !== undefined || parsed.data !== undefined) {
    const raw = postData?.text !== undefined
      ? postData.text
      : typeof parsed.data === "string" ? parsed.data : JSON.stringify(parsed.data);
    if (contentType.includes("json") || postData?.mimeType?.includes("json")) {
      request.bodyType = "json";
      try {
        request.bodies.json = JSON.stringify(JSON.parse(raw), null, 2);
      } catch {
        request.bodies.json = raw;
      }
      request.body = request.bodies.json;
    } else {
      request.bodyType = "text";
      request.bodies.text = raw;
      request.body = raw;
    }
  }
  return request;
}

async function importCurlCommand() {
  const command = curlImportText.value.trim();
  if (!command || curlImporting.value) return;
  curlImporting.value = true;
  curlImportError.value = "";
  try {
    const { toHarString, toJsonObjectWarn } = await import("curlconverter");
    const [parsed, warnings] = toJsonObjectWarn(command);
    const har = JSON.parse(toHarString(command));
    const request = requestFromCurl(parsed, har.log?.entries?.[0]);
    let target = findRequestGroupById(curlImportTargetId.value)?.group;
    if (!target) {
      if (workspace.collections.length) throw new Error("请选择有效的目标分组");
      target = {
        id: uid(), name: "我的接口", expanded: true, cookiePolicy: "environment",
        preScriptProfileId: "", preScriptPlaceholders: [], requests: [],
        requestCount: 0, requestsLoaded: true, groups: [],
      };
      workspace.collections.push(target);
      curlImportTargetId.value = target.id;
    }
    target = resolveRequestGroup(target);
    if (isTauri() && !target.requestsLoaded) await loadGroupRequests(target);
    target.requests.push(request);
    target.requestCount = target.requests.length;
    target.expanded = true;
    if (isTauri()) cacheRequestDetail(request);
    curlImportOpen.value = false;
    await changeSelectedRequest(request.id);
    clearTimeout(saveTimer);
    await persist();
    showNotice(warnings.length ? `cURL 已导入，解析器返回 ${warnings.length} 条兼容性提示` : "cURL 已导入");
  } catch (error) {
    curlImportError.value = formatError(error);
  } finally {
    curlImporting.value = false;
  }
}

async function openArtifactImport() {
  if (!isTauri()) {
    artifactImportInput.value?.click();
    return;
  }
  if (importingArtifact.value) return;
  try {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const path = await open({ multiple: false, filters: [{ name: "Reqly JSON", extensions: ["json"] }] });
    if (!path) return;
    importingArtifact.value = true;
    clearTimeout(saveTimer);
    await persist();
    const conflict = await invoke("inspect_artifact_import", { path });
    const preScriptStrategy = await chooseImportPreScriptStrategy(conflict);
    const groupUiState = new Map(workspace.collections.flatMap(requestContainers).map((group) => [group.id, {
      expanded: group.expanded,
      archiveExpanded: group.archiveExpanded,
      requestsLoaded: group.requestsLoaded,
    }]));
    clearTimeout(importProgressTimer);
    suppressWorkspaceSave += 1;
    importProgress.open = true;
    importProgress.percent = 0;
    importProgress.label = "准备导入";
    const result = await invoke("import_artifact", {
      path,
      targetGroupId: selectedRequestGroup.value?.id || null,
      preScriptStrategy,
    });
    const selectedId = result.selectedRequestId || workspace.selectedRequestId;
    Object.assign(workspace, normalizeWorkspace(result.workspace));
    for (const [groupId, state] of groupUiState) {
      const location = findRequestGroupById(groupId);
      if (!location) continue;
      location.group.expanded = state.expanded;
      location.group.archiveExpanded = state.archiveExpanded;
      if (state.requestsLoaded) await loadGroupRequests(location.group);
    }
    await ensureRequestVisible(selectedId);
    await loadRequestDetail(selectedId);
    workspace.selectedRequestId = selectedId;
    await nextTick();
    await persist();
    importProgress.percent = 100;
    importProgress.label = "导入完成";
    showNotice("导入成功，已创建新副本");
    importProgressTimer = window.setTimeout(() => (importProgress.open = false), 1200);
  } catch (error) {
    clearTimeout(importProgressTimer);
    importProgress.open = false;
    showNotice(`导入失败：${formatError(error)}`);
  } finally {
    importingArtifact.value = false;
    suppressWorkspaceSave = Math.max(0, suppressWorkspaceSave - 1);
  }
}

function cloneImportedRequest(source) {
  if (!source || typeof source !== "object" || typeof source.name !== "string") throw new Error("接口数据格式无效");
  const request = { ...makeRequest(source.name, source.url || ""), ...cloneData(source), id: uid() };
  request.cookieMode = ["inherit", "disabled", "manual"].includes(request.cookieMode) ? request.cookieMode : "inherit";
  for (const field of ["params", "headers", "formBody", "formData"]) {
    request[field] = (request[field] || []).map((item) => ({ ...item, id: uid() }));
    if (!request[field].length) request[field].push(pair());
  }
  return request;
}

async function yieldToUi() {
  await new Promise((resolve) => window.requestAnimationFrame(resolve));
}

function readImportFile(file) {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onprogress = (event) => {
      if (event.lengthComputable) importProgress.percent = Math.round((event.loaded / event.total) * 30);
    };
    reader.onerror = () => reject(reader.error || new Error("读取文件失败"));
    reader.onload = () => resolve(reader.result);
    reader.readAsText(file);
  });
}

function parseImportContent(content) {
  return new Promise((resolve, reject) => {
    const workerUrl = URL.createObjectURL(new Blob([
      `self.onmessage = (event) => {
        try { self.postMessage({ value: JSON.parse(event.data) }); }
        catch (error) { self.postMessage({ error: error.message }); }
      };`,
    ], { type: "text/javascript" }));
    const worker = new Worker(workerUrl);
    worker.onmessage = (event) => {
      worker.terminate();
      URL.revokeObjectURL(workerUrl);
      if (event.data.error) reject(new Error(event.data.error));
      else resolve(event.data.value);
    };
    worker.onerror = (event) => {
      worker.terminate();
      URL.revokeObjectURL(workerUrl);
      reject(new Error(event.message || "解析导入文件失败"));
    };
    worker.postMessage(content);
  });
}

function registerImportedPreScript(script, name) {
  if (!script?.trim() || script.trim() === defaultPreScript.trim()) return "";
  const existing = workspace.preScriptProfiles.find((profile) => profile.script?.trim() === script.trim());
  if (existing) return existing.id;
  const profile = { id: uid(), name: `${name} Pre Script`, script };
  workspace.preScriptProfiles.push(profile);
  return profile.id;
}

function importedPreScriptBinding(source, fallback, strategy = "create") {
  if (source.preScriptBinding === "") return "";
  const embedded = source.preScriptProfile;
  if (embedded && typeof embedded.script === "string") {
    const baseName = embedded.name || `${source.name} Pre Script`;
    const existing = workspace.preScriptProfiles.find((profile) => profile.name === baseName);
    if (strategy === "reuse" && existing) return existing.id;
    const profile = { id: uid(), name: importedProfileName(baseName, workspace.preScriptProfiles), script: embedded.script };
    workspace.preScriptProfiles.push(profile);
    return profile.id;
  }
  return registerImportedPreScript(source.preScript, source.name)
    || (preScriptProfile(source.preScriptProfileId) ? source.preScriptProfileId : fallback);
}

function importedPreScriptPlaceholders(source) {
  const bindings = source.preScriptPlaceholders
    || (source.preScriptReplacements
      ? source.preScriptReplacements.map((replacement) => ({ name: replacement.target, sourceType: replacement.sourceType, source: replacement.source }))
      : (source.preScriptVariables || []).map((variable) => ({ name: variable.key, sourceType: "literal", source: variable.value })));
  return bindings.map((binding) => ({ ...cloneData(binding), id: uid() }));
}

async function cloneImportedSubgroup(source, progress) {
  if (!source || typeof source.name !== "string" || !Array.isArray(source.requests || [])) throw new Error("二级分组数据格式无效");
  const { requests: _requests, ...metadata } = source;
  const group = {
    ...cloneData(metadata),
    id: uid(),
    name: `${source.name} 副本`,
    expanded: true,
    archiveExpanded: false,
    requests: [],
  };
  delete group.preScriptProfileId;
  delete group.preScriptPlaceholders;
  delete group.preScriptReplacements;
  delete group.preScript;
  delete group.preScriptBinding;
  delete group.preScriptProfile;
  delete group.preScriptVariables;
  for (const request of source.requests || []) {
    group.requests.push(cloneImportedRequest(request));
    await progress();
  }
  return group;
}

async function cloneImportedCollection(source, progress, preScriptStrategy = "create") {
  if (!source || typeof source.name !== "string" || !Array.isArray(source.requests || [])) throw new Error("分组数据格式无效");
  const { requests: _requests, groups: _groups, ...metadata } = source;
  const collection = {
    ...cloneData(metadata),
    id: uid(),
    name: `${source.name} 副本`,
    expanded: true,
    archiveExpanded: false,
    cookiePolicy: ["environment", "isolated", "disabled"].includes(source.cookiePolicy) ? source.cookiePolicy : "environment",
    preScriptProfileId: importedPreScriptBinding(source, "", preScriptStrategy),
    preScriptPlaceholders: importedPreScriptPlaceholders(source),
    requests: [],
    groups: [],
  };
  delete collection.preScript;
  delete collection.preScriptBinding;
  delete collection.preScriptProfile;
  delete collection.preScriptReplacements;
  delete collection.preScriptVariables;
  for (const request of source.requests || []) {
    collection.requests.push(cloneImportedRequest(request));
    await progress();
  }
  for (const group of source.groups || []) collection.groups.push(await cloneImportedSubgroup(group, progress));
  return collection;
}

function parentCollectionForGroup(group) {
  return workspace.collections.find((collection) => collection.id === group?.id || (collection.groups || []).some((item) => item.id === group?.id));
}

async function importArtifactFile(event) {
  const [file] = event.target.files || [];
  event.target.value = "";
  if (!file || importingArtifact.value) return;
  clearTimeout(importProgressTimer);
  importingArtifact.value = true;
  importProgress.open = true;
  importProgress.percent = 0;
  importProgress.label = "正在读取导入文件";
  try {
    const content = await readImportFile(file);
    importProgress.percent = 35;
    importProgress.label = "正在解析 JSON";
    await yieldToUi();
    const payload = await parseImportContent(content);
    const preScriptStrategy = await chooseImportPreScriptStrategy(browserImportPreScriptConflict(payload));
    const totalRequests = payload?.format === "reqly-collection"
      ? (payload.data.requests || []).length + (payload.data.groups || []).reduce((sum, group) => sum + (group.requests || []).length, 0)
      : payload?.format === "reqly-subgroup" ? (payload.data.requests || []).length : 1;
    let processedRequests = 0;
    const updateCloneProgress = async () => {
      processedRequests += 1;
      if (processedRequests % 250 !== 0 && processedRequests !== totalRequests) return;
      importProgress.percent = 40 + Math.round((processedRequests / Math.max(1, totalRequests)) * 30);
      importProgress.label = `正在生成副本 ${processedRequests.toLocaleString()} / ${totalRequests.toLocaleString()}`;
      await yieldToUi();
    };
    const targetGroup = selectedRequestGroup.value;
    if (payload?.format === "reqly-request") {
      let target = targetGroup || workspace.collections[0];
      if (!target) {
        target = { id: uid(), name: "我的接口", expanded: true, cookiePolicy: "environment", preScriptProfileId: "", preScriptPlaceholders: [], requests: [], requestCount: 0, requestsLoaded: true, groups: [] };
        workspace.collections.push(target);
      }
      const request = cloneImportedRequest(payload.data);
      request.name = `${request.name} 副本`;
      target.requests.push(request);
      target.expanded = true;
      workspace.selectedRequestId = request.id;
    } else if (payload?.format === "reqly-subgroup") {
      const parent = parentCollectionForGroup(targetGroup) || selectedCollection.value || workspace.collections[0];
      if (!parent) throw new Error("请先创建一个一级分组");
      parent.groups ||= [];
      parent.groups.push(await cloneImportedSubgroup(payload.data, updateCloneProgress));
      parent.expanded = true;
    } else if (payload?.format === "reqly-collection") {
      const collection = await cloneImportedCollection(payload.data, updateCloneProgress, preScriptStrategy);
      workspace.collections.push(collection);
      workspace.selectedRequestId = collectionRequests(collection).find((request) => !request.archived)?.id || "";
    } else {
      throw new Error("不支持的文件类型，请选择 Reqly 分组或接口导出文件");
    }
    if (isTauri()) {
      importProgress.percent = 75;
      importProgress.label = "正在写入 SQLite 数据库";
      await yieldToUi();
      const selectedId = workspace.selectedRequestId;
      const selectedDetail = findRequestLocation(selectedId)?.request;
      await persist();
      importProgress.percent = 96;
      importProgress.label = "正在刷新分组索引";
      if (selectedDetail?.params || selectedDetail?.bodyType) cacheRequestDetail(selectedDetail);
      const index = await invoke("load_workspace");
      index.selectedRequestId = "";
      suppressWorkspaceSave += 1;
      try {
        Object.assign(workspace, normalizeWorkspace(index));
        await ensureRequestVisible(selectedId);
        workspace.selectedRequestId = selectedId;
        await nextTick();
      } finally {
        suppressWorkspaceSave = Math.max(0, suppressWorkspaceSave - 1);
      }
    }
    importProgress.percent = 100;
    importProgress.label = "导入完成";
    showNotice("导入成功，已创建新副本");
    importProgressTimer = window.setTimeout(() => (importProgress.open = false), 1200);
  } catch (error) {
    clearTimeout(importProgressTimer);
    importProgress.open = false;
    showNotice(`导入失败：${formatError(error)}`);
  } finally {
    importingArtifact.value = false;
  }
}

function resizeSidebar(event) {
  if (!resizingSidebar.value) return;
  workspace.appearance.sidebarWidth = Math.min(520, Math.max(SIDEBAR_MIN_WIDTH, event.clientX));
}

function stopSidebarResize() {
  resizingSidebar.value = false;
  document.body.classList.remove("resizing-sidebar");
  window.removeEventListener("pointermove", resizeSidebar);
  window.removeEventListener("pointerup", stopSidebarResize);
}

function startSidebarResize(event) {
  event.preventDefault();
  resizingSidebar.value = true;
  document.body.classList.add("resizing-sidebar");
  window.addEventListener("pointermove", resizeSidebar);
  window.addEventListener("pointerup", stopSidebarResize);
}

function resizeRequestPanels(event) {
  if (!resizingRequest.value) return;
  const top = document.querySelector(".request-workbench")?.getBoundingClientRect().top || 48;
  const available = window.innerHeight - top;
  workspace.appearance.requestEditorHeight = Math.min(available - 190, Math.max(240, event.clientY - top));
}

function stopRequestResize() {
  resizingRequest.value = false;
  document.body.classList.remove("resizing-row");
  window.removeEventListener("pointermove", resizeRequestPanels);
  window.removeEventListener("pointerup", stopRequestResize);
}

function startRequestResize(event) {
  event.preventDefault();
  resizingRequest.value = true;
  document.body.classList.add("resizing-row");
  window.addEventListener("pointermove", resizeRequestPanels);
  window.addEventListener("pointerup", stopRequestResize);
}

function resizeConsolePanel(event) {
  if (!resizingConsole.value) return;
  workspace.appearance.consoleHeight = Math.min(window.innerHeight * 0.8, Math.max(150, window.innerHeight - event.clientY));
}

function stopConsoleResize() {
  resizingConsole.value = false;
  document.body.classList.remove("resizing-row");
  window.removeEventListener("pointermove", resizeConsolePanel);
  window.removeEventListener("pointerup", stopConsoleResize);
}

function startConsoleResize(event) {
  event.preventDefault();
  resizingConsole.value = true;
  document.body.classList.add("resizing-row");
  window.addEventListener("pointermove", resizeConsolePanel);
  window.addEventListener("pointerup", stopConsoleResize);
}

function resizeSettingsPanel(event) {
  if (!resizingSettings.value) return;
  workspace.appearance.settingsWidth = Math.min(window.innerWidth * 0.9, Math.max(380, window.innerWidth - event.clientX));
}

function stopSettingsResize() {
  resizingSettings.value = false;
  document.body.classList.remove("resizing-sidebar");
  window.removeEventListener("pointermove", resizeSettingsPanel);
  window.removeEventListener("pointerup", stopSettingsResize);
}

function startSettingsResize(event) {
  event.preventDefault();
  resizingSettings.value = true;
  document.body.classList.add("resizing-sidebar");
  window.addEventListener("pointermove", resizeSettingsPanel);
  window.addEventListener("pointerup", stopSettingsResize);
}

function resizeTemplateList(event) {
  if (!resizingTemplateList.value || !templateManagerRef.value) return;
  const bounds = templateManagerRef.value.getBoundingClientRect();
  const maxWidth = Math.max(150, Math.min(420, bounds.width - 320));
  workspace.appearance.templateListWidth = Math.min(maxWidth, Math.max(150, event.clientX - bounds.left));
}

function stopTemplateListResize() {
  resizingTemplateList.value = false;
  document.body.classList.remove("resizing-sidebar");
  window.removeEventListener("pointermove", resizeTemplateList);
  window.removeEventListener("pointerup", stopTemplateListResize);
}

function startTemplateListResize(event) {
  event.preventDefault();
  resizingTemplateList.value = true;
  document.body.classList.add("resizing-sidebar");
  window.addEventListener("pointermove", resizeTemplateList);
  window.addEventListener("pointerup", stopTemplateListResize);
}

function interpolate(value, variables) {
  return String(value || "").replace(/\{\{\s*([^{}]+?)\s*\}\}/g, (match, key) =>
    Object.prototype.hasOwnProperty.call(variables, key) ? variables[key] : match,
  );
}

function validVariableKey(key) {
  if (!key) return true;
  const segments = key.split(".");
  return segments.length <= 3 && segments.every((segment) => segment.trim().length > 0);
}

function variableLeafName(variable) {
  return variable.key.split(".").at(-1);
}

function variableFrom(variable, value = "") {
  const created = environmentVariable(variable.key, value, Boolean(variable.isPrivate));
  created.enabled = variable.enabled !== false;
  return created;
}

function emptyVariableFrom(variable) {
  return variableFrom(variable);
}

function propagateVariableName(variable, sourceEnvironmentId = settingsEnvironment.value?.id) {
  const key = variable.key?.trim();
  if (!key || !validVariableKey(key)) return [];
  const createdTargets = [];
  for (const environment of workspace.environments) {
    if (environment.id === sourceEnvironmentId || environment.variables.some((item) => item.key === key)) continue;
    const placeholder = environment.variables.find((item) => !item.key?.trim());
    if (placeholder) {
      const created = variableFrom({ ...variable, key }, variable.value ?? "");
      created.id = placeholder.id;
      Object.assign(placeholder, created);
      delete placeholder.namespace;
      createdTargets.push({ environmentId: environment.id, variableId: placeholder.id });
    } else {
      const created = variableFrom({ ...variable, key }, variable.value ?? "");
      environment.variables.push(created);
      createdTargets.push({ environmentId: environment.id, variableId: created.id });
    }
  }
  return createdTargets;
}

function trackInitialVariableTargets(variable, targets) {
  if (targets.length && !variable.value) pendingInitialVariableTargets.set(variable.id, targets);
}

function syncInitialVariableValue(variable) {
  const targets = pendingInitialVariableTargets.get(variable.id);
  if (!targets || !variable.value) return;
  for (const target of targets) {
    const environment = workspace.environments.find((item) => item.id === target.environmentId);
    const targetVariable = environment?.variables.find((item) => item.id === target.variableId);
    if (targetVariable) targetVariable.value = variable.value;
  }
  pendingInitialVariableTargets.delete(variable.id);
}

function renameVariableLeaf(variable, namespace, value) {
  const leaf = value.trim();
  if (!leaf || leaf.includes(".")) return;
  const isNew = !variable.key?.trim();
  variable.key = namespace ? `${namespace}.${leaf}` : leaf;
  delete variable.namespace;
  if (isNew) trackInitialVariableTargets(variable, propagateVariableName(variable));
}

function renameVariableKey(variable, value) {
  const key = value.trim();
  if (key && validVariableKey(key)) {
    const isNew = !variable.key?.trim();
    variable.key = key;
    delete variable.namespace;
    if (isNew) trackInitialVariableTargets(variable, propagateVariableName(variable));
  }
}

function removeVariable(variable) {
  const key = variable.key?.trim();
  const targetEnvironments = key ? workspace.environments : [settingsEnvironment.value].filter(Boolean);
  for (const environment of targetEnvironments) {
    environment.variables = environment.variables.filter((item) => key ? item.key !== key : item.id !== variable.id);
    if (!environment.variables.length) environment.variables.push(environmentVariable());
  }
  pendingInitialVariableTargets.delete(variable.id);
}

function addVariableAt(namespace = "") {
  const variable = environmentVariable();
  if (namespace) variable.namespace = namespace;
  settingsEnvironmentVariables.value.push(variable);
  collapsedNamespaces[namespace] = false;
}

function addDirectVariable() {
  const key = variableDraftKey.value.trim();
  if (!key || !validVariableKey(key)) return;
  const existing = settingsEnvironmentVariables.value.find((item) => item.key === key);
  if (existing) {
    existing.value = variableDraftValue.value;
    existing.enabled = true;
    existing.isPrivate = variableDraftIsPrivate.value;
    delete existing.namespace;
  } else {
    const variable = environmentVariable(key, variableDraftValue.value, variableDraftIsPrivate.value);
    settingsEnvironmentVariables.value.push(variable);
    propagateVariableName(variable);
  }
  variableDraftKey.value = "";
  variableDraftValue.value = "";
  variableDraftIsPrivate.value = true;
}

function addEnvironment() {
  const name = environmentDraftName.value.trim();
  if (!name) return;
  const inheritedVariables = settingsEnvironmentVariables.value
    .filter((variable) => variable.key?.trim() && validVariableKey(variable.key))
    .map(emptyVariableFrom);
  const environment = {
    id: uid(),
    name,
    color: "#ffffff",
    isDefault: false,
    variables: inheritedVariables.length ? inheritedVariables : [environmentVariable()],
  };
  workspace.environments.push(environment);
  settingsEnvironmentId.value = environment.id;
  environmentDraftName.value = "";
}

async function removeEnvironment() {
  const environment = settingsEnvironment.value;
  if (workspace.environments.length <= 1 || !environment || environment.isDefault) return;
  const confirmed = await askConfirm({
    title: "删除环境",
    message: `确定删除“${environment.name}”及其全部变量吗？`,
    confirmLabel: "删除",
  });
  if (!confirmed) return;
  const index = workspace.environments.findIndex((item) => item.id === environment.id);
  workspace.environments.splice(index, 1);
  settingsEnvironmentId.value = workspace.environments[Math.min(index, workspace.environments.length - 1)].id;
  if (workspace.activeEnvironmentId === environment.id) {
    workspace.activeEnvironmentId = workspace.environments.find((item) => item.isDefault)?.id || workspace.environments[0].id;
  }
}

function beginAddSubNamespace(parentPath) {
  subNamespaceParent.value = parentPath;
  subNamespaceDraft.value = "";
  collapsedNamespaces[parentPath] = false;
  nextTick(() => document.querySelector(`[data-sub-namespace="${parentPath}"]`)?.focus());
}

function addSubNamespace() {
  const name = subNamespaceDraft.value.trim();
  if (!subNamespaceParent.value || !name || name.includes(".")) return;
  addVariableAt(`${subNamespaceParent.value}.${name}`);
  subNamespaceParent.value = "";
  subNamespaceDraft.value = "";
}

function cancelAddSubNamespace() {
  subNamespaceParent.value = "";
  subNamespaceDraft.value = "";
}

function toggleNamespace(path) {
  collapsedNamespaces[path] = !collapsedNamespaces[path];
}

function variablesMapFrom(rows) {
  return Object.fromEntries(
    rows.filter((item) => item.enabled && item.key).map((item) => [item.key, item.value]),
  );
}

function setVariableRow(rows, key, value, enabled = true) {
  if (!key) return;
  const existing = [...rows].reverse().find((item) => item.key === key);
  for (let index = rows.length - 1; index >= 0; index -= 1) {
    if (rows[index].key === key) rows.splice(index, 1);
  }
  rows.push({ id: existing?.id || uid(), key, value, enabled });
}

function resolvePreScript(group, variables) {
  const collection = parentCollectionForGroup(group);
  const profile = effectivePreScriptProfile(collection);
  if (!profile) return { script: "", warnings: [] };
  const values = variablesMapFrom(variables);
  const warnings = [];
  const bindings = new Map((collection.preScriptPlaceholders || []).map((binding) => [binding.name, binding]));
  const script = transformPreScriptPlaceholders(profile.script, (name) => {
    const binding = bindings.get(name) || { name, sourceType: "variable", source: name };
    if (binding.sourceType === "literal") return binding.source ?? "";
    const value = values[binding.source];
    if (!Object.prototype.hasOwnProperty.call(values, binding.source) || String(value ?? "").trim() === "") {
      warnings.push(`占位符 ${name} 的环境变量 ${binding.source} 不存在或为空`);
      return "";
    }
    return value;
  });
  return { script, warnings: [...new Set(warnings)] };
}

function batchVariables(overrides, baseVariables = activeEnvironmentVariables.value) {
  const rows = cloneData(baseVariables);
  for (const [key, rawValue] of Object.entries(overrides)) {
    const value = batchVariableValue(rawValue);
    setVariableRow(rows, key, value, true);
  }
  return rows;
}

function batchVariableValue(value) {
  return value !== null && typeof value === "object" ? JSON.stringify(value) : String(value ?? "");
}

function applyBatchOverrides(request, overrides) {
  const output = cloneData(request);
  const variables = Object.fromEntries(
    Object.entries(overrides).map(([key, value]) => [key, batchVariableValue(value)]),
  );
  const applyRows = (rows = []) => rows.forEach((item) => {
    item.key = interpolate(item.key, variables);
    item.value = interpolate(item.value, variables);
  });

  output.url = interpolate(output.url, variables);
  applyRows(output.params);
  applyRows(output.headers);
  applyRows(output.formBody);
  applyRows(output.formData);
  output.body = interpolate(output.body, variables);
  return output;
}

function prepareInput(request, variables) {
  const unresolved = new Set();
  const resolve = (value) => {
    const resolved = interpolate(value, variables);
    for (const match of resolved.matchAll(/\{\{\s*([^{}]+?)\s*\}\}/g)) {
      unresolved.add(match[1].trim());
    }
    return resolved;
  };
  const resolvedUrl = resolve(request.url);
  const params = (request.params || [])
    .filter((item) => item.enabled && item.key)
    .map((item) => [resolve(item.key), resolve(item.value)]);
  const headers = [];
  for (const item of request.headers || []) {
    if (!item.enabled || !item.key) continue;
    const key = resolve(item.key);
    if (request.bodyType === "formdata" && key.toLowerCase() === "content-type") continue;
    headers.push({ ...item, key, value: resolve(item.value) });
  }
  if (request.bodyType === "json" && !headers.some((item) => item.key.toLowerCase() === "content-type")) {
    headers.push({ id: uid(), key: "Content-Type", value: "application/json", enabled: true });
  }
  if (request.bodyType === "form" && !headers.some((item) => item.key.toLowerCase() === "content-type")) {
    headers.push({ id: uid(), key: "Content-Type", value: "application/x-www-form-urlencoded", enabled: true });
  }
  const body = request.bodyType === "form"
    ? new URLSearchParams(
        request.formBody
          .filter((item) => item.enabled && item.key)
          .map((item) => [resolve(item.key), resolve(item.value)]),
      ).toString()
    : request.bodyType === "none" || request.bodyType === "binary" || request.bodyType === "formdata"
      ? ""
      : resolve(request.body);
  let bodyFilePath = null;
  let multipart = [];
  if (request.bodyType === "binary") {
    bodyFilePath = resolve(request.body);
    if (!headers.some((item) => item.key.toLowerCase() === "content-type")) {
      headers.push({ id: uid(), key: "Content-Type", value: inferredContentType(bodyFilePath), enabled: true });
    }
  }
  if (request.bodyType === "formdata") {
    multipart = (request.formData || [])
      .filter((item) => item.enabled && item.key)
      .map((item) => ({
        name: resolve(item.key),
        value: resolve(item.value),
        kind: item.type === "file" ? "file" : "text",
      }));
  }
  if (unresolved.size) throw new Error(`未找到环境变量：${[...unresolved].join("、")}`);

  const url = new URL(resolvedUrl);
  const paramsByKey = new Map();
  for (const [key, value] of params) {
    if (!paramsByKey.has(key)) paramsByKey.set(key, []);
    paramsByKey.get(key).push(value);
  }
  let queryChanged = false;
  for (const [key, values] of paramsByKey) {
    const existing = url.searchParams.getAll(key);
    if (existing.length === values.length && values.every((value, index) => existing[index] === value)) continue;
    url.searchParams.set(key, values[0]);
    for (const value of values.slice(1)) url.searchParams.append(key, value);
    queryChanged = true;
  }
  return {
    method: request.method,
    url: queryChanged ? url.toString() : resolvedUrl,
    headers,
    body,
    bodyFilePath,
    multipart,
    proxy: cloneData(workspace.proxy),
  };
}

function collectionCookiePolicy(group) {
  const collection = parentCollectionForGroup(group) || group;
  return ["environment", "isolated", "disabled"].includes(collection?.cookiePolicy)
    ? collection.cookiePolicy
    : "environment";
}

function cookieScopeForGroup(group, environmentId = workspace.activeEnvironmentId) {
  const policy = collectionCookiePolicy(group);
  if (policy === "disabled") return null;
  const collection = parentCollectionForGroup(group) || group;
  return policy === "isolated" && collection?.id
    ? `collection:${environmentId}:${collection.id}`
    : `environment:${environmentId}`;
}

function applyCookiePolicy(input, request, group, environmentId) {
  const requestMode = ["inherit", "disabled", "manual"].includes(request.cookieMode)
    ? request.cookieMode
    : "inherit";
  const cookieHeader = input.headers.some((item) => item.key.trim().toLowerCase() === "cookie");
  input.cookieScope = null;
  if (requestMode === "disabled") {
    input.headers = input.headers.filter((item) => item.key.trim().toLowerCase() !== "cookie");
    return input;
  }
  if (requestMode === "manual") return input;

  const policy = collectionCookiePolicy(group);
  if (policy === "disabled") {
    input.headers = input.headers.filter((item) => item.key.trim().toLowerCase() !== "cookie");
    return input;
  }
  if (cookieHeader) return input;
  input.cookieScope = cookieScopeForGroup(group, environmentId);
  return input;
}

function cookieModeDescription(request, group) {
  if (request?.cookieMode === "disabled") return "当前请求不发送 Cookie";
  if (request?.cookieMode === "manual") return "仅发送请求头中手动填写的 Cookie";
  const policy = collectionCookiePolicy(group);
  if (policy === "disabled") return "当前分组已禁用 Cookie";
  return policy === "isolated" ? "使用当前环境下的分组独立 Cookie" : "使用当前环境共享 Cookie";
}

async function clearCollectionCookies(collection) {
  const scope = cookieScopeForGroup(collection);
  if (!scope) return;
  const shared = collectionCookiePolicy(collection) === "environment";
  const confirmed = await askConfirm({
    title: "清空 Cookie",
    message: shared
      ? `将清空“${activeEnvironment.value?.name}”环境共享的全部 Cookie，其他继承该环境 Cookie 的分组也会受到影响。`
      : `将清空“${collection.name}”在“${activeEnvironment.value?.name}”环境下的独立 Cookie。`,
    confirmLabel: "清空",
  });
  if (!confirmed) return;
  if (!isTauri()) {
    showNotice("Cookie Jar 仅支持 Reqly 桌面端");
    return;
  }
  await invoke("clear_cookie_scope", { scope });
  showNotice(shared ? "已清空当前环境 Cookie" : "已清空当前分组 Cookie");
}

async function executeHttp(input) {
  let result;
  if (isTauri()) {
    result = await invoke("send_request", { input });
  } else {
    if (input.bodyFilePath || input.multipart.some((item) => item.kind === "file")) {
      throw new Error("文件上传仅支持 Reqly 桌面端");
    }
    const started = performance.now();
    const browserBody = input.multipart.length
      ? input.multipart.reduce((form, item) => {
          form.append(item.name, item.value);
          return form;
        }, new FormData())
      : input.body;
    const response = await fetch(input.url, {
      method: input.method,
      headers: Object.fromEntries(input.headers.map((item) => [item.key, item.value])),
      body: ["GET", "HEAD"].includes(input.method) ? undefined : browserBody,
    });
    const body = await response.text();
    result = {
      status: response.status,
      statusText: response.statusText,
      statusLine: `HTTP ${response.status} ${response.statusText}`.trimEnd(),
      durationMs: Math.round(performance.now() - started),
      size: new Blob([body]).size,
      headers: [...response.headers.entries()],
      body,
      timings: null,
      connection: { effectiveUrl: response.url, remoteAddress: null, localAddress: null },
    };
  }
  return {
    ...result,
    rawRequest: result.rawRequest || [
      `${input.method} ${input.url}`,
      ...input.headers.map((item) => `${item.key}: ${item.value}`),
      "",
      input.bodyFilePath
        ? `[Binary file: ${input.bodyFilePath}]`
        : input.multipart.length
          ? input.multipart.map((item) => `${item.name}=${item.kind === "file" ? `[File: ${item.value}]` : item.value}`).join("\r\n")
          : input.body,
    ].join("\r\n"),
    requestHeaders: result.requestHeaders?.length ? result.requestHeaders : input.headers.map((item) => [item.key, item.value]),
  };
}

async function sendSandboxRequest(nestedRequest, variables = activeEnvironmentVariables.value, group = selectedRequestGroup.value, environmentId = workspace.activeEnvironmentId) {
  appendConsole({ phase: "request", level: "info", args: [`${nestedRequest.method} ${nestedRequest.url}`] });
  const source = { ...nestedRequest, params: [], cookieMode: nestedRequest.cookieMode || "inherit" };
  const input = applyCookiePolicy(prepareInput(source, variablesMapFrom(variables)), source, group, environmentId);
  input.proxy = cloneData(workspace.proxy);
  const result = await executeHttp(input);
  appendConsole({ phase: "response", level: result.status >= 400 ? "error" : "info", args: [`HTTP ${result.status} ${result.statusText}`, `${result.durationMs} ms`] });
  return {
    code: result.status,
    status: result.statusText,
    header: result.headers.map(([key, value]) => ({ key, value })),
    body: result.body,
    responseTime: result.durationMs,
  };
}

function applyScriptVariables(variables, environmentId) {
  const targetVariables = environmentVariables(environmentId);
  const existingKeys = new Set(targetVariables.map((variable) => variable.key));
  const privacyByKey = new Map(targetVariables.map((variable) => [variable.key, Boolean(variable.isPrivate)]));
  const outputKeys = new Set(variables.map((variable) => variable.key));
  const disabledVariables = targetVariables.filter((item) => !item.enabled);
  const environment = workspace.environments.find((item) => item.id === environmentId);
  environment.variables = [
    ...disabledVariables.filter((variable) => !outputKeys.has(variable.key)),
    ...variables.map((variable) => ({
      ...variable,
      isPrivate: privacyByKey.has(variable.key) ? privacyByKey.get(variable.key) : true,
    })),
  ];
  environment.variables
    .filter((variable) => !existingKeys.has(variable.key))
    .forEach((variable) => propagateVariableName(variable, environmentId));
}

async function buildInput(source, variables, persistVariables = true, group = selectedRequestGroup.value, environmentId = workspace.activeEnvironmentId) {
  const { runPreRequest } = await import("./services/postmanSandbox");
  const resolvedPreScript = resolvePreScript(group, variables);
  const execution = await runPreRequest({
    script: resolvedPreScript.script,
    request: cloneData(source),
    variables,
    onConsole: (entry) => appendConsole({ phase: "pre", ...entry }),
    onRequest: (request) => sendSandboxRequest(request, variables, group, environmentId),
  });
  if (persistVariables) applyScriptVariables(execution.variables, environmentId);
  const input = prepareInput(execution.request, variablesMapFrom(execution.variables));
  return {
    input: applyCookiePolicy(input, execution.request, group, environmentId),
    request: execution.request,
    variables: execution.variables,
    changedEnvironmentKeys: execution.changedEnvironmentKeys,
    warnings: resolvedPreScript.warnings,
  };
}

async function recordRequestAttempt(source, metadata, run) {
  const entry = { id: uid(), requestId: source.id, requestName: source.name, createdAt: Date.now(), ...metadata };
  entry.request = captureHistoryParameters(source, (value) => value);
  const capture = {
    parameters(variables, changedEnvironmentKeys) {
      try {
        const fixed = variablesMapFrom(variables);
        for (const key of changedEnvironmentKeys) delete fixed[key];
        entry.request = captureHistoryParameters(source, (value) => interpolate(value, fixed));
      } catch {
        entry.snapshotError = "本次请求参数快照生成失败";
      }
    },
    response(result) {
      const { rawRequest, requestHeaders, ...response } = result;
      entry.response = response;
    },
  };
  try {
    return await run(capture);
  } catch (error) {
    entry.error = formatError(error);
    throw error;
  } finally {
    try {
      await storeRequestHistory(entry);
    } catch {
      showNotice("历史记录保存失败");
    }
  }
}

async function executePreparedRequest(source, variables, persistVariables, group, environmentId, metadata, onPrepared, onResponse) {
  return recordRequestAttempt(source, metadata, async (capture) => {
    const execution = await buildInput(source, variables, persistVariables, group, environmentId);
    capture.parameters(variables, execution.changedEnvironmentKeys);
    onPrepared(execution);
    const result = await executeHttp(execution.input);
    capture.response(result);
    onResponse(result);
    try {
      const post = await runResponseScript(execution.request, result, execution.variables, persistVariables, group, environmentId);
      return { result, post };
    } catch (error) {
      const scriptError = new Error(`Post Script 执行失败：${formatError(error)}`);
      scriptError.phase = "post";
      scriptError.response = result;
      throw scriptError;
    }
  });
}

async function executeRequestLifecycle(source, group, variables, persistVariables = true, overrides = {}, environmentId = workspace.activeEnvironmentId, origin = "manual") {
  const executionVariables = variables || cloneData(environmentVariables(environmentId));
  let currentVariables = batchVariables(overrides, executionVariables);
  let result;
  let retryCount = 0;
  const scriptWarnings = new Set();
  while (true) {
    const attempt = await executePreparedRequest(source, currentVariables, persistVariables, group, environmentId, { origin, retryCount },
      (execution) => {
        execution.warnings.forEach((warning) => {
          if (!scriptWarnings.has(warning)) appendConsole({ requestName: source.name, phase: "pre", level: "warn", args: [warning] });
          scriptWarnings.add(warning);
        });
        appendConsole({ requestName: source.name, phase: "request", level: "info", args: [`${execution.input.method} ${execution.input.url}`] });
      },
      (response) => {
        if (scriptWarnings.size) response.scriptWarnings = [...scriptWarnings];
        appendConsole({
          requestName: source.name,
          phase: "response",
          level: response.status >= 400 ? "error" : "info",
          args: [`HTTP ${response.status} ${response.statusText}`, `${response.durationMs} ms`],
        });
      },
    );
    result = attempt.result;
    currentVariables = attempt.post.variables;
    if (!attempt.post.retryRequested) break;
    if (retryCount >= 1) {
      appendConsole({ requestName: source.name, phase: "post", level: "warn", args: ["已达到自动重试上限（1 次）"] });
      break;
    }
    retryCount += 1;
    appendConsole({ requestName: source.name, phase: "post", level: "info", args: ["凭证已刷新，正在重新执行请求"] });
  }
  return result;
}

async function runResponseScript(request, result, variables, persistVariables = true, group = selectedRequestGroup.value, environmentId = workspace.activeEnvironmentId) {
  const script = request.postScript?.trim();
  if (!script || script === defaultPostScript.trim()) return { retryRequested: false, variables };
  const { runPostResponse } = await import("./services/postmanSandbox");
  const execution = await runPostResponse({
    script,
    request: cloneData(request),
    response: cloneData(result),
    variables,
    onConsole: (entry) => appendConsole({ phase: "post", ...entry }),
    onRequest: (nestedRequest) => sendSandboxRequest(nestedRequest, variables, group, environmentId),
  });
  if (persistVariables) applyScriptVariables(execution.variables, environmentId);
  const next = execution.nextRequest;
  return {
    retryRequested: next === request.name || next === request.id,
    variables: execution.variables,
  };
}

function formatError(error) {
  if (typeof error === "string") return error.replace(/^Error:\s*/, "");
  if (error instanceof Error && error.message) return error.message;
  if (error && typeof error === "object") {
    for (const key of ["message", "error", "reason", "detail", "details"]) {
      const value = error[key];
      if (typeof value === "string" && value.trim()) return value.replace(/^Error:\s*/, "");
    }
    try {
      return stringifyObject(error, 2);
    } catch {
      return "未知请求错误";
    }
  }
  return String(error ?? "未知请求错误");
}

async function loadPublicIp() {
  if (publicIpState.loading) return;
  publicIpState.loading = true;
  publicIpState.address = "";
  publicIpState.provider = "";
  publicIpState.error = "";
  try {
    if (!isTauri()) throw new Error("公网出口IP检测仅支持 Reqly 桌面端");
    const result = await invoke("get_public_ip", { proxy: cloneData(workspace.proxy) });
    publicIpState.address = result.address;
    publicIpState.provider = result.provider;
  } catch (error) {
    publicIpState.error = "检测失败";
    console.warn("公网出口IP检测失败", formatError(error));
  } finally {
    publicIpState.loading = false;
  }
}

function showNotice(message) {
  noticeMessage.value = message;
  clearTimeout(noticeTimer);
  noticeTimer = window.setTimeout(() => (noticeMessage.value = ""), 3200);
}

async function sendRequest() {
  const draft = editorRequest.value;
  if (!draft || sendingRequestIds.has(draft.id)) return;
  const history = selectedHistory.value;
  const requestId = history?.requestId || draft.id;
  const environmentId = workspace.activeEnvironmentId;
  const source = { ...applyRequestEnvironment(draft, environmentId), id: requestId };
  const group = editorRequestGroup.value;
  const setResult = (result, error) => {
    if (!history) {
      setRequestExecutionResult(requestId, result, error);
    } else if (selectedHistory.value === history && historyDraft.value === draft) {
      historyResult.value = result;
      historyError.value = error;
      historyResponseTab.value = "body";
    }
  };
  sendingRequestIds.add(draft.id);
  setResult(null, "");
  try {
    const result = await executeRequestLifecycle(source, group, null, true, {}, environmentId, history ? "history" : "manual");
    setResult(result, "");
  } catch (error) {
    const message = formatError(error);
    setResult(error?.response || null, message);
    appendConsole({ requestName: source.name, phase: error?.phase || "request", level: "error", args: [message] });
  } finally {
    sendingRequestIds.delete(draft.id);
  }
}

async function executeMcpRequest({ requestId, variables = {}, environmentId = workspace.activeEnvironmentId }) {
  environmentId ||= workspace.activeEnvironmentId;
  const location = await ensureRequestVisible(requestId);
  const group = location?.group;
  const request = await loadRequestDetail(requestId);
  if (!request) throw new Error(`未找到请求：${requestId}`);
  const hasOverrides = variables && Object.keys(variables).length > 0;
  const environmentRequest = applyRequestEnvironment(request, environmentId);
  const source = hasOverrides ? applyBatchOverrides(environmentRequest, variables) : environmentRequest;
  const result = await executeRequestLifecycle(source, group, cloneData(environmentVariables(environmentId)), !hasOverrides, variables, environmentId, "mcp");
  setRequestExecutionResult(requestId, result, "");
  return { response: result, scriptsExecuted: true };
}

function setRequestExecutionResult(requestId, result, error) {
  if (workspace.selectedRequestId === requestId) {
    response.value = result;
    errorMessage.value = error;
    responseTab.value = "body";
    return;
  }
  const session = requestSessions.get(requestId) || {};
  requestSessions.set(requestId, {
    ...session,
    response: result,
    errorMessage: error,
    responseTab: "body",
  });
}

function requestPlaceholders(request) {
  const values = [];
  for (const item of request.params || []) {
    if (item.enabled) values.push(item.key, item.value);
  }
  if (request.bodyType === "form") {
    for (const item of request.formBody || []) if (item.enabled) values.push(item.key, item.value);
  } else if (request.bodyType === "formdata") {
    for (const item of request.formData || []) if (item.enabled) values.push(item.key, item.value);
  } else if (request.bodyType !== "none") {
    values.push(request.body);
  }

  const names = new Set();
  for (const value of values) {
    for (const match of String(value || "").matchAll(/\{\{\s*([^{}]+?)\s*\}\}/g)) names.add(match[1].trim());
  }
  return [...names];
}

function suggestedBatchData(placeholders) {
  return JSON.stringify([
    Object.fromEntries(placeholders.map((name) => [name, ""])),
  ], null, 2);
}

function batchTemplateChanged(request, placeholders) {
  const previous = request.batchPlaceholderNames || [];
  if (!request.batchData.trim()) return true;
  if (previous.length) {
    const changed = previous.length !== placeholders.length || previous.some((name) => !placeholders.includes(name));
    return changed && request.batchData === suggestedBatchData(previous);
  }
  if (request.batchData === legacyBatchData) return true;
  try {
    const rows = JSON.parse(request.batchData);
    return Array.isArray(rows) && (!rows.length || (rows.length === 2 && rows[0] === 1 && rows[1] === 2));
  } catch {
    return false;
  }
}

function batchValue(source, name) {
  if (Object.prototype.hasOwnProperty.call(source, name)) return { found: true, value: source[name] };
  let value = source;
  for (const segment of name.split(".")) {
    if (!value || typeof value !== "object" || !Object.prototype.hasOwnProperty.call(value, segment)) {
      return { found: false, value: undefined };
    }
    value = value[segment];
  }
  return { found: true, value };
}

function variablesForBatchItem(item, placeholders, index) {
  const variables = Object.create(null);
  const missing = [];
  for (const name of placeholders) {
    const resolved = batchValue(item, name);
    if (resolved.found) variables[name] = resolved.value;
    else missing.push(name);
  }
  if (missing.length) throw new Error(`第 ${index + 1} 项缺少参数：${missing.join("、")}`);
  return variables;
}

function parseBatchData() {
  batchError.value = "";
  try {
    const placeholders = requestPlaceholders(applyRequestEnvironment(editorRequest.value));
    batchPlaceholders.value = placeholders;
    if (!placeholders.length) throw new Error("当前请求中没有可替换的 {{变量}} 占位符");
    const rows = JSON.parse(editorRequest.value.batchData);
    if (!Array.isArray(rows) || !rows.length) throw new Error("请输入至少包含一项的 JSON 数组");
    if (rows.length > 500) throw new Error("单次最多执行 500 项");
    if (placeholders.length === 1) {
      const name = placeholders[0];
      return rows.map((item, index) => {
        if (!item || Array.isArray(item) || typeof item !== "object") {
          return { source: item, variables: { [name]: item } };
        }
        return { source: item, variables: variablesForBatchItem(item, placeholders, index) };
      });
    }

    return rows.map((item, index) => {
      if (!item || Array.isArray(item) || typeof item !== "object") {
        throw new Error(`检测到多个占位符，第 ${index + 1} 项必须是 JSON 对象`);
      }
      return { source: item, variables: variablesForBatchItem(item, placeholders, index) };
    });
  } catch (error) {
    batchError.value = formatError(error);
    return null;
  }
}

function openBatchRunner() {
  const request = editorRequest.value;
  if (!request) return;
  const placeholders = requestPlaceholders(applyRequestEnvironment(request));
  if (!placeholders.length) {
    showNotice("请先在 Query 参数或请求 Body 中添加 {{变量}} 占位符");
    return;
  }
  batchPlaceholders.value = placeholders;
  if (batchTemplateChanged(request, placeholders)) {
    request.batchData = suggestedBatchData(placeholders);
  }
  request.batchPlaceholderNames = [...placeholders];
  batchError.value = "";
  const inset = window.innerWidth <= 760 ? 16 : 48;
  batchDialogSize.width = Math.min(1320, Math.max(320, window.innerWidth - inset));
  batchDialogSize.height = Math.min(820, Math.max(320, window.innerHeight - inset));
  environmentMenuOpen.value = false;
  batchEnvironmentMenuOpen.value = false;
  batchOpen.value = true;
}

function stopBatchRun() {
  batchStopping.value = true;
}

function showBatchResponse(item) {
  selectedBatchResultId.value = item.id;
}

async function runBatch() {
  const request = editorRequest.value;
  if (!request || batchRunning.value) return;
  const rows = parseBatchData();
  if (!rows) return;

  const environmentId = workspace.activeEnvironmentId;
  const history = selectedHistory.value;
  const source = { ...applyRequestEnvironment(request, environmentId), id: history?.requestId || request.id };
  const group = editorRequestGroup.value;
  batchResults.value = [];
  selectedBatchResultId.value = "";
  batchProgress.current = 0;
  batchProgress.total = rows.length;
  batchRunning.value = true;
  batchStopping.value = false;

  for (let index = 0; index < rows.length; index += 1) {
    if (batchStopping.value) break;
    const iteration = rows[index];
    const item = { id: uid(), index, data: iteration.source, status: "running", response: null, error: "" };
    batchResults.value.push(item);
    selectedBatchResultId.value = item.id;
    try {
      let variables = batchVariables(iteration.variables, environmentVariables(environmentId));
      const iterationRequest = applyBatchOverrides(source, iteration.variables);
      let retryCount = 0;
      while (true) {
        const { post } = await executePreparedRequest(iterationRequest, variables, false, group, environmentId,
          { origin: "batch", batchRow: index + 1, retryCount },
          (execution) => appendConsole({ phase: "batch", level: "info", args: [`#${index + 1}`, `${execution.input.method} ${execution.input.url}`] }),
          (result) => { item.response = result; },
        );
        variables = post.variables;
        if (!post.retryRequested || retryCount >= 1) break;
        retryCount += 1;
      }
      item.status = "completed";
      appendConsole({
        phase: "batch",
        level: item.response.status >= 400 ? "error" : "info",
        args: [`#${index + 1}`, `HTTP ${item.response.status} ${item.response.statusText}`, `${item.response.durationMs} ms`],
      });
    } catch (error) {
      item.status = "failed";
      item.error = formatError(error);
      appendConsole({ phase: "batch", level: "error", args: [`#${index + 1}`, item.error] });
    }
    batchProgress.current = index + 1;
  }

  batchRunning.value = false;
  batchStopping.value = false;
}

function stringifyObject(value, spacing = 0) {
  const visited = new WeakSet();
  const result = JSON.stringify(
    value,
    (_key, item) => {
      if (typeof item === "bigint") return item.toString();
      if (typeof item === "function") return `[Function: ${item.name || "anonymous"}]`;
      if (item && typeof item === "object") {
        if (visited.has(item)) return "[Circular]";
        visited.add(item);
      }
      return item;
    },
    spacing,
  );
  return result === undefined ? String(value) : result;
}

function formatLogArg(value) {
  if (typeof value === "string") return value;
  try {
    return stringifyObject(value, 2);
  } catch {
    return String(value);
  }
}

function queueWorkspaceWrite(command, args) {
  const write = workspaceWriteQueue.then(() => invoke(command, args));
  workspaceWriteQueue = write.catch(() => {});
  return write;
}

async function persist(throwOnError = false) {
  saveState.value = "saving";
  const snapshot = cloneData(workspace);
  try {
    if (isTauri()) await queueWorkspaceWrite("save_workspace", { workspace: snapshot });
    else localStorage.setItem("reqly-workspace", JSON.stringify(snapshot));
    saveState.value = "saved";
  } catch (error) {
    saveState.value = "error";
    errorMessage.value = `保存失败：${formatError(error)}`;
    if (throwOnError === true) throw error;
  }
}

async function saveDirtyRequest(id, snapshot) {
  await queueWorkspaceWrite("save_request", { request: snapshot });
  if (dirtyRequestDetails.get(id) === snapshot) {
    dirtyRequestDetails.delete(id);
  }
}

async function prepareWorkspaceBackup() {
  if (sendingRequestIds.size || batchRunning.value || importingArtifact.value || curlImporting.value) {
    throw new Error("请等待正在执行的请求或导入结束");
  }
  await nextTick();
  clearTimeout(saveTimer);
  requestSaveTimers.forEach((timer) => clearTimeout(timer));
  requestSaveTimers.clear();
  const updates = [...dirtyRequestDetails];
  await workspaceWriteQueue;
  await persist(true);
  for (const [id, snapshot] of updates) {
    if (dirtyRequestDetails.get(id) === snapshot) await saveDirtyRequest(id, snapshot);
  }
  saveCurrentRequestSession();
  return cloneData({
    openRequestIds: openRequestIds.value,
    visibleRequestIds: visibleRequestIds.value,
    recentRequestIds: recentRequestIds.value,
    requestSessions: [...requestSessions],
    scriptLogs: JSON.parse(stringifyObject(scriptLogs.value)),
    consoleOpen: consoleOpen.value,
    consoleUnread: consoleUnread.value,
    collapsedSettings,
  });
}

async function restoreWorkspaceSession() {
  const session = await invoke("take_restored_session");
  if (!session || typeof session !== "object") return;
  const validIds = new Set(Array.isArray(session.requestIds) ? session.requestIds : []);
  const restoreIds = (ids, valid = validIds) => Array.isArray(ids)
    ? [...new Set(ids.filter((id) => valid.has(id)))].slice(0, OPEN_REQUEST_LIMIT)
    : [];
  openRequestIds.value = restoreIds(session.openRequestIds);
  if (validIds.has(workspace.selectedRequestId) && !openRequestIds.value.includes(workspace.selectedRequestId)) {
    openRequestIds.value = [...openRequestIds.value.slice(-(OPEN_REQUEST_LIMIT - 1)), workspace.selectedRequestId];
  }
  const openIds = new Set(openRequestIds.value);
  if (Array.isArray(session.openTabs)) {
    for (const tab of session.openTabs) {
      if (openIds.has(tab?.id)) restoredTabSummaries.set(tab.id, tab);
    }
  }
  visibleRequestIds.value = restoreIds(session.visibleRequestIds, openIds);
  recentRequestIds.value = restoreIds(session.recentRequestIds, openIds);
  addVisibleRequestTab(workspace.selectedRequestId);
  if (Array.isArray(session.requestSessions)) {
    for (const entry of session.requestSessions) {
      if (!Array.isArray(entry) || !validIds.has(entry[0]) || !entry[1] || typeof entry[1] !== "object") continue;
      requestSessions.set(entry[0], entry[1]);
    }
  }
  const selected = requestSessions.get(workspace.selectedRequestId);
  if (selected) {
    response.value = selected.response || null;
    errorMessage.value = selected.errorMessage || "";
    activeTab.value = selected.activeTab || initialRequestTab(selectedRequest.value);
    responseTab.value = selected.responseTab || "body";
    batchResults.value = Array.isArray(selected.batchResults) ? selected.batchResults : [];
    selectedBatchResultId.value = selected.selectedBatchResultId || "";
    batchResponseTab.value = selected.batchResponseTab || "body";
  }
  if (Array.isArray(session.scriptLogs)) scriptLogs.value = session.scriptLogs.slice(-500);
  consoleOpen.value = Boolean(session.consoleOpen);
  if (Number.isSafeInteger(session.consoleUnread)) consoleUnread.value = session.consoleUnread;
  for (const key of Object.keys(collapsedSettings)) {
    if (typeof session.collapsedSettings?.[key] === "boolean") collapsedSettings[key] = session.collapsedSettings[key];
  }
}

watch(
  workspace,
  () => {
    if (!ready.value || backupBusy.value || suppressWorkspaceSave > 0) return;
    saveState.value = "dirty";
    clearTimeout(saveTimer);
    saveTimer = window.setTimeout(persist, 500);
  },
  { deep: true },
);

watch(sidebarCompact, closeSidebarMenu);

watch(
  () => selectedRequest.value?.id,
  (id) => {
    activeTab.value = requestSessions.get(id)?.activeTab || initialRequestTab(selectedRequest.value);
  },
  { immediate: true },
);

watch(
  () => workspace.selectedRequestId,
  (id) => {
    cancelRequestTabSwitcher();
    if (!ready.value || !id) return;
    addOpenRequestTab(id);
    recentRequestIds.value = [id, ...recentRequestIds.value.filter((recentId) => recentId !== id)];
  },
);

watch(() => [...openRequestIds.value], (ids) => {
  const openIds = new Set(ids);
  recentRequestIds.value = recentRequestIds.value.filter((id) => openIds.has(id));
  if (requestTabSwitcher.value?.ids.some((id) => !openIds.has(id))) cancelRequestTabSwitcher();
});

watch(() => requestTabSwitcher.value?.index, () => {
  requestTabSwitcherList.value?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
}, { flush: "post" });

watch(requestTabsElement, (element, previousElement) => {
  if (!requestTabsResizeObserver) return;
  if (previousElement) requestTabsResizeObserver.unobserve(previousElement);
  if (element) {
    requestTabsResizeObserver.observe(element);
    updateRequestTabsAvailableWidth(element.clientWidth);
  }
});

watch(
  () => visibleRequestTabs.value.map((tab) => `${tab.id}:${tab.name}`).join("\0"),
  () => trimVisibleRequestTabs(),
);

watch(searchText, (value) => {
  if (!isTauri()) return;
  clearTimeout(requestSearchTimer);
  const query = value.trim();
  if (!query) {
    requestSearchResults.value = [];
    return;
  }
  requestSearchTimer = window.setTimeout(async () => {
    try {
      requestSearchResults.value = await invoke("search_requests", { query, limit: 500 });
    } catch (error) {
      showNotice(`搜索失败：${formatError(error)}`);
    }
  }, 800);
});

watch(
  selectedRequest,
  (request) => {
    if (!ready.value || !isTauri() || !request) return;
    const location = findRequestLocation(request.id);
    if (location) Object.assign(location.request, requestSummary(request));
    saveState.value = "dirty";
    const snapshot = cloneData(request);
    dirtyRequestDetails.set(request.id, snapshot);
    clearTimeout(requestSaveTimers.get(request.id));
    const timer = window.setTimeout(async () => {
      requestSaveTimers.delete(request.id);
      try {
        saveState.value = "saving";
        await saveDirtyRequest(request.id, snapshot);
        saveState.value = "saved";
      } catch (error) {
        saveState.value = "error";
        errorMessage.value = `保存接口失败：${formatError(error)}`;
      }
    }, 500);
    requestSaveTimers.set(request.id, timer);
  },
  { deep: true },
);

watch(
  () => selectedRequest.value?.body,
  () => {
    bodyFormatError.value = "";
  },
);

function handleKeydown(event) {
  if (!ready.value) return;
  if (backupBusy.value) {
    if ((event.ctrlKey || event.metaKey) && ["s", "enter", "tab"].includes(event.key.toLowerCase())) event.preventDefault();
    return;
  }
  const modifierKey = event.ctrlKey || event.metaKey;
  const requestTabShortcutBlocked = confirmDialog.open || settingsOpen.value || batchOpen.value || curlImportOpen.value;
  if (modifierKey && !event.altKey && !requestTabShortcutBlocked && event.key === "Tab") {
    event.preventDefault();
    stepRequestTabSwitcher(event.shiftKey ? -1 : 1, event.ctrlKey ? "Control" : "Meta");
    return;
  }
  if (requestTabSwitcher.value && event.key === "Escape") {
    event.preventDefault();
    cancelRequestTabSwitcher();
    return;
  }
  if (event.key === "Escape" && curlImportOpen.value && !curlImporting.value) {
    closeCurlImport();
    return;
  }
  if (curlImportOpen.value && (event.ctrlKey || event.metaKey) && event.key === "Enter") {
    event.preventDefault();
    void importCurlCommand();
    return;
  }
  if (event.key === "Escape" && sidebarActionMenuKey.value) {
    closeSidebarMenu();
    return;
  }
  if (event.key === "Escape" && requestTabMenuOpen.value) {
    requestTabMenuOpen.value = false;
    return;
  }
  if (event.key === "Escape" && environmentMenuOpen.value) {
    environmentMenuOpen.value = false;
    return;
  }
  if (event.key === "Escape" && batchEnvironmentMenuOpen.value) {
    batchEnvironmentMenuOpen.value = false;
    return;
  }
  if (event.key === "Escape" && confirmDialog.open) {
    resolveConfirm(false);
    return;
  }
  if (event.key === "Escape" && responseFullscreen.value) {
    responseFullscreen.value = false;
    return;
  }
  if (event.key === "Escape" && batchResponseFullscreen.value) {
    batchResponseFullscreen.value = false;
    return;
  }
  if (event.key === "Escape" && batchOpen.value && !batchRunning.value) {
    batchOpen.value = false;
    return;
  }
  if (modifierKey && !requestTabShortcutBlocked && (event.key === "PageDown" || event.key === "PageUp")) {
    event.preventDefault();
    switchRequestTab(event.shiftKey || event.key === "PageUp" ? -1 : 1);
    return;
  }
  if (modifierKey && !requestTabShortcutBlocked && !event.altKey && !event.shiftKey && /^[1-9]$/.test(event.key)) {
    event.preventDefault();
    switchRequestTabByIndex(Number(event.key) - 1);
    return;
  }
  if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
    event.preventDefault();
    sendRequest();
  }
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
    event.preventDefault();
    persist();
  }
}

function handleRequestTabSwitcherKeyup(event) {
  if (event.key !== requestTabSwitcher.value?.modifier) return;
  event.preventDefault();
  confirmRequestTabSwitcher();
}

function reloadWorkspace() {
  window.location.reload();
}

onMounted(async () => {
  const desktop = isTauri();
  try {
    let saved = desktop
      ? await invoke("load_workspace")
      : JSON.parse(localStorage.getItem("reqly-workspace") || "null");
    if (saved === null) {
      await persist();
      if (saveState.value === "error") throw new Error(errorMessage.value);
      saved = desktop ? await invoke("load_workspace") : cloneData(workspace);
    }
    if (!Array.isArray(saved?.collections) || !saved.proxy || typeof saved.proxy !== "object") {
      throw new Error("本地工作区数据格式无效");
    }
    const selectedId = saved.selectedRequestId || "";
    if (desktop) saved.selectedRequestId = "";
    Object.assign(workspace, normalizeWorkspace(saved));
    if (desktop && selectedId) {
      try {
        if (await ensureRequestVisible(selectedId) && await loadRequestDetail(selectedId)) {
          workspace.selectedRequestId = selectedId;
        }
      } catch (error) {
        showNotice(`恢复上次打开的接口失败：${formatError(error)}`);
      }
    }
    openRequestIds.value = workspace.selectedRequestId ? [workspace.selectedRequestId] : [];
    visibleRequestIds.value = [...openRequestIds.value];
    recentRequestIds.value = [...openRequestIds.value];
    if (desktop) {
      try {
        await restoreWorkspaceSession();
      } catch (error) {
        showNotice(`恢复页签会话失败：${formatError(error)}`);
      }
    }
    await nextTick();
    ready.value = true;
  } catch (error) {
    startupError.value = formatError(error);
    return;
  }

  if (desktop) {
    for (const collection of workspace.collections) {
      if (collection.expanded) {
        void loadGroupRequests(collection).catch((error) => {
          showNotice(`加载分组失败：${formatError(error)}`);
        });
      }
    }
  }

  window.addEventListener("keydown", handleKeydown);
  window.addEventListener("keyup", handleRequestTabSwitcherKeyup);
  window.addEventListener("blur", cancelRequestTabSwitcher);
  if (typeof ResizeObserver === "function") {
    requestTabsResizeObserver = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry) updateRequestTabsAvailableWidth(entry.contentRect.width);
    });
  }
  if (requestTabsElement.value) {
    requestTabsResizeObserver?.observe(requestTabsElement.value);
    updateRequestTabsAvailableWidth(requestTabsElement.value.clientWidth);
  }
  startAutomaticUpdateChecks();
  void initializeUpdater();
  try {
    if (desktop) {
      stopWorkspaceListener = await listen("workspace-updated", async (event) => {
        const syncVersion = ++workspaceSyncVersion;
        const selectionVersion = requestSelectionVersion;
        const saved = event.payload;
        if (!saved?.collections || !saved?.variables || !saved?.proxy) return;
        clearTimeout(saveTimer);
        const preferredSelectedId = workspace.selectedRequestId || saved.selectedRequestId;
        const loadedGroupIds = workspace.collections
          .flatMap(requestContainers)
          .filter((group) => group.requestsLoaded)
          .map((group) => group.id);
        suppressWorkspaceSave += 1;
        try {
          requestGroupLoadPromises.clear();
          Object.assign(workspace, normalizeWorkspace(cloneData(saved)));
          for (const groupId of loadedGroupIds) {
            const location = findRequestGroupById(groupId);
            if (location) await loadGroupRequests(location.group);
          }
          if (syncVersion !== workspaceSyncVersion) return;
          if (selectionVersion !== requestSelectionVersion) return;
          let selectedId = preferredSelectedId;
          if (!await ensureRequestVisible(selectedId)) {
            selectedId = saved.selectedRequestId || "";
            await ensureRequestVisible(selectedId);
          }
          if (syncVersion !== workspaceSyncVersion) return;
          await loadRequestDetail(selectedId);
          workspace.selectedRequestId = selectedId;
          await nextTick();
        } finally {
          suppressWorkspaceSave = Math.max(0, suppressWorkspaceSave - 1);
        }
        showNotice("已同步 MCP 工作区变更");
      });
      stopRequestDetailListener = await listen("request-detail-updated", (event) => {
        const request = cacheRequestDetail(normalizeRequest(cloneData(event.payload)));
        const location = findRequestLocation(request.id);
        if (location) Object.assign(location.request, requestSummary(request));
        showNotice(`已同步 MCP 接口变更：${request.name}`);
      });
      stopRequestDeletedListener = await listen("request-deleted", (event) => {
        const requestId = event.payload?.requestId;
        if (!requestId) return;
        const { wasSelected, nextOpenRequestId } = purgeDeletedRequestState([requestId]);
        if (!wasSelected) return;
        clearSelectedRequestView(false);
        const nextRequestId = event.payload?.nextRequestId || nextOpenRequestId;
        if (nextRequestId) void changeSelectedRequest(nextRequestId);
      });
      const status = await invoke("get_mcp_status");
      mcpRuntime.running = status.running;
      mcpRuntime.port = status.port;
      stopMcpRequestListener = await listen("mcp-run-request", (event) => {
        mcpRequestQueue = mcpRequestQueue.catch(() => {}).then(async () => {
          const { callId, requestId, variables, environmentId } = event.payload;
          if (backupBusy.value) {
            await invoke("complete_mcp_request", { callId, result: null, error: "正在处理工作区备份" });
            return;
          }
          try {
            const result = await executeMcpRequest({ requestId, variables, environmentId });
            await invoke("complete_mcp_request", { callId, result, error: null });
          } catch (error) {
            const message = formatError(error);
            setRequestExecutionResult(requestId, error?.response || null, message);
            await invoke("complete_mcp_request", { callId, result: null, error: message });
          }
        });
      });
      stopArtifactProgressListener = await listen("artifact-import-progress", (event) => {
        importProgress.open = true;
        importProgress.percent = event.payload.percent;
        importProgress.label = event.payload.label;
      });
    }
  } catch (error) {
    showNotice(`初始化桌面服务失败：${formatError(error)}`);
  }
});

onBeforeUnmount(() => {
  stopWorkspaceListener?.();
  stopRequestDetailListener?.();
  stopRequestDeletedListener?.();
  stopMcpRequestListener?.();
  stopArtifactProgressListener?.();
  requestTabsResizeObserver?.disconnect();
  requestTabsResizeObserver = null;
  window.removeEventListener("keydown", handleKeydown);
  window.removeEventListener("keyup", handleRequestTabSwitcherKeyup);
  window.removeEventListener("blur", cancelRequestTabSwitcher);
  window.removeEventListener("focus", handleUpdateFocus);
  document.removeEventListener("visibilitychange", handleUpdateFocus);
  stopSidebarResize();
  stopRequestResize();
  stopConsoleResize();
  stopSettingsResize();
  stopTemplateListResize();
  cancelRequestDrag();
  clearTimeout(saveTimer);
  requestSaveTimers.forEach((timer) => clearTimeout(timer));
  requestSaveTimers.clear();
  clearTimeout(noticeTimer);
  clearTimeout(importProgressTimer);
  clearTimeout(requestSearchTimer);
  clearInterval(updateCheckTimer);
});
</script>

<template>
  <div v-if="!ready" class="app-startup-state">
    <template v-if="startupError">
      <p role="alert">工作区加载失败。{{ startupError }}</p>
      <button type="button" class="dialog-button" @click="reloadWorkspace">重新加载</button>
    </template>
    <template v-else>
      <div class="startup-brand"><span class="startup-mark" aria-hidden="true">R</span>Reqly</div>
      <div class="startup-progress" aria-hidden="true"></div>
      <p role="status">正在读取工作区…</p>
    </template>
  </div>
  <div v-else class="app-shell" :class="`theme-${workspace.appearance.mode}`" :style="{ '--accent': workspace.appearance.accent }">
    <header class="topbar" :inert="backupBusy">
      <div class="brand"><span class="brand-mark">R</span><span>Reqly</span></div>
      <div class="topbar-actions">
        <button v-if="environmentMenuOpen && !settingsOpen" class="environment-menu-backdrop" aria-label="关闭环境菜单" @click="environmentMenuOpen = false"></button>
        <div v-if="!settingsOpen" class="environment-switcher" :style="{ '--environment-color': activeEnvironment?.color, '--environment-text': environmentTextColor(activeEnvironment?.color) }">
          <button class="environment-trigger" type="button" :aria-expanded="environmentMenuOpen" title="切换当前环境" @click="environmentMenuOpen = !environmentMenuOpen">
            <Server class="environment-server-icon" :size="14" />
            <span class="environment-current">{{ activeEnvironment?.name }}</span>
            <ChevronDown :size="14" />
          </button>
          <div v-if="environmentMenuOpen" class="environment-menu" role="menu">
            <div class="environment-menu-label">当前环境</div>
            <button
              v-for="environment in workspace.environments"
              :key="environment.id"
              type="button"
              role="menuitemradio"
              :aria-checked="environment.id === workspace.activeEnvironmentId"
              :class="{ active: environment.id === workspace.activeEnvironmentId }"
              :style="{ '--environment-color': environment.color, '--environment-text': environmentTextColor(environment.color) }"
              @click="workspace.activeEnvironmentId = environment.id; environmentMenuOpen = false"
            >
              <Server class="environment-server-icon" :size="14" />
              <span class="environment-option-name">{{ environment.name }}</span>
              <Check v-if="environment.id === workspace.activeEnvironmentId" :size="14" />
            </button>
          </div>
        </div>
        <span class="save-status" :class="saveState">
          <Check v-if="saveState === 'saved'" :size="14" />
          <Save v-else :size="14" />
          {{ saveState === "saved" ? "已保存" : saveState === "saving" ? "保存中" : saveState === "error" ? "保存失败" : "未保存" }}
        </span>
        <button class="icon-button console-toggle" title="全局 Console" @click="toggleConsole"><Terminal :size="18" /><span v-if="consoleUnread">{{ consoleUnread }}</span></button>
        <button class="icon-button" title="管理 Pre Script 模板" @click="openPreScriptTemplateManager"><Code2 :size="18" /></button>
        <button class="icon-button" title="代理与环境变量" @click="openSettings"><Settings2 :size="18" /></button>
      </div>
    </header>
    <div v-if="updateNoticeVisible" class="app-update-notice" role="status">
      <RefreshCw :size="16" />
      <span>发现 Reqly v{{ updaterState.version }}</span>
      <button class="app-update-action" @click="openUpdateSettings">查看更新</button>
      <button class="app-update-dismiss" title="暂时忽略" @click="dismissedUpdateVersion = updaterState.version"><X :size="15" /></button>
    </div>
    <div v-if="noticeMessage" class="app-notice" :class="{ 'with-update': updateNoticeVisible }"><AlertTriangle :size="16" /><span>{{ noticeMessage }}</span></div>

    <div class="workspace-layout" :inert="backupBusy" :style="{ '--sidebar-width': `${workspace.appearance.sidebarWidth || 252}px` }">
      <aside class="sidebar" :class="{ 'sidebar-compact': sidebarCompact, 'sidebar-hide-counts': sidebarHideCounts }">
        <button v-if="sidebarActionMenuKey" class="sidebar-action-menu-backdrop" aria-label="关闭操作菜单" @click="closeSidebarMenu"></button>
        <div class="sidebar-heading">
          <div class="sidebar-heading-title"><span class="eyebrow">WORKSPACE</span><strong>接口集合</strong></div>
          <div class="sidebar-heading-actions">
            <button class="icon-button" title="折叠全部" @click="collapseAllCollections"><ChevronsUp :size="17" /></button>
            <button class="icon-button" title="粘贴 cURL 导入" @click="openCurlImport()"><ClipboardPaste :size="17" /></button>
            <button class="icon-button sidebar-import-button" :disabled="importingArtifact" :title="importingArtifact ? importProgress.label : '导入'" @click="openArtifactImport"><FileInput :size="17" /></button>
            <button class="icon-button" title="新建集合" @click="addCollection"><FolderPlus :size="17" /></button>
          </div>
        </div>
        <input ref="artifactImportInput" class="artifact-import-input" type="file" accept="application/json,.json" @change="importArtifactFile" />
        <div
          v-if="importProgress.open"
          class="sidebar-import-progress"
          role="progressbar"
          :aria-label="importProgress.label"
          :aria-valuenow="importProgress.percent"
          aria-valuemin="0"
          aria-valuemax="100"
        >
          <div><span>{{ importProgress.label }}</span><strong>{{ importProgress.percent }}%</strong></div>
          <div class="import-progress-track"><span :style="{ width: `${importProgress.percent}%` }"></span></div>
        </div>
        <label class="search-box"><Search :size="15" /><input v-model="searchText" placeholder="搜索请求" /></label>
        <div class="collection-list">
          <section v-for="collection in filteredCollections" :key="collection.id" class="collection" :class="{ 'has-selected-request': collectionRequests(collection).some((request) => request.id === workspace.selectedRequestId), 'generated-collection': isGeneratedCollection(collection) }">
            <div class="collection-row" :title="collection.name" @click="toggleCollectionFromRow($event, collection)">
              <span class="collapse-button" aria-hidden="true">
                <ChevronDown v-if="collection.expanded" :size="15" /><ChevronRight v-else :size="15" />
              </span>
              <Folder :size="16" class="folder-icon" />
              <div class="collection-name-area">
                <input
                  v-if="editingCollectionId === collection.id"
                  v-model="collection.name"
                  class="collection-name-input"
                  :data-collection-edit="collection.id"
                  @blur="finishRenameCollection(collection)"
                  @keydown.enter.prevent="$event.currentTarget.blur()"
                />
                <span v-else class="collection-name"><span v-for="(part, index) in sidebarNameParts(collection.name)" :key="index" :class="{ 'sidebar-caps': isSidebarCapsPart(part) }">{{ part }}</span></span>
                <span v-if="isGeneratedCollection(collection)" class="generated-collection-mark" title="自动生成的接口分组" aria-label="自动生成的接口分组"><Sparkles :size="13" /></span>
              </div>
              <span class="count sidebar-item-count">{{ collectionRequestCount(collection) }}</span>
              <span class="sidebar-direct-actions">
                <button class="row-action" title="重命名集合" @click="beginRenameCollection(collection)"><Pencil :size="13" /></button>
                <button class="row-action" title="集合脚本" @click="openCollectionScript(collection)"><Code2 :size="14" /></button>
                <button class="row-action" title="添加二级分组" @click="addSubgroup(collection)"><FolderPlus :size="14" /></button>
                <button class="row-action" title="添加请求" @click="addRequest(collection)"><Plus :size="15" /></button>
                <button class="row-action" title="导入 cURL 到此集合" @click="openCurlImport(collection.id)"><ClipboardPaste :size="13" /></button>
                <button class="row-action" title="导出分组" @click="exportCollection(collection)"><Download :size="13" /></button>
                <button class="row-action danger" title="删除集合" @click="removeCollection(collection)"><Trash2 :size="14" /></button>
              </span>
              <button class="row-action sidebar-overflow" title="更多操作" :aria-expanded="sidebarMenuOpen('collection', collection.id)" @click="toggleSidebarMenu($event, 'collection', collection.id)"><Ellipsis :size="16" /></button>
              <div v-if="sidebarMenuOpen('collection', collection.id)" class="sidebar-action-menu" @click.stop>
                <button @click="beginRenameCollection(collection); closeSidebarMenu()"><Pencil :size="13" /><span>重命名集合</span></button>
                <button @click="openCollectionScript(collection); closeSidebarMenu()"><Code2 :size="14" /><span>集合脚本</span></button>
                <button @click="addSubgroup(collection); closeSidebarMenu()"><FolderPlus :size="14" /><span>添加二级分组</span></button>
                <button @click="addRequest(collection); closeSidebarMenu()"><Plus :size="15" /><span>添加请求</span></button>
                <button @click="openCurlImport(collection.id); closeSidebarMenu()"><ClipboardPaste :size="13" /><span>导入 cURL 到此集合</span></button>
                <button @click="exportCollection(collection); closeSidebarMenu()"><Download :size="13" /><span>导出分组</span></button>
                <button class="danger" @click="removeCollection(collection); closeSidebarMenu()"><Trash2 :size="14" /><span>删除集合</span></button>
              </div>
            </div>
            <div v-if="collection.expanded" class="request-list">
              <div v-if="loadingRequestGroups.has(collection.id)" class="empty-group">正在加载接口…</div>
              <button v-else-if="isTauri() && !searchText.trim() && !collection.requestsLoaded && collection.requestCount > 0" class="empty-group loadable" @click="loadGroupRequests(collection)">接口未加载，点击加载</button>
              <RequestHistoryRow
                v-for="request in activeRequests(collection)"
                :key="request.id"
                :expanded="expandedHistory.has(request.id)"
                :entries="historyByRequest.get(request.id)"
                :selected-id="selectedHistory?.id"
                @toggle="toggleRequestHistory(request.id)"
                @select="showRequestHistory"
                :deleting-ids="deletingHistoryIds"
                @delete="deleteHistoryEntry"
              >
              <div
                :title="request.name"
                class="request-item"
                :class="{ active: !selectedHistory && request.id === workspace.selectedRequestId, pinned: request.pinned, dragging: draggedRequest?.requestId === request.id, 'drop-before': requestDropTarget.id === request.id && requestDropTarget.position === 'before', 'drop-after': requestDropTarget.id === request.id && requestDropTarget.position === 'after' }"
                :data-group-id="collection.id"
                :data-request-id="request.id"
                role="button"
                tabindex="0"
                @click="selectRequest(request)"
                @keydown.enter.prevent="selectRequest(request)"
              >
                <span class="method-label" :class="methodClass(request.method)">{{ request.method }}</span>
                <span class="request-item-name"><span><span v-for="(part, index) in sidebarNameParts(request.name)" :key="index" :class="{ 'sidebar-caps': isSidebarCapsPart(part) }">{{ part }}</span></span><Pin v-if="request.pinned" :size="11" class="pinned-indicator" /></span>
                <div v-if="!sidebarCompact" class="request-direct-actions" @click.stop @keydown.enter.stop>
                  <span v-if="!request.pinned" class="request-drag-handle" title="拖动排序" @pointerdown="startRequestDrag($event, collection, request)"><GripVertical :size="14" /></span>
                  <button type="button" class="request-action" :aria-pressed="!!request.pinned" :title="request.pinned ? '取消置顶' : '置顶请求'" @click="togglePinRequest(collection, request)"><Pin :size="13" /></button>
                  <button type="button" class="request-action" title="归档请求" @click="archiveRequest(collection, request)"><Archive :size="13" /></button>
                  <button type="button" class="request-action" title="复制到当前分组" @click="duplicateRequest(collection, request)"><CopyPlus :size="13" /></button>
                  <button type="button" class="request-action danger" title="清空历史" :disabled="historyClears.has(request.id)" @click="clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /></button>
                  <button type="button" class="request-action danger" title="删除请求" @click="removeRequest(collection, request)"><Trash2 :size="13" /></button>
                </div>
                <button v-else class="request-action request-overflow" title="更多操作" :aria-expanded="sidebarMenuOpen('request', request.id)" @click="toggleSidebarMenu($event, 'request', request.id)" @keydown.enter.stop><Ellipsis :size="15" /></button>
                <div v-if="sidebarCompact && sidebarMenuOpen('request', request.id)" class="sidebar-action-menu request-action-menu" @click.stop @keydown.enter.stop>
                  <button @click="togglePinRequest(collection, request); closeSidebarMenu()"><Pin :size="13" /><span>{{ request.pinned ? '取消置顶' : '置顶请求' }}</span></button>
                  <button @click="archiveRequest(collection, request); closeSidebarMenu()"><Archive :size="13" /><span>归档请求</span></button>
                  <button @click="duplicateRequest(collection, request); closeSidebarMenu()"><CopyPlus :size="13" /><span>复制到当前分组</span></button>
                  <button class="danger request-clear-history" :disabled="historyClears.has(request.id)" @click="closeSidebarMenu(); clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /><span>清空历史</span></button>
                  <button class="danger" @click="removeRequest(collection, request); closeSidebarMenu()"><Trash2 :size="13" /><span>删除请求</span></button>
                </div>
              </div>
              </RequestHistoryRow>
              <div v-if="collection.requestsLoaded && !activeRequests(collection).length && !collection.groups.length" class="empty-group">暂无活跃请求</div>
              <div v-if="archivedRequests(collection).length" class="archive-section" :class="{ active: archivedRequests(collection).some((request) => request.id === workspace.selectedRequestId) }">
                <button class="archive-heading" @click="toggleArchive(collection)">
                  <ChevronDown v-if="collection.archiveExpanded || searchText.trim()" :size="13" />
                  <ChevronRight v-else :size="13" />
                  <Archive :size="13" />
                  <span>归档</span>
                  <span class="archive-count">{{ archivedRequests(collection).length }}</span>
                </button>
                <div v-if="collection.archiveExpanded || searchText.trim()" class="archive-list">
                  <RequestHistoryRow
                    v-for="request in archivedRequests(collection)"
                    :key="request.id"
                    :expanded="expandedHistory.has(request.id)"
                    :entries="historyByRequest.get(request.id)"
                    :selected-id="selectedHistory?.id"
                    @toggle="toggleRequestHistory(request.id)"
                    @select="showRequestHistory"
                    :deleting-ids="deletingHistoryIds"
                    @delete="deleteHistoryEntry"
                  >
                  <div
                    :title="request.name"
                    class="request-item archived"
                    :class="{ active: !selectedHistory && request.id === workspace.selectedRequestId }"
                    role="button"
                    tabindex="0"
                    @click="selectRequest(request)"
                    @keydown.enter.prevent="selectRequest(request)"
                  >
                    <span class="method-label" :class="methodClass(request.method)">{{ request.method }}</span>
                    <span class="request-item-name"><span><span v-for="(part, index) in sidebarNameParts(request.name)" :key="index" :class="{ 'sidebar-caps': isSidebarCapsPart(part) }">{{ part }}</span></span></span>
                    <div v-if="!sidebarCompact" class="request-direct-actions" @click.stop @keydown.enter.stop>
                      <button type="button" class="request-action" title="恢复请求" @click="restoreRequest(collection, request)"><ArchiveRestore :size="13" /></button>
                      <button type="button" class="request-action danger" title="清空历史" :disabled="historyClears.has(request.id)" @click="clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /></button>
                      <button type="button" class="request-action danger" title="删除请求" @click="removeRequest(collection, request)"><Trash2 :size="13" /></button>
                    </div>
                    <button v-else class="request-action request-overflow" title="更多操作" :aria-expanded="sidebarMenuOpen('request', request.id)" @click="toggleSidebarMenu($event, 'request', request.id)" @keydown.enter.stop><Ellipsis :size="15" /></button>
                    <div v-if="sidebarCompact && sidebarMenuOpen('request', request.id)" class="sidebar-action-menu request-action-menu" @click.stop @keydown.enter.stop>
                      <button @click="restoreRequest(collection, request); closeSidebarMenu()"><ArchiveRestore :size="13" /><span>恢复请求</span></button>
                      <button class="danger request-clear-history" :disabled="historyClears.has(request.id)" @click="closeSidebarMenu(); clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /><span>清空历史</span></button>
                      <button class="danger" @click="removeRequest(collection, request); closeSidebarMenu()"><Trash2 :size="13" /><span>删除请求</span></button>
                    </div>
                  </div>
                  </RequestHistoryRow>
                </div>
              </div>
              <section v-for="group in collection.groups" :key="group.id" class="subcollection" :class="{ active: group.requests.some((request) => request.id === workspace.selectedRequestId) }">
                <div class="subcollection-row" :title="group.name" @click="toggleSubgroupFromRow($event, group)">
                  <span class="collapse-button" aria-hidden="true"><ChevronDown v-if="group.expanded" :size="15" /><ChevronRight v-else :size="15" /></span>
                  <Folder :size="16" class="folder-icon" />
                  <input
                    v-if="editingCollectionId === group.id"
                    v-model="group.name"
                    class="collection-name-input"
                    :data-collection-edit="group.id"
                    @blur="finishRenameCollection(group)"
                    @keydown.enter.prevent="$event.currentTarget.blur()"
                  />
                  <span v-else class="collection-name"><span v-for="(part, index) in sidebarNameParts(group.name)" :key="index" :class="{ 'sidebar-caps': isSidebarCapsPart(part) }">{{ part }}</span></span>
                  <span class="count sidebar-item-count">{{ group.requestCount || group.requests.length }}</span>
                  <span class="sidebar-direct-actions">
                     <button class="row-action" title="重命名分组" @click="beginRenameCollection(group)"><Pencil :size="12" /></button>
                     <button class="row-action" title="添加请求" @click="addRequest(group)"><Plus :size="14" /></button>
                     <button class="row-action" title="导入 cURL 到此分组" @click="openCurlImport(group.id)"><ClipboardPaste :size="13" /></button>
                     <button class="row-action" title="导出二级分组" @click="exportSubgroup(group)"><Download :size="13" /></button>
                    <button class="row-action danger" title="删除二级分组" @click="removeSubgroup(collection, group)"><Trash2 :size="13" /></button>
                  </span>
                  <button class="row-action sidebar-overflow" title="更多操作" :aria-expanded="sidebarMenuOpen('group', group.id)" @click="toggleSidebarMenu($event, 'group', group.id)"><Ellipsis :size="16" /></button>
                  <div v-if="sidebarMenuOpen('group', group.id)" class="sidebar-action-menu" @click.stop>
                     <button @click="beginRenameCollection(group); closeSidebarMenu()"><Pencil :size="12" /><span>重命名分组</span></button>
                     <button @click="addRequest(group); closeSidebarMenu()"><Plus :size="14" /><span>添加请求</span></button>
                     <button @click="openCurlImport(group.id); closeSidebarMenu()"><ClipboardPaste :size="13" /><span>导入 cURL 到此分组</span></button>
                     <button @click="exportSubgroup(group); closeSidebarMenu()"><Download :size="13" /><span>导出二级分组</span></button>
                    <button class="danger" @click="removeSubgroup(collection, group); closeSidebarMenu()"><Trash2 :size="13" /><span>删除二级分组</span></button>
                  </div>
                </div>
                <div v-if="group.expanded" class="subrequest-list">
                  <div v-if="loadingRequestGroups.has(group.id)" class="empty-group">正在加载接口…</div>
                  <button v-else-if="isTauri() && !searchText.trim() && !group.requestsLoaded && group.requestCount > 0" class="empty-group loadable" @click="loadGroupRequests(group)">接口未加载，点击加载</button>
                  <RequestHistoryRow
                    v-for="request in activeRequests(group)"
                    :key="request.id"
                    :expanded="expandedHistory.has(request.id)"
                    :entries="historyByRequest.get(request.id)"
                    :selected-id="selectedHistory?.id"
                    @toggle="toggleRequestHistory(request.id)"
                    @select="showRequestHistory"
                    :deleting-ids="deletingHistoryIds"
                    @delete="deleteHistoryEntry"
                  >
                  <div
                    :title="request.name"
                    class="request-item"
                    :class="{ active: !selectedHistory && request.id === workspace.selectedRequestId, pinned: request.pinned, dragging: draggedRequest?.requestId === request.id, 'drop-before': requestDropTarget.id === request.id && requestDropTarget.position === 'before', 'drop-after': requestDropTarget.id === request.id && requestDropTarget.position === 'after' }"
                    :data-group-id="group.id"
                    :data-request-id="request.id"
                    role="button"
                    tabindex="0"
                    @click="selectRequest(request)"
                    @keydown.enter.prevent="selectRequest(request)"
                  >
                    <span class="method-label" :class="methodClass(request.method)">{{ request.method }}</span>
                    <span class="request-item-name"><span><span v-for="(part, index) in sidebarNameParts(request.name)" :key="index" :class="{ 'sidebar-caps': isSidebarCapsPart(part) }">{{ part }}</span></span><Pin v-if="request.pinned" :size="11" class="pinned-indicator" /></span>
                    <div v-if="!sidebarCompact" class="request-direct-actions" @click.stop @keydown.enter.stop>
                      <span v-if="!request.pinned" class="request-drag-handle" title="拖动排序" @pointerdown="startRequestDrag($event, group, request)"><GripVertical :size="14" /></span>
                      <button type="button" class="request-action" :aria-pressed="!!request.pinned" :title="request.pinned ? '取消置顶' : '置顶请求'" @click="togglePinRequest(group, request)"><Pin :size="13" /></button>
                      <button type="button" class="request-action" title="归档请求" @click="archiveRequest(group, request)"><Archive :size="13" /></button>
                      <button type="button" class="request-action" title="复制到当前分组" @click="duplicateRequest(group, request)"><CopyPlus :size="13" /></button>
                      <button type="button" class="request-action danger" title="清空历史" :disabled="historyClears.has(request.id)" @click="clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /></button>
                      <button type="button" class="request-action danger" title="删除请求" @click="removeRequest(group, request)"><Trash2 :size="13" /></button>
                    </div>
                    <button v-else class="request-action request-overflow" title="更多操作" :aria-expanded="sidebarMenuOpen('request', request.id)" @click="toggleSidebarMenu($event, 'request', request.id)" @keydown.enter.stop><Ellipsis :size="15" /></button>
                    <div v-if="sidebarCompact && sidebarMenuOpen('request', request.id)" class="sidebar-action-menu request-action-menu" @click.stop @keydown.enter.stop>
                      <button @click="togglePinRequest(group, request); closeSidebarMenu()"><Pin :size="13" /><span>{{ request.pinned ? '取消置顶' : '置顶请求' }}</span></button>
                      <button @click="archiveRequest(group, request); closeSidebarMenu()"><Archive :size="13" /><span>归档请求</span></button>
                      <button @click="duplicateRequest(group, request); closeSidebarMenu()"><CopyPlus :size="13" /><span>复制到当前分组</span></button>
                      <button class="danger request-clear-history" :disabled="historyClears.has(request.id)" @click="closeSidebarMenu(); clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /><span>清空历史</span></button>
                      <button class="danger" @click="removeRequest(group, request); closeSidebarMenu()"><Trash2 :size="13" /><span>删除请求</span></button>
                    </div>
                  </div>
                  </RequestHistoryRow>
                  <div v-if="group.requestsLoaded && !activeRequests(group).length" class="empty-group">暂无活跃请求</div>
                  <div v-if="archivedRequests(group).length" class="archive-section" :class="{ active: archivedRequests(group).some((request) => request.id === workspace.selectedRequestId) }">
                    <button class="archive-heading" @click="toggleArchive(group)">
                      <ChevronDown v-if="group.archiveExpanded || searchText.trim()" :size="13" /><ChevronRight v-else :size="13" />
                      <Archive :size="13" /><span>归档</span><span class="archive-count">{{ archivedRequests(group).length }}</span>
                    </button>
                    <div v-if="group.archiveExpanded || searchText.trim()" class="archive-list">
                      <RequestHistoryRow
                        v-for="request in archivedRequests(group)"
                        :key="request.id"
                        :expanded="expandedHistory.has(request.id)"
                        :entries="historyByRequest.get(request.id)"
                        :selected-id="selectedHistory?.id"
                        @toggle="toggleRequestHistory(request.id)"
                        @select="showRequestHistory"
                        :deleting-ids="deletingHistoryIds"
                        @delete="deleteHistoryEntry"
                      >
                      <div :title="request.name" class="request-item archived" :class="{ active: !selectedHistory && request.id === workspace.selectedRequestId }" role="button" tabindex="0" @click="selectRequest(request)" @keydown.enter.prevent="selectRequest(request)">
                        <span class="method-label" :class="methodClass(request.method)">{{ request.method }}</span>
                        <span class="request-item-name"><span><span v-for="(part, index) in sidebarNameParts(request.name)" :key="index" :class="{ 'sidebar-caps': isSidebarCapsPart(part) }">{{ part }}</span></span></span>
                        <div v-if="!sidebarCompact" class="request-direct-actions" @click.stop @keydown.enter.stop>
                          <button type="button" class="request-action" title="恢复请求" @click="restoreRequest(group, request)"><ArchiveRestore :size="13" /></button>
                          <button type="button" class="request-action danger" title="清空历史" :disabled="historyClears.has(request.id)" @click="clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /></button>
                          <button type="button" class="request-action danger" title="删除请求" @click="removeRequest(group, request)"><Trash2 :size="13" /></button>
                        </div>
                        <button v-else class="request-action request-overflow" title="更多操作" :aria-expanded="sidebarMenuOpen('request', request.id)" @click="toggleSidebarMenu($event, 'request', request.id)" @keydown.enter.stop><Ellipsis :size="15" /></button>
                        <div v-if="sidebarCompact && sidebarMenuOpen('request', request.id)" class="sidebar-action-menu request-action-menu" @click.stop @keydown.enter.stop>
                          <button @click="restoreRequest(group, request); closeSidebarMenu()"><ArchiveRestore :size="13" /><span>恢复请求</span></button>
                          <button class="danger request-clear-history" :disabled="historyClears.has(request.id)" @click="closeSidebarMenu(); clearInterfaceHistory(request.id, request.name)"><ListX :size="13" /><span>清空历史</span></button>
                          <button class="danger" @click="removeRequest(group, request); closeSidebarMenu()"><Trash2 :size="13" /><span>删除请求</span></button>
                        </div>
                      </div>
                      </RequestHistoryRow>
                    </div>
                  </div>
                </div>
              </section>
            </div>
          </section>
        </div>
      </aside>

      <div class="sidebar-resizer" title="拖动调整集合栏宽度，双击恢复" @pointerdown="startSidebarResize" @dblclick="workspace.appearance.sidebarWidth = 252"></div>

      <main v-if="scriptTemplateManagerOpen" class="collection-script-workbench">
        <header class="collection-script-header">
          <div><span class="eyebrow">PRE-REQUEST TEMPLATES</span><h2>Pre Script 模板</h2></div>
          <div class="collection-script-header-actions">
            <button class="dialog-button profile-create-button" @click="createPreScriptProfile"><Plus :size="14" />新建模板</button>
            <button type="button" class="dialog-button profile-create-button script-close-button" title="关闭脚本设置" @click="scriptTemplateManagerOpen = false"><X :size="14" />关闭</button>
          </div>
        </header>
        <div ref="templateManagerRef" class="template-manager-layout" :style="{ '--template-list-width': `${workspace.appearance.templateListWidth || 220}px` }">
          <aside class="template-list-pane">
            <button
              v-for="profile in workspace.preScriptProfiles"
              :key="profile.id"
              :class="{ active: selectedPreScriptProfileId === profile.id }"
              @click="selectedPreScriptProfileId = profile.id"
            >
              <Code2 :size="14" /><span>{{ profile.name }}</span>
            </button>
            <div v-if="!workspace.preScriptProfiles.length" class="profile-variable-empty">暂无模板</div>
          </aside>
          <div class="template-list-resizer" title="拖动调整模板列表宽度，双击恢复" @pointerdown="startTemplateListResize" @dblclick="workspace.appearance.templateListWidth = 220"></div>
          <section v-if="selectedPreScriptProfile" class="template-editor-pane">
            <div class="profile-meta-bar">
              <label><span>模板名称</span><input v-model="selectedPreScriptProfile.name" class="profile-name-input" /></label>
              <span class="profile-usage" :title="selectedPreScriptProfileGroups.join('\n')">{{ selectedPreScriptProfileGroups.length }} 个分组正在引用</span>
              <button class="icon-button danger" title="删除模板" @click="removePreScriptProfile(selectedPreScriptProfile)"><Trash2 :size="15" /></button>
            </div>
            <div class="editor-caption"><Code2 :size="15" /><span>Pre-request JavaScript</span><span class="hint">模板修改会同步到所有引用分组</span></div>
            <ScriptEditor
              :key="`template-${selectedPreScriptProfile.id}-${workspace.appearance.mode}`"
              v-model="selectedPreScriptProfile.script"
              :theme="workspace.appearance.mode"
              :variables="activeEnvironmentVariables"
            />
          </section>
          <div v-else class="profile-empty"><Code2 :size="22" /><strong>还没有 Pre Script 模板</strong><span>新建模板后可由不同分组引用</span></div>
        </div>
      </main>

      <main v-else-if="scriptCollection" class="collection-script-workbench">
        <header class="collection-script-header">
          <div><span class="eyebrow">PRE-REQUEST BINDING</span><h2>{{ scriptCollection.name }}</h2></div>
          <div class="collection-script-header-actions">
            <span>一级分组</span>
            <button type="button" class="dialog-button profile-create-button script-close-button" title="关闭脚本设置" @click="scriptCollectionId = ''"><X :size="14" />关闭</button>
          </div>
        </header>
        <div class="collection-script-content">
          <div class="profile-binding-bar">
            <label>
              <span>引用模板</span>
              <select v-model="scriptCollection.preScriptProfileId">
                <option value="">不使用 Pre Script</option>
                <option v-for="profile in workspace.preScriptProfiles" :key="profile.id" :value="profile.id">{{ profile.name }}</option>
              </select>
            </label>
            <label class="cookie-policy-field">
              <span>Cookie 范围</span>
              <select v-model="scriptCollection.cookiePolicy">
                <option value="environment">继承当前环境</option>
                <option value="isolated">分组独立</option>
                <option value="disabled">禁用 Cookie</option>
              </select>
            </label>
            <button class="dialog-button" :disabled="scriptCollection.cookiePolicy === 'disabled'" @click="clearCollectionCookies(scriptCollection)">清空当前 Cookie</button>
            <button class="dialog-button profile-create-button" @click="openPreScriptTemplateManager"><Code2 :size="14" />管理模板</button>
          </div>
          <div class="replacement-heading">
            <div><strong>占位符值</strong><span>模板中直接使用 <code v-text="'{{name}}'"></code>（不要加引号），分组可为其指定环境变量或固定值</span></div>
          </div>
          <div class="replacement-list">
            <div class="replacement-list-head placeholder-list-head"><span>模板占位符</span><span>值来源</span><span>环境变量或固定值</span></div>
            <div v-for="name in activePreScriptPlaceholders" :key="name" class="replacement-row placeholder-row">
              <code v-text="`{{${name}}}`"></code>
              <select v-model="ensurePreScriptPlaceholder(scriptCollection, name).sourceType"><option value="variable">环境变量</option><option value="literal">固定值</option></select>
              <div v-if="ensurePreScriptPlaceholder(scriptCollection, name).sourceType === 'variable'" class="placeholder-variable-combobox">
                <input
                  :value="placeholderVariableSearch[placeholderSearchKey(scriptCollection, name)] ?? ensurePreScriptPlaceholder(scriptCollection, name).source"
                  placeholder="搜索环境变量"
                  @focus="openPlaceholderVariableMenu(scriptCollection, name, $event)"
                  @input="placeholderVariableSearch[placeholderSearchKey(scriptCollection, name)] = $event.currentTarget.value; activePlaceholderVariableMenu = placeholderSearchKey(scriptCollection, name)"
                  @blur="closePlaceholderVariableMenu(placeholderSearchKey(scriptCollection, name))"
                  @keydown.enter.prevent="selectFirstPlaceholderVariable(scriptCollection, name)"
                  @keydown.esc="activePlaceholderVariableMenu = ''"
                />
                <Teleport to="body">
                  <div
                    v-if="activePlaceholderVariableMenu === placeholderSearchKey(scriptCollection, name)"
                    class="placeholder-variable-options"
                    :class="`theme-${workspace.appearance.mode}`"
                    :style="{ top: `${placeholderVariableMenuPosition.top}px`, left: `${placeholderVariableMenuPosition.left}px`, width: `${placeholderVariableMenuPosition.width}px` }"
                  >
                    <button v-for="variable in placeholderVariableOptions(scriptCollection, name)" :key="variable" @mousedown.prevent="selectPlaceholderVariable(scriptCollection, name, variable)">{{ variable }}</button>
                    <span v-if="!placeholderVariableOptions(scriptCollection, name).length">没有匹配的环境变量</span>
                  </div>
                </Teleport>
              </div>
              <input v-else v-model="ensurePreScriptPlaceholder(scriptCollection, name).source" placeholder="输入固定值" />
            </div>
            <div v-if="!activePreScriptProfile" class="replacement-empty">当前分组未引用模板。</div>
            <div v-else-if="!activePreScriptPlaceholders.length" class="replacement-empty">当前模板没有占位符。</div>
          </div>
        </div>
      </main>

      <main v-else-if="editorRequest" class="request-workbench" :style="{ '--request-editor-height': `${workspace.appearance.requestEditorHeight || 430}px` }">
        <section class="request-editor">
          <div class="request-document-tabbar">
            <nav ref="requestTabsElement" class="request-document-tabs" role="tablist" aria-label="当前显示的接口">
              <div
                v-for="tab in visibleRequestTabs"
                :key="tab.id"
                :data-request-tab="tab.id"
                class="request-document-tab"
                :class="{ active: tab.id === displayedRequestId, archived: tab.archived }"
                :style="{ width: `${tab.width}px` }"
                role="tab"
                :aria-selected="tab.id === displayedRequestId"
                :tabindex="tab.id === workspace.selectedRequestId ? 0 : -1"
                @click="changeSelectedRequest(tab.id)"
                @keydown.enter.prevent="changeSelectedRequest(tab.id)"
                @keydown.space.prevent="changeSelectedRequest(tab.id)"
                @auxclick.middle.prevent="closeRequestTab(tab.id)"
              >
                <span class="request-document-method" :class="methodClass(tab.method)">{{ tab.method }}</span>
                <span class="request-document-name" :title="tab.name">{{ tab.name }}</span>
                <button class="request-document-close" :title="`关闭 ${tab.name}`" :aria-label="`关闭 ${tab.name}`" @click.stop="closeRequestTab(tab.id)"><X :size="13" /></button>
              </div>
            </nav>
            <button v-if="requestTabMenuOpen" class="request-tab-menu-backdrop" aria-label="关闭 Tab 管理" @click="requestTabMenuOpen = false"></button>
            <div class="request-tab-manager">
              <button class="request-tab-manager-trigger" title="管理已打开接口" :aria-label="`管理已打开接口，共 ${openRequestTabs.length} 个`" :aria-expanded="requestTabMenuOpen" @click="toggleRequestTabMenu">
                <List :size="15" />
                <span>{{ openRequestTabs.length }}</span>
                <ChevronDown :size="13" />
              </button>
              <div v-if="requestTabMenuOpen" class="request-tab-menu" role="menu">
                <header><strong>已打开接口</strong><span>{{ openRequestTabs.length }}</span></header>
                <label class="request-tab-search"><Search :size="14" /><input v-model="requestTabSearch" placeholder="搜索接口" /></label>
                <div class="request-tab-menu-list">
                  <div v-for="tab in filteredOpenRequestTabs" :key="tab.id" class="request-tab-menu-row" :class="{ active: tab.id === workspace.selectedRequestId }">
                    <button class="request-tab-menu-select" role="menuitem" @click="selectManagedRequestTab(tab.id)">
                      <span class="request-document-method" :class="methodClass(tab.method)">{{ tab.method }}</span>
                      <span :title="tab.name">{{ tab.name }}</span>
                      <Check v-if="tab.id === workspace.selectedRequestId" :size="14" />
                    </button>
                    <button class="request-tab-menu-close" :title="`关闭 ${tab.name}`" :aria-label="`关闭 ${tab.name}`" @click="closeRequestTab(tab.id)"><X :size="13" /></button>
                  </div>
                  <div v-if="!filteredOpenRequestTabs.length" class="request-tab-menu-empty">没有匹配的接口</div>
                </div>
                <footer>
                  <button :disabled="openRequestTabs.length < 2" @click="closeOtherRequestTabs()">关闭其他</button>
                  <button class="danger" @click="closeAllRequestTabs">关闭全部</button>
                </footer>
              </div>
            </div>
          </div>
          <div class="request-title-row">
            <label class="editable-title request-title-edit" title="点击修改接口名称">
              <Pencil :size="13" class="edit-indicator" />
              <input v-model="editorRequest.name" class="request-name" aria-label="接口名称" placeholder="接口名称" @focus="$event.currentTarget.select()" />
            </label>
            <span class="title-divider"></span>
            <label v-if="editorRequestGroup" class="editable-title collection-title-edit" :title="selectedHistory ? undefined : '点击修改分组名称'">
              <Pencil :size="13" class="edit-indicator" />
              <span v-if="editorRequestGroup.id !== editorCollection.id" class="group-parent-path">{{ editorCollection.name }} /</span>
              <input v-model="editorRequestGroup.name" :readonly="!!selectedHistory" class="collection-path" aria-label="分组名称" placeholder="分组名称" @focus="$event.currentTarget.select()" />
            </label>
            <span v-if="editorRequest.archived" class="archived-badge"><Archive :size="13" />已归档</span>
          </div>

          <div class="url-bar">
            <select v-model="editorRequest.method" class="method-select" :class="methodClass(editorRequest.method)">
              <option v-for="method in ['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS']" :key="method" :class="methodClass(method)">{{ method }}</option>
            </select>
            <input v-model="editorRequest.url" class="url-input" placeholder="https://api.example.com/users" @input="syncParamsFromUrl(editorRequest)" @keydown.enter="sendRequest" />
            <button class="send-button" :disabled="sending" @click="sendRequest">
              <span v-if="sending" class="spinner"></span><Send v-else :size="17" />{{ sending ? "发送中" : "发送" }}
            </button>
            <button class="batch-button" :disabled="sending" title="使用数据列表批量运行" @click="openBatchRunner"><span class="batch-flight-icon"><Send :size="14" /><Send :size="14" /></span></button>
          </div>

          <nav class="tabs" aria-label="请求配置">
            <button v-for="tab in requestConfigTabs" :key="tab.id" :class="{ active: displayedRequestTab === tab.id }" @click="selectRequestTab(tab.id)">
              {{ tab.label }}
              <span v-if="tab.id === 'params'" class="tab-count">{{ editorRequest.params.filter((item) => item.enabled && item.key).length }}</span>
              <span v-if="tab.id === 'headers'" class="tab-count">{{ editorRequest.headers.filter((item) => item.enabled && item.key).length }}</span>
            </button>
          </nav>

          <div class="request-panel">
            <div v-if="displayedRequestTab === 'headers'" class="request-cookie-policy">
              <label>
                <span>Cookie</span>
                <select v-model="editorRequest.cookieMode">
                  <option value="inherit">继承分组策略</option>
                  <option value="disabled">当前请求禁用</option>
                  <option value="manual">仅使用手动 Cookie</option>
                </select>
              </label>
              <span>{{ cookieModeDescription(editorRequest, editorRequestGroup) }}</span>
            </div>
            <div v-if="displayedRequestTab === 'params' || displayedRequestTab === 'headers'" class="kv-editor">
              <div class="kv-head"><span></span><span>KEY</span><span>VALUE</span><span></span></div>
              <div v-for="(item, index) in displayedRequestTab === 'params' ? editorRequest.params : editorRequest.headers" :key="item.id" class="kv-row">
                <input v-model="item.enabled" type="checkbox" aria-label="启用" @change="displayedRequestTab === 'params' && syncUrlFromParams(editorRequest)" />
                <input
                  v-model="item.key"
                  :data-row-key="item.id"
                  autocomplete="off"
                  placeholder="键"
                  @click="displayedRequestTab === 'headers' && openHeaderSuggestions(item, $event)"
                  @input="displayedRequestTab === 'params' ? syncUrlFromParams(editorRequest) : openHeaderSuggestions(item, $event)"
                  @blur="displayedRequestTab === 'headers' && closeHeaderSuggestions(item)"
                  @keydown.enter="handleHeaderSuggestionEnter(item, $event)"
                  @keydown.esc="activeHeaderSuggestionRow = ''"
                />
                <Teleport to="body">
                  <div
                    v-if="displayedRequestTab === 'headers' && activeHeaderSuggestionRow === item.id"
                    class="placeholder-variable-options"
                    :class="`theme-${workspace.appearance.mode}`"
                    :style="{ top: `${headerSuggestionMenuPosition.top}px`, left: `${headerSuggestionMenuPosition.left}px`, width: `${headerSuggestionMenuPosition.width}px` }"
                  >
                    <button v-for="header in headerSuggestions(item.key)" :key="header" @mousedown.prevent="selectHeaderSuggestion(item, header)">{{ header }}</button>
                    <span v-if="!headerSuggestions(item.key).length">没有匹配的请求头</span>
                  </div>
                </Teleport>
                <div v-if="displayedRequestTab === 'params'" class="kv-value-editor" :class="{ json: usesJsonEditor(item), 'environment-overridden': hasEnvironmentValue(item), 'environment-inherited': !selectedHistory && !activeEnvironmentIsDefault && !hasEnvironmentValue(item) }">
                  <div v-if="usesJsonEditor(item)" class="kv-json-editor">
                    <ScriptEditor
                      :key="`param-json-${item.id}-${workspace.activeEnvironmentId}-${workspace.appearance.mode}`"
                      :model-value="requestValue(item)"
                      language="json"
                      :theme="workspace.appearance.mode"
                      @update:model-value="updateJsonValue(item, $event, editorRequest)"
                    />
                  </div>
                  <textarea v-else :value="requestValue(item)" rows="1" placeholder="值" @input="setRequestValue(item, $event.currentTarget.value); syncUrlFromParams(editorRequest)"></textarea>
                </div>
                <div v-else class="kv-value-editor simple" :class="{ 'environment-overridden': hasEnvironmentValue(item), 'environment-inherited': !selectedHistory && !activeEnvironmentIsDefault && !hasEnvironmentValue(item) }">
                  <textarea
                    :value="requestValue(item)"
                    rows="1"
                    placeholder="值"
                    @click="openHeaderValueSuggestions(item, $event)"
                    @input="setRequestValue(item, $event.currentTarget.value); openHeaderValueSuggestions(item, $event)"
                    @blur="closeHeaderValueSuggestions(item)"
                    @keydown.enter="handleHeaderValueSuggestionEnter(item, $event)"
                    @keydown.esc="activeHeaderValueSuggestionRow = ''"
                  ></textarea>
                  <Teleport to="body">
                    <div
                      v-if="activeHeaderValueSuggestionRow === item.id"
                      class="placeholder-variable-options"
                      :class="`theme-${workspace.appearance.mode}`"
                      :style="{ top: `${headerValueSuggestionMenuPosition.top}px`, left: `${headerValueSuggestionMenuPosition.left}px`, width: `${headerValueSuggestionMenuPosition.width}px` }"
                    >
                      <button v-for="value in headerValueSuggestions(item)" :key="value" @mousedown.prevent="selectHeaderValueSuggestion(item, value)">{{ value }}</button>
                      <span v-if="!headerValueSuggestions(item).length">没有匹配的请求头值</span>
                    </div>
                  </Teleport>
                </div>
                <button class="row-action" title="删除" @click="removeRow(displayedRequestTab === 'params' ? editorRequest.params : editorRequest.headers, index); displayedRequestTab === 'params' && syncUrlFromParams(editorRequest)"><X :size="14" /></button>
              </div>
              <button class="add-row" @click="addRow(displayedRequestTab === 'params' ? editorRequest.params : editorRequest.headers)"><Plus :size="14" />添加一行</button>
            </div>

            <div v-else-if="displayedRequestTab === 'body'" class="body-editor">
              <div class="body-toolbar">
                <div class="segmented body-type-segmented">
                  <button v-for="type in [{id:'none',label:'None',title:'No Body'}, {id:'json',label:'JSON',title:'application/json'}, {id:'form',label:'URL Encoded',title:'application/x-www-form-urlencoded'}, {id:'formdata',label:'Form Data',title:'multipart/form-data'}, {id:'text',label:'Text',title:'text/plain'}, {id:'binary',label:'Binary',title:'Binary file'}]" :key="type.id" :class="{ active: editorRequest.bodyType === type.id }" :title="type.title" @click="selectBodyType(editorRequest, type.id)">{{ type.label }}</button>
                </div>
                <div v-if="!selectedHistory && !activeEnvironmentIsDefault && !['none', 'form', 'formdata'].includes(editorRequest.bodyType)" class="body-environment-state" :class="{ overridden: hasBodyEnvironmentValue(editorRequest) }">
                  <span>{{ hasBodyEnvironmentValue(editorRequest) ? `${activeEnvironment.name} 覆盖` : `继承 Default` }}</span>
                </div>
                <div v-if="editorRequest.bodyType === 'form' || editorRequest.bodyType === 'formdata'" class="form-toolbar-actions">
                  <button class="format-button" title="导入表单数据" @click="formImportOpen = !formImportOpen; formImportError = ''"><ClipboardPaste :size="14" />导入</button>
                  <button class="format-button danger-button" title="清空全部表单参数" @click="clearFormData"><Trash2 :size="14" />清空参数</button>
                </div>
              </div>
              <div v-if="formImportOpen && (editorRequest.bodyType === 'form' || editorRequest.bodyType === 'formdata')" class="form-importer">
                <div class="form-import-heading"><span>批量导入参数</span><button class="icon-button small" title="关闭导入框" @click="formImportOpen = false; formImportError = ''"><X :size="15" /></button></div>
                <textarea v-model="formImportText" spellcheck="false" placeholder="粘贴 a=1&b=2、逐行 key=value，或 JSON 对象"></textarea>
                <div class="form-import-options">
                  <div class="segmented compact-segmented">
                    <button v-for="option in [{id:'auto',label:'自动识别'}, {id:'encoded',label:'URL 解码'}, {id:'raw',label:'保留原文'}]" :key="option.id" :class="{ active: formImportMode === option.id }" @click="formImportMode = option.id">{{ option.label }}</button>
                  </div>
                  <div class="segmented compact-segmented">
                    <button :class="{ active: formImportStrategy === 'replace' }" @click="formImportStrategy = 'replace'">替换</button>
                    <button :class="{ active: formImportStrategy === 'append' }" @click="formImportStrategy = 'append'">追加</button>
                  </div>
                  <button class="primary-button import-confirm" :disabled="!formImportText.trim()" @click="importFormData">生成表格</button>
                </div>
                <div v-if="formImportError" class="body-format-error">导入失败：{{ formImportError }}</div>
              </div>
              <div v-if="editorRequest.bodyType === 'form' || editorRequest.bodyType === 'formdata'" class="kv-editor form-editor">
                <div class="kv-head" :class="{ 'formdata-layout': editorRequest.bodyType === 'formdata' }"><span></span><span v-if="editorRequest.bodyType === 'formdata'">TYPE</span><span>KEY</span><span>VALUE</span><span></span></div>
                <div v-for="(item, index) in editorRequest.bodyType === 'form' ? editorRequest.formBody : editorRequest.formData" :key="item.id" class="kv-row" :class="{ 'formdata-layout': editorRequest.bodyType === 'formdata' }">
                  <input v-model="item.enabled" type="checkbox" aria-label="启用" />
                  <select v-if="editorRequest.bodyType === 'formdata'" :value="item.type || 'text'" class="formdata-type" aria-label="字段类型" @change="item.type = $event.currentTarget.value"><option value="text">Text</option><option value="file">File</option></select>
                  <input v-model="item.key" :data-row-key="item.id" placeholder="字段名" />
                  <div class="kv-value-editor" :class="{ json: usesJsonEditor(item), 'environment-overridden': hasEnvironmentValue(item), 'environment-inherited': !selectedHistory && !activeEnvironmentIsDefault && !hasEnvironmentValue(item) }">
                    <div v-if="editorRequest.bodyType === 'formdata' && item.type === 'file'" class="file-value-editor">
                      <button class="file-select-action" title="选择文件" @click="selectFormDataFile(item)"><FileUp :size="14" /><span>选择文件</span></button><span class="file-selected-name" :title="requestValue(item)">{{ selectedFileName(requestValue(item)) }}</span>
                    </div>
                    <div v-else-if="usesJsonEditor(item)" class="kv-json-editor">
                      <ScriptEditor
                        :key="`form-json-${item.id}-${workspace.activeEnvironmentId}-${workspace.appearance.mode}`"
                        :model-value="requestValue(item)"
                        language="json"
                        :theme="workspace.appearance.mode"
                        @update:model-value="updateJsonValue(item, $event)"
                      />
                    </div>
                    <textarea v-else :value="requestValue(item)" rows="1" placeholder="字段值" @input="setRequestValue(item, $event.currentTarget.value)"></textarea>
                  </div>
                  <button class="row-action" title="删除" @click="removeRow(editorRequest.bodyType === 'form' ? editorRequest.formBody : editorRequest.formData, index)"><X :size="14" /></button>
                </div>
                <button class="add-row" @click="editorRequest.bodyType === 'form' ? addRow(editorRequest.formBody) : addFormDataRow(editorRequest)"><Plus :size="14" />添加字段</button>
              </div>
              <div v-else-if="editorRequest.bodyType === 'binary'" class="binary-file-editor">
                <button class="binary-file-icon" title="选择文件" @click="selectBinaryFile(editorRequest)"><FileUp :size="28" /></button>
                <div><strong>{{ selectedFileName(activeRequestBody) }}</strong><span :title="activeRequestBody">{{ activeRequestBody || '选择一个本地文件作为请求体' }}</span></div>
                <button class="format-button" title="选择文件" @click="selectBinaryFile(editorRequest)"><FileUp :size="14" />选择文件</button>
              </div>
              <ScriptEditor
                v-else-if="editorRequest.bodyType === 'json'"
                :key="`body-json-${editorRequest.id}-${workspace.activeEnvironmentId}-${workspace.appearance.mode}`"
                v-model="activeRequestBody"
                language="json"
                :theme="workspace.appearance.mode"
              />
              <textarea v-else-if="editorRequest.bodyType !== 'none'" v-model="activeRequestBody" spellcheck="false" placeholder="请求体" @input="bodyFormatError = ''"></textarea>
              <div v-else class="empty-editor"><FileJson :size="26" /><span>此请求不发送 Body</span></div>
              <div v-if="bodyFormatError" class="body-format-error">JSON 格式错误：{{ bodyFormatError }}</div>
            </div>

            <div v-else-if="displayedRequestTab === 'post'" class="request-script-editor">
              <div class="editor-caption"><Code2 :size="15" /><span>Post-response JavaScript</span><span class="hint">收到当前请求响应后运行</span></div>
              <ScriptEditor
                :key="`request-post-${editorRequest.id}-${workspace.appearance.mode}`"
                v-model="editorRequest.postScript"
                :theme="workspace.appearance.mode"
                :variables="activeEnvironmentVariables"
              />
            </div>
          </div>
        </section>

        <div class="request-resizer" title="拖动调整请求与响应区域高度" @pointerdown="startRequestResize" @dblclick="workspace.appearance.requestEditorHeight = 430"></div>

        <ResponseViewer v-model:tab="editorResponseTab" v-model:fullscreen="responseFullscreen" :response="editorResponse" :error-message="selectedHistory ? historyError : errorMessage" :public-ip="publicIpState" :theme="workspace.appearance.mode" @load-public-ip="loadPublicIp" @create-request-from-url="createTemporaryRequestFromUrl" @open-url="openResponseUrl" />
      </main>

      <main v-else class="no-selection">
        <div class="empty-logo">R</div>
        <strong>{{ hasWorkspaceRequests ? "未打开接口" : "还没有请求" }}</strong>
        <span>{{ hasWorkspaceRequests ? "从左侧选择接口打开" : "从左侧分组创建请求" }}</span>
      </main>
    </div>

    <div v-if="requestTabSwitcher" class="request-switcher-backdrop" @click.self="cancelRequestTabSwitcher">
      <section class="request-tab-menu request-switcher">
        <header><strong>最近使用的接口</strong></header>
        <div ref="requestTabSwitcherList" class="request-tab-menu-list" role="listbox" aria-label="最近使用的接口">
          <div
            v-for="(tab, index) in requestTabSwitcherTabs"
            :key="tab.id"
            class="request-tab-menu-row"
            :class="{ active: index === requestTabSwitcher.index }"
            role="option"
            :aria-selected="index === requestTabSwitcher.index"
          >
            <div class="request-tab-menu-select">
              <span class="request-document-method" :class="methodClass(tab.method)">{{ tab.method }}</span>
              <span :title="tab.name">{{ tab.name }}</span>
              <Check v-if="index === requestTabSwitcher.index" :size="14" />
            </div>
          </div>
        </div>
      </section>
    </div>

    <div v-if="curlImportOpen" class="curl-import-backdrop" @click.self="closeCurlImport">
      <form class="curl-import-dialog" @submit.prevent="importCurlCommand">
        <header>
          <div><span class="curl-import-icon"><ClipboardPaste :size="17" /></span><h2>导入 cURL</h2></div>
          <button type="button" class="icon-button small" title="关闭" :disabled="curlImporting" @click="closeCurlImport"><X :size="17" /></button>
        </header>
        <div class="curl-import-body">
          <span class="curl-import-field-label">目标分组</span>
          <div class="curl-import-target-combobox" @focusout="closeCurlImportTargetMenu">
            <button type="button" class="curl-import-target-trigger" :disabled="curlImporting" :aria-expanded="curlImportTargetMenuOpen" @click="toggleCurlImportTargetMenu">
              <Folder :size="14" />
              <span :title="curlImportTargetName">{{ curlImportTargetName }}</span>
              <ChevronDown :size="14" />
            </button>
            <div v-if="curlImportTargetMenuOpen" class="curl-import-target-menu">
              <label class="curl-import-target-search">
                <Search :size="14" />
                <input
                  v-model="curlImportTargetSearch"
                  placeholder="搜索分组"
                  @keydown.enter.prevent="selectFirstCurlImportTarget"
                  @keydown.esc.stop="curlImportTargetMenuOpen = false"
                />
              </label>
              <div class="curl-import-target-options">
                <button
                  v-for="target in filteredCurlImportTargets"
                  :key="target.id"
                  type="button"
                  :class="{ active: target.id === curlImportTargetId }"
                  @mousedown.prevent="selectCurlImportTarget(target.id)"
                >
                  <Folder :size="14" />
                  <span><strong :title="target.label">{{ target.label }}</strong><small>{{ target.kind }}</small></span>
                  <Check v-if="target.id === curlImportTargetId" :size="14" />
                </button>
                <div v-if="!filteredCurlImportTargets.length" class="curl-import-target-empty">没有匹配的分组</div>
              </div>
            </div>
          </div>
          <label for="curl-import-command">cURL 命令</label>
          <textarea
            id="curl-import-command"
            v-model="curlImportText"
            class="curl-import-text"
            spellcheck="false"
            placeholder="curl 'https://api.example.com/users' -H 'Accept: application/json'"
            @input="curlImportError = ''"
          ></textarea>
          <div v-if="curlImportError" class="curl-import-error">{{ curlImportError }}</div>
        </div>
        <footer>
          <span class="curl-import-target">导入到 <strong>{{ curlImportTargetName }}</strong></span>
          <button type="button" class="dialog-button" :disabled="curlImporting" @click="closeCurlImport">取消</button>
          <button type="submit" class="primary-button" :disabled="curlImporting || !curlImportText.trim()">
            <span v-if="curlImporting" class="spinner"></span>
            <ClipboardPaste v-else :size="14" />
            {{ curlImporting ? '解析中' : '导入请求' }}
          </button>
        </footer>
      </form>
    </div>

    <div v-if="batchOpen" class="batch-backdrop">
      <button v-if="batchEnvironmentMenuOpen" class="environment-menu-backdrop" aria-label="关闭环境菜单" @click="batchEnvironmentMenuOpen = false"></button>
      <section class="batch-runner" :style="{ width: `${batchDialogSize.width}px`, height: `${batchDialogSize.height}px` }" role="dialog" aria-modal="true" aria-label="批量运行">
        <header>
          <div><span class="eyebrow">DATA RUNNER</span><h2>批量运行</h2></div>
          <div class="batch-header-actions">
            <div class="environment-switcher batch-environment-switcher" :style="{ '--environment-color': activeEnvironment?.color, '--environment-text': environmentTextColor(activeEnvironment?.color) }">
              <button class="environment-trigger" type="button" :disabled="batchRunning" :aria-expanded="batchEnvironmentMenuOpen" title="切换当前环境" @click="batchEnvironmentMenuOpen = !batchEnvironmentMenuOpen">
                <Server class="environment-server-icon" :size="14" />
                <span class="environment-current">{{ activeEnvironment?.name }}</span>
                <ChevronDown :size="14" />
              </button>
              <div v-if="batchEnvironmentMenuOpen" class="environment-menu" role="menu">
                <div class="environment-menu-label">当前环境</div>
                <button
                  v-for="environment in workspace.environments"
                  :key="environment.id"
                  type="button"
                  role="menuitemradio"
                  :aria-checked="environment.id === workspace.activeEnvironmentId"
                  :class="{ active: environment.id === workspace.activeEnvironmentId }"
                  :style="{ '--environment-color': environment.color, '--environment-text': environmentTextColor(environment.color) }"
                  @click="workspace.activeEnvironmentId = environment.id; batchEnvironmentMenuOpen = false"
                >
                  <Server class="environment-server-icon" :size="14" />
                  <span class="environment-option-name">{{ environment.name }}</span>
                  <Check v-if="environment.id === workspace.activeEnvironmentId" :size="14" />
                </button>
              </div>
            </div>
            <button class="icon-button" title="关闭" :disabled="batchRunning" @click="batchEnvironmentMenuOpen = false; batchOpen = false"><X :size="19" /></button>
          </div>
        </header>
        <div class="batch-content">
          <section class="batch-input-section">
            <div class="batch-section-heading">
              <div>
                <strong>迭代数据</strong>
                <span v-if="batchPlaceholders.length === 1">请求模板使用 <code v-pre>{{参数名}}</code><br />单参数可直接输入值数组，如 <code>[1, 2]</code></span>
                <span v-else>请求模板使用 <code v-pre>{{参数名}}</code><br />多参数请输入包含全部参数的对象数组</span>
              </div>
              <div class="batch-heading-actions">
                <span v-if="batchRunning" class="batch-progress">{{ batchProgress.current }} / {{ batchProgress.total }}</span>
              </div>
            </div>
            <div class="batch-placeholder-list">
              <div class="batch-placeholder-label"><strong>替换参数</strong><span>{{ batchPlaceholders.length }}</span></div>
              <div class="batch-placeholder-tags"><code v-for="name in batchPlaceholders" :key="name">{{ name }}</code></div>
            </div>
            <div class="batch-editor">
              <ScriptEditor
                :key="`batch-${editorRequest.id}-${workspace.appearance.mode}`"
                v-model="editorRequest.batchData"
                language="json"
                :theme="workspace.appearance.mode"
              />
            </div>
            <div v-if="batchError" class="body-format-error">数据格式错误：{{ batchError }}</div>
          </section>

          <section class="batch-results-section">
            <div class="batch-section-heading">
              <div><strong>执行结果</strong><span v-if="batchResults.length">{{ batchResults.filter((item) => item.status === 'completed').length }} 完成，{{ batchResults.filter((item) => item.status === 'failed').length }} 失败</span></div>
            </div>
            <div v-if="batchResults.length" class="batch-results">
              <div class="batch-result-head"><span>#</span><span>迭代数据</span><span>状态</span><span>耗时</span></div>
              <div v-for="item in batchResults" :key="item.id" class="batch-result-row" :class="{ selected: item.id === selectedBatchResultId }" @click="showBatchResponse(item)">
                <span>{{ item.index + 1 }}</span>
                <code :title="stringifyObject(item.data)">{{ stringifyObject(item.data) }}</code>
                <span v-if="item.status === 'running'" class="batch-status running"><span class="spinner"></span>执行中</span>
                <span v-else-if="item.status === 'failed'" class="batch-status failed" :title="item.error">失败</span>
                <span v-else class="batch-status" :class="item.response.status < 400 ? 'success' : 'failed'">HTTP {{ item.response.status }}</span>
                <span>{{ item.response ? `${item.response.durationMs} ms` : '—' }}</span>
              </div>
            </div>
            <div v-else class="batch-results-empty"><Send :size="26" /><span>运行后将在这里汇总每次请求</span></div>
            <ResponseViewer
              v-if="selectedBatchResult"
              v-model:tab="batchResponseTab"
              v-model:fullscreen="batchResponseFullscreen"
              class="batch-response-viewer"
              :response="selectedBatchResult.response"
              :error-message="selectedBatchResult.error"
              :public-ip="publicIpState"
              :theme="workspace.appearance.mode"
              hide-status-and-duration
              empty-text="当前批次请求执行完成后，结果会显示在这里"
              @load-public-ip="loadPublicIp"
              @create-request-from-url="createTemporaryRequestFromUrl"
              @open-url="openResponseUrl"
            />
          </section>
        </div>
        <footer>
          <span v-if="batchStopping" class="batch-stop-hint">当前请求完成后停止</span>
          <button v-if="batchRunning" class="dialog-button danger-confirm" :disabled="batchStopping" @click="stopBatchRun">{{ batchStopping ? '正在停止' : '停止' }}</button>
          <button class="primary-button" :disabled="batchRunning || !editorRequest.batchData.trim()" @click="runBatch"><Send :size="16" />{{ batchResults.length ? '重新运行' : '开始运行' }}</button>
        </footer>
      </section>
    </div>

    <div v-if="settingsOpen" class="modal-backdrop" @click="closeSettingsFromBackdrop">
      <div class="settings-resizer" title="拖动调整设置面板宽度" @pointerdown="startSettingsResize"></div>
      <section class="settings-panel" :style="{ width: `${workspace.appearance.settingsWidth || 520}px` }">
        <header><div><span class="eyebrow">WORKSPACE</span><h2>设置</h2></div><button class="icon-button" title="关闭" :disabled="backupBusy" @click="settingsOpen = false"><X :size="19" /></button></header>
        <div class="settings-content">
          <div class="setting-section" :inert="backupBusy" :class="{ collapsed: collapsedSettings.theme }">
            <div class="setting-title"><button class="setting-title-toggle" @click="collapsedSettings.theme = !collapsedSettings.theme"><ChevronRight v-if="collapsedSettings.theme" :size="16" /><ChevronDown v-else :size="16" /><div><h3>主题模式</h3><p>默认使用柔和浅色主题</p></div></button></div>
            <div v-if="!collapsedSettings.theme" class="theme-mode-control">
              <button :class="{ active: workspace.appearance.mode === 'light' }" @click="workspace.appearance.mode = 'light'"><Sun :size="16" />浅色</button>
              <button :class="{ active: workspace.appearance.mode === 'dark' }" @click="workspace.appearance.mode = 'dark'"><Moon :size="16" />深色</button>
            </div>
          </div>
          <div class="setting-section" :inert="backupBusy" :class="{ collapsed: collapsedSettings.accent }">
            <div class="setting-title"><button class="setting-title-toggle" @click="collapsedSettings.accent = !collapsedSettings.accent"><ChevronRight v-if="collapsedSettings.accent" :size="16" /><ChevronDown v-else :size="16" /><div><h3>主题色</h3><p>不会改变请求方法的语义颜色</p></div></button></div>
            <div v-if="!collapsedSettings.accent" class="color-picker-row">
              <button
                v-for="color in themeColors"
                :key="color"
                class="color-swatch"
                :class="{ active: workspace.appearance.accent === color }"
                :style="{ backgroundColor: color }"
                :title="color"
                @click="workspace.appearance.accent = color"
              ><Check v-if="workspace.appearance.accent === color" :size="14" /></button>
              <label class="custom-color" title="自定义主题色">
                <input v-model="workspace.appearance.accent" type="color" />
                <span>自定义</span>
              </label>
            </div>
          </div>
          <div class="setting-section" :inert="backupBusy" :class="{ collapsed: collapsedSettings.mcp }">
            <div class="setting-title">
              <button class="setting-title-toggle" @click="collapsedSettings.mcp = !collapsedSettings.mcp"><ChevronRight v-if="collapsedSettings.mcp" :size="16" /><ChevronDown v-else :size="16" /><div><h3>MCP 服务</h3><p>允许本机 AI 客户端管理分组、创建并调用接口</p></div></button>
              <label class="switch" @click.stop><input v-model="workspace.mcp.enabled" type="checkbox" :disabled="mcpRuntime.applying" @change="applyMcpConfig" /><span></span></label>
            </div>
            <template v-if="!collapsedSettings.mcp">
            <label class="field mcp-port-field"><span>监听端口</span><input v-model.number="workspace.mcp.port" type="number" min="1024" max="65535" step="1" :disabled="mcpRuntime.applying" @change="workspace.mcp.enabled && applyMcpConfig()" /></label>
            <div class="setting-status-row" :class="{ running: mcpRuntime.running, error: mcpRuntime.error }">
              <span class="setting-status-dot"></span>
              <strong>{{ mcpRuntime.applying ? '正在应用' : mcpRuntime.running ? '运行中' : '已关闭' }}</strong>
              <code>http://0.0.0.0:{{ workspace.mcp.port }}/mcp</code>
              <button class="setting-row-action" :disabled="!workspace.mcp.enabled" :title="mcpAddressesOpen ? '收起地址' : '查看所有地址'" @click="toggleMcpAddresses"><Network :size="14" /><span>{{ mcpAddressesOpen ? '收起' : '地址' }}</span></button>
            </div>
            <div v-if="mcpAddressesOpen" class="mcp-address-list">
              <div v-for="address in mcpAddresses" :key="address" class="mcp-address-row">
                <code>{{ address }}</code>
                <button :title="copiedMcpAddress === address ? '已复制' : '复制地址'" @click="copyMcpAddress(address)"><Check v-if="copiedMcpAddress === address" :size="14" /><Copy v-else :size="14" /></button>
              </div>
            </div>
            <div class="mcp-tools">
              <div class="mcp-tools-heading"><strong>支持的方法</strong><span>{{ mcpTools.length }}</span></div>
              <div class="mcp-tool-list">
                <div v-for="tool in mcpTools" :key="tool.name" class="mcp-tool-row"><code>{{ tool.name }}</code><span>{{ tool.description }}</span></div>
              </div>
            </div>
            <div v-if="mcpRuntime.error" class="mcp-setting-error">{{ mcpRuntime.error }}</div>
            </template>
          </div>
          <div class="setting-section" :inert="backupBusy" :class="{ collapsed: collapsedSettings.proxy }">
            <div class="setting-title"><button class="setting-title-toggle" @click="collapsedSettings.proxy = !collapsedSettings.proxy"><ChevronRight v-if="collapsedSettings.proxy" :size="16" /><ChevronDown v-else :size="16" /><div><h3>网络代理</h3><p>HTTP 与 HTTPS 请求均通过此代理发送</p></div></button><label class="switch" @click.stop><input v-model="workspace.proxy.enabled" type="checkbox" /><span></span></label></div>
            <template v-if="!collapsedSettings.proxy">
            <label class="field"><span>代理地址</span><input v-model="workspace.proxy.url" :disabled="!workspace.proxy.enabled" placeholder="http://127.0.0.1:7890" /></label>
            <div class="field-grid">
              <label class="field"><span>用户名</span><input v-model="workspace.proxy.username" :disabled="!workspace.proxy.enabled" autocomplete="off" /></label>
              <label class="field"><span>密码</span><input v-model="workspace.proxy.password" :disabled="!workspace.proxy.enabled" type="password" autocomplete="new-password" /></label>
            </div>
            </template>
          </div>
          <div class="setting-section variables-section" :inert="backupBusy" :class="{ collapsed: collapsedSettings.variables }">
            <div class="setting-title"><button class="setting-title-toggle" @click="collapsedSettings.variables = !collapsedSettings.variables"><ChevronRight v-if="collapsedSettings.variables" :size="16" /><ChevronDown v-else :size="16" /><div><h3>环境变量</h3><p>公开变量可由 MCP 读取，隐私变量仅在 Reqly 内使用</p></div></button></div>
            <div v-if="!collapsedSettings.variables" class="variable-tree">
              <div class="environment-manager">
                <select v-model="settingsEnvironmentId" title="查看环境变量">
                  <option v-for="environment in workspace.environments" :key="environment.id" :value="environment.id">{{ environment.name }}</option>
                </select>
                <input v-if="settingsEnvironment" v-model="settingsEnvironment.name" aria-label="环境名称" :disabled="settingsEnvironment.isDefault" />
                <label v-if="settingsEnvironment" class="environment-color-picker" :class="{ disabled: settingsEnvironment.isDefault }" :title="settingsEnvironment.isDefault ? 'Default 背景固定为白色' : '下拉菜单背景颜色'">
                  <input v-model="settingsEnvironment.color" type="color" aria-label="下拉菜单背景颜色" :disabled="settingsEnvironment.isDefault" />
                </label>
                <input v-model="environmentDraftName" placeholder="新环境名称" @keydown.enter="addEnvironment" />
                <button title="添加环境" :disabled="!environmentDraftName.trim()" @click="addEnvironment"><Plus :size="14" /></button>
                <button title="删除当前环境" :disabled="workspace.environments.length <= 1 || settingsEnvironment?.isDefault" @click="removeEnvironment"><Trash2 :size="14" /></button>
              </div>
              <div class="environment-create">
                <div class="environment-create-fields direct-variable-fields">
                  <input v-model="variableDraftKey" :class="{ invalid: variableDraftKey.trim() && !validVariableKey(variableDraftKey.trim()) }" placeholder="变量名" @keydown.enter="addDirectVariable" />
                  <input v-model="variableDraftValue" :type="variableDraftIsPrivate ? 'password' : 'text'" placeholder="值" autocomplete="off" @keydown.enter="addDirectVariable" />
                  <button type="button" class="draft-privacy" :class="{ private: variableDraftIsPrivate }" :title="variableDraftIsPrivate ? '隐私变量不会通过 MCP 返回' : '公开变量可通过 MCP 读取'" @click="variableDraftIsPrivate = !variableDraftIsPrivate"><Lock v-if="variableDraftIsPrivate" :size="13" /><Unlock v-else :size="13" />{{ variableDraftIsPrivate ? '隐私' : '公开' }}</button>
                  <button :disabled="!variableDraftKey.trim() || !validVariableKey(variableDraftKey.trim())" @click="addDirectVariable"><Plus :size="14" />添加变量</button>
                </div>
              </div>
              <div class="namespace-row root"><span>{{ settingsEnvironment?.name }}</span></div>
              <div v-for="item in variableHierarchy.roots" :key="item.id" class="kv-row variable-row level-0">
                <input v-model="item.enabled" type="checkbox" aria-label="启用" />
                <input :value="item.key" :class="{ invalid: !validVariableKey(item.key) }" placeholder="变量名" @change="renameVariableKey(item, $event.target.value)" />
                <input v-model="item.value" :type="item.isPrivate ? 'password' : 'text'" placeholder="值" autocomplete="off" @change="syncInitialVariableValue(item)" />
                <button class="row-action variable-privacy" :class="{ private: item.isPrivate }" :title="item.isPrivate ? '隐私变量：MCP 无法读取，点击设为公开' : '公开变量：MCP 可读取，点击设为隐私'" @click="item.isPrivate = !item.isPrivate"><Lock v-if="item.isPrivate" :size="13" /><Unlock v-else :size="13" /></button>
                <button class="row-action" title="删除" @click="removeVariable(item)"><X :size="14" /></button>
              </div>

              <section v-for="group in variableHierarchy.groups" :key="group.path" class="namespace-group">
                <div class="namespace-row" @click="toggleNamespace(group.path)">
                  <ChevronRight v-if="collapsedNamespaces[group.path]" :size="14" /><ChevronDown v-else :size="14" />
                  <Folder :size="15" /><strong>{{ group.name }}</strong>
                  <button class="row-action" title="添加子分组" @click.stop="beginAddSubNamespace(group.path)"><FolderPlus :size="14" /></button>
                  <button class="row-action" title="在此命名空间添加变量" @click.stop="addVariableAt(group.path)"><Plus :size="14" /></button>
                </div>
                <template v-if="!collapsedNamespaces[group.path]">
                  <div v-if="subNamespaceParent === group.path" class="namespace-create-row">
                    <FolderPlus :size="14" />
                    <input v-model="subNamespaceDraft" :data-sub-namespace="group.path" placeholder="子分组名称" @keydown.enter.prevent="addSubNamespace" @keydown.esc="cancelAddSubNamespace" />
                    <button title="确认" :disabled="!subNamespaceDraft.trim() || subNamespaceDraft.includes('.')" @click="addSubNamespace"><Check :size="14" /></button>
                    <button title="取消" @click="cancelAddSubNamespace"><X :size="14" /></button>
                  </div>
                  <div v-for="item in group.variables" :key="item.id" class="kv-row variable-row level-1">
                    <input v-model="item.enabled" type="checkbox" aria-label="启用" />
                    <input :value="variableLeafName(item)" placeholder="变量名" @change="renameVariableLeaf(item, group.path, $event.target.value)" />
                    <input v-model="item.value" :type="item.isPrivate ? 'password' : 'text'" placeholder="值" autocomplete="off" @change="syncInitialVariableValue(item)" />
                    <button class="row-action variable-privacy" :class="{ private: item.isPrivate }" :title="item.isPrivate ? '隐私变量：MCP 无法读取，点击设为公开' : '公开变量：MCP 可读取，点击设为隐私'" @click="item.isPrivate = !item.isPrivate"><Lock v-if="item.isPrivate" :size="13" /><Unlock v-else :size="13" /></button>
                    <button class="row-action" title="删除" @click="removeVariable(item)"><X :size="14" /></button>
                  </div>
                  <section v-for="subgroup in group.groups" :key="subgroup.path" class="namespace-group nested">
                    <div class="namespace-row level-1" @click="toggleNamespace(subgroup.path)">
                      <ChevronRight v-if="collapsedNamespaces[subgroup.path]" :size="14" /><ChevronDown v-else :size="14" />
                      <Folder :size="14" /><strong>{{ subgroup.name }}</strong>
                      <button class="row-action" title="在此命名空间添加变量" @click.stop="addVariableAt(subgroup.path)"><Plus :size="14" /></button>
                    </div>
                    <div v-if="!collapsedNamespaces[subgroup.path]">
                      <div v-for="item in subgroup.variables" :key="item.id" class="kv-row variable-row level-2">
                        <input v-model="item.enabled" type="checkbox" aria-label="启用" />
                        <input :value="variableLeafName(item)" placeholder="变量名" @change="renameVariableLeaf(item, subgroup.path, $event.target.value)" />
                        <input v-model="item.value" :type="item.isPrivate ? 'password' : 'text'" placeholder="值" autocomplete="off" @change="syncInitialVariableValue(item)" />
                        <button class="row-action variable-privacy" :class="{ private: item.isPrivate }" :title="item.isPrivate ? '隐私变量：MCP 无法读取，点击设为公开' : '公开变量：MCP 可读取，点击设为隐私'" @click="item.isPrivate = !item.isPrivate"><Lock v-if="item.isPrivate" :size="13" /><Unlock v-else :size="13" /></button>
                        <button class="row-action" title="删除" @click="removeVariable(item)"><X :size="14" /></button>
                      </div>
                    </div>
                  </section>
                </template>
              </section>

            </div>
          </div>
          <div class="setting-section" :class="{ collapsed: collapsedSettings.backups }">
            <div class="setting-title"><button class="setting-title-toggle" :disabled="backupBusy" @click="collapsedSettings.backups = !collapsedSettings.backups"><ChevronRight v-if="collapsedSettings.backups" :size="16" /><ChevronDown v-else :size="16" /><div><h3>数据与备份</h3><p>创建工作区快照或迁移全部数据</p></div></button></div>
            <WorkspaceBackups v-if="!collapsedSettings.backups" v-model:busy="backupBusy" :desktop="isTauri()" :prepare="prepareWorkspaceBackup" />
          </div>
          <div class="setting-section" :inert="backupBusy" :class="{ collapsed: collapsedSettings.about }">
            <div class="setting-title"><button class="setting-title-toggle" @click="collapsedSettings.about = !collapsedSettings.about"><ChevronRight v-if="collapsedSettings.about" :size="16" /><ChevronDown v-else :size="16" /><div><h3>关于与更新</h3><p>检查并安装最新版本</p></div></button></div>
            <template v-if="!collapsedSettings.about">
              <div class="about-section">
                <div class="setting-status-row" :class="{ running: updaterState.checked && !updaterState.available && !updaterState.error, available: updaterState.available, error: updaterState.error }">
                  <span class="setting-status-dot"></span>
                  <strong>Reqly {{ appVersion ? `v${appVersion}` : "开发模式" }}</strong>
                  <span class="setting-status-text">{{ updaterStatusText }}</span>
                  <button
                    v-if="updaterSupported"
                    class="setting-row-action"
                    :disabled="updaterState.checking || updaterState.downloading"
                    title="检查更新"
                    @click="checkForUpdates(false)"
                  >
                    <RefreshCw :size="14" :class="{ spinning: updaterState.checking }" />
                    <span>检查</span>
                  </button>
                </div>
                <div v-if="updaterState.available" class="about-update-details">
                  <p v-if="updaterState.notes" class="about-update-notes">{{ updaterState.notes }}</p>
                  <div v-if="updaterState.downloading" class="about-progress">
                    <div class="about-progress-track"><div class="about-progress-bar" :style="{ width: `${updaterState.progress}%` }"></div></div>
                    <span>{{ updaterState.progress }}%</span>
                  </div>
                  <button
                    v-if="!updaterState.downloaded"
                    class="primary-button about-update-btn"
                    :disabled="updaterState.checking || updaterState.downloading"
                    @click="downloadAndInstallUpdate"
                  >
                    <Download :size="15" />
                    {{ updaterState.downloading ? `下载中 ${updaterState.progress}%` : "下载并安装" }}
                  </button>
                  <div v-else class="about-update-done">下载完成，正在重启…</div>
                </div>
                <div v-if="updaterState.error" class="mcp-setting-error">{{ updaterState.error }}</div>
              </div>
            </template>
          </div>
        </div>
      </section>
    </div>

    <div v-if="confirmDialog.open" class="confirm-backdrop" @click.self="resolveConfirm(false)">
      <form class="confirm-dialog" @submit.prevent="resolveConfirm(true)">
        <div class="confirm-icon"><AlertTriangle :size="20" /></div>
        <div class="confirm-copy"><h3>{{ confirmDialog.title }}</h3><p>{{ confirmDialog.message }}</p></div>
        <div class="confirm-actions">
          <button type="button" class="dialog-button" @click="resolveConfirm(false)">{{ confirmDialog.cancelLabel }}</button>
          <button type="submit" class="dialog-button danger-confirm">{{ confirmDialog.confirmLabel }}</button>
        </div>
      </form>
    </div>

    <section v-if="consoleOpen" class="global-console" :inert="backupBusy" :style="{ height: `${workspace.appearance.consoleHeight || 300}px` }">
      <div class="console-resizer" title="拖动调整 Console 高度" @pointerdown="startConsoleResize" @dblclick="workspace.appearance.consoleHeight = 300"></div>
      <header>
        <div><Terminal :size="16" /><strong>Console</strong><span>{{ scriptLogs.length }} 条</span></div>
        <div>
          <button class="console-command" :disabled="!scriptLogs.length" @click="scriptLogs = []"><Trash2 :size="14" />清空</button>
          <button class="icon-button small" title="关闭 Console" @click="consoleOpen = false"><X :size="16" /></button>
        </div>
      </header>
      <div v-if="scriptLogs.length" class="global-console-logs">
        <div v-for="entry in scriptLogs" :key="entry.id" class="global-console-line" :class="entry.level">
          <time>{{ entry.time }}</time>
          <span class="console-source">{{ entry.requestName }}</span>
          <span class="console-phase">{{ entry.phase }} · {{ entry.level }}</span>
          <code>{{ entry.args.map(formatLogArg).join(' ') }}</code>
        </div>
      </div>
      <div v-else class="global-console-empty">暂无日志</div>
    </section>
  </div>
</template>

<style src="./styles.css"></style>
