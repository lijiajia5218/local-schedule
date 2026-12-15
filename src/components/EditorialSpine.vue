<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import {
  AlertTriangle,
  Archive,
  ArrowUpCircle,
  Cloud,
  CloudOff,
  Download,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Settings,
  Target,
} from 'lucide-vue-next';
import AccountSyncPopover from '@/components/AccountSyncPopover.vue';
import PersistentGoalCard from '@/components/PersistentGoalCard.vue';
import { parseLocalDate, todayStr } from '@/core/dateUtils';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import { useSyncStore } from '@/stores/syncStore';
import { useUpdaterStore } from '@/stores/updaterStore';

const emit = defineEmits<{
  openExport: [];
  openSettings: [];
}>();

const scheduleStore = useScheduleStore();
const goalStore = useGoalStore();
const sync = useSyncStore();
const updater = useUpdaterStore();

const quickGoalText = ref('');
const showSyncPopover = ref(false);
const syncWrapRef = ref<HTMLElement | null>(null);
const avatarImgFailed = ref(false);

watch(
  () => sync.status.account?.avatarUrl,
  () => {
    avatarImgFailed.value = false;
  }
);

const today = computed(() => todayStr());
const todayParts = computed(() => {
  const dt = parseLocalDate(today.value);
  const weekdays = ['星期日', '星期一', '星期二', '星期三', '星期四', '星期五', '星期六'];
  const monthNames = [
    '一月',
    '二月',
    '三月',
    '四月',
    '五月',
    '六月',
    '七月',
    '八月',
    '九月',
    '十月',
    '十一月',
    '十二月',
  ];
  return {
    day: dt.getDate(),
    monthLabel: `${dt.getFullYear()} · ${monthNames[dt.getMonth()]}`,
    weekday: weekdays[dt.getDay()],
  };
});



const accountInitial = computed(() => {
  const name = sync.status.account?.name || sync.status.account?.email || 'G';
  return name.trim().charAt(0).toUpperCase() || 'G';
});

const syncPillTitle = computed(() => {
  if (!sync.isSupported) return 'Google 云盘自动同步（仅桌面端可用）';
  if (sync.isAuthenticating) return '正在等待 Google 浏览器授权…';
  if (!sync.isSignedIn) return '登录 Google 账号并自动同步日程';
  if (sync.isAuthExpired) return 'Google 登录已过期，点击重新授权';
  if (sync.isOffline) return '网络离线，待恢复后自动同步';
  if (sync.isSyncing) return '正在同步 Google 云盘…';
  if (sync.hasPendingChanges) return `有 ${sync.status.pendingChanges} 项待同步变更`;
  return `已同步 (${sync.status.account?.email ?? ''})`;
});

async function submitQuickGoal(): Promise<void> {
  const raw = quickGoalText.value.trim();
  if (!raw) return;
  const created = await goalStore.quickAddGoal(raw);
  if (created) {
    quickGoalText.value = '';
  }
}



function handleOutsideClick(e: MouseEvent): void {
  const target = e.target as Node | null;
  if (showSyncPopover.value && syncWrapRef.value && target && !syncWrapRef.value.contains(target)) {
    showSyncPopover.value = false;
  }
}

onMounted(() => {
  document.addEventListener('click', handleOutsideClick);
});

onUnmounted(() => {
  document.removeEventListener('click', handleOutsideClick);
});
</script>

