<script setup lang="ts">
import { computed, ref } from 'vue';
import {
  AlertTriangle,
  CheckCircle2,
  Cloud,
  CloudOff,
  Laptop,
  LogIn,
  LogOut,
  RefreshCw,
  Settings,
} from 'lucide-vue-next';
import { useSyncStore } from '@/stores/syncStore';

const emit = defineEmits<{
  close: [];
  openSettings: [];
}>();

const sync = useSyncStore();
const avatarFailed = ref(false);
const confirmLogout = ref(false);

const accountInitial = computed(() => {
  const name = sync.status.account?.name || sync.status.account?.email || 'G';
  return name.trim().charAt(0).toUpperCase() || 'G';
});

const statusLabel = computed(() => {
  switch (sync.status.state) {
    case 'authenticating':
      return '正在浏览器中授权…';
    case 'syncing':
      return '正在与 Google 云盘同步…';
    case 'synced':
      return '已同步至 Google 云盘';
    case 'idle':
      return sync.hasPendingChanges
        ? `有 ${sync.status.pendingChanges} 项本地变更待同步`
        : '自动同步已就绪';
    case 'offline':
      return sync.hasPendingChanges
        ? `离线 · ${sync.status.pendingChanges} 项待同步`
        : '网络离线（本地编辑正常保存）';
    case 'auth_expired':
      return '登录授权已过期，需要重新登录';
    case 'error':
      return '最近一次同步遇到异常';
    default:
      return '未登录 Google 账号';
  }
});

