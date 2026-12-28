<script setup lang="ts">
import { computed, ref } from 'vue';
import { Trash2 } from 'lucide-vue-next';
import DocLineEditor from '@/components/DocLineEditor.vue';
import { useDragReorder } from '@/composables/useDragReorder';
import { weekStartOf, type WeekDayMeta } from '@/core/dateUtils';
import { parsePersistentGoalInput } from '@/core/goalParser';
import {
  classifyQuickLine,
  formatDailyMemoLine,
  isBlankOrBarePrefix,
  parseMemoLine,
  resolveEditedMemo,
} from '@/core/timeParser';
import { useDocEditorStore } from '@/stores/docEditorStore';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyMemo } from '@/types/schedule';

const props = defineProps<{
  day: WeekDayMeta;
  colIndex: number;
  isLastCol?: boolean;
}>();

const store = useScheduleStore();
const goalStore = useGoalStore();
const docEditor = useDocEditorStore();

const GOAL_PREFIX_RE = /^(?:目标[:：]|goal[:：])\s*/i;

const memos = computed(() => store.memosForDate(props.day.date));
const tasks = computed(() => store.tasksForDate(props.day.date));
const memoListRef = ref<HTMLUListElement | null>(null);
const newEditorNonce = ref(0);
let hadEditorOnPointerDown = false;

const isFocused = computed(
  () => store.focusedDateForWeek(weekStartOf(props.day.date)) === props.day.date
);
const isAddingNew = computed(() => docEditor.isEditing('memo', 'new', props.day.date));

const { draggingId, dropIndicator, onRowPointerDown } = useDragReorder({
  getItemIds: () => memos.value.map((m) => m.id),
  getRowElements: () =>
    Array.from(memoListRef.value?.querySelectorAll<HTMLElement>('[data-drag-id]') ?? []),
  onReorder: (orderedIds) => store.reorderMemos(props.day.date, orderedIds),
  isDisabled: () =>
    docEditor.active !== null &&
    docEditor.active.kind === 'memo' &&
    docEditor.active.date === props.day.date,
});

function handleZonePointerDown(e: PointerEvent): void {
  const target = e.target as HTMLElement | null;
  if (target?.closest('.doc-line-editor')) {
    hadEditorOnPointerDown = false;
    return;
  }
  hadEditorOnPointerDown = docEditor.active !== null;
}

function handleBlankClick(): void {
  if (hadEditorOnPointerDown) {
    hadEditorOnPointerDown = false;
    return;
  }
  if (!isFocused.value) return;
  if (docEditor.active && docEditor.active.date === props.day.date) return;
  newEditorNonce.value += 1;
  docEditor.start('memo', 'new', props.day.date);
}

function handleRowClick(): void {
  store.setFocusedDateForWeek(weekStartOf(props.day.date), props.day.date);
}

function handleStartEdit(memo: DailyMemo): void {
  if (docEditor.isEditing('memo', memo.id, props.day.date)) return;
  docEditor.start('memo', memo.id, props.day.date);
}

