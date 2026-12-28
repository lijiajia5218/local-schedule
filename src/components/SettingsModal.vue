<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import {
  ArrowUpCircle,
  Bell,
  Check,
  Cloud,
  CloudOff,
  Copy,
  Database,
  FolderOpen,
  HardDrive,
  LogIn,
  LogOut,
  Monitor,
  Moon,
  RefreshCw,
  ShieldCheck,
  Sun,
  Terminal,
  X,
} from 'lucide-vue-next';
import {
  checkNotificationPermission,
  sendTestDesktopNotification,
  type NotificationPermissionStatus,
} from '@/services/notificationHelper';
import { isTauriRuntime, scheduleApi } from '@/services/scheduleApi';
import { useScheduleStore } from '@/stores/scheduleStore';
import { useSyncStore } from '@/stores/syncStore';
import { useThemeStore, type ThemePreference } from '@/stores/themeStore';
import { useUpdaterStore } from '@/stores/updaterStore';
import type { McpConfigInfo } from '@/types/schedule';

const emit = defineEmits<{
  close: [];
  openExport: [];
}>();

const store = useScheduleStore();
const sync = useSyncStore();
const themeStore = useThemeStore();
const updater = useUpdaterStore();

const themeOptions: Array<{ value: ThemePreference; label: string }> = [
  { value: 'light', label: '浅色纸面' },
  { value: 'dark', label: '深色墨炭' },
  { value: 'system', label: '跟随系统' },
];
const dirInput = ref(store.settings.dataDir);
const leadMinutesInput = ref(store.settings.reminderLeadMinutes);
const closeToTrayInput = ref(store.settings.closeToTray);
const autoSyncInput = ref(sync.status.autoSyncEnabled);
const syncIntervalInput = ref(sync.status.syncIntervalSecs);
const confirmLogout = ref(false);
const avatarFailed = ref(false);
const notifPerm = ref<NotificationPermissionStatus>('unsupported');
const deliveryError = ref<string | null>(null);
const mcpInfo = ref<McpConfigInfo | null>(null);
const mcpError = ref('');
const mcpCopied = ref(false);

const saving = ref(false);
const savingReminderCfg = ref(false);
const errorMsg = ref('');
const reminderErrMsg = ref('');

const isDesktop = computed(() => isTauriRuntime());
const runtimeMode = computed(() => {
  if (!isDesktop.value) {
    return '浏览器预览模式（LocalStorage 持久化，登录同步仅桌面端可用）';
  }
  return sync.isSignedIn ? '桌面本地 SQLite + Google 云盘同步' : '桌面本地 SQLite 模式';
});

const syncIntervalPresets = [
  { label: '1 分钟', secs: 60 },
  { label: '5 分钟', secs: 300 },
  { label: '15 分钟', secs: 900 },
];

const syncLastAtLabel = computed(() => {
  const raw = sync.status.lastSyncAt;
  if (!raw) return '尚未同步';
  const ts = Date.parse(raw);
  if (Number.isNaN(ts)) return raw;
  return new Date(ts).toLocaleString('zh-CN');
});

const syncRemoteStatusLabel = computed(() => {
  if (!sync.isSignedIn) return '未连接';
  if (sync.isAuthExpired) return '授权已过期，需重新登录';
  if (sync.isOffline) return '离线（待网络恢复后自动同步）';
  if (sync.isSyncing) return '同步中…';
  return sync.status.hasRemoteFile ? '云端快照已就绪 (appDataFolder)' : '云端尚未初始化快照';
});

watch(
  () => [sync.status.autoSyncEnabled, sync.status.syncIntervalSecs],
  ([enabled, secs]) => {
    autoSyncInput.value = Boolean(enabled);
    syncIntervalInput.value = Number(secs);
  }
);

watch(
  () => sync.status.account?.avatarUrl,
  () => {
    avatarFailed.value = false;
  }
);

async function applySyncSettings(): Promise<void> {
  await sync.updateSyncSettings(autoSyncInput.value, syncIntervalInput.value);
}

async function setSyncInterval(secs: number): Promise<void> {
  syncIntervalInput.value = secs;
  await applySyncSettings();
}

