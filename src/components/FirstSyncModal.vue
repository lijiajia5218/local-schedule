<script setup lang="ts">
import { computed } from 'vue';
import {
  AlertTriangle,
  Cloud,
  DownloadCloud,
  GitMerge,
  HardDrive,
  ShieldCheck,
  UploadCloud,
  X,
} from 'lucide-vue-next';
import { useSyncStore } from '@/stores/syncStore';
import type { FirstSyncStrategy } from '@/types/sync';

const sync = useSyncStore();
const probe = computed(() => sync.firstSyncProbe);

const remoteTimeLabel = computed(() => {
  const raw = probe.value?.remoteModifiedAt;
  if (!raw) return '暂无云端快照';
  const ts = Date.parse(raw);
  if (Number.isNaN(ts)) return raw;
  return new Date(ts).toLocaleString('zh-CN');
});

async function choose(strategy: FirstSyncStrategy): Promise<void> {
  await sync.confirmFirstSync(strategy);
}
</script>

<template>
  <div
    v-if="probe"
    class="modal-backdrop"
    @click.self="sync.dismissFirstSyncModal()"
  >
    <div class="modal-card" role="dialog" aria-modal="true" aria-label="首次云盘同步策略">
      <header class="modal-header">
        <div>
          <h2 class="modal-title">选择首次同步策略</h2>
          <p class="modal-subtitle">
            正在绑定 Google 账号：{{ sync.status.account?.email }}
          </p>
        </div>
        <button
          type="button"
          class="icon-btn"
          :disabled="sync.firstSyncBusy"
          title="暂不同步"
          @click="sync.dismissFirstSyncModal()"
        >
          <X :size="16" />
        </button>
      </header>

      <div class="modal-body">
        <div v-if="probe.switchedAccount" class="switch-warn">
          <AlertTriangle :size="16" />
          <div>
            <strong>检测到切换至新的 Google 账号</strong>
            <p>
              当前本地数据库保留着上一账号期间的日程记录。请确认是否将这些本地日程并入新账号，或先以新账号云端数据替换本地。
            </p>
          </div>
        </div>

        <div class="overview-grid">
          <div class="overview-card">
            <div class="ov-head">
              <HardDrive :size="14" />
              <span>本机 SQLite 数据</span>
            </div>
            <div class="ov-counts tabular-nums">
              <div>周重点：<strong>{{ probe.localCounts.weeklyFocus }}</strong></div>
              <div>日待办：<strong>{{ probe.localCounts.dailyTask }}</strong></div>
              <div>日备忘：<strong>{{ probe.localCounts.dailyMemo }}</strong></div>
              <div>跨周目标：<strong>{{ probe.localCounts.persistentGoal ?? 0 }}</strong></div>
            </div>
          </div>

          <div class="overview-card">
            <div class="ov-head">
              <Cloud :size="14" />
              <span>Google 云盘快照</span>
            </div>
            <div v-if="probe.remoteCounts" class="ov-counts tabular-nums">
              <div>周重点：<strong>{{ probe.remoteCounts.weeklyFocus }}</strong></div>
              <div>日待办：<strong>{{ probe.remoteCounts.dailyTask }}</strong></div>
              <div>日备忘：<strong>{{ probe.remoteCounts.dailyMemo }}</strong></div>
              <div>跨周目标：<strong>{{ probe.remoteCounts.persistentGoal ?? 0 }}</strong></div>
            </div>
            <div v-else class="ov-empty">云盘暂无历史快照</div>
            <div class="ov-time">最近更新：{{ remoteTimeLabel }}</div>
          </div>
        </div>

        <div class="strategy-list">
          <button
            type="button"
            class="strategy-item recommended"
            :disabled="sync.firstSyncBusy"
            @click="choose('merge')"
          >
            <GitMerge :size="17" class="st-icon" />
            <div class="st-body">
              <div class="st-title">
                智能合并两端日程
                <span class="rec-tag">推荐</span>
              </div>
              <div class="st-desc">
                保留双方所有不冲突条目；同一条目以较新的修改时间（UTC）为准自动合并。
              </div>
            </div>
          </button>

          <button
            type="button"
            class="strategy-item"
            :disabled="sync.firstSyncBusy || !probe.hasRemoteData"
            @click="choose('prefer_remote')"
          >
            <DownloadCloud :size="17" class="st-icon" />
            <div class="st-body">
              <div class="st-title">以云端覆盖本地</div>
              <div class="st-desc">
                清空当前本机日程并替换为 Google 云盘快照（执行前会自动留存本地安全备份）。
              </div>
            </div>
          </button>

          <button
            type="button"
            class="strategy-item"
            :disabled="sync.firstSyncBusy"
            @click="choose('prefer_local')"
          >
            <UploadCloud :size="17" class="st-icon" />
            <div class="st-body">
              <div class="st-title">以本地覆盖云端</div>
              <div class="st-desc">
                保留当前本机全部日程，并将其直接上传覆盖 Google 云盘中的历史快照。
              </div>
            </div>
          </button>
        </div>

        <div class="safety-note">
          <ShieldCheck :size="14" />
          <span>
            安全保障：无论选择哪种策略，写入前都会在本地 <code>backups/</code> 目录自动生成一份 <code>pre-sync-*.json</code> 安全备份。
          </span>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.modal-backdrop {
  position: fixed;
  inset: 0;
  z-index: 60;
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
  max-width: 560px;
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
  font-size: 12px;
  color: var(--text-tertiary);
}

