<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { ChevronLeft, ChevronRight, Columns3, HelpCircle } from 'lucide-vue-next';
import DayView from '@/components/DayView.vue';
import EditorialSpine from '@/components/EditorialSpine.vue';
import ExportModal from '@/components/ExportModal.vue';
import FirstSyncModal from '@/components/FirstSyncModal.vue';
import GoalArchiveDrawer from '@/components/GoalArchiveDrawer.vue';
import QuickCaptureIsland from '@/components/QuickCaptureIsland.vue';
import SettingsModal from '@/components/SettingsModal.vue';
import UndoToast from '@/components/UndoToast.vue';
import WeekView from '@/components/WeekView.vue';
import {
  formatFullDayLabel,
  formatWeekEditorialTitle,
  getIsoWeekNumber,
  parseLocalDate,
  weekStartOf,
} from '@/core/dateUtils';
import { isTauriRuntime } from '@/services/scheduleApi';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import { useSyncStore } from '@/stores/syncStore';
import { useUpdaterStore } from '@/stores/updaterStore';
import type { SyncDataUpdatedPayload, SyncStatusSnapshot } from '@/types/sync';

interface DueMemoReminderPayload {
  memoId: string;
  memoDate: string;
  reminderTime: string;
  content: string;
  leadMinutes: number;
}

const store = useScheduleStore();
const goalStore = useGoalStore();
const sync = useSyncStore();
const updater = useUpdaterStore();

const showExportModal = ref(false);
const showSettingsModal = ref(false);
const showSyntaxGuide = ref(false);
const syntaxWrapRef = ref<HTMLElement | null>(null);
let updateCheckTimer: ReturnType<typeof setTimeout> | null = null;
let todayCheckTimer: ReturnType<typeof setInterval> | null = null;
const unlistenFns: Array<() => void> = [];

const weekTitleParts = computed(() => formatWeekEditorialTitle(store.currentWeekStart));

const periodEyebrow = computed(() => {
  const today = store.today;
  const currentWs = weekStartOf(today);
  if (store.viewMode === 'week') {
    const isoW = getIsoWeekNumber(store.currentWeekStart);
    const diffDays = Math.round(
      (parseLocalDate(store.currentWeekStart).getTime() - parseLocalDate(currentWs).getTime()) /
        86_400_000
    );
    const diffWeeks = Math.round(diffDays / 7);
    let rel = '本周';
    if (diffWeeks === -1) rel = '上周';
    else if (diffWeeks === 1) rel = '下周';
    else if (diffWeeks < -1) rel = `${Math.abs(diffWeeks)} 周前`;
    else if (diffWeeks > 1) rel = `${diffWeeks} 周后`;
    const prefix = weekTitleParts.value.yearPrefix ? `${weekTitleParts.value.yearPrefix} · ` : '';
    return `${prefix}WEEK ${isoW} · ${rel}`;
  }
  const isoW = getIsoWeekNumber(store.selectedDate);
  const rel = store.selectedDate === today ? '今天' : store.selectedDate;
  return `WEEK ${isoW} · ${rel}`;
});

const dayFullTitle = computed(() => formatFullDayLabel(store.selectedDate));

const isAtToday = computed(() => {
  const today = store.today;
  if (store.viewMode === 'week') {
    return store.weekDays.some((d) => d.date === today);
  }
  return store.selectedDate === today;
});

function focusQuickCapture(): void {
  store.triggerCapturePrefill('', store.selectedDate);
}

function handleWindowFocus(): void {
  store.refreshToday();
  void sync.notifyWindowFocused();
}

function handleVisibilityChange(): void {
  if (typeof document !== 'undefined' && document.visibilityState === 'visible') {
    store.refreshToday();
  }
}

function handleOutsideClick(e: MouseEvent): void {
  const target = e.target as Node | null;
  if (
    showSyntaxGuide.value &&
    syntaxWrapRef.value &&
    target &&
    !syntaxWrapRef.value.contains(target)
  ) {
    showSyntaxGuide.value = false;
  }
}

