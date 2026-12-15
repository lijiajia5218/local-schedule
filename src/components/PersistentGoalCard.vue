<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { Check, ChevronDown, Minus, Pause, Plus, XCircle } from 'lucide-vue-next';
import { formatGoalDuration } from '@/core/goalParser';
import { useGoalStore } from '@/stores/goalStore';
import type { PersistentGoal } from '@/types/schedule';

const props = defineProps<{
  goal: PersistentGoal;
}>();

const goalStore = useGoalStore();

const isExpanded = computed(() => goalStore.expandedGoalId === props.goal.id);
const isCompleting = computed(() => Boolean(goalStore.completingGoalIds[props.goal.id]));

const hasSteps = computed(
  () => props.goal.totalSteps != null && props.goal.currentStep != null && props.goal.totalSteps > 0
);

const RING_RADIUS = 9.5;
const RING_CIRCUMFERENCE = 2 * Math.PI * RING_RADIUS;

const ringProgress = computed(() => {
  if (!hasSteps.value) return 0;
  return Math.min(1, Math.max(0, (props.goal.currentStep ?? 0) / (props.goal.totalSteps ?? 1)));
});

const ringOffset = computed(() => RING_CIRCUMFERENCE * (1 - ringProgress.value));

const durationLabel = computed(
  () => formatGoalDuration(props.goal.startedAt || props.goal.createdAt).label
);

const metaParts = computed(() => {
  const parts: string[] = [];
  if (hasSteps.value) {
    parts.push(`${props.goal.currentStep}/${props.goal.totalSteps}`);
  }
  if (props.goal.targetText) {
    parts.push(props.goal.targetText);
  }
  parts.push(durationLabel.value);
  return parts.join(' · ');
});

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

async function handleRingClick(): Promise<void> {
  if (isCompleting.value) return;
  if (hasSteps.value) {
    await goalStore.stepGoalProgress(props.goal, 1);
  } else {
    await goalStore.transitionStatus(props.goal, 'done');
  }
}

