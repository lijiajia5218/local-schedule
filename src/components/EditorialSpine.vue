<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import {
  AlertTriangle,
  Archive,
  ArrowUpCircle,
  Cloud,
  CloudOff,
  Download,
  Moon,
  PanelLeftClose,
  PanelLeftOpen,
  Plus,
  RefreshCw,
  Settings,
  Sun,
} from 'lucide-vue-next';
import AccountSyncPopover from '@/components/AccountSyncPopover.vue';
import MiniMonthCalendar from '@/components/MiniMonthCalendar.vue';
import PersistentGoalCard from '@/components/PersistentGoalCard.vue';
import { getIsoWeekNumber, parseLocalDate } from '@/core/dateUtils';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import { useSyncStore } from '@/stores/syncStore';
import { useThemeStore } from '@/stores/themeStore';
import { useUpdaterStore } from '@/stores/updaterStore';
import type { DailyTask, WeeklyFocus } from '@/types/schedule';

const emit = defineEmits<{
  openExport: [];
  openSettings: [];
}>();

const scheduleStore = useScheduleStore();
const goalStore = useGoalStore();
const sync = useSyncStore();
const themeStore = useThemeStore();
const updater = useUpdaterStore();

const quickGoalText = ref('');
const showSyncPopover = ref(false);
const syncWrapRef = ref<HTMLElement | null>(null);
const avatarImgFailed = ref(false);
const isGoalsDropOver = ref(false);
let railExpandTimer: ReturnType<typeof setTimeout> | null = null;

watch(
  () => sync.status.account?.avatarUrl,
  () => {
    avatarImgFailed.value = false;
  }
);

const todayParts = computed(() => {
  const iso = scheduleStore.today;
  const dt = parseLocalDate(iso);
  const weekdays = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
  const isoWeek = getIsoWeekNumber(iso);
  return {
    day: String(dt.getDate()),
    weekday: weekdays[dt.getDay()],
    meta: `${dt.getFullYear()}年${dt.getMonth() + 1}月 · 第${isoWeek}周`,
  };
});

const accountInitial = computed(() => {
  const name = sync.status.account?.name || sync.status.account?.email || 'G';
  return name.slice(0, 1).toUpperCase();
});

const syncPillTitle = computed(() => {
  if (!sync.isSupported) return '浏览器预览模式（同步仅桌面端可用）';
  if (!sync.isSignedIn) return '登录 Google 账号以开启云盘自动同步';
  if (sync.isSyncing) return '正在与 Google Drive 同步…';
  if (sync.isAuthExpired) return 'Google 登录已过期，点击重新授权';
  if (sync.status.state === 'error') return sync.status.lastError || '同步出错，点击查看';
  if (sync.isOffline) return '离线状态，联网后自动同步';
  if (sync.hasPendingChanges) return '本地有待同步变更，点击管理';
  return '已同步至 Google Drive';
});

const syncLabel = computed(() => {
  if (sync.isAuthenticating) return '授权中';
  if (!sync.isSignedIn) return sync.isSupported ? '云盘同步' : '本地模式';
  if (sync.isSyncing) return '同步中';
  if (sync.isAuthExpired) return '需重连';
  if (sync.status.state === 'error') return '同步异常';
  if (sync.isOffline) return '已离线';
  if (sync.hasPendingChanges) return '待同步';
  return '已同步';
});

async function submitQuickGoal(): Promise<void> {
  const raw = quickGoalText.value.trim();
  if (!raw) return;
  const created = await goalStore.quickAddGoal(raw);
  if (created) {
    quickGoalText.value = '';
  }
}

function handleGoalInputKeydown(e: KeyboardEvent): void {
  if (e.isComposing || e.keyCode === 229) return;
}

function hasPromotablePayload(e: DragEvent): boolean {
  const types = e.dataTransfer?.types;
  if (!types) return false;
  return (
    types.includes('application/x-localschedule-task') ||
    types.includes('application/x-localschedule-focus')
  );
}

function findTaskInStore(taskId: string): DailyTask | null {
  for (const bundle of Object.values(scheduleStore.weeksByStart)) {
    const found = bundle.tasks.find((t) => t.id === taskId);
    if (found) return found;
  }
  return null;
}

function findFocusInStore(focusId: string): WeeklyFocus | null {
  for (const bundle of Object.values(scheduleStore.weeksByStart)) {
    const found = bundle.focuses.find((f) => f.id === focusId);
    if (found) return found;
  }
  return null;
}

function handleGoalsDragOver(e: DragEvent): void {
  if (!hasPromotablePayload(e)) return;
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
  isGoalsDropOver.value = true;
}

