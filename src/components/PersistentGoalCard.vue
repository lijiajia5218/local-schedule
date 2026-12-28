<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { Check, ChevronDown, Minus, Pause, Plus, XCircle } from 'lucide-vue-next';
import { formatGoalDuration } from '@/core/goalParser';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { PersistentGoal } from '@/types/schedule';

const props = defineProps<{
  goal: PersistentGoal;
}>();

const goalStore = useGoalStore();
const scheduleStore = useScheduleStore();

const isExpanded = computed(() => goalStore.expandedGoalId === props.goal.id);
const isCompleting = computed(() => Boolean(goalStore.completingGoalIds[props.goal.id]));

const hasSteps = computed(
  () => props.goal.totalSteps != null && props.goal.currentStep != null && props.goal.totalSteps > 0
);

const usePips = computed(() => hasSteps.value && (props.goal.totalSteps ?? 0) <= 8);

const progressPct = computed(() => {
  if (!hasSteps.value) return 0;
  return Math.min(
    100,
    Math.max(0, Math.round(((props.goal.currentStep ?? 0) / (props.goal.totalSteps ?? 1)) * 100))
  );
});

const durationInfo = computed(() =>
  formatGoalDuration(props.goal.startedAt || props.goal.createdAt)
);

const draftTitle = ref(props.goal.title);
const draftTarget = ref(props.goal.targetText ?? '');
const draftNote = ref(props.goal.note ?? '');

watch(
  () => props.goal,
  (next) => {
    draftTitle.value = next.title;
    draftTarget.value = next.targetText ?? '';
    draftNote.value = next.note ?? '';
  },
  { deep: true }
);

async function commitMetaEdit(): Promise<void> {
  const nextTitle = draftTitle.value.trim() || props.goal.title;
  const nextTarget = draftTarget.value.trim() || null;
  const nextNote = draftNote.value.trim();
  if (
    nextTitle === props.goal.title &&
    nextTarget === props.goal.targetText &&
    nextNote === (props.goal.note ?? '')
  ) {
    draftTitle.value = props.goal.title;
    return;
  }
  await goalStore.saveGoal({
    id: props.goal.id,
    title: nextTitle,
    targetText: nextTarget,
    note: nextNote,
    currentStep: props.goal.currentStep,
    totalSteps: props.goal.totalSteps,
    status: props.goal.status,
    sortOrder: props.goal.sortOrder,
    startedAt: props.goal.startedAt,
  });
}

async function handlePipClick(index: number): Promise<void> {
  if (!hasSteps.value || isCompleting.value) return;
  const current = props.goal.currentStep ?? 0;
  const target = current === index + 1 ? index : index + 1;
  const delta = target - current;
  if (delta !== 0) {
    await goalStore.stepGoalProgress(props.goal, delta);
  }
}

async function handleQuickComplete(): Promise<void> {
  if (isCompleting.value) return;
  if (hasSteps.value) {
    await goalStore.stepGoalProgress(props.goal, 1);
  } else {
    await goalStore.transitionStatus(props.goal, 'done');
  }
}

async function enableProgressSteps(): Promise<void> {
  await goalStore.saveGoal({
    id: props.goal.id,
    title: props.goal.title,
    targetText: props.goal.targetText,
    note: props.goal.note,
    currentStep: 0,
    totalSteps: 3,
    status: props.goal.status,
    sortOrder: props.goal.sortOrder,
    startedAt: props.goal.startedAt,
  });
}

async function adjustTotalSteps(delta: number): Promise<void> {
  if (!hasSteps.value) return;
  const nextTotal = Math.max(1, Math.min(99, (props.goal.totalSteps ?? 3) + delta));
  const nextCurrent = Math.min(props.goal.currentStep ?? 0, nextTotal);
  await goalStore.saveGoal({
    id: props.goal.id,
    title: props.goal.title,
    targetText: props.goal.targetText,
    note: props.goal.note,
    currentStep: nextCurrent,
    totalSteps: nextTotal,
    status: props.goal.status,
    sortOrder: props.goal.sortOrder,
    startedAt: props.goal.startedAt,
  });
}