const relativeLastSync = computed(() => {
  const raw = sync.status.lastSyncAt;
  if (!raw) return '尚未同步';
  const ts = Date.parse(raw);
  if (Number.isNaN(ts)) return raw;
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 60) return '刚刚';
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin} 分钟前`;
  const diffHour = Math.floor(diffMin / 60);
  if (diffHour < 24) return `${diffHour} 小时前`;
  return new Date(ts).toLocaleString('zh-CN', {
    month: 'numeric',
    day: 'numeric',
    hour: '2-digit',
    minute: '2-digit',
  });
});

function handleOpenSettings(): void {
  emit('close');
  emit('openSettings');
}

async function handleLogin(): Promise<void> {
  emit('close');
  await sync.startLogin();
}

async function handleSyncNow(): Promise<void> {
  await sync.triggerSyncNow();
}

async function handleConfirmLogout(): Promise<void> {
  confirmLogout.value = false;
  emit('close');
  await sync.logout();
}
</script>

<template>
  <div class="sync-popover" role="dialog" aria-label="Google 账号与云盘同步">
    <template v-if="!sync.isSupported">
      <div class="pop-header">
        <CloudOff :size="16" class="icon-muted" />
        <div>
          <div class="pop-title">Google 云盘自动同步</div>
          <div class="pop-sub">仅桌面客户端可用</div>
        </div>
      </div>
      <p class="pop-desc">
        当前处于浏览器预览模式（LocalStorage 持久化）。请使用 macOS 或 Windows 桌面客户端以启用 Google 账号登录与云盘多端同步。
      </p>
    </template>

    <template v-else-if="sync.isAuthenticating">
      <div class="pop-header">
        <RefreshCw :size="16" class="icon-accent spinning" />
        <div>
          <div class="pop-title">正在等待 Google 授权…</div>
          <div class="pop-sub">请在打开的系统浏览器中完成确认</div>
        </div>
      </div>
      <div class="pop-actions">
        <button type="button" class="btn full-btn" @click="sync.cancelLogin()">
          取消登录
        </button>
      </div>
    </template>

    <template v-else-if="!sync.isSignedIn">
      <div class="pop-header">
        <Cloud :size="16" class="icon-accent" />
        <div>
          <div class="pop-title">登录同步多端日程</div>
          <div class="pop-sub">Local-First · 隐私安全</div>
        </div>
      </div>
      <p class="pop-desc">
        登录后将通过个人 Google 云盘应用专属隐藏空间（<code>appDataFolder</code>）自动同步周重点、待办与备忘，无权访问您的其他网盘文件。
      </p>
      <div class="pop-actions">
        <button type="button" class="btn btn-primary full-btn" @click="handleLogin()">
          <LogIn :size="14" />
          <span>使用 Google 账号登录</span>
        </button>
      </div>
    </template>

    <template v-else>
      <div class="account-row">
        <img
          v-if="sync.status.account?.avatarUrl && !avatarFailed"
          :src="sync.status.account.avatarUrl"
          alt="Google 头像"
          class="avatar-img"
          @error="avatarFailed = true"
        />
        <span v-else class="avatar-fallback">{{ accountInitial }}</span>
        <div class="account-meta">
          <div class="account-name">{{ sync.status.account?.name }}</div>
          <div class="account-email">{{ sync.status.account?.email }}</div>
        </div>
      </div>

      <div class="status-box" :class="`tone-${sync.status.state}`">
        <AlertTriangle v-if="sync.isAuthExpired || sync.status.state === 'error'" :size="14" />
        <CloudOff v-else-if="sync.isOffline" :size="14" />
        <RefreshCw v-else-if="sync.isSyncing" :size="14" class="spinning" />
        <CheckCircle2 v-else :size="14" />
        <span>{{ statusLabel }}</span>
      </div>

      <p v-if="sync.status.lastError" class="err-box">{{ sync.status.lastError }}</p>

      <div class="meta-rows">
        <div class="meta-item">
          <span class="meta-key">最近同步</span>
          <span class="meta-val">{{ relativeLastSync }}</span>
        </div>
        <div class="meta-item">
          <span class="meta-key">
            <Laptop :size="12" />
            当前设备
          </span>
          <span class="meta-val">{{ sync.status.deviceName }}</span>
        </div>
      </div>

      <div class="pop-actions">
        <button
          v-if="sync.isAuthExpired"
          type="button"
          class="btn btn-primary full-btn"
          @click="handleLogin()"
        >
          <LogIn :size="13.5" />
          <span>重新登录 Google</span>
        </button>
        <button
          v-else
          type="button"
          class="btn btn-primary full-btn"
          :disabled="sync.isSyncing || sync.busy"
          @click="handleSyncNow()"
        >
          <RefreshCw :size="13.5" :class="{ spinning: sync.isSyncing }" />
          <span>{{ sync.isSyncing ? '同步中…' : '立即同步' }}</span>
        </button>

        <div class="sub-actions">
          <button type="button" class="btn" @click="handleOpenSettings()">
            <Settings :size="13" />
            <span>同步设置</span>
          </button>
          <button
            v-if="!confirmLogout"
            type="button"
            class="btn"
            @click="confirmLogout = true"
          >
            <LogOut :size="13" />
            <span>退出登录</span>
          </button>
          <button
            v-else
            type="button"
            class="btn btn-danger"
            @click="handleConfirmLogout()"
          >
            确认退出
          </button>
        </div>
      </div>
    </template>
  </div>
</template>

<style scoped>
.sync-popover {
  position: absolute;
  top: calc(100% + 8px);
  right: 0;
  width: 304px;
  padding: 14px;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-lg);
  display: flex;
  flex-direction: column;
  gap: 10px;
  white-space: normal;
  z-index: 50;
}

.pop-header {
  display: flex;
  align-items: flex-start;
  gap: 9px;
}

.icon-accent {
  color: var(--accent);
  flex-shrink: 0;
  margin-top: 2px;
}

.icon-muted {
  color: var(--text-tertiary);
  flex-shrink: 0;
  margin-top: 2px;
}

.pop-title {
  font-size: var(--text-md);
  font-weight: var(--weight-semibold);
  color: var(--text-primary);
}

.pop-sub {
  font-size: var(--text-sm);
  color: var(--text-tertiary);
}

.pop-desc {
  margin: 0;
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-secondary);
}

.pop-desc code {
  font-family: var(--font-mono);
  font-size: 11px;
  background: var(--bg-muted);
  padding: 1px 4px;
  border-radius: var(--radius-xs);
}

.account-row {
  display: flex;
  align-items: center;
  gap: 10px;
}

.avatar-img,
.avatar-fallback {
  width: 34px;
  height: 34px;
  border-radius: 50%;
  flex-shrink: 0;
}

.avatar-img {
  object-fit: cover;
  border: 1px solid var(--border-hairline);
}

.avatar-fallback {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: var(--accent-soft);
  border: 1px solid var(--accent-border);
  color: var(--accent);
  font-size: var(--text-md);
  font-weight: var(--weight-semibold);
}

.account-meta {
  min-width: 0;
}

.account-name {
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
  color: var(--text-primary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.account-email {
  font-size: var(--text-sm);
  color: var(--text-tertiary);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.status-box {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 7px 10px;
  border-radius: var(--radius-sm);
  font-size: 12px;
  font-weight: 500;
  background: var(--bg-surface-subtle);
  border: 1px solid var(--border-hairline);
  color: var(--text-secondary);
}

.status-box.tone-synced {
  background: var(--success-soft);
  border-color: var(--success-border);
  color: var(--success);
}

.status-box.tone-syncing {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  color: var(--accent);
}

.status-box.tone-auth_expired,
.status-box.tone-offline {
  background: var(--warning-soft);
  border-color: var(--warning-border);
  color: var(--warning);
}

.status-box.tone-error {
  background: var(--danger-soft);
  border-color: var(--danger-border);
  color: var(--danger);
}

.err-box {
  margin: 0;
  font-size: var(--text-sm);
  line-height: 1.45;
  color: var(--danger);
  word-break: break-word;
}

.meta-rows {
  display: flex;
  flex-direction: column;
  gap: 5px;
  padding: 6px 0;
  border-top: 1px solid var(--border-subtle);
  border-bottom: 1px solid var(--border-subtle);
}

.meta-item {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: var(--text-sm);
}

.meta-key {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--text-tertiary);
}

.meta-val {
  color: var(--text-secondary);
  font-weight: 500;
}

.pop-actions {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.full-btn {
  width: 100%;
  justify-content: center;
}

.sub-actions {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 6px;
}

.sub-actions .btn {
  justify-content: center;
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
</style>