function handleGoalsDragLeave(e: DragEvent): void {
  const related = e.relatedTarget as Node | null;
  const current = e.currentTarget as HTMLElement | null;
  if (current && related && current.contains(related)) return;
  isGoalsDropOver.value = false;
}

async function handleGoalsDrop(e: DragEvent): Promise<void> {
  isGoalsDropOver.value = false;
  if (!e.dataTransfer) return;

  const taskRaw = e.dataTransfer.getData('application/x-localschedule-task');
  if (taskRaw) {
    e.preventDefault();
    try {
      const payload = JSON.parse(taskRaw) as { taskId: string };
      const task = findTaskInStore(payload.taskId);
      if (task) {
        await scheduleStore.promoteTaskToGoal(task);
      }
    } catch {
      // ignore malformed payload
    }
    return;
  }

  const focusRaw = e.dataTransfer.getData('application/x-localschedule-focus');
  if (focusRaw) {
    e.preventDefault();
    try {
      const payload = JSON.parse(focusRaw) as { focusId: string };
      const focus = findFocusInStore(payload.focusId);
      if (focus) {
        await scheduleStore.promoteFocusToGoal(focus);
      }
    } catch {
      // ignore malformed payload
    }
  }
}

function handleCollapsedRailDragOver(e: DragEvent): void {
  if (!goalStore.spineCollapsed || !hasPromotablePayload(e)) return;
  e.preventDefault();
  if (!railExpandTimer) {
    railExpandTimer = setTimeout(() => {
      railExpandTimer = null;
      goalStore.toggleSpineCollapsed(false);
    }, 380);
  }
}

function handleCollapsedRailDragLeave(): void {
  if (railExpandTimer) {
    clearTimeout(railExpandTimer);
    railExpandTimer = null;
  }
}

function handleOutsideClick(e: MouseEvent): void {
  const target = e.target as Node | null;
  if (showSyncPopover.value && syncWrapRef.value && target && !syncWrapRef.value.contains(target)) {
    showSyncPopover.value = false;
  }
}

function handleSpineKeydown(e: KeyboardEvent): void {
  if (e.key === 'Escape' && showSyncPopover.value) {
    showSyncPopover.value = false;
  }
}

function handleWindowDragEnd(): void {
  isGoalsDropOver.value = false;
  handleCollapsedRailDragLeave();
}

onMounted(() => {
  document.addEventListener('click', handleOutsideClick);
  window.addEventListener('keydown', handleSpineKeydown);
  window.addEventListener('dragend', handleWindowDragEnd);
});

onUnmounted(() => {
  document.removeEventListener('click', handleOutsideClick);
  window.removeEventListener('keydown', handleSpineKeydown);
  window.removeEventListener('dragend', handleWindowDragEnd);
  if (railExpandTimer) {
    clearTimeout(railExpandTimer);
    railExpandTimer = null;
  }
});
</script>