async function commitMemoLine(
  raw: string,
  existingMemo: DailyMemo | null,
  isBlur: boolean
): Promise<{ ok: boolean; kind?: 'task' | 'memo' | 'goal'; id?: string; removed?: boolean }> {
  const trimmed = raw.trim();

  // Cross-type: memo -> PersistentGoal
  if (GOAL_PREFIX_RE.test(trimmed)) {
    const rest = trimmed.replace(GOAL_PREFIX_RE, '').trim();
    const parsedGoal = parsePersistentGoalInput(rest);
    if (!parsedGoal.ok) {
      store.pushToast(parsedGoal.error, 'error');
      return { ok: false };
    }
    const goalInput = {
      title: parsedGoal.title,
      targetText: parsedGoal.targetText,
      currentStep: parsedGoal.currentStep,
      totalSteps: parsedGoal.totalSteps,
      status: 'active' as const,
    };
    if (existingMemo) {
      await store.convertMemoToGoal(existingMemo, goalInput);
    } else {
      const createdGoal = await goalStore.saveGoal(goalInput);
      store.pushToast(`已添加跨周目标「${createdGoal.title}」`, 'success');
    }
    return { ok: true, kind: 'goal', removed: true };
  }

  // Editing an existing memo
  if (existingMemo) {
    // Allow cross-type conversion if user explicitly types task shorthand (`【】...` or `9-10|...`)
    if (
      (trimmed.startsWith('【') ||
        trimmed.startsWith('[') ||
        trimmed.includes('|') ||
        trimmed.includes('｜')) &&
      !trimmed.startsWith('·') &&
      !trimmed.startsWith('-') &&
      !trimmed.startsWith('－') &&
      !trimmed.startsWith('•')
    ) {
      const quick = classifyQuickLine(trimmed);
      if (quick.kind === 'task') {
        if (!quick.parsed.ok) {
          store.pushToast(quick.parsed.error, 'error');
          return { ok: false };
        }
        const createdTask = await store.convertMemoToTask(existingMemo, {
          taskDate: props.day.date,
          startTime: quick.parsed.startTime,
          endTime: quick.parsed.endTime,
          title: quick.parsed.title,
          isDone: quick.parsed.isDone,
        });
        return { ok: true, kind: 'task', id: createdTask.id };
      }
    }

    const decision = resolveEditedMemo(raw, formatDailyMemoLine(existingMemo));
    if (decision.action === 'blank') {
      if (!isBlur) store.requestDeleteMemo(existingMemo);
      return { ok: true, removed: true };
    }
    if (decision.action === 'unchanged') {
      return { ok: true, kind: 'memo', id: existingMemo.id };
    }
    if (decision.action === 'error') {
      store.pushToast(decision.error, 'error');
      return { ok: false };
    }
    const saved = await store.saveMemo({
      id: existingMemo.id,
      memoDate: existingMemo.memoDate,
      content: decision.content,
      reminderTime: decision.reminderTime,
      sortOrder: existingMemo.sortOrder,
    });
    return { ok: true, kind: 'memo', id: saved.id };
  }

  // Creating a new memo
  if (isBlankOrBarePrefix(raw)) {
    return { ok: true, removed: true };
  }
  const classified = classifyQuickLine(trimmed);
  if (classified.kind === 'empty') return { ok: true, removed: true };
  if (classified.kind === 'invalid') {
    if (
      !trimmed.startsWith('【') &&
      !trimmed.startsWith('[') &&
      !trimmed.includes('|') &&
      !trimmed.includes('｜')
    ) {
      const fallbackMemo = parseMemoLine(`· ${trimmed}`);
      if (fallbackMemo.ok) {
        const saved = await store.saveMemo({
          memoDate: props.day.date,
          content: fallbackMemo.content,
          reminderTime: fallbackMemo.reminderTime,
        });
        return { ok: true, kind: 'memo', id: saved.id };
      }
      store.pushToast(fallbackMemo.error, 'error');
      return { ok: false };
    }
    store.pushToast(classified.error, 'error');
    return { ok: false };
  }
  if (classified.kind === 'task') {
    if (!classified.parsed.ok) {
      store.pushToast(classified.parsed.error, 'error');
      return { ok: false };
    }
    const createdTask = await store.saveTask({
      taskDate: props.day.date,
      startTime: classified.parsed.startTime,
      endTime: classified.parsed.endTime,
      title: classified.parsed.title,
      isDone: classified.parsed.isDone,
    });
    return { ok: true, kind: 'task', id: createdTask.id };
  }

  const saved = await store.saveMemo({
    memoDate: props.day.date,
    content: classified.content,
    reminderTime: classified.reminderTime,
  });
  return { ok: true, kind: 'memo', id: saved.id };
}