function handleGlobalKeydown(e: KeyboardEvent): void {
  if (e.key === 'Escape') {
    if (goalStore.showArchiveDrawer) {
      goalStore.closeArchiveDrawer();
      return;
    }
    if (sync.showFirstSyncModal) {
      sync.dismissFirstSyncModal();
      return;
    }
    if (showExportModal.value) {
      showExportModal.value = false;
      return;
    }
    if (showSettingsModal.value) {
      showSettingsModal.value = false;
      return;
    }
    if (showSyntaxGuide.value) {
      showSyntaxGuide.value = false;
      return;
    }
  }

  const target = e.target as HTMLElement | null;
  const isTyping =
    target &&
    (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable);

  const hasOverlay =
    goalStore.showArchiveDrawer ||
    sync.showFirstSyncModal ||
    showExportModal.value ||
    showSettingsModal.value;

  if (!isTyping && !hasOverlay && (e.metaKey || e.ctrlKey) && !e.shiftKey && !e.altKey) {
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      void store.stepPrev();
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      void store.stepNext();
    }
  }
}

onMounted(async () => {
  store.init();
  goalStore.loadGoals();
  sync.init();
  updater.ensureCurrentVersion();

  updateCheckTimer = setTimeout(() => {
    updater.checkForUpdates({ silent: true });
  }, 3000);
  todayCheckTimer = setInterval(() => {
    store.refreshToday();
  }, 60_000);
  window.addEventListener('keydown', handleGlobalKeydown);
  window.addEventListener('focus', handleWindowFocus);
  document.addEventListener('visibilitychange', handleVisibilityChange);
  document.addEventListener('click', handleOutsideClick);

  if (isTauriRuntime()) {
    try {
      const { listen } = await import('@tauri-apps/api/event');
      const unlistenReminder = await listen<DueMemoReminderPayload>('memo-reminder', (event) => {
        const p = event.payload;
        if (!p) return;
        const prefix =
          p.leadMinutes === 0
            ? `⏰ 备忘提醒 (${p.reminderTime})`
            : `⏰ 备忘即将开始 (${p.reminderTime})`;
        store.pushToast(`${prefix}：${p.content}`, 'info');
      });
      const unlistenUpdate = await listen('tray-check-update', () => {
        showSettingsModal.value = true;
        updater.checkForUpdates({ silent: false });
      });
      const unlistenSyncStatus = await listen<SyncStatusSnapshot>(
        'sync-status-changed',
        (event) => {
          if (event.payload) {
            sync.applyStatusUpdate(event.payload);
          }
        }
      );
      const unlistenAuthState = await listen<SyncStatusSnapshot>('auth-state-changed', (event) => {
        if (event.payload) {
          sync.applyStatusUpdate(event.payload);
        }
      });
      const unlistenSyncData = await listen<SyncDataUpdatedPayload>(
        'sync-data-updated',
        (event) => {
          void sync.handleRemoteDataUpdated(event.payload);
        }
      );
      const unlistenTraySync = await listen('tray-sync-now', () => {
        if (sync.isSignedIn) {
          void sync.triggerSyncNow();
        } else {
          showSettingsModal.value = true;
          store.pushToast('请先登录 Google 账号以使用云盘同步', 'info');
        }
      });
      unlistenFns.push(
        unlistenReminder,
        unlistenUpdate,
        unlistenSyncStatus,
        unlistenAuthState,
        unlistenSyncData,
        unlistenTraySync
      );
    } catch {
      // ignore if event bridge is unavailable
    }
  }
});

onUnmounted(() => {
  if (updateCheckTimer) {
    clearTimeout(updateCheckTimer);
    updateCheckTimer = null;
  }
  if (todayCheckTimer) {
    clearInterval(todayCheckTimer);
    todayCheckTimer = null;
  }
  window.removeEventListener('keydown', handleGlobalKeydown);
  window.removeEventListener('focus', handleWindowFocus);
  document.removeEventListener('visibilitychange', handleVisibilityChange);
  document.removeEventListener('click', handleOutsideClick);
  while (unlistenFns.length > 0) {
    const unlisten = unlistenFns.pop();
    if (unlisten) unlisten();
  }
});
</script>

