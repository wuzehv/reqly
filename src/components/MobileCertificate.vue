<script setup>
import { computed, ref, watch } from "vue";
import { RefreshCw, Smartphone, TabletSmartphone } from "@lucide/vue";
import { QrcodeSvg } from "qrcode.vue";
import ListenerAddressList from "./ListenerAddressList.vue";

const props = defineProps({
  certificate: { type: Object, required: true },
  busy: Boolean,
});
defineEmits(["error", "upgrade"]);
const address = ref(props.certificate.addresses[0]);
watch(() => props.certificate.addresses, (addresses) => {
  if (!addresses.includes(address.value)) address.value = addresses[0];
});
const apple = ref(true);
const downloadUrl = computed(() => {
  const path = apple.value ? props.certificate.applePath : props.certificate.path;
  return `${address.value}${path}?ca=${props.certificate.fingerprint.slice(0, 16)}`;
});
</script>

<template>
  <div v-if="address" class="mobile-certificate">
    <nav class="tabs" aria-label="证书安装平台">
      <button type="button" :class="{ active: apple }" :aria-pressed="apple" @click="apple = true">
        <TabletSmartphone :size="14" aria-hidden="true" />iOS / iPadOS
      </button>
      <button type="button" :class="{ active: !apple }" :aria-pressed="!apple" @click="apple = false">
        <Smartphone :size="14" aria-hidden="true" />Android
      </button>
    </nav>
    <div v-if="certificate.legacy" class="legacy-certificate">
      <p>旧根证书缺少组织名称，手机可能显示「由 null 提供」。重启不会更新证书。</p>
      <button type="button" class="dialog-button" :disabled="busy" @click="$emit('upgrade')">
        <span v-if="busy" class="spinner" aria-hidden="true"></span>
        <RefreshCw v-else :size="14" aria-hidden="true" />{{ busy ? "更新中…" : "更新根证书" }}
      </button>
    </div>
    <p>手机和电脑连接同一局域网后，扫码下载{{ apple ? "描述文件" : "根证书" }}</p>
    <QrcodeSvg class="certificate-qr" :value="downloadUrl" :size="205" :margin="4" level="M"
          role="img" aria-label="Reqly 根证书下载二维码" />
    <label v-if="certificate.addresses.length > 1" class="certificate-address">
      电脑地址
      <select v-model="address">
        <option v-for="item in certificate.addresses" :key="item" :value="item">{{ item }}</option>
      </select>
    </label>
    <ListenerAddressList :addresses="[downloadUrl]" @error="$emit('error', $event)" />
    <div class="certificate-instructions">
      <p v-if="apple">用 Safari 打开，前往「设置 → 已下载描述文件」安装，再到「通用 → 关于本机 → 证书信任设置」启用对 Reqly 根证书的完全信任。</p>
      <p v-else>下载后在系统设置中搜索「安装证书」，选择「CA 证书」，打开下载的 reqly-ca.crt 文件。</p>
    </div>
    <details>
      <summary>核对证书指纹（SHA-256）</summary>
      <p>{{ certificate.fingerprint.match(/.{2}/g).join(":") }}</p>
    </details>
  </div>
  <p v-else class="debug-muted">未检测到局域网地址，请将电脑接入与手机相同的局域网后重新打开</p>
</template>

<style scoped>
.mobile-certificate { display: grid; grid-template-columns: minmax(0, 1fr); gap: 12px; padding-top: 12px; line-height: 1.6; }
.mobile-certificate p, .mobile-certificate :deep(.mcp-address-list) { margin: 0; }
.mobile-certificate .tabs { justify-content: center; }
.mobile-certificate > p { text-align: center; }
.certificate-qr { justify-self: center; max-width: 100%; height: auto; border-radius: 6px; background: white; }
.certificate-address { display: flex; align-items: center; gap: 10px; }
.certificate-address select { flex: 1; min-width: 0; padding: 5px 8px; border: 1px solid var(--line); border-radius: 4px; background: var(--panel); color: var(--text); }
.certificate-instructions { display: grid; gap: 8px; border-top: 1px solid var(--line-soft); padding-top: 12px; }
.legacy-certificate { display: flex; align-items: center; gap: 10px; padding: 9px 10px; border: 1px solid var(--line); border-radius: 5px; background: var(--panel-soft); }
.legacy-certificate .dialog-button { flex-shrink: 0; }
.mobile-certificate summary { cursor: pointer; color: var(--muted); }
.mobile-certificate details p { padding-top: 6px; overflow-wrap: anywhere; user-select: text; }
</style>
