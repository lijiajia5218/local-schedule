<script setup lang="ts">
import { computed } from 'vue';
import { RotateCcw, Trash2, X } from 'lucide-vue-next';
import { formatGoalDuration } from '@/core/goalParser';
import { useGoalStore } from '@/stores/goalStore';
import type { GoalStatus, PersistentGoal } from '@/types/schedule';

const goalStore = useGoalStore();

const tabs: Array<{ key: Exclude<GoalStatus, 'active'>; label: string }> = [
  { key: 'paused', label: '暂搁' },
  { key: 'done', label: '已完成' },
  { key: 'dropped', label: '已放弃' },
];

const tabCounts = computed(() => ({
  paused: goalStore.pausedGoals.length,
  done: goalStore.doneGoals.length,
  dropped: goalStore.droppedGoals.length,
}));

const visibleItems = computed<PersistentGoal[]>(() => {
  if (goalStore.archiveTab === 'paused') return goalStore.pausedGoals;
  if (goalStore.archiveTab === 'done') return goalStore.doneGoals;
  return goalStore.droppedGoals;
});

function formatClosedDate(iso: string | null): string {
  if (!iso) return '';
  return iso.slice(0, 10);
}
</script>

<template>
  <div
    class="drawer-layer"
    :class="{ 'is-open': goalStore.showArchiveDrawer }"
    :aria-hidden="!goalStore.showArchiveDrawer"
  >
    <div class="drawer-backdrop" @click="goalStore.closeArchiveDrawer()" />

    <aside class="archive-drawer" role="dialog" aria-label="跨周目标归档">
      <header class="drawer-header">
        <div>
          <h2 class="drawer-title">跨周目标归档</h2>
          <p class="drawer-subtitle">暂搁、已完成与已放弃的目标均可随时恢复</p>
        </div>
        <button
          type="button"
          class="close-btn"
          aria-label="关闭归档抽屉"
          @click="goalStore.closeArchiveDrawer()"
        >
          <X :size="16" />
        </button>
      </header>

      <div class="drawer-tabs" role="tablist">
        <button
          v-for="tab in tabs"
          :key="tab.key"
          type="button"
          role="tab"
          :aria-selected="goalStore.archiveTab === tab.key"
          class="drawer-tab"
          :class="{ 'is-active': goalStore.archiveTab === tab.key }"
          @click="goalStore.archiveTab = tab.key"
        >
          <span>{{ tab.label }}</span>
          <span class="tab-count tabular-nums">{{ tabCounts[tab.key] }}</span>
        </button>
      </div>

      <div class="drawer-body">
        <div v-if="visibleItems.length === 0" class="drawer-empty">
          当前分类下暂无目标记录。
        </div>

        <article v-for="goal in visibleItems" :key="goal.id" class="archive-item">
          <div class="item-main">
            <div class="item-title">{{ goal.title }}</div>
            <div class="item-meta tabular-nums">
              <span v-if="goal.totalSteps != null && goal.currentStep != null">
                {{ goal.currentStep }}/{{ goal.totalSteps }} ·
              </span>
              <span v-if="goal.targetText">{{ goal.targetText }} · </span>
              <span>{{ formatGoalDuration(goal.startedAt || goal.createdAt, goal.closedAt).label }}</span>
              <span v-if="goal.closedAt"> · 归档于 {{ formatClosedDate(goal.closedAt) }}</span>
            </div>
            <p v-if="goal.note" class="item-note">{{ goal.note }}</p>
          </div>

          <div class="item-actions">
            <button
              type="button"
              class="action-btn is-restore"
              @click="goalStore.transitionStatus(goal, 'active')"
            >
              <RotateCcw :size="12.5" />
              <span>恢复进行</span>
            </button>
            <button
              type="button"
              class="action-btn is-delete"
              @click="goalStore.deleteGoalPermanently(goal)"
            >
              <Trash2 :size="12.5" />
              <span>删除</span>
            </button>
          </div>
        </article>
      </div>
    </aside>
  </div>
</template>

<style scoped>
.drawer-layer {
  position: fixed;
  inset: 0;
  z-index: 55;
  pointer-events: none;
}

.drawer-layer.is-open {
  pointer-events: auto;
}

.drawer-backdrop {
  position: absolute;
  inset: 0;
  background: var(--backdrop-scrim);
  opacity: 0;
  transition: opacity 0.3s ease;
}

.drawer-layer.is-open .drawer-backdrop {
  opacity: 1;
}

.archive-drawer {
  position: absolute;
  top: 0;
  right: 0;
  bottom: 0;
  width: 390px;
  max-width: 92vw;
  background: var(--bg-canvas);
  border-left: 1px solid var(--border-hairline);
  box-shadow: var(--shadow-lg);
  display: flex;
  flex-direction: column;
  transform: translateX(100%);
  transition: transform 0.36s var(--ease-fluid);
}

.drawer-layer.is-open .archive-drawer {
  transform: translateX(0);
}

.drawer-header {
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
  padding: 20px 20px 14px;
  border-bottom: 1px solid var(--border-hairline);
}

.drawer-title {
  margin: 0;
  font-size: 16px;
  font-weight: 600;
  color: var(--text-primary);
}

.drawer-subtitle {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--text-tertiary);
}

.close-btn {
  width: 30px;
  height: 30px;
  border: none;
  border-radius: 7px;
  background: transparent;
  color: var(--text-secondary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
}

.close-btn:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}

.drawer-tabs {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
  padding: 12px 20px;
  border-bottom: 1px solid var(--border-subtle);
}

.drawer-tab {
  height: 32px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--text-secondary);
  font-size: 12.5px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  cursor: pointer;
  transition: all 0.16s ease;
}

.drawer-tab:hover:not(.is-active) {
  background: var(--bg-hover);
}

.drawer-tab.is-active {
  background: var(--bg-surface-raised);
  border-color: var(--border-hairline);
  color: var(--accent);
  font-weight: 600;
  box-shadow: var(--shadow-xs);
}

.tab-count {
  font-size: 11px;
  color: var(--text-tertiary);
}

.drawer-body {
  flex: 1;
  overflow-y: auto;
  padding: 16px 20px 24px;
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.drawer-empty {
  padding: 36px 16px;
  text-align: center;
  font-size: 13px;
  color: var(--text-tertiary);
}

.archive-item {
  padding: 13px 14px;
  border-radius: 10px;
  background: var(--bg-surface-raised);
  border: 1px solid var(--border-hairline);
  display: flex;
  flex-direction: column;
  gap: 10px;
}

.item-title {
  font-size: 13.5px;
  font-weight: 500;
  color: var(--text-primary);
  line-height: 1.4;
}

.item-meta {
  margin-top: 3px;
  font-size: 11.5px;
  color: var(--text-tertiary);
}

.item-note {
  margin: 6px 0 0;
  font-size: 12px;
  line-height: 1.45;
  color: var(--text-secondary);
}

.item-actions {
  display: flex;
  align-items: center;
  justify-content: flex-end;
  gap: 8px;
}

.action-btn {
  height: 27px;
  padding: 0 10px;
  border-radius: 6px;
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface-subtle);
  color: var(--text-secondary);
  font-size: 12px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  cursor: pointer;
  transition: all 0.14s ease;
}

.action-btn.is-restore:hover {
  background: var(--accent-soft);
  border-color: var(--accent-border);
  color: var(--accent);
}

.action-btn.is-delete:hover {
  background: var(--danger-soft);
  border-color: var(--danger-border);
  color: var(--danger);
}
</style>