async function handleLogoutConfirm(): Promise<void> {
  confirmLogout.value = false;
  await sync.logout();
}

const leadPresets = [
  { label: '准点', minutes: 0 },
  { label: '5 分钟', minutes: 5 },
  { label: '10 分钟', minutes: 10 },
  { label: '15 分钟', minutes: 15 },
  { label: '30 分钟', minutes: 30 },
];

const notifPermLabel = computed(() => {
  switch (notifPerm.value) {
    case 'desktop-managed':
      return '由系统通知中心托管';
    default:
      return '仅桌面端可用';
  }
});

watch(
  () => [store.settings.reminderLeadMinutes, store.settings.closeToTray],
  ([lead, tray]) => {
    leadMinutesInput.value = Number(lead);
    closeToTrayInput.value = Boolean(tray);
  }
);

async function loadMcpInfo(): Promise<void> {
  mcpError.value = '';
  try {
    mcpInfo.value = await scheduleApi.getMcpConfigInfo();
  } catch (err) {
    mcpError.value = err instanceof Error ? err.message : '获取本地 MCP 配置失败';
  }
}

onMounted(async () => {
  notifPerm.value = await checkNotificationPermission();
  deliveryError.value = await scheduleApi.getNotificationDeliveryError();
  await loadMcpInfo();
});

async function copyMcpConfig(): Promise<void> {
  if (!mcpInfo.value?.configSnippet) return;
  try {
    await navigator.clipboard.writeText(mcpInfo.value.configSnippet);
    mcpCopied.value = true;
    store.pushToast('已复制 MCP 配置 JSON，可直接粘贴到 Claude Desktop / Cursor / Codex', 'success');
    window.setTimeout(() => {
      mcpCopied.value = false;
    }, 1800);
  } catch {
    store.pushToast('复制失败，请手动选中下方 JSON 文本复制', 'error');
  }
}

async function handleSendTestNotification(): Promise<void> {
  try {
    await sendTestDesktopNotification();
    deliveryError.value = await scheduleApi.getNotificationDeliveryError();
    store.pushToast('已发送测试通知，请查看屏幕角落系统横幅（若未弹出请检查系统通知设置）', 'info');
  } catch (err) {
    const msg = err instanceof Error ? err.message : '发送测试通知失败';
    deliveryError.value = msg;
    store.pushToast(msg, 'error');
  }
}

async function applyLeadPreset(minutes: number): Promise<void> {
  leadMinutesInput.value = minutes;
  await saveReminderAndTraySettings();
}

async function saveReminderAndTraySettings(): Promise<void> {
  const parsed = Number(leadMinutesInput.value);
  if (!Number.isInteger(parsed) || parsed < 0 || parsed > 1440) {
    reminderErrMsg.value = '提前提醒分钟数需为 0 至 1440 的整数';
    return;
  }
  savingReminderCfg.value = true;
  reminderErrMsg.value = '';
  try {
    await store.updateAppSettings(parsed, closeToTrayInput.value);
  } catch (err) {
    reminderErrMsg.value = err instanceof Error ? err.message : '保存设置失败';
  } finally {
    savingReminderCfg.value = false;
  }
}

async function saveDataDir(): Promise<void> {
  const next = dirInput.value.trim();
  if (!next) {
    errorMsg.value = '数据目录路径不能为空';
    return;
  }
  saving.value = true;
  errorMsg.value = '';
  try {
    await store.updateDataDir(next);
    await loadMcpInfo();
  } catch (err) {
    errorMsg.value = err instanceof Error ? err.message : typeof err === 'string' ? err : '更新目录失败';
  } finally {
    saving.value = false;
  }
}

function jumpToExport(): void {
  emit('close');
  emit('openExport');
}
</script>