<template>
  <div class="app-shell">
    <EditorialSpine
      @open-export="showExportModal = true"
      @open-settings="showSettingsModal = true"
    />

    <div class="app-canvas">
      <header class="editorial-header">
        <div class="header-heading">
          <div class="header-eyebrow">{{ periodEyebrow }}</div>
          <h1 v-if="store.viewMode === 'week'" class="header-title tabular-nums">
            <span>{{ weekTitleParts.startText }}</span>
            <em class="title-dash">—</em>
            <span>{{ weekTitleParts.endText }}</span>
          </h1>
          <h1 v-else class="header-title tabular-nums">{{ dayFullTitle }}</h1>
        </div>

        <div class="header-controls">
          <div class="stepper-pair">
            <button
              type="button"
              class="stepper-btn"
              title="上一周期 (⌘←)"
              aria-label="上一周期"
              @click="store.stepPrev()"
            >
              <ChevronLeft :size="16" :stroke-width="1.9" />
            </button>
            <button
              type="button"
              class="stepper-btn"
              title="下一周期 (⌘→)"
              aria-label="下一周期"
              @click="store.stepNext()"
            >
              <ChevronRight :size="16" :stroke-width="1.9" />
            </button>
          </div>

          <button
            type="button"
            class="ghost-pill"
            :class="{ 'is-active': isAtToday }"
            @click="store.goToday()"
          >
            今天
          </button>

          <button
            v-if="store.viewMode === 'week'"
            type="button"
            class="ghost-pill"
            :class="{ 'is-active': !store.hideWeekends }"
            :title="store.hideWeekends ? '当前默认收起周末，点击展开 7 天' : '当前展示 7 天，点击默认收起周末'"
            @click="store.toggleHideWeekends()"
          >
            <Columns3 :size="13" :stroke-width="1.8" />
            <span>{{ store.hideWeekends ? '5天' : '7天' }}</span>
          </button>

          <div class="segmented" role="tablist" aria-label="视图切换">
            <button
              type="button"
              role="tab"
              :aria-selected="store.viewMode === 'week'"
              class="seg-item"
              :class="{ active: store.viewMode === 'week' }"
              @click="store.setViewMode('week')"
            >
              周
            </button>
            <button
              type="button"
              role="tab"
              :aria-selected="store.viewMode === 'day'"
              class="seg-item"
              :class="{ active: store.viewMode === 'day' }"
              @click="store.setViewMode('day')"
            >
              日
            </button>
          </div>

          <button type="button" class="ghost-pill capture-trigger" @click="focusQuickCapture()">
            <span>速记</span>
            <kbd>/</kbd>
          </button>

          <div ref="syntaxWrapRef" class="syntax-wrap">
            <button
              type="button"
              class="icon-btn help-btn"
              :class="{ 'is-active': showSyntaxGuide }"
              title="输入语法与快捷键"
              aria-label="输入语法与快捷键"
              @click.stop="showSyntaxGuide = !showSyntaxGuide"
            >
              <HelpCircle :size="15" :stroke-width="1.8" />
            </button>

            <div v-if="showSyntaxGuide" class="syntax-popover" role="dialog" aria-label="输入语法">
              <div class="pop-item">
                <span class="pop-tag task">待办</span>
                <code>【】9-10｜周会</code>
                <span class="pop-extra">支持 10.30-11.30 · 拖至月历跨周改期</span>
              </div>
              <div class="pop-item">
                <span class="pop-tag memo">备忘</span>
                <code>- 开会 @9:00</code>
                <span class="pop-extra">自动转为 ·，@时间定时提醒</span>
              </div>
              <div class="pop-item">
                <span class="pop-tag focus">目标</span>
                <code>目标：标题 0/3 @月底前</code>
                <span class="pop-extra">或直接将待办/周重点拖入左侧目标区</span>
              </div>
              <div class="pop-shortcuts">
                <span><kbd>双击</kbd> 原地编辑</span>
                <span><kbd>⏎</kbd> 续开新行</span>
                <span><kbd>⌘⏎</kbd> 切换完成</span>
                <span><kbd>↑↓</kbd> 换行</span>
                <span><kbd>⌥↑↓</kbd> 备忘排序</span>
                <span><kbd>⌘⇧←→</kbd> 整行改期</span>
              </div>
            </div>
          </div>
        </div>
      </header>

      <main class="app-main">
        <WeekView v-if="store.viewMode === 'week'" @open-export="showExportModal = true" />
        <DayView v-else />
        <QuickCaptureIsland />
      </main>
    </div>

    <GoalArchiveDrawer />
    <ExportModal v-if="showExportModal" @close="showExportModal = false" />
    <SettingsModal
      v-if="showSettingsModal"
      @close="showSettingsModal = false"
      @open-export="showExportModal = true"
    />
    <FirstSyncModal v-if="sync.showFirstSyncModal" />
    <UndoToast />
  </div>
</template>

<style scoped>
.app-shell {
  height: 100vh;
  width: 100%;
  display: flex;
  flex-direction: row;
  background: var(--bg-canvas);
  overflow: hidden;
}