async function enableProgressRing(): Promise<void> {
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

async function removeProgressRing(): Promise<void> {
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
    class="goal-card"
    :class="{
      'is-expanded': isExpanded,
      'is-completing': isCompleting,
    }"
  >
    <div class="goal-summary" @click="goalStore.toggleGoalAccordion(goal.id)">
      <button
        type="button"
        class="ring-trigger"
        :class="{ 'is-done': isCompleting, 'is-dot': !hasSteps }"
        :title="hasSteps ? '点击推进进度 +1' : '点击标记完成'"
        @click.stop="handleRingClick"
      >
        <svg v-if="hasSteps" class="ring-svg" viewBox="0 0 24 24" width="24" height="24">
          <circle
            class="ring-track"
            cx="12"
            cy="12"
            :r="RING_RADIUS"
            fill="none"
            stroke-width="2"
          />
          <circle
            class="ring-fill"
            cx="12"
            cy="12"
            :r="RING_RADIUS"
            fill="none"
            stroke-width="2"
            stroke-linecap="round"
            :stroke-dasharray="RING_CIRCUMFERENCE"
            :stroke-dashoffset="ringOffset"
          />
        </svg>
        <span v-if="hasSteps && !isCompleting" class="ring-num tabular-nums">
          {{ goal.currentStep }}
        </span>
        <Check v-else-if="isCompleting" :size="12" :stroke-width="2.6" class="ring-check" />
        <span v-else class="dot-marker" />
      </button>

      <div class="goal-body">
        <div class="goal-title">{{ goal.title }}</div>
        <div class="goal-meta tabular-nums">{{ metaParts }}</div>
      </div>

      <ChevronDown class="goal-chevron" :size="14" :stroke-width="1.8" />
    </div>

    <div class="goal-accordion" :aria-hidden="!isExpanded">
      <div class="goal-accordion-inner">
        <div class="accordion-content">
          <div class="field-row">
            <input
              v-model="draftTitle"
              type="text"
              class="inline-input title-input"
              placeholder="目标名称"
              @blur="commitMetaEdit"
              @keydown.enter.prevent="($event.target as HTMLInputElement).blur()"
            />
          </div>

          <div class="field-row">
            <input
              v-model="draftTarget"
              type="text"
              class="inline-input target-input"
              placeholder="预期节点（如：本月底前、Q4）"
              @blur="commitMetaEdit"
              @keydown.enter.prevent="($event.target as HTMLInputElement).blur()"
            />
          </div>

          <div class="field-row">
            <textarea
              v-model="draftNote"
              class="inline-textarea"
              rows="2"
              placeholder="进展备注或阶段拆解…"
              @blur="commitMetaEdit"
            />
          </div>

          <div class="stepper-row">
            <template v-if="hasSteps">
              <span class="stepper-label">进度计数</span>
              <div class="stepper-controls">
                <button
                  type="button"
                  class="step-btn"
                  title="当前进度 -1"
                  :disabled="(goal.currentStep ?? 0) <= 0"
                  @click.stop="goalStore.stepGoalProgress(goal, -1)"
                >
                  <Minus :size="11" />
                </button>
                <span class="step-val tabular-nums">
                  {{ goal.currentStep }} / {{ goal.totalSteps }}
                </span>
                <button
                  type="button"
                  class="step-btn"
                  title="当前进度 +1"
                  @click.stop="goalStore.stepGoalProgress(goal, 1)"
                >
                  <Plus :size="11" />
                </button>
                <button
                  type="button"
                  class="step-text-btn"
                  title="增加总步数"
                  @click.stop="adjustTotalSteps(1)"
                >
                  总+1
                </button>
                <button
                  type="button"
                  class="step-text-btn is-muted"
                  title="移除计数环"
                  @click.stop="removeProgressRing"
                >
                  取消计数
                </button>
              </div>
            </template>
            <template v-else>
              <button type="button" class="enable-ring-btn" @click.stop="enableProgressRing">
                <Plus :size="12" />
                <span>启用进度计数环 (0/3)</span>
              </button>
            </template>
          </div>

          <div class="lifecycle-actions">
            <button
              type="button"
              class="life-btn is-done-btn"
              @click.stop="goalStore.transitionStatus(goal, 'done')"
            >
              <Check :size="12" />
              <span>完成</span>
            </button>
            <button
              type="button"
              class="life-btn"
              @click.stop="goalStore.transitionStatus(goal, 'paused')"
            >
              <Pause :size="12" />
              <span>暂搁</span>
            </button>
            <button
              type="button"
              class="life-btn is-drop-btn"
              @click.stop="goalStore.transitionStatus(goal, 'dropped')"
            >
              <XCircle :size="12" />
              <span>放弃</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  </article>
</template>

<style scoped>
.goal-card {
  border-radius: 10px;
  background: rgba(255, 255, 255, 0.72);
  border: 1px solid rgba(31, 36, 43, 0.065);
  transition:
    background-color 0.24s ease,
    border-color 0.24s ease,
    box-shadow 0.24s ease,
    opacity 0.45s var(--ease-fluid),
    transform 0.45s var(--ease-fluid);
}

.goal-card:hover {
  background: rgba(255, 255, 255, 0.94);
  border-color: rgba(74, 100, 130, 0.18);
}

.goal-card.is-expanded {
  background: #ffffff;
  border-color: rgba(74, 100, 130, 0.24);
  box-shadow: 0 4px 14px rgba(31, 36, 43, 0.05);
}

.goal-card.is-completing {
  background: var(--success-soft);
  border-color: rgba(70, 131, 103, 0.3);
  opacity: 0.22;
  transform: translateY(-4px) scale(0.98);
}

.goal-summary {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  padding: 10px 10px 10px 9px;
  cursor: pointer;
  user-select: none;
}

.ring-trigger {
  position: relative;
  width: 24px;
  height: 24px;
  flex-shrink: 0;
  margin-top: 1px;
  border: none;
  padding: 0;
  border-radius: 50%;
  background: transparent;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: transform 0.2s var(--ease-bounce), background-color 0.18s ease;
}

.ring-trigger:hover {
  transform: scale(1.08);
  background: rgba(74, 100, 130, 0.08);
}

.ring-trigger:active {
  transform: scale(0.94);
}

.ring-svg {
  transform: rotate(-90deg);
}

.ring-track {
  stroke: rgba(31, 36, 43, 0.1);
}

.ring-fill {
  stroke: var(--accent);
  transition:
    stroke-dashoffset 0.44s var(--ease-fluid),
    stroke 0.26s ease;
}

.ring-trigger.is-done .ring-fill {
  stroke: var(--success);
}

.ring-num {
  position: absolute;
  font-size: 9.5px;
  font-weight: 600;
  color: var(--accent);
  line-height: 1;
}

.ring-check {
  position: absolute;
  color: var(--success);
}

.ring-trigger.is-dot {
  border: 1.5px solid rgba(74, 100, 130, 0.34);
  background: rgba(255, 255, 255, 0.7);
}

.ring-trigger.is-dot:hover {
  border-color: var(--success);
  background: var(--success-soft);
}

.dot-marker {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--accent);
  transition: background-color 0.2s ease, transform 0.2s ease;
}