<template>
  <div class="modal-backdrop" @click.self="emit('close')">
    <div class="modal-card" role="dialog" aria-modal="true" aria-label="设置">
      <header class="modal-header">
        <div>
          <h2 class="modal-title">设置</h2>
          <p class="modal-subtitle">本地优先 · 可选 Google 云盘同步</p>
        </div>
        <button type="button" class="icon-btn" title="关闭" @click="emit('close')">
          <X :size="16" />
        </button>
      </header>

      <div class="modal-body">
        <div class="runtime-banner">
          <ShieldCheck :size="15" />
          <span>{{ runtimeMode }}</span>
        </div>

        <div class="sync-card">
          <div class="sync-head">
            <div class="setting-label">
              <Cloud v-if="sync.isSupported" :size="14" />
              <CloudOff v-else :size="14" />
              <span>账号与 Google 云盘同步</span>
            </div>
            <template v-if="sync.isSupported">
              <button
                v-if="sync.isAuthenticating"
                type="button"
                class="btn"
                @click="sync.cancelLogin()"
              >
                取消登录
              </button>
              <button
                v-else-if="!sync.isSignedIn || sync.isAuthExpired"
                type="button"
                class="btn btn-primary"
                :disabled="sync.busy"
                @click="sync.startLogin()"
              >
                <LogIn :size="13" />
                <span>{{ sync.isAuthExpired ? '重新登录 Google' : '使用 Google 账号登录' }}</span>
              </button>
              <template v-else>
                <button
                  v-if="!confirmLogout"
                  type="button"
                  class="btn"
                  :disabled="sync.busy"
                  @click="confirmLogout = true"
                >
                  <LogOut :size="13" />
                  <span>退出登录</span>
                </button>
                <button
                  v-else
                  type="button"
                  class="btn btn-danger"
                  :disabled="sync.busy"
                  @click="handleLogoutConfirm()"
                >
                  确认退出
                </button>
              </template>
            </template>
          </div>

          <p v-if="!sync.isSupported" class="sub-desc">
            Google 账号登录与云盘自动同步仅桌面客户端可用；当前浏览器预览模式继续通过 LocalStorage 保存本地数据。
          </p>

          <p v-else-if="!sync.isSignedIn" class="sub-desc">
            登录后通过您的个人 Google Drive 应用专属空间（<code>appDataFolder</code>）在 macOS 与 Windows 间自动同步日程，不读取任何其他网盘文件。
          </p>

          <template v-else>
            <div class="sync-account-bar">
              <img
                v-if="sync.status.account?.avatarUrl && !avatarFailed"
                :src="sync.status.account.avatarUrl"
                alt="Google 头像"
                class="sync-avatar-img"
                @error="avatarFailed = true"
              />
              <span v-else class="sync-avatar-char">
                {{ (sync.status.account?.name || sync.status.account?.email || 'G').charAt(0).toUpperCase() }}
              </span>
              <div class="sync-account-info">
                <span class="sub-label">{{ sync.status.account?.name }}</span>
                <span class="sub-desc">{{ sync.status.account?.email }}</span>
              </div>
            </div>

            <label class="tray-toggle-row sync-toggle-row">
              <div class="reminder-info">
                <span class="sub-label">开启自动同步</span>
                <span class="sub-desc">启动 3 秒、编辑停顿 4 秒防抖、窗口聚焦及后台定时自动对账</span>
              </div>
              <input
                v-model="autoSyncInput"
                type="checkbox"
                class="tray-checkbox"
                @change="applySyncSettings()"
              />
            </label>

            <div class="reminder-row">
              <div class="reminder-info">
                <span class="sub-label">后台定时轮询间隔</span>
              </div>
              <div class="preset-row">
                <button
                  v-for="item in syncIntervalPresets"
                  :key="item.secs"
                  type="button"
                  class="preset-chip"
                  :class="{ active: syncIntervalInput === item.secs }"
                  :disabled="!autoSyncInput"
                  @click="setSyncInterval(item.secs)"
                >
                  {{ item.label }}
                </button>
              </div>
            </div>

            <div class="sync-detail-list">
              <div class="info-row">
                <span class="info-key">云端文件状态</span>
                <span class="info-val">{{ syncRemoteStatusLabel }}</span>
              </div>
              <div class="info-row">
                <span class="info-key">上次同步时间</span>
                <span class="info-val tabular-nums">{{ syncLastAtLabel }}</span>
              </div>
              <div class="info-row">
                <span class="info-key">本地待同步变更</span>
                <span class="info-val tabular-nums">{{ sync.status.pendingChanges }} 项</span>
              </div>
            </div>

            <p v-if="sync.status.lastError" class="err-msg">{{ sync.status.lastError }}</p>

            <div class="sync-action-row">
              <button
                type="button"
                class="btn btn-primary"
                :disabled="sync.isSyncing || sync.busy || sync.isAuthExpired"
                @click="sync.triggerSyncNow()"
              >
                <RefreshCw :size="13" :class="{ spinning: sync.isSyncing }" />
                <span>{{ sync.isSyncing ? '同步中…' : '立即同步' }}</span>
              </button>
              <button type="button" class="btn" @click="sync.openBackupsDir()">
                <FolderOpen :size="13" />
                <span>查看本地同步前备份目录</span>
              </button>
            </div>
          </template>
        </div>

        <div class="theme-card">
          <div class="setting-label">
            <Sun v-if="!themeStore.isDark" :size="14" />
            <Moon v-else :size="14" />
            <span>外观主题</span>
          </div>
          <div class="theme-options" role="radiogroup" aria-label="外观主题">
            <button
              v-for="opt in themeOptions"
              :key="opt.value"
              type="button"
              role="radio"
              :aria-checked="themeStore.preference === opt.value"
              class="theme-opt-btn"
              :class="{ active: themeStore.preference === opt.value }"
              @click="themeStore.setTheme(opt.value)"
            >
              <Sun v-if="opt.value === 'light'" :size="13" />
              <Moon v-else-if="opt.value === 'dark'" :size="13" />
              <Monitor v-else :size="13" />
              <span>{{ opt.label }}</span>
            </button>
          </div>
        </div>

        <div class="reminder-card">
          <div class="setting-label">
            <Bell :size="14" />
            <span>备忘提醒与窗口行为</span>
          </div>

          <div class="reminder-row">
            <div class="reminder-info">
              <span class="sub-label">备忘提前提醒时间</span>
              <span class="sub-desc">备忘含 <code>@9:00</code> 时将在到点前按设定分钟触发通知</span>
            </div>
            <div class="lead-input-wrap">
              <input
                v-model.number="leadMinutesInput"
                type="number"
                min="0"
                max="1440"
                step="1"
                class="field-input lead-input tabular-nums"
                @change="saveReminderAndTraySettings()"
              />
              <span class="unit-label">分钟</span>
            </div>
          </div>

          <div class="preset-row">
            <button
              v-for="p in leadPresets"
              :key="p.minutes"
              type="button"
              class="preset-chip"
              :class="{ active: leadMinutesInput === p.minutes }"
              :disabled="savingReminderCfg"
              @click="applyLeadPreset(p.minutes)"
            >
              {{ p.label }}
            </button>
          </div>
          <p v-if="reminderErrMsg" class="err-msg">{{ reminderErrMsg }}</p>

          <div class="perm-row">
            <div class="perm-meta">
              <span class="sub-label">系统通知状态</span>
              <span class="perm-badge" :class="`perm-${notifPerm}`">{{ notifPermLabel }}</span>
            </div>
            <button
              v-if="isDesktop"
              type="button"
              class="btn"
              @click="handleSendTestNotification()"
            >
              发送测试通知
            </button>
          </div>
          <p v-if="isDesktop" class="perm-hint">
            桌面端无法直接读取系统通知开关。请确保系统设置中已允许「本地日程」发送通知（macOS：系统设置 → 通知 → 本地日程；Windows：设置 → 系统 → 通知），窗口打开时仍会显示应用内提醒。
          </p>
          <p v-if="deliveryError" class="err-msg">{{ deliveryError }}</p>

          <label class="tray-toggle-row">
            <div class="reminder-info">
              <span class="sub-label">关闭窗口时最小化到系统托盘</span>
              <span class="sub-desc">常驻后台以按时提醒备忘；macOS 下同步隐藏程序坞图标仅留顶部状态栏</span>
            </div>
            <input
              v-model="closeToTrayInput"
              type="checkbox"
              class="tray-checkbox"
              :disabled="savingReminderCfg"
              @change="saveReminderAndTraySettings()"
            />
          </label>
        </div>

        <div class="setting-group">
          <label class="setting-label" for="data-dir-input">
            <FolderOpen :size="14" />
            <span>本地数据目录</span>
          </label>
          <p class="setting-desc">
            请选择空目录的绝对路径。验证通过后将切换到新目录，原数据库、导出文件和备份会保留在原目录。
          </p>
          <div class="dir-row">
            <input
              id="data-dir-input"
              v-model="dirInput"
              type="text"
              class="field-input mono"
              placeholder="~/Documents/本地日程"
              @keydown.enter.prevent="saveDataDir()"
            />
            <button
              type="button"
              class="btn btn-primary"
              :disabled="saving"
              @click="saveDataDir()"
            >
              {{ saving ? '搬迁中…' : '保存目录' }}
            </button>
          </div>
          <p v-if="errorMsg" class="err-msg">{{ errorMsg }}</p>
        </div>

        <div class="info-card">
          <div class="info-row">
            <span class="info-key">
              <Database :size="13" />
              数据库文件
            </span>
            <span class="info-val mono">{{ store.settings.dbPath }}</span>
          </div>
          <div class="info-row">
            <span class="info-key">
              <HardDrive :size="13" />
              导出文件夹
            </span>
            <span class="info-val mono">{{ store.settings.exportsDir }}</span>
          </div>
          <div class="info-row">
            <span class="info-key">数据结构版本</span>
            <span class="info-val tabular-nums">v{{ store.settings.schemaVersion }}</span>
          </div>
        </div>

        <div class="mcp-card">
          <div class="mcp-head">
            <div class="setting-label">
              <Terminal :size="14" />
              <span>本地 MCP 开放接口</span>
              <span
                v-if="isDesktop && mcpInfo"
                class="perm-badge"
                :class="mcpInfo.binaryExists ? 'perm-desktop-managed' : 'mcp-badge-warn'"
              >
                {{ mcpInfo.binaryExists ? '已就绪' : '未找到二进制' }}
              </span>
              <span v-else class="perm-badge">仅桌面端可用</span>
            </div>
            <button
              v-if="mcpInfo"
              type="button"
              class="btn"
              @click="copyMcpConfig()"
            >
              <Check v-if="mcpCopied" :size="13" />
              <Copy v-else :size="13" />
              <span>{{ mcpCopied ? '已复制' : '复制配置 JSON' }}</span>
            </button>
          </div>

          <p class="sub-desc">
            通过标准 MCP（<code>stdio</code>）协议供 Claude Desktop、Cursor、Codex、Claude Code 等本地 Agent 读写日程、空闲时段与跨周目标。Agent 修改后桌面端约 1.5 秒自动刷新并触发云同步。
          </p>

          <p v-if="mcpError" class="err-msg">{{ mcpError }}</p>
          <template v-else-if="mcpInfo">
            <pre class="mcp-code-block"><code>{{ mcpInfo.configSnippet }}</code></pre>
            <div class="info-row">
              <span class="info-key">数据目录</span>
              <span class="info-val mono">{{ mcpInfo.dataDir }}</span>
            </div>
          </template>

          <p class="perm-hint">
            安全说明：仅限本机进程通过标准输入输出通信，不监听网络端口。macOS 若提示无权访问「文稿」目录，请在「系统设置 → 隐私与安全性 → 文件和文件夹」中为对应的 AI 客户端开启「文稿文件夹」权限。
          </p>
        </div>

        <div class="update-card">
          <div class="update-head">
            <div class="update-title-wrap">
              <ArrowUpCircle :size="14" />
              <span class="update-title">软件版本与更新</span>
              <span class="version-tag tabular-nums">v{{ updater.currentVersion }}</span>
            </div>
            <button
              type="button"
              class="btn"
              :disabled="updater.status === 'checking' || updater.status === 'downloading'"
              @click="updater.checkForUpdates({ silent: false })"
            >
              <RefreshCw
                :size="13"
                :class="{ spinning: updater.status === 'checking' }"
              />
              <span>{{ updater.status === 'checking' ? '检查中…' : '检查更新' }}</span>
            </button>
          </div>

          <p v-if="updater.status === 'up-to-date'" class="update-status ok">
            当前已是最新版本。
          </p>
          <p v-else-if="updater.status === 'unsupported'" class="update-status">
            仅桌面客户端支持自动检查与原地更新。
          </p>
          <p v-else-if="updater.status === 'error'" class="update-status err">
            {{ updater.errorMessage }}
          </p>

          <div
            v-else-if="updater.status === 'available' || updater.status === 'downloading'"
            class="update-available-box"
          >
            <div class="update-available-row">
              <span class="new-ver-label">发现新版本 v{{ updater.availableVersion }}</span>
              <button
                type="button"
                class="btn btn-primary"
                :disabled="updater.status === 'downloading'"
                @click="updater.downloadAndInstallUpdate()"
              >
                {{
                  updater.status === 'downloading'
                    ? updater.downloadProgress !== null
                      ? `下载中 ${updater.downloadProgress}%`
                      : '下载并安装中…'
                    : '立即更新并重启'
                }}
              </button>
            </div>
            <p v-if="updater.releaseNotes" class="release-notes">
              {{ updater.releaseNotes }}
            </p>
            <div
              v-if="updater.status === 'downloading' && updater.downloadProgress !== null"
              class="progress-track"
            >
              <div
                class="progress-fill"
                :style="{ width: `${updater.downloadProgress}%` }"
              />
            </div>
          </div>
        </div>

        <div class="footer-row">
          <button type="button" class="btn" @click="jumpToExport()">
            打开导出与 JSON 备份…
          </button>
          <button type="button" class="btn btn-primary" @click="emit('close')">完成</button>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 40;
  background: var(--backdrop-scrim);
  backdrop-filter: blur(4px);
  -webkit-backdrop-filter: blur(4px);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 20px;
}