<template>
  <aside
    class="editorial-spine"
    :class="{ 'is-collapsed': goalStore.spineCollapsed }"
    aria-label="左侧编辑书脊"
  >
    <!-- Dual-Layer Persistent DOM: Expanded Layer -->
    <div class="spine-expanded-layer" :aria-hidden="goalStore.spineCollapsed">
      <div class="spine-top-bar">
        <button
          type="button"
          class="masthead"
          title="回到今天"
          @click="scheduleStore.goToday()"
        >
          <span class="masthead-day tabular-nums">{{ todayParts.day }}</span>
          <span class="masthead-meta">
            <span class="masthead-weekday">{{ todayParts.weekday }}</span>
            <span class="masthead-month">{{ todayParts.monthLabel }}</span>
          </span>
        </button>

        <button
          type="button"
          class="spine-icon-btn"
          title="收起左侧栏"
          aria-label="收起左侧栏"
          @click="goalStore.toggleSpineCollapsed(true)"
        >
          <PanelLeftClose :size="15" :stroke-width="1.8" />
        </button>
      </div>


      <section class="goals-section" aria-label="跨周目标">
        <div class="goals-header">
          <div class="goals-title-wrap">
            <Target :size="13.5" :stroke-width="2" class="goals-icon" />
            <span class="goals-heading">跨周目标</span>
            <span class="goals-count tabular-nums">{{ goalStore.activeGoals.length }}</span>
          </div>
          <button
            type="button"
            class="archive-trigger"
            title="查看暂搁、已完成与已放弃的目标"
            @click="goalStore.openArchiveDrawer()"
          >
            <Archive :size="12.5" :stroke-width="1.8" />
            <span>归档</span>
            <span v-if="goalStore.archivedCount > 0" class="archive-badge tabular-nums">
              {{ goalStore.archivedCount }}
            </span>
          </button>
        </div>

        <div class="goals-list">
          <PersistentGoalCard
            v-for="goal in goalStore.activeGoals"
            :key="goal.id"
            :goal="goal"
          />

          <div v-if="goalStore.activeGoals.length === 0" class="goals-empty">
            暂无进行中的跨周目标，可在下方速记一条长期重点。
          </div>
        </div>

        <form class="goal-quick-add" @submit.prevent="submitQuickGoal">
          <Plus :size="13.5" class="quick-add-icon" />
          <input
            v-model="quickGoalText"
            type="text"
            class="quick-add-input"
            placeholder="新目标… 支持 0/3 @月底前"
            @focus="scheduleStore.beginInlineEdit()"
            @blur="scheduleStore.endInlineEdit()"
          />
        </form>
      </section>

      <footer class="spine-footer">
        <button
          v-if="updater.status === 'available' && updater.availableVersion"
          type="button"
          class="update-banner"
          @click="emit('openSettings')"
        >
          <ArrowUpCircle :size="13.5" :stroke-width="2" />
          <span>发现新版本 v{{ updater.availableVersion }}</span>
        </button>

        <div class="footer-controls">
          <div ref="syncWrapRef" class="sync-wrap">
            <button
              type="button"
              class="sync-pill"
              :class="[
                `state-${sync.status.state}`,
                { 'is-open': showSyncPopover, 'is-unsupported': !sync.isSupported },
              ]"
              :title="syncPillTitle"
              @click.stop="showSyncPopover = !showSyncPopover"
            >
              <template v-if="sync.isAuthenticating">
                <RefreshCw :size="13" class="spinning" />
                <span>授权中</span>
              </template>
              <template v-else-if="!sync.isSignedIn">
                <CloudOff v-if="!sync.isSupported" :size="13.5" :stroke-width="1.8" />
                <Cloud v-else :size="13.5" :stroke-width="1.8" />
                <span>{{ sync.isSupported ? '云盘同步' : '本地模式' }}</span>
              </template>
              <template v-else>
                <img
                  v-if="sync.status.account?.avatarUrl && !avatarImgFailed"
                  :src="sync.status.account.avatarUrl"
                  alt="Google 头像"
                  class="sync-avatar"
                  @error="avatarImgFailed = true"
                />
                <span v-else class="sync-avatar-fallback">{{ accountInitial }}</span>
                <RefreshCw v-if="sync.isSyncing" :size="12" class="spinning" />
                <AlertTriangle
                  v-else-if="sync.isAuthExpired || sync.status.state === 'error'"
                  :size="12"
                />
                <CloudOff v-else-if="sync.isOffline" :size="12" />
                <span
                  v-else
                  class="sync-dot"
                  :class="{ 'is-pending': sync.hasPendingChanges }"
                  aria-hidden="true"
                />
                <span class="sync-text">
                  {{
                    sync.isSyncing
                      ? '同步中'
                      : sync.isAuthExpired
                        ? '重连'
                        : sync.status.state === 'error'
                          ? '异常'
                          : sync.isOffline
                            ? '离线'
                            : sync.hasPendingChanges
                              ? '待同步'
                              : '已同步'
                  }}
                </span>
              </template>
            </button>

            <div v-if="showSyncPopover" class="spine-sync-popover-anchor">
              <AccountSyncPopover
                @close="showSyncPopover = false"
                @open-settings="emit('openSettings')"
              />
            </div>
          </div>

          <div class="footer-icon-group">
            <button
              type="button"
              class="spine-icon-btn"
              title="导出与备份"
              aria-label="导出与备份"
              @click="emit('openExport')"
            >
              <Download :size="14.5" :stroke-width="1.8" />
            </button>
            <button
              type="button"
              class="spine-icon-btn settings-btn"
              title="设置"
              aria-label="设置"
              @click="emit('openSettings')"
            >
              <Settings :size="14.5" :stroke-width="1.8" />
              <span v-if="updater.status === 'available'" class="settings-dot" aria-hidden="true" />
            </button>
          </div>
        </div>
      </footer>
    </div>

    <!-- Dual-Layer Persistent DOM: Collapsed Mini-Rail Layer -->
    <div class="spine-collapsed-layer" :aria-hidden="!goalStore.spineCollapsed">
      <button
        type="button"
        class="rail-btn"
        title="展开左侧栏"
        aria-label="展开左侧栏"
        @click="goalStore.toggleSpineCollapsed(false)"
      >
        <PanelLeftOpen :size="16" :stroke-width="1.8" />
      </button>

      <button
        type="button"
        class="rail-date-badge tabular-nums"
        title="回到今天"
        @click="scheduleStore.goToday()"
      >
        {{ todayParts.day }}
      </button>

      <button
        type="button"
        class="rail-goal-pill"
        :title="`进行中的跨周目标（${goalStore.activeGoals.length}）— 点击展开`"
        @click="goalStore.toggleSpineCollapsed(false)"
      >
        <Target :size="14" :stroke-width="1.9" />
        <span class="tabular-nums">{{ goalStore.activeGoals.length }}</span>
      </button>

      <button
        type="button"
        class="rail-btn"
        title="跨周目标归档"
        @click="goalStore.openArchiveDrawer()"
      >
        <Archive :size="15" :stroke-width="1.8" />
      </button>

      <div class="rail-spacer" />

      <button
        type="button"
        class="rail-btn rail-sync-btn"
        :class="`state-${sync.status.state}`"
        :title="syncPillTitle"
        aria-label="云盘同步状态"
        @click="goalStore.toggleSpineCollapsed(false)"
      >
        <RefreshCw v-if="sync.isSyncing || sync.isAuthenticating" :size="14" class="spinning" />
        <AlertTriangle v-else-if="sync.isAuthExpired || sync.status.state === 'error'" :size="14" />
        <CloudOff v-else-if="!sync.isSupported || !sync.isSignedIn || sync.isOffline" :size="14" />
        <Cloud v-else :size="14" />
        <span
          v-if="sync.isSignedIn && !sync.isSyncing"
          class="rail-sync-dot"
          :class="{
            'is-pending': sync.hasPendingChanges,
            'is-warn': sync.isAuthExpired || sync.isOffline,
            'is-error': sync.status.state === 'error',
          }"
          aria-hidden="true"
        />
      </button>

      <button
        type="button"
        class="rail-btn"
        title="导出与备份"
        @click="emit('openExport')"
      >
        <Download :size="15" :stroke-width="1.8" />
      </button>

      <button
        type="button"
        class="rail-btn settings-btn"
        title="设置"
        @click="emit('openSettings')"
      >
        <Settings :size="15" :stroke-width="1.8" />
        <span v-if="updater.status === 'available'" class="settings-dot" aria-hidden="true" />
      </button>
    </div>
  </aside>