<template>
  <aside
    class="editorial-spine"
    :class="{ 'is-collapsed': goalStore.spineCollapsed }"
    aria-label="左侧编辑书脊"
    @dragover="handleCollapsedRailDragOver"
    @dragleave="handleCollapsedRailDragLeave"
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
            <span class="masthead-weekday">
              <span class="seal-dot" aria-hidden="true" />
              {{ todayParts.weekday }}
            </span>
            <span class="masthead-month">{{ todayParts.meta }}</span>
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

      <div class="spine-scroll-area">
        <MiniMonthCalendar />

        <section
          class="goals-section"
          :class="{ 'is-drop-over': isGoalsDropOver }"
          aria-label="跨周目标"
          @dragover="handleGoalsDragOver"
          @dragleave="handleGoalsDragLeave"
          @drop="handleGoalsDrop"
        >
          <div class="goals-header">
            <div class="goals-title-wrap">
              <span class="goals-heading">跨周目标</span>
              <span class="goals-count tabular-nums">{{ goalStore.activeGoals.length }}</span>
            </div>
            <button
              type="button"
              class="archive-trigger"
              title="查看暂搁、已完成与已放弃的目标"
              @click="goalStore.openArchiveDrawer()"
            >
              <span>归档</span>
              <span v-if="goalStore.archivedCount > 0" class="archive-badge tabular-nums">
                {{ goalStore.archivedCount }}
              </span>
            </button>
          </div>

          <div v-if="isGoalsDropOver" class="goals-drop-banner">
            松开即可转为跨周目标
          </div>

          <div class="goals-list">
            <PersistentGoalCard
              v-for="goal in goalStore.activeGoals"
              :key="goal.id"
              :goal="goal"
            />

            <div v-if="goalStore.activeGoals.length === 0" class="goals-empty">
              暂无跨周目标，可速记或将本周待办拖入此处。
            </div>
          </div>

          <form class="goal-quick-add" @submit.prevent="submitQuickGoal">
            <Plus :size="13" class="quick-add-icon" />
            <input
              v-model="quickGoalText"
              type="text"
              class="quick-add-input"
              placeholder="新目标… 0/3 @月底前"
              @keydown="handleGoalInputKeydown"
              @focus="scheduleStore.beginInlineEdit()"
              @blur="scheduleStore.endInlineEdit()"
            />
          </form>
        </section>
      </div>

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
                <RefreshCw :size="12.5" class="spinning" />
                <span class="sync-text">{{ syncLabel }}</span>
              </template>
              <template v-else-if="!sync.isSignedIn">
                <CloudOff v-if="!sync.isSupported" :size="13" :stroke-width="1.8" />
                <Cloud v-else :size="13" :stroke-width="1.8" />
                <span class="sync-text">{{ syncLabel }}</span>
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
                <RefreshCw v-if="sync.isSyncing" :size="11.5" class="spinning" />
                <AlertTriangle
                  v-else-if="sync.isAuthExpired || sync.status.state === 'error'"
                  :size="11.5"
                />
                <CloudOff v-else-if="sync.isOffline" :size="11.5" />
                <span
                  v-else
                  class="sync-dot"
                  :class="{ 'is-pending': sync.hasPendingChanges }"
                  aria-hidden="true"
                />
                <span class="sync-text">{{ syncLabel }}</span>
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
              class="spine-icon-btn"
              :title="themeStore.isDark ? '切换浅色纸面' : '切换深色墨炭'"
              aria-label="切换明暗主题"
              @click="themeStore.toggleTheme()"
            >
              <Sun v-if="themeStore.isDark" :size="14.5" :stroke-width="1.8" />
              <Moon v-else :size="14.5" :stroke-width="1.8" />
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
        class="rail-goal-count tabular-nums"
        :title="`展开查看 ${goalStore.activeGoals.length} 个跨周目标`"
        @click="goalStore.toggleSpineCollapsed(false)"
      >
        <span>{{ goalStore.activeGoals.length }}</span>
      </button>

      <div class="rail-spacer" />

      <button
        type="button"
        class="rail-btn"
        title="归档目标"
        aria-label="归档目标"
        @click="goalStore.openArchiveDrawer()"
      >
        <Archive :size="15" :stroke-width="1.8" />
      </button>

      <button
        type="button"
        class="rail-btn"
        :title="themeStore.isDark ? '切换浅色纸面' : '切换深色墨炭'"
        aria-label="切换明暗主题"
        @click="themeStore.toggleTheme()"
      >
        <Sun v-if="themeStore.isDark" :size="15" :stroke-width="1.8" />
        <Moon v-else :size="15" :stroke-width="1.8" />
      </button>

      <button
        type="button"
        class="rail-btn"
        title="导出与备份"
        aria-label="导出与备份"
        @click="emit('openExport')"
      >
        <Download :size="15" :stroke-width="1.8" />
      </button>

      <button
        type="button"
        class="rail-btn settings-btn"
        title="设置"
        aria-label="设置"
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
  z-index: 30;
  width: 256px;
  flex-shrink: 0;
  height: 100%;
  background: var(--bg-rail);
  border-right: 1px solid var(--border-hairline);
  transition: width 0.36s var(--ease-fluid);
  user-select: none;
  -webkit-user-select: none;
}

.editorial-spine.is-collapsed {
  width: 56px;
}

.spine-expanded-layer {
  position: absolute;
  inset: 0;
  width: 256px;
  display: flex;
  flex-direction: column;
  padding: 20px 16px 12px;
  opacity: 1;
  transform: translateX(0);
  transition: opacity 0.24s var(--ease-fluid), transform 0.32s var(--ease-fluid);
}

.editorial-spine.is-collapsed .spine-expanded-layer {
  opacity: 0;
  transform: translateX(-14px);
  pointer-events: none;
}

.spine-collapsed-layer {
  position: absolute;
  inset: 0;
  width: 56px;
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 14px 0 12px;
  gap: 10px;
  opacity: 0;
  transform: translateX(-8px);
  pointer-events: none;
  transition: opacity 0.24s var(--ease-fluid), transform 0.32s var(--ease-fluid);
}

.editorial-spine.is-collapsed .spine-collapsed-layer {
  opacity: 1;
  transform: translateX(0);
  pointer-events: auto;
}

/* Top Masthead */
.spine-top-bar {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 20px;
  flex-shrink: 0;
}

.masthead {
  display: flex;
  align-items: flex-end;
  gap: 11px;
  border: none;
  background: transparent;
  padding: 0;
  text-align: left;
}

.masthead:hover .masthead-day {
  color: var(--seal);
}