.modal-body {
  padding: 16px 20px 20px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.switch-warn {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 12px;
  border-radius: var(--radius-md);
  background: var(--warning-soft);
  border: 1px solid var(--warning-border);
  color: var(--warning);
  font-size: 12px;
  line-height: 1.45;
}

.switch-warn strong {
  display: block;
  margin-bottom: 2px;
}

.switch-warn p {
  margin: 0;
  color: var(--text-secondary);
}

.overview-grid {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 10px;
}

.overview-card {
  padding: 11px 13px;
  border-radius: var(--radius-md);
  background: var(--bg-surface-subtle);
  border: 1px solid var(--border-hairline);
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.ov-head {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
  color: var(--text-primary);
}

.ov-counts {
  display: flex;
  flex-direction: column;
  gap: 3px;
  font-size: 12px;
  color: var(--text-secondary);
}

.ov-empty {
  font-size: 12px;
  color: var(--text-tertiary);
}

.ov-time {
  font-size: 11px;
  color: var(--text-tertiary);
}

.strategy-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.strategy-item {
  width: 100%;
  text-align: left;
  padding: 11px 13px;
  border-radius: var(--radius-md);
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface);
  display: flex;
  align-items: flex-start;
  gap: 11px;
  cursor: pointer;
  transition: border-color 0.14s ease, background-color 0.14s ease;
}

.strategy-item:hover:not(:disabled) {
  border-color: var(--accent-border);
  background: var(--bg-surface-subtle);
}

.strategy-item.recommended {
  border-color: var(--accent-border);
  background: var(--accent-soft);
}

.strategy-item.recommended:hover:not(:disabled) {
  background: var(--accent-soft);
  border-color: var(--accent);
}

.strategy-item:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.st-icon {
  color: var(--accent);
  flex-shrink: 0;
  margin-top: 2px;
}

.st-title {
  display: flex;
  align-items: center;
  gap: 6px;
  font-size: var(--text-base);
  font-weight: var(--weight-semibold);
  color: var(--text-primary);
}

.rec-tag {
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  padding: 1px 6px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  color: var(--bg-surface-raised);
}

.st-desc {
  margin-top: 3px;
  font-size: var(--text-sm);
  line-height: 1.45;
  color: var(--text-secondary);
}

.safety-note {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  font-size: var(--text-sm);
  line-height: 1.45;
  color: var(--text-tertiary);
}

.safety-note code {
  font-family: var(--font-mono);
  background: var(--bg-muted);
  padding: 0 4px;
  border-radius: var(--radius-xs);
  color: var(--text-secondary);
}
</style>