async function handleSubmit(
  raw: string,
  existingMemo: DailyMemo | null,
  keepOpen: boolean
): Promise<boolean> {
  const res = await commitMemoLine(raw, existingMemo, false);
  if (!res.ok) return false;
  if (res.removed || !keepOpen || res.kind === 'goal') {
    docEditor.stop();
    return true;
  }
  newEditorNonce.value += 1;
  docEditor.start(res.kind === 'task' ? 'task' : 'memo', 'new', props.day.date);
  return true;
}

async function handleBlurSubmit(raw: string, existingMemo: DailyMemo | null): Promise<boolean> {
  const sessionSeq = docEditor.activeSeq;
  const res = await commitMemoLine(raw, existingMemo, true);
  if (!res.ok) {
    return false;
  }
  docEditor.stopIfSeq(sessionSeq);
  return true;
}

async function handleMoveVertical(
  raw: string,
  existingMemo: DailyMemo | null,
  delta: -1 | 1
): Promise<boolean> {
  const res = await commitMemoLine(raw, existingMemo, true);
  if (!res.ok) return false;
  docEditor.moveVertical(
    props.day.date,
    res.kind === 'task' ? 'task' : 'memo',
    res.id ?? existingMemo?.id ?? 'new',
    delta
  );
  return true;
}

async function handleReorder(raw: string, memo: DailyMemo, delta: -1 | 1): Promise<boolean> {
  const res = await commitMemoLine(raw, memo, true);
  if (!res.ok) return false;
  if (res.removed || res.kind !== 'memo') {
    docEditor.stop();
    return true;
  }
  const ids = memos.value.map((m) => m.id);
  const idx = ids.indexOf(memo.id);
  const targetIdx = idx + delta;
  if (idx === -1 || targetIdx < 0 || targetIdx >= ids.length) return false;
  [ids[idx], ids[targetIdx]] = [ids[targetIdx], ids[idx]];
  await store.reorderMemos(props.day.date, ids);
  docEditor.start('memo', memo.id, props.day.date);
  return false;
}

async function handleReschedule(
  raw: string,
  memo: DailyMemo,
  deltaDays: -1 | 1
): Promise<boolean> {
  const res = await commitMemoLine(raw, memo, true);
  if (!res.ok) return false;
  if (res.removed) {
    docEditor.stop();
    return true;
  }
  await docEditor.rescheduleItem(
    res.kind === 'task' ? 'task' : 'memo',
    res.id ?? memo.id,
    props.day.date,
    deltaDays
  );
  return true;
}

function handleBackspaceEmpty(existingMemo: DailyMemo | null): void {
  const targetId = existingMemo?.id ?? 'new';
  if (existingMemo) {
    store.requestDeleteMemo(existingMemo);
  }
  docEditor.moveVertical(props.day.date, 'memo', targetId, -1);
}
</script>