.masthead-day {
  font-family: var(--font-display);
  font-size: 50px;
  line-height: 0.84;
  font-weight: 400;
  letter-spacing: -0.025em;
  color: var(--text-ink);
  transition: color 0.16s ease;
}

.masthead-meta {
  display: flex;
  flex-direction: column;
  gap: 2px;
  padding-bottom: 2px;
}

.masthead-weekday {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 13px;
  font-weight: 600;
  color: var(--text-ink);
}

.seal-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--seal);
}

.masthead-month {
  font-size: 11px;
  color: var(--text-tertiary);
  white-space: nowrap;
}

/* Middle scrollable section: Mini calendar + Goals */
.spine-scroll-area {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 22px;
  padding-right: 2px;
  margin-right: -2px;
}

/* Goals section & drop zone */
.goals-section {
  display: flex;
  flex-direction: column;
  padding: 8px;
  margin: -8px;
  border-radius: 10px;
  border: 1.5px dashed transparent;
  transition: background-color 0.18s ease, border-color 0.18s ease;
}

.goals-section.is-drop-over {
  background: var(--warning-soft);
  border-color: var(--warning);
}

.goals-drop-banner {
  margin-bottom: 8px;
  padding: 6px 8px;
  border-radius: 7px;
  background: var(--bg-surface-raised);
  border: 1px solid var(--warning-border);
  color: var(--warning);
  font-size: 11.5px;
  font-weight: 500;
  text-align: center;
}

.goals-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 8px;
}

.goals-title-wrap {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.goals-heading {
  font-size: 11px;
  letter-spacing: 0.08em;
  color: var(--text-tertiary);
  font-weight: 500;
}

.goals-count {
  font-size: 11px;
  color: var(--text-muted);
}

.archive-trigger {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: none;
  background: transparent;
  color: var(--text-tertiary);
  font-size: 11px;
  padding: 2px 5px;
  border-radius: 5px;
}

.archive-trigger:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.archive-badge {
  color: var(--text-muted);
}

.goals-list {
  display: flex;
  flex-direction: column;
}

.goals-empty {
  padding: 12px 2px;
  font-size: 12px;
  color: var(--text-tertiary);
  line-height: 1.5;
}

.goal-quick-add {
  display: flex;
  align-items: center;
  gap: 6px;
  margin-top: 6px;
  padding: 7px 2px 4px;
  border-top: 1px dashed var(--border-strong);
}

.quick-add-icon {
  color: var(--text-tertiary);
  flex-shrink: 0;
}

.quick-add-input {
  flex: 1;
  min-width: 0;
  border: none;
  outline: none;
  background: transparent;
  font-size: 12.5px;
  color: var(--text-primary);
}

.quick-add-input::placeholder {
  color: var(--text-placeholder);
}

/* Footer */
.spine-footer {
  margin-top: 10px;
  padding-top: 10px;
  border-top: 1px solid var(--border-hairline);
  display: flex;
  flex-direction: column;
  gap: 8px;
  flex-shrink: 0;
}

.update-banner {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  width: 100%;
  padding: 6px 9px;
  border-radius: 8px;
  border: 1px solid var(--accent-border);
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11.5px;
  font-weight: 500;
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

.sync-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  height: 28px;
  padding: 0 8px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 12px;
  max-width: 132px;
  transition: background-color 0.14s ease, color 0.14s ease;
}

.sync-pill:hover,
.sync-pill.is-open {
  background: var(--bg-hover);
  color: var(--text-ink);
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
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--success);
  box-shadow: 0 0 0 3px var(--success-soft);
  flex-shrink: 0;
}

.sync-dot.is-pending {
  background: var(--warning);
  box-shadow: 0 0 0 3px var(--warning-soft);
}

.sync-pill.state-error,
.sync-pill.state-auth_expired {
  color: var(--seal);
}

.sync-text {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.spine-sync-popover-anchor {
  position: absolute;
  left: 0;
  bottom: calc(100% + 10px);
  z-index: 60;
}

.footer-icon-group {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.spine-icon-btn,
.rail-btn {
  position: relative;
  width: 28px;
  height: 28px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: background-color 0.14s ease, color 0.14s ease;
}

.spine-icon-btn:hover,
.rail-btn:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.settings-dot {
  position: absolute;
  top: 5px;
  right: 5px;
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--seal);
}

.rail-date-badge {
  width: 34px;
  height: 34px;
  border-radius: 10px;
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface);
  color: var(--seal);
  font-family: var(--font-display);
  font-size: 16px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.rail-goal-count {
  width: 28px;
  height: 28px;
  border-radius: 8px;
  border: 1px dashed var(--border-strong);
  background: transparent;
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 600;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.rail-goal-count:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.rail-spacer {
  flex: 1;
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
