<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import {
  ChevronLeft,
  ChevronRight,
  Columns3,
  HelpCircle,
} from 'lucide-vue-next';
import DayView from '@/components/DayView.vue';
import EditorialSpine from '@/components/EditorialSpine.vue';
import ExportModal from '@/components/ExportModal.vue';
import FirstSyncModal from '@/components/FirstSyncModal.vue';
import GoalArchiveDrawer from '@/components/GoalArchiveDrawer.vue';
import QuickCaptureIsland from '@/components/QuickCaptureIsland.vue';
import SettingsModal from '@/components/SettingsModal.vue';
import UndoToast from '@/components/UndoToast.vue';
import WeekView from '@/components/WeekView.vue';
import { formatFullDayLabel, formatWeekRangeLabel, todayStr } from '@/core/dateUtils';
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
const unlistenFns: Array<() => void> = [];

const periodLabel = computed(() => {
  if (store.viewMode === 'week') {
    return formatWeekRangeLabel(store.currentWeekStart);
  }
  return formatFullDayLabel(store.selectedDate);
});

const isAtToday = computed(() => {
  const today = todayStr();
  if (store.viewMode === 'week') {
    return store.weekDays.some((d) => d.date === today);
  }
  return store.selectedDate === today;
});

function handleWindowFocus(): void {
  void sync.notifyWindowFocused();
}

function handleOutsideClick(e: MouseEvent): void {
  const target = e.target as Node | null;
  if (showSyntaxGuide.value && syntaxWrapRef.value && target && !syntaxWrapRef.value.contains(target)) {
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

  if (!isTyping && (e.metaKey || e.ctrlKey)) {
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      store.stepPrev();
    } else if (e.key === 'ArrowRight') {
      e.preventDefault();
      store.stepNext();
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
  window.addEventListener('keydown', handleGlobalKeydown);
  window.addEventListener('focus', handleWindowFocus);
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
      const unlistenSyncStatus = await listen<SyncStatusSnapshot>('sync-status-changed', (event) => {
        if (event.payload) {
          sync.applyStatusUpdate(event.payload);
        }
      });
      const unlistenAuthState = await listen<SyncStatusSnapshot>('auth-state-changed', (event) => {
        if (event.payload) {
          sync.applyStatusUpdate(event.payload);
        }
      });
      const unlistenSyncData = await listen<SyncDataUpdatedPayload>('sync-data-updated', (event) => {
        void sync.handleRemoteDataUpdated(event.payload);
      });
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
  window.removeEventListener('keydown', handleGlobalKeydown);
  window.removeEventListener('focus', handleWindowFocus);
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
      <header class="canvas-utility-bar">
        <div class="utility-left">
          <div class="nav-stepper">
            <button
              type="button"
              class="stepper-btn"
              title="上一周期"
              @click="store.stepPrev()"
            >
              <ChevronLeft :size="14" :stroke-width="2" />
            </button>
            <span class="period-label tabular-nums">{{ periodLabel }}</span>
            <button
              type="button"
              class="stepper-btn"
              :disabled="!store.canStepNext"
              title="下一周期"
              @click="store.stepNext()"
            >
              <ChevronRight :size="14" :stroke-width="2" />
            </button>
          </div>

          <button
            type="button"
            class="btn today-btn"
            :class="{ 'is-active': isAtToday }"
            @click="store.goToday()"
          >
            今天
          </button>
        </div>

        <div class="utility-right">
          <button
            v-if="store.viewMode === 'week'"
            type="button"
            class="btn weekend-toggle-btn"
            :class="{ 'is-collapsed': store.hideWeekends }"
            :title="store.hideWeekends ? '当前 5 天工作日，点击显示 7 天' : '当前 7 天，点击切换 5 天'"
            @click="store.toggleHideWeekends()"
          >
            <Columns3 :size="13.5" :stroke-width="1.8" />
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
                <span class="pop-extra">支持 10.30-11.30 / 跨天拖拽</span>
              </div>
              <div class="pop-item">
                <span class="pop-tag memo">备忘</span>
                <code>- 开会 @9:00</code>
                <span class="pop-extra">脱离输入框后展示为 ·，@时间可选</span>
              </div>
              <div class="pop-item">
                <span class="pop-tag focus">目标</span>
                <code>目标：标题 0/3 @月底前</code>
                <span class="pop-extra">底部速记岛按 / 键随时呼出</span>
              </div>
              <div class="pop-tip">点击列切换焦点 · 双击编辑 · 拖拽跨天调度</div>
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

.canvas-utility-bar {
  position: relative;
  z-index: 20;
  height: 44px;
  padding: 0 20px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  background: rgba(246, 245, 241, 0.86);
  backdrop-filter: saturate(180%) blur(12px);
  -webkit-backdrop-filter: saturate(180%) blur(12px);
  border-bottom: 1px solid var(--border-subtle);
  flex-shrink: 0;
  user-select: none;
}

.utility-left,
.utility-right {
  display: flex;
  align-items: center;
  gap: 8px;
}

.nav-stepper {
  display: inline-flex;
  align-items: center;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-sm);
  height: 28px;
  padding: 0 2px;
}

.stepper-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 24px;
  height: 24px;
  border: none;
  border-radius: var(--radius-xs);
  background: transparent;
  color: var(--text-secondary);
  cursor: pointer;
}

.stepper-btn:hover:not(:disabled) {
  background: var(--bg-hover);
  color: var(--text-primary);
}

.stepper-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}

.period-label {
  padding: 0 8px;
  font-size: var(--text-base);
  font-weight: var(--weight-medium);
  color: var(--text-primary);
  min-width: 126px;
  text-align: center;
}

.today-btn.is-active,
.weekend-toggle-btn.is-collapsed {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  color: var(--accent);
}

.segmented {
  display: inline-flex;
  align-items: center;
  padding: 2px;
  background: var(--bg-muted);
  border-radius: var(--radius-sm);
  border: 1px solid var(--border-subtle);
}

.seg-item {
  height: 24px;
  padding: 0 11px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--text-secondary);
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
  cursor: pointer;
  transition: all 0.14s ease;
}

.seg-item.active {
  background: var(--bg-surface);
  color: var(--text-primary);
  box-shadow: var(--shadow-xs);
  font-weight: var(--weight-semibold);
}

.syntax-wrap {
  position: relative;
}

.help-btn {
  width: 28px;
  height: 28px;
  border-radius: var(--radius-sm);
}

.help-btn.is-active {
  background: var(--accent-soft);
  color: var(--accent);
}

.syntax-popover {
  position: absolute;
  top: calc(100% + 8px);
  right: 0;
  width: 318px;
  padding: 12px 14px;
  background: var(--bg-surface);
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
  border: 1px solid var(--accent-border);
}

.pop-tag.memo {
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.pop-tag.focus {
  background: var(--warning-soft);
  color: var(--warning);
  border: 1px solid var(--warning-border);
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

.pop-tip {
  padding-top: 6px;
  border-top: 1px solid var(--border-subtle);
  font-size: 11px;
  color: var(--text-tertiary);
}

.app-main {
  position: relative;
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
</style>