.app-canvas {
  flex: 1;
  min-width: 0;
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--bg-canvas);
}

.editorial-header {
  position: relative;
  z-index: 20;
  display: flex;
  align-items: flex-end;
  justify-content: space-between;
  gap: 20px;
  padding: 20px 26px 14px;
  flex-shrink: 0;
  user-select: none;
}

.header-heading {
  min-width: 0;
}

.header-eyebrow {
  font-size: 11px;
  letter-spacing: 0.1em;
  color: var(--text-tertiary);
  margin-bottom: 4px;
}

.header-title {
  margin: 0;
  font-family: var(--font-display);
  font-size: 27px;
  font-weight: 400;
  letter-spacing: -0.015em;
  line-height: 1.1;
  color: var(--text-ink);
  white-space: nowrap;
}

.title-dash {
  font-style: normal;
  color: var(--text-tertiary);
  padding: 0 6px;
}

.header-controls {
  display: flex;
  align-items: center;
  gap: 7px;
  flex-shrink: 0;
}

.stepper-pair {
  display: inline-flex;
  align-items: center;
}

.stepper-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 28px;
  height: 28px;
  border: none;
  border-radius: 8px;
  background: transparent;
  color: var(--text-secondary);
  transition: background-color 0.14s ease, color 0.14s ease;
}

.stepper-btn:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.ghost-pill {
  height: 29px;
  padding: 0 11px;
  border-radius: 9px;
  border: 1px solid var(--border-strong);
  background: transparent;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  transition: border-color 0.14s ease, color 0.14s ease, background-color 0.14s ease;
}

.ghost-pill:hover {
  color: var(--text-ink);
  border-color: var(--text-muted);
  background: var(--bg-surface);
}

.ghost-pill.is-active {
  background: var(--bg-surface);
  color: var(--text-ink);
  border-color: var(--border-strong);
}

.capture-trigger kbd {
  font-family: var(--font-mono);
  font-size: 10px;
  color: var(--text-tertiary);
}

.segmented {
  display: inline-flex;
  align-items: center;
  padding: 2px;
  background: var(--bg-muted);
  border-radius: 9px;
}

.seg-item {
  height: 25px;
  padding: 0 11px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  transition: all 0.16s var(--ease-fluid);
}

.seg-item.active {
  background: var(--bg-surface-raised);
  color: var(--text-ink);
  box-shadow: var(--shadow-xs);
  font-weight: 600;
}

.syntax-wrap {
  position: relative;
}

.help-btn {
  width: 28px;
  height: 28px;
  border-radius: 8px;
}

.help-btn.is-active {
  background: var(--accent-soft);
  color: var(--accent);
}

.syntax-popover {
  position: absolute;
  top: calc(100% + 8px);
  right: 0;
  width: 348px;
  padding: 13px 14px;
  background: var(--bg-surface-raised);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-md);
  box-shadow: var(--shadow-lg);
  display: flex;
  flex-direction: column;
  gap: 8px;
  z-index: 50;
}

.pop-item {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
  font-size: 12px;
}

.pop-tag {
  flex-shrink: 0;
  padding: 1px 7px;
  border-radius: var(--radius-xs);
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
}

.pop-tag.task {
  background: var(--accent-soft);
  color: var(--accent);
}

.pop-tag.memo {
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.pop-tag.focus {
  background: var(--warning-soft);
  color: var(--warning);
}

.pop-item code {
  font-family: var(--font-mono);
  font-size: var(--text-sm);
  background: var(--bg-surface-subtle);
  border: 1px solid var(--border-subtle);
  padding: 1px 6px;
  border-radius: var(--radius-xs);
  color: var(--text-primary);
}

.pop-extra {
  font-size: 11px;
  color: var(--text-tertiary);
}

.pop-shortcuts {
  display: flex;
  flex-wrap: wrap;
  gap: 6px 10px;
  padding-top: 8px;
  border-top: 1px solid var(--border-subtle);
  font-size: 11px;
  color: var(--text-tertiary);
}

.pop-shortcuts kbd {
  font-family: var(--font-mono);
  font-size: 10px;
  padding: 0 4px;
  border: 1px solid var(--border-strong);
  border-radius: 4px;
  color: var(--text-secondary);
  margin-right: 2px;
}

.app-main {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

@media (max-width: 960px) {
  .editorial-header {
    padding: 14px 14px 10px;
    flex-wrap: wrap;
  }
  .header-title {
    font-size: 22px;
  }
}
</style>