async function removeProgressSteps(): Promise<void> {
  await goalStore.saveGoal({
    id: props.goal.id,
    title: props.goal.title,
    targetText: props.goal.targetText,
    note: props.goal.note,
    currentStep: null,
    totalSteps: null,
    status: props.goal.status,
    sortOrder: props.goal.sortOrder,
    startedAt: props.goal.startedAt,
  });
}
</script>

<template>
  <article
    class="goal-item"
    :class="{
      'is-expanded': isExpanded,
      'is-completing': isCompleting,
    }"
  >
    <div class="goal-summary" @click="goalStore.toggleGoalAccordion(goal.id)">
      <div class="goal-top-row">
        <button
          v-if="!hasSteps"
          type="button"
          class="goal-check"
          :class="{ checked: isCompleting }"
          title="点击标记完成"
          aria-label="标记完成"
          @click.stop="handleQuickComplete()"
        >
          <Check :size="9.5" :stroke-width="3" />
        </button>

        <span class="goal-title">{{ goal.title }}</span>

        <ChevronDown
          :size="13"
          :stroke-width="1.8"
          class="expand-chevron"
          :class="{ 'is-open': isExpanded }"
        />
      </div>

      <div class="goal-meta-row">
        <div
          v-if="usePips"
          class="goal-pips"
          :title="`进度 ${goal.currentStep}/${goal.totalSteps}，点击调整`"
          @click.stop
        >
          <button
            v-for="n in goal.totalSteps ?? 0"
            :key="n"
            type="button"
            class="pip-btn"
            :class="{ 'is-on': n <= (goal.currentStep ?? 0) }"
            :aria-label="`设置进度为 ${n}/${goal.totalSteps}`"
            @click="handlePipClick(n - 1)"
          />
          <span class="pip-ratio tabular-nums">{{ goal.currentStep }}/{{ goal.totalSteps }}</span>
        </div>

        <button
          v-else-if="hasSteps"
          type="button"
          class="goal-bar-wrap"
          :title="`进度 ${goal.currentStep}/${goal.totalSteps}，点击 +1`"
          @click.stop="handleQuickComplete()"
        >
          <span class="goal-bar-track">
            <span class="goal-bar-fill" :style="{ width: `${progressPct}%` }" />
          </span>
          <span class="pip-ratio tabular-nums">{{ goal.currentStep }}/{{ goal.totalSteps }}</span>
        </button>

        <span
          v-else
          class="goal-duration"
          :class="{ 'is-stale': durationInfo.isStale }"
        >
          {{ durationInfo.label }}
        </span>

        <span v-if="goal.targetText" class="goal-due">@{{ goal.targetText }}</span>
      </div>
    </div>

    <div class="goal-drawer-wrap" :class="{ 'is-open': isExpanded }">
      <div class="goal-drawer-inner">
        <div class="goal-drawer-body">
          <div class="drawer-field">
            <input
              v-model="draftTitle"
              type="text"
              class="drawer-input"
              placeholder="目标标题"
              @focus="scheduleStore.beginInlineEdit()"
              @blur="
                scheduleStore.endInlineEdit();
                commitMetaEdit();
              "
              @keydown.enter="($event.target as HTMLInputElement).blur()"
            />
          </div>

          <div class="drawer-field">
            <input
              v-model="draftTarget"
              type="text"
              class="drawer-input drawer-input-sm"
              placeholder="预期节点（如 12/25前、月底前）"
              @focus="scheduleStore.beginInlineEdit()"
              @blur="
                scheduleStore.endInlineEdit();
                commitMetaEdit();
              "
              @keydown.enter="($event.target as HTMLInputElement).blur()"
            />
          </div>

          <div class="drawer-field">
            <textarea
              v-model="draftNote"
              rows="2"
              class="drawer-textarea"
              placeholder="写一点推进备注、进展或卡点…"
              @focus="scheduleStore.beginInlineEdit()"
              @blur="
                scheduleStore.endInlineEdit();
                commitMetaEdit();
              "
            />
          </div>

          <div class="progress-control-row">
            <template v-if="hasSteps">
              <div class="stepper-group">
                <span class="ctrl-label">进度</span>
                <button
                  type="button"
                  class="mini-step-btn"
                  :disabled="(goal.currentStep ?? 0) <= 0"
                  title="进度 -1"
                  @click="goalStore.stepGoalProgress(goal, -1)"
                >
                  <Minus :size="11" />
                </button>
                <span class="step-readout tabular-nums">
                  {{ goal.currentStep }} / {{ goal.totalSteps }}
                </span>
                <button
                  type="button"
                  class="mini-step-btn"
                  title="进度 +1"
                  @click="goalStore.stepGoalProgress(goal, 1)"
                >
                  <Plus :size="11" />
                </button>
              </div>
              <div class="total-group">
                <button
                  type="button"
                  class="text-link-btn"
                  title="减少总步数"
                  @click="adjustTotalSteps(-1)"
                >
                  总-1
                </button>
                <button
                  type="button"
                  class="text-link-btn"
                  title="增加总步数"
                  @click="adjustTotalSteps(1)"
                >
                  总+1
                </button>
                <button
                  type="button"
                  class="text-link-btn is-muted"
                  title="关闭步数计数"
                  @click="removeProgressSteps"
                >
                  关闭
                </button>
              </div>
            </template>
            <template v-else>
              <button type="button" class="enable-ring-btn" @click="enableProgressSteps">
                <Plus :size="11.5" />
                <span>开启进度计数 (0/3)</span>
              </button>
            </template>
          </div>

          <div class="lifecycle-actions">
            <button
              type="button"
              class="life-btn"
              title="暂搁此目标（可在归档中恢复）"
              @click="goalStore.transitionStatus(goal, 'paused')"
            >
              <Pause :size="11.5" />
              <span>暂搁</span>
            </button>
            <button
              type="button"
              class="life-btn is-done"
              title="标记已完成并归档"
              @click="goalStore.transitionStatus(goal, 'done')"
            >
              <Check :size="11.5" />
              <span>完成</span>
            </button>
            <button
              type="button"
              class="life-btn is-drop"
              title="标记为已放弃并归档"
              @click="goalStore.transitionStatus(goal, 'dropped')"
            >
              <XCircle :size="11.5" />
              <span>放弃</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  </article>