</template>

<style scoped>
.editorial-spine {
  position: relative;
  width: 288px;
  flex-shrink: 0;
  height: 100%;
  background: linear-gradient(180deg, var(--bg-spine-top) 0%, var(--bg-spine-bot) 100%);
  border-right: 1px solid var(--border-hairline);
  transition: width 0.44s var(--ease-fluid);
  overflow: visible;
  z-index: 25;
}

.editorial-spine.is-collapsed {
  width: 58px;
}

.spine-expanded-layer {
  position: absolute;
  inset: 0;
  width: 288px;
  display: flex;
  flex-direction: column;
  padding: 16px 14px 14px;
  gap: 14px;
  opacity: 1;
  transform: translateX(0);
  transition:
    opacity 0.28s ease 0.08s,
    transform 0.36s var(--ease-fluid);
}

.editorial-spine.is-collapsed .spine-expanded-layer {
  opacity: 0;
  transform: translateX(-14px);
  pointer-events: none;
  transition:
    opacity 0.16s ease,
    transform 0.24s ease;
}

.spine-collapsed-layer {
  position: absolute;
  inset: 0;
  width: 58px;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 14px 0;
  gap: 12px;
  opacity: 0;
  transform: translateX(8px);
  pointer-events: none;
  transition:
    opacity 0.16s ease,
    transform 0.24s ease;
}