<template>
  <div
    class="memo-zone"
    :class="{ 'is-focused-zone': isFocused }"
    @pointerdown="handleZonePointerDown"
    @click="handleBlankClick()"
  >
    <ul v-if="memos.length > 0" ref="memoListRef" class="memo-list">
      <li
        v-for="memo in memos"
        :key="memo.id"
        :data-drag-id="memo.id"
        class="memo-row"
        :class="{
          'is-editing': docEditor.isEditing('memo', memo.id, day.date),
          'is-dragging': draggingId === memo.id,
          'drag-over-before': dropIndicator?.id === memo.id && dropIndicator.position === 'before',
          'drag-over-after': dropIndicator?.id === memo.id && dropIndicator.position === 'after',
        }"
        @pointerdown="onRowPointerDown(memo.id, $event)"
        @click.stop="handleRowClick()"
        @dblclick.stop="handleStartEdit(memo)"
      >
        <DocLineEditor
          v-if="docEditor.isEditing('memo', memo.id, day.date)"
          :initial-value="formatDailyMemoLine(memo)"
          origin-kind="memo"
          :date="day.date"
          :existing-day-tasks="tasks"
          placeholder="· 备忘内容 @14:30"
          @submit="(raw, keep) => handleSubmit(raw, memo, keep)"
          @blur-submit="(raw) => handleBlurSubmit(raw, memo)"
          @cancel="docEditor.stop()"
          @move-vertical="(raw, delta) => handleMoveVertical(raw, memo, delta)"
          @reorder="(raw, delta) => handleReorder(raw, memo, delta)"
          @reschedule="(raw, delta) => handleReschedule(raw, memo, delta)"
          @backspace-empty="handleBackspaceEmpty(memo)"
        />

        <template v-else>
          <span class="memo-dot" aria-hidden="true">·</span>
          <span class="memo-text" title="双击编辑">
            {{ memo.content }}
          </span>
          <span
            v-if="memo.reminderTime"
            class="memo-bell tabular-nums"
            :title="`将于 ${memo.reminderTime} 前提醒`"
          >
            {{ memo.reminderTime }}
          </span>
          <button
            type="button"
            class="row-del-btn"
            title="删除"
            aria-label="删除"
            @click.stop="store.requestDeleteMemo(memo)"
            @dblclick.stop
          >
            <Trash2 :size="11" />
          </button>
        </template>
      </li>
    </ul>

    <DocLineEditor
      v-if="isAddingNew"
      :key="`new-memo-${day.date}-${newEditorNonce}`"
      initial-value="· "
      origin-kind="memo"
      :date="day.date"
      :existing-day-tasks="tasks"
      :is-new="true"
      placeholder="· 备忘内容（可选 @14:30 提醒）"
      @submit="(raw, keep) => handleSubmit(raw, null, keep)"
      @blur-submit="(raw) => handleBlurSubmit(raw, null)"
      @cancel="docEditor.stop()"
      @move-vertical="(raw, delta) => handleMoveVertical(raw, null, delta)"
      @backspace-empty="handleBackspaceEmpty(null)"
    />

    <div v-else-if="isFocused" class="memo-blank-hint">· 记一条备忘…</div>
  </div>
</template>

<style scoped>
.memo-zone {
  margin-top: auto;
  min-height: 54px;
  padding: 6px 8px 10px;
  border-top: 1px dashed var(--border-strong);
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.memo-zone.is-focused-zone {
  cursor: text;
}

.memo-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.memo-row {
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 4px 6px;
  border-radius: 7px;
  font-size: 12.5px;
  line-height: 1.45;
  color: var(--text-secondary);
  transition: background-color 0.14s ease;
}

.memo-row:not(.is-editing):hover {
  background: var(--bg-hover);
}

.memo-row.is-editing {
  display: block;
  padding: 0;
}

.memo-dot {
  flex-shrink: 0;
  color: var(--text-muted);
  font-weight: 700;
}

.memo-text {
  flex: 1;
  min-width: 0;
  word-break: break-word;
  cursor: text;
}

.memo-bell {
  flex-shrink: 0;
  margin-top: 1px;
  font-family: var(--font-mono);
  font-size: 10.5px;
  line-height: 17px;
  height: 17px;
  padding: 0 5px;
  border-radius: 4px;
  background: var(--warning-soft);
  color: var(--warning);
}

.row-del-btn {
  flex-shrink: 0;
  width: 18px;
  height: 18px;
  border: none;
  border-radius: 4px;
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  opacity: 0;
  transition: opacity 0.12s ease, background-color 0.12s ease, color 0.12s ease;
}

.memo-row:hover .row-del-btn {
  opacity: 1;
}

.row-del-btn:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

.memo-blank-hint {
  padding: 4px 6px;
  font-size: 11.5px;
  color: var(--text-muted);
  opacity: 0;
  transition: opacity 0.15s ease;
  user-select: none;
}

.memo-zone:hover .memo-blank-hint {
  opacity: 1;
}
</style>