</template>

<style scoped>
.goal-item {
  border-top: 1px solid var(--border-hairline);
  padding: 9px 0;
  transition: opacity 0.25s var(--ease-fluid);
}

.goal-item:first-child {
  border-top: none;
  padding-top: 2px;
}

.goal-item.is-completing {
  opacity: 0.55;
}

.goal-summary {
  cursor: pointer;
  border-radius: 8px;
  padding: 2px 4px;
  margin: -2px -4px;
  transition: background-color 0.14s ease;
}

.goal-summary:hover {
  background: var(--bg-hover);
}

.goal-top-row {
  display: flex;
  align-items: flex-start;
  gap: 7px;
}

.goal-check {
  width: 15px;
  height: 15px;
  margin-top: 2px;
  flex-shrink: 0;
  border-radius: 50%;
  border: 1.5px solid var(--check-border);
  background: transparent;
  color: transparent;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: all 0.16s ease;
}

.goal-check:hover {
  border-color: var(--success);
  background: var(--success-soft);
  color: var(--success);
}

.goal-check.checked {
  border-color: var(--success);
  background: var(--success);
  color: #ffffff;
}

.goal-title {
  flex: 1;
  min-width: 0;
  font-size: 13px;
  font-weight: 500;
  line-height: 1.4;
  color: var(--text-ink);
  word-break: break-word;
}

.expand-chevron {
  flex-shrink: 0;
  margin-top: 3px;
  color: var(--text-muted);
  opacity: 0;
  transition: transform 0.24s var(--ease-fluid), opacity 0.15s ease;
}

.goal-summary:hover .expand-chevron,
.goal-item.is-expanded .expand-chevron {
  opacity: 1;
}