.editorial-spine.is-collapsed .spine-collapsed-layer {
  opacity: 1;
  transform: translateX(0);
  pointer-events: auto;
  transition:
    opacity 0.26s ease 0.14s,
    transform 0.34s var(--ease-fluid) 0.08s;
}

.spine-top-bar {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
}

.masthead {
  display: inline-flex;
  align-items: baseline;
  gap: 10px;
  border: none;
  background: transparent;
  padding: 2px 4px;
  border-radius: 8px;
  cursor: pointer;
  text-align: left;
  transition: background-color 0.16s ease;
}

.masthead:hover {
  background: rgba(31, 36, 43, 0.04);
}

.masthead-day {
  font-family: var(--font-serif);
  font-size: 38px;
  font-weight: 600;
  line-height: 0.95;
  letter-spacing: -0.03em;
  color: var(--text-primary);
}

.masthead-meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.masthead-weekday {
  font-size: 13px;
  font-weight: 600;
  color: var(--text-primary);
}

.masthead-month {
  font-size: 11px;
  color: var(--text-tertiary);
}


.goals-section {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.goals-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding: 0 2px;
}

.goals-title-wrap {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.goals-icon {
  color: var(--accent);
}

.goals-heading {
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--text-secondary);
}

.goals-count {
  font-size: 11px;
  font-weight: 600;
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--accent-soft);
  color: var(--accent);
}

.archive-trigger {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 8px;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--text-tertiary);
  font-size: 11.5px;
  cursor: pointer;
  transition: all 0.16s ease;
}

.archive-trigger:hover {
  background: rgba(31, 36, 43, 0.05);
  color: var(--text-primary);
}

.archive-badge {
  font-size: 10.5px;
  color: var(--text-secondary);
}

.goals-list {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-right: 2px;
}

.goals-empty {
  padding: 14px 12px;
  border-radius: 10px;
  border: 1px dashed rgba(31, 36, 43, 0.12);
  font-size: 12px;
  line-height: 1.5;
  color: var(--text-tertiary);
}

.goal-quick-add {
  display: flex;
  align-items: center;
  gap: 7px;
  padding: 7px 10px;
  border-radius: 9px;
  background: rgba(255, 255, 255, 0.65);
  border: 1px solid rgba(31, 36, 43, 0.08);
  transition: border-color 0.18s ease, background-color 0.18s ease;
}

.goal-quick-add:focus-within {
  background: #ffffff;
  border-color: var(--accent-border);
}