.modal-card {
  width: 100%;
  max-width: 580px;
  max-height: 88vh;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-lg);
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.modal-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  padding: 16px 20px 12px;
  border-bottom: 1px solid var(--border-subtle);
}

.modal-title {
  margin: 0;
  font-size: var(--text-xl);
  font-weight: var(--weight-semibold);
}

.modal-subtitle {
  margin: 2px 0 0;
  font-size: var(--text-sm);
  color: var(--text-tertiary);
}

.modal-body {
  padding: 16px 20px 20px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.runtime-banner {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  padding: 8px 12px;
  border-radius: var(--radius-md);
  background: var(--accent-soft);
  color: var(--accent);
  font-size: var(--text-base);
  font-weight: var(--weight-medium);
}

.theme-card,
.sync-card,
.reminder-card,
.info-card,
.mcp-card,
.update-card {
  padding: 12px 14px;
  border-radius: var(--radius-md);
  background: var(--bg-surface-subtle);
  border: 1px solid var(--border-hairline);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.theme-options {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
}

.theme-opt-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 32px;
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
  transition: all 0.14s ease;
}

.theme-opt-btn:hover {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.theme-opt-btn.active {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  color: var(--accent);
  font-weight: var(--weight-semibold);
}

.mcp-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.mcp-badge-warn {
  background: var(--warning-soft);
  color: var(--warning);
}

.mcp-code-block {
  margin: 0;
  padding: 10px 12px;
  border-radius: var(--radius-sm);
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  font-family: var(--font-mono);
  font-size: 11.5px;
  line-height: 1.5;
  color: var(--text-primary);
  overflow-x: auto;
  user-select: all;
}

.reminder-row,
.perm-row,
.tray-toggle-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}

.tray-toggle-row {
  padding-top: 8px;
  border-top: 1px solid var(--border-subtle);
  cursor: pointer;
}

.reminder-info {
  display: flex;
  flex-direction: column;
  gap: 2px;
  min-width: 0;
}

.sub-label {
  font-size: var(--text-base);
  font-weight: var(--weight-medium);
  color: var(--text-primary);
}

.sub-desc {
  font-size: var(--text-sm);
  color: var(--text-tertiary);
  line-height: 1.45;
}

.sub-desc code {
  font-family: var(--font-mono);
  background: var(--bg-muted);
  padding: 0 4px;
  border-radius: var(--radius-xs);
  color: var(--text-secondary);
}

.lead-input-wrap {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.lead-input {
  width: 74px;
  height: 28px;
  text-align: center;
  padding: 0 6px;
}

.unit-label {
  font-size: 12px;
  color: var(--text-secondary);
}

.preset-row {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.preset-chip {
  height: 24px;
  padding: 0 10px;
  border-radius: var(--radius-pill);
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
  transition: all 0.12s ease;
}

.preset-chip:hover:not(:disabled) {
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.preset-chip.active {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  color: var(--accent);
  font-weight: var(--weight-semibold);
}

.perm-meta {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.perm-badge {
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  padding: 1px 8px;
  border-radius: var(--radius-pill);
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.perm-badge.perm-desktop-managed {
  background: var(--accent-soft);
  border: 1px solid var(--accent-border);
  color: var(--accent);
}

.perm-hint {
  margin: -2px 0 0;
  font-size: var(--text-sm);
  color: var(--text-tertiary);
  line-height: 1.45;
}

.tray-checkbox {
  width: 16px;
  height: 16px;
  accent-color: var(--accent);
  cursor: pointer;
  flex-shrink: 0;
}

.setting-group {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.setting-label {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}

.setting-desc {
  margin: 0;
  font-size: 12px;
  color: var(--text-secondary);
}

.setting-desc code {
  font-family: var(--font-mono);
  background: var(--bg-muted);
  padding: 1px 4px;
  border-radius: var(--radius-xs);
}

.dir-row {
  display: flex;
  gap: 8px;
}

.mono {
  font-family: var(--font-mono);
  font-size: 12px;
}

.err-msg {
  margin: 0;
  font-size: 12px;
  color: var(--danger);
}

.info-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  font-size: var(--text-base);
}

.info-key {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--text-secondary);
  flex-shrink: 0;
}

.info-val {
  color: var(--text-primary);
  text-align: right;
  word-break: break-all;
}

.update-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.update-title-wrap {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--text-primary);
}

.update-title {
  font-size: 13px;
  font-weight: 600;
}

.version-tag {
  font-size: 11px;
  font-weight: 600;
  padding: 1px 6px;
  border-radius: var(--radius-pill);
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.spinning {
  animation: spin 1s linear infinite;
}

@keyframes spin {
  from {
    transform: rotate(0deg);
  }
  to {
    transform: rotate(360deg);
  }
}

.update-status {
  margin: 0;
  font-size: 12px;
  color: var(--text-secondary);
}

.update-status.ok {
  color: var(--success);
}

.update-status.err {
  color: var(--danger);
  overflow-wrap: anywhere;
}

.update-available-box {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 6px;
  border-top: 1px solid var(--border-subtle);
}

.update-available-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.new-ver-label {
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
  color: var(--accent);
}

.release-notes {
  margin: 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--text-secondary);
  white-space: pre-line;
}

.progress-track {
  width: 100%;
  height: 5px;
  border-radius: var(--radius-pill);
  background: var(--bg-muted);
  overflow: hidden;
}

.progress-fill {
  height: 100%;
  background: var(--accent);
  transition: width 0.16s ease;
}

.footer-row {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding-top: 4px;
}

.sync-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.sync-account-bar {
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 6px 0;
}

.sync-avatar-img,
.sync-avatar-char {
  width: 30px;
  height: 30px;
  border-radius: 50%;
  flex-shrink: 0;
}

.sync-avatar-img {
  object-fit: cover;
  border: 1px solid var(--border-hairline);
}

.sync-avatar-char {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: var(--accent-soft);
  border: 1px solid var(--accent-border);
  color: var(--accent);
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
}

.sync-account-info {
  display: flex;
  flex-direction: column;
  min-width: 0;
}

.sync-toggle-row {
  padding-top: 8px;
}

.sync-detail-list {
  display: flex;
  flex-direction: column;
  gap: 6px;
  padding-top: 6px;
  border-top: 1px solid var(--border-subtle);
}

.sync-action-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  padding-top: 2px;
}
</style>