.expand-chevron.is-open {
  transform: rotate(180deg);
  color: var(--accent);
}

.goal-meta-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-top: 6px;
}

.goal-pips {
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

.pip-btn {
  width: 13px;
  height: 4px;
  padding: 0;
  border: none;
  border-radius: 2px;
  background: var(--border-strong);
  transition: background-color 0.18s ease, transform 0.12s ease;
}

.pip-btn:hover {
  transform: scaleY(1.35);
}

.pip-btn.is-on {
  background: var(--text-ink);
}

.pip-ratio {
  margin-left: 4px;
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--text-tertiary);
}

.goal-bar-wrap {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  border: none;
  background: transparent;
  padding: 0;
}

.goal-bar-track {
  width: 58px;
  height: 4px;
  border-radius: 2px;
  background: var(--border-strong);
  overflow: hidden;
}

.goal-bar-fill {
  display: block;
  height: 100%;
  background: var(--text-ink);
  border-radius: 2px;
  transition: width 0.28s var(--ease-fluid);
}

.goal-duration {
  font-size: 11px;
  color: var(--text-tertiary);
}

.goal-duration.is-stale {
  color: var(--warning);
}

.goal-due {
  font-size: 11px;
  color: var(--warning);
  white-space: nowrap;
}

/* Smooth 0fr <-> 1fr Accordion */
.goal-drawer-wrap {
  display: grid;
  grid-template-rows: 0fr;
  transition: grid-template-rows 0.3s var(--ease-fluid);
}

.goal-drawer-wrap.is-open {
  grid-template-rows: 1fr;
}

.goal-drawer-inner {
  overflow: hidden;
}

.goal-drawer-body {
  margin-top: 8px;
  padding: 10px;
  border-radius: var(--radius-sm);
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.drawer-input,
.drawer-textarea {
  width: 100%;
  border: 1px solid var(--border-hairline);
  border-radius: 6px;
  background: var(--bg-surface-raised);
  color: var(--text-primary);
  font-size: 12px;
  padding: 5px 8px;
  outline: none;
  transition: border-color 0.14s ease;
}

.drawer-input-sm {
  font-size: 11.5px;
}

.drawer-textarea {
  resize: none;
  line-height: 1.45;
  font-size: 11.5px;
}

.drawer-input:focus,
.drawer-textarea:focus {
  border-color: var(--accent);
}

.progress-control-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding-top: 2px;
}

.stepper-group {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.ctrl-label {
  font-size: 11px;
  color: var(--text-tertiary);
}

.mini-step-btn {
  width: 20px;
  height: 20px;
  border-radius: 5px;
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface-raised);
  color: var(--text-secondary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
}

.mini-step-btn:hover:not(:disabled) {
  border-color: var(--accent);
  color: var(--accent);
}

.mini-step-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}

.step-readout {
  font-family: var(--font-mono);
  font-size: 11px;
  font-weight: 600;
  color: var(--text-primary);
  min-width: 32px;
  text-align: center;
}

.total-group {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.text-link-btn {
  border: none;
  background: transparent;
  color: var(--accent);
  font-size: 11px;
  padding: 2px 4px;
  border-radius: 4px;
}

.text-link-btn:hover {
  background: var(--accent-soft);
}

.text-link-btn.is-muted {
  color: var(--text-tertiary);
}

.enable-ring-btn {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 1px dashed var(--accent-border);
  border-radius: 6px;
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 11px;
  padding: 3px 8px;
}

.lifecycle-actions {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 5px;
  padding-top: 6px;
  border-top: 1px dashed var(--border-hairline);
}

.life-btn {
  height: 25px;
  border-radius: 6px;
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface-raised);
  color: var(--text-secondary);
  font-size: 11px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  transition: all 0.14s ease;
}

.life-btn:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}

.life-btn.is-done:hover {
  background: var(--success-soft);
  border-color: var(--success-border);
  color: var(--success);
}

.life-btn.is-drop:hover {
  background: var(--danger-soft);
  border-color: var(--danger-border);
  color: var(--danger);
}
</style>