.ring-trigger.is-dot:hover .dot-marker {
  background: var(--success);
  transform: scale(1.2);
}

.goal-body {
  flex: 1;
  min-width: 0;
}

.goal-title {
  font-size: 13px;
  font-weight: 500;
  line-height: 1.38;
  color: var(--text-primary);
  word-break: break-word;
}

.goal-meta {
  margin-top: 3px;
  font-size: 11px;
  line-height: 1.3;
  color: var(--text-tertiary);
}

.goal-chevron {
  flex-shrink: 0;
  margin-top: 3px;
  color: var(--text-muted);
  transition: transform 0.32s var(--ease-fluid), color 0.2s ease;
}

.goal-card.is-expanded .goal-chevron {
  transform: rotate(180deg);
  color: var(--accent);
}

.goal-accordion {
  display: grid;
  grid-template-rows: 0fr;
  transition: grid-template-rows 0.34s var(--ease-fluid);
}

.goal-card.is-expanded .goal-accordion {
  grid-template-rows: 1fr;
}

.goal-accordion-inner {
  overflow: hidden;
}

.accordion-content {
  padding: 2px 10px 10px 10px;
  border-top: 1px solid rgba(31, 36, 43, 0.055);
  display: flex;
  flex-direction: column;
  gap: 7px;
}

.field-row {
  display: flex;
}

.inline-input,
.inline-textarea {
  width: 100%;
  border: 1px solid rgba(31, 36, 43, 0.09);
  border-radius: 6px;
  background: var(--bg-surface-subtle);
  padding: 5px 8px;
  font-size: 12px;
  color: var(--text-primary);
  outline: none;
  transition: border-color 0.16s ease, background-color 0.16s ease;
}

.inline-input:focus,
.inline-textarea:focus {
  border-color: var(--accent-border);
  background: #ffffff;
}

.inline-textarea {
  resize: vertical;
  min-height: 44px;
  line-height: 1.45;
}

.stepper-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding-top: 2px;
}

.stepper-label {
  font-size: 11px;
  color: var(--text-tertiary);
}

.stepper-controls {
  display: inline-flex;
  align-items: center;
  gap: 4px;
}

.step-btn {
  width: 22px;
  height: 22px;
  border: 1px solid var(--border-hairline);
  border-radius: 5px;
  background: #ffffff;
  color: var(--text-secondary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
}

.step-btn:hover:not(:disabled) {
  border-color: var(--accent-border);
  color: var(--accent);
}

.step-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.step-val {
  min-width: 34px;
  text-align: center;
  font-size: 11.5px;
  font-weight: 500;
  color: var(--text-primary);
}

.step-text-btn,
.enable-ring-btn {
  border: none;
  background: transparent;
  padding: 2px 5px;
  border-radius: 4px;
  font-size: 11px;
  color: var(--accent);
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  gap: 3px;
}

.step-text-btn:hover,
.enable-ring-btn:hover {
  background: var(--accent-soft);
}

.step-text-btn.is-muted {
  color: var(--text-tertiary);
}

.lifecycle-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  padding-top: 4px;
  border-top: 1px dashed rgba(31, 36, 43, 0.07);
}

.life-btn {
  flex: 1;
  height: 26px;
  border: 1px solid var(--border-hairline);
  border-radius: 6px;
  background: var(--bg-surface-subtle);
  color: var(--text-secondary);
  font-size: 11.5px;
  font-weight: 500;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  cursor: pointer;
  transition: all 0.14s ease;
}

.life-btn:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}

.life-btn.is-done-btn:hover {
  background: var(--success-soft);
  border-color: rgba(70, 131, 103, 0.28);
  color: var(--success);
}

.life-btn.is-drop-btn:hover {
  background: var(--danger-soft);
  border-color: var(--danger-border);
  color: var(--danger);
}
</style>