.quick-add-icon {
  color: var(--text-muted);
  flex-shrink: 0;
}

.quick-add-input {
  flex: 1;
  min-width: 0;
  border: none;
  background: transparent;
  font-size: 12.5px;
  color: var(--text-primary);
  outline: none;
}

.quick-add-input::placeholder {
  color: var(--text-muted);
}

.spine-footer {
  display: flex;
  flex-direction: column;
  gap: 8px;
  padding-top: 10px;
  border-top: 1px solid rgba(31, 36, 43, 0.07);
}

.update-banner {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  height: 28px;
  border-radius: 8px;
  border: 1px solid var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.footer-controls {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.sync-wrap {
  position: relative;
  min-width: 0;
}

.spine-sync-popover-anchor {
  position: absolute;
  bottom: calc(100% + 10px);
  left: 0;
  z-index: 60;
}

.spine-sync-popover-anchor :deep(.sync-popover) {
  position: static;
  top: auto;
  right: auto;
}

.sync-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border-radius: 999px;
  border: 1px solid var(--border-hairline);
  background: rgba(255, 255, 255, 0.8);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
  transition: all 0.15s ease;
}

.sync-pill:hover,
.sync-pill.is-open {
  background: #ffffff;
  border-color: var(--border-strong);
  color: var(--text-primary);
}

.sync-pill.state-authenticating,
.sync-pill.state-syncing {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  color: var(--accent);
}

.sync-pill.state-auth_expired,
.sync-pill.state-offline {
  background: var(--warning-soft);
  border-color: var(--warning-border);
  color: var(--warning);
}

.sync-pill.state-error {
  background: var(--danger-soft);
  border-color: var(--danger-border);
  color: var(--danger);
}

.sync-avatar,
.sync-avatar-fallback {
  width: 17px;
  height: 17px;
  border-radius: 50%;
  flex-shrink: 0;
}

.sync-avatar {
  object-fit: cover;
}

.sync-avatar-fallback {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10px;
  font-weight: 600;
}

.sync-dot {
  width: 6.5px;
  height: 6.5px;
  border-radius: 50%;
  background: var(--success);
}

.sync-dot.is-pending {
  background: var(--warning);
}

.footer-icon-group {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.spine-icon-btn,
.rail-btn {
  position: relative;
  width: 30px;
  height: 30px;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: var(--text-secondary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: all 0.15s ease;
}

.spine-icon-btn:hover,
.rail-btn:hover {
  background: rgba(31, 36, 43, 0.06);
  color: var(--text-primary);
}

.settings-dot {
  position: absolute;
  top: 5px;
  right: 5px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--warning);
}

.rail-date-badge {
  width: 34px;
  height: 34px;
  border-radius: 9px;
  border: 1px solid rgba(31, 36, 43, 0.1);
  background: #ffffff;
  font-family: var(--font-serif);
  font-size: 17px;
  font-weight: 600;
  color: var(--text-primary);
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: border-color 0.15s ease, transform 0.18s var(--ease-bounce);
}

.rail-date-badge:hover {
  border-color: var(--accent-border);
  transform: scale(1.05);
}

.rail-goal-pill {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 2px;
  width: 34px;
  padding: 6px 0;
  border-radius: 9px;
  border: 1px solid rgba(74, 100, 130, 0.18);
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
}

.rail-spacer {
  flex: 1;
}

.rail-sync-btn.state-authenticating,
.rail-sync-btn.state-syncing {
  color: var(--accent);
}

.rail-sync-btn.state-auth_expired,
.rail-sync-btn.state-offline {
  color: var(--warning);
}

.rail-sync-btn.state-error {
  color: var(--danger);
}

.rail-sync-dot {
  position: absolute;
  top: 5px;
  right: 5px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--success);
}

.rail-sync-dot.is-pending,
.rail-sync-dot.is-warn {
  background: var(--warning);
}

.rail-sync-dot.is-error {
  background: var(--danger);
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
