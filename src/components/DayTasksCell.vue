<script setup lang="ts">
import { computed, ref } from 'vue';
import { Check, Trash2 } from 'lucide-vue-next';
import DocLineEditor from '@/components/DocLineEditor.vue';
import { weekStartOf, type WeekDayMeta } from '@/core/dateUtils';
import { parsePersistentGoalInput } from '@/core/goalParser';
import {
  currentClockMinutes,
  findConflictingTaskIds,
  getTaskStatusFlags,
} from '@/core/scheduleInsights';
import {
  classifyQuickLine,
  formatDailyTaskLine,
  isBlankOrBarePrefix,
  parseShorthandTask,
} from '@/core/timeParser';
import { useDocEditorStore } from '@/stores/docEditorStore';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const props = defineProps<{
  day: WeekDayMeta;
  colIndex: number;
  isLastCol?: boolean;
  nowMinutes?: number;
}>();

const store = useScheduleStore();
const goalStore = useGoalStore();
const docEditor = useDocEditorStore();

const GOAL_PREFIX_RE = /^(?:目标[:：]|goal[:：])\s*/i;

const tasks = computed(() => store.tasksForDate(props.day.date));
const conflictIds = computed(() => findConflictingTaskIds(tasks.value));
const clockMin = computed(() => props.nowMinutes ?? currentClockMinutes());
const today = computed(() => store.today);

const isFocused = computed(
  () => store.focusedDateForWeek(weekStartOf(props.day.date)) === props.day.date
);

const isAddingNew = computed(() => docEditor.isEditing('task', 'new', props.day.date));
const newEditorNonce = ref(0);
let hadEditorOnPointerDown = false;

const draggingId = ref<string | null>(null);
const dropIndicator = ref<{ id: string; position: 'before' | 'after' } | null>(null);

function statusFor(task: DailyTask) {
  return getTaskStatusFlags(task, today.value, clockMin.value, conflictIds.value);
}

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
  docEditor.start('task', 'new', props.day.date);
}

function handleRowClick(): void {
  store.setFocusedDateForWeek(weekStartOf(props.day.date), props.day.date);
}

function handleStartEdit(task: DailyTask): void {
  if (docEditor.isEditing('task', task.id, props.day.date)) return;
  docEditor.start('task', task.id, props.day.date);
}

/**
 * Commits either a new task line or an edited existing task.
 * Supports seamless cross-type conversion to Memo or PersistentGoal with safe Undo.
 */
async function commitTaskLine(
  raw: string,
  existingTask: DailyTask | null,
  isBlur: boolean
): Promise<{ ok: boolean; kind?: 'task' | 'memo' | 'goal'; id?: string; removed?: boolean }> {
  if (isBlankOrBarePrefix(raw)) {
    if (existingTask && !isBlur) {
      store.requestDeleteTask(existingTask);
    }
    return { ok: true, removed: true };
  }

  const trimmed = raw.trim();

  // Cross-type conversion: task -> PersistentGoal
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
    if (existingTask) {
      await store.convertTaskToGoal(existingTask, goalInput);
    } else {
      const createdGoal = await goalStore.saveGoal(goalInput);
      store.pushToast(`已添加跨周目标「${createdGoal.title}」`, 'success');
    }
    return { ok: true, kind: 'goal', removed: true };
  }

  const classified = classifyQuickLine(trimmed);
  if (classified.kind === 'empty') {
    if (existingTask && !isBlur) store.requestDeleteTask(existingTask);
    return { ok: true, removed: true };
  }
  if (classified.kind === 'invalid') {
    store.pushToast(classified.error, 'error');
    return { ok: false };
  }

  // Cross-type conversion: task -> DailyMemo
  if (classified.kind === 'memo') {
    const memoInput = {
      memoDate: props.day.date,
      content: classified.content,
      reminderTime: classified.reminderTime,
    };
    const createdMemo = existingTask
      ? await store.convertTaskToMemo(existingTask, memoInput)
      : await store.saveMemo(memoInput);
    return { ok: true, kind: 'memo', id: createdMemo.id };
  }

  const parsed = existingTask ? parseShorthandTask(trimmed) : classified.parsed;
  if (!parsed.ok) {
    store.pushToast(parsed.error, 'error');
    return { ok: false };
  }

  const saved = await store.saveTask({
    id: existingTask?.id,
    taskDate: props.day.date,
    startTime: parsed.startTime,
    endTime: parsed.endTime,
    title: parsed.title,
    isDone: parsed.isDone,
    sortOrder: existingTask?.sortOrder,
  });
  return { ok: true, kind: 'task', id: saved.id };
}

async function handleSubmit(
  raw: string,
  existingTask: DailyTask | null,
  keepOpen: boolean
): Promise<boolean> {
  const res = await commitTaskLine(raw, existingTask, false);
  if (!res.ok) {
    return false;
  }
  if (res.removed || !keepOpen || res.kind === 'goal') {
    docEditor.stop();
    return true;
  }
  newEditorNonce.value += 1;
  docEditor.start(res.kind === 'memo' ? 'memo' : 'task', 'new', props.day.date);
  return true;
}

async function handleBlurSubmit(raw: string, existingTask: DailyTask | null): Promise<boolean> {
  const sessionSeq = docEditor.activeSeq;
  const res = await commitTaskLine(raw, existingTask, true);
  if (!res.ok) {
    return false;
  }
  docEditor.stopIfSeq(sessionSeq);
  return true;
}

async function handleMoveVertical(
  raw: string,
  existingTask: DailyTask | null,
  delta: -1 | 1
): Promise<boolean> {
  const res = await commitTaskLine(raw, existingTask, true);
  if (!res.ok) return false;
  docEditor.moveVertical(
    props.day.date,
    res.kind === 'memo' ? 'memo' : 'task',
    res.id ?? existingTask?.id ?? 'new',
    delta
  );
  return true;
}

async function handleReschedule(
  raw: string,
  task: DailyTask,
  deltaDays: -1 | 1
): Promise<boolean> {
  const res = await commitTaskLine(raw, task, true);
  if (!res.ok) return false;
  if (res.removed) {
    docEditor.stop();
    return true;
  }
  await docEditor.rescheduleItem(
    res.kind === 'memo' ? 'memo' : 'task',
    res.id ?? task.id,
    props.day.date,
    deltaDays
  );
  return true;
}

async function handleReorder(raw: string, task: DailyTask, delta: -1 | 1): Promise<boolean> {
  const res = await commitTaskLine(raw, task, true);
  if (!res.ok) return false;
  if (res.removed || res.kind !== 'task') {
    docEditor.stop();
    return true;
  }
  const ids = tasks.value.map((t) => t.id);
  const idx = ids.indexOf(task.id);
  const targetIdx = idx + delta;
  if (idx === -1 || targetIdx < 0 || targetIdx >= ids.length) return false;
  [ids[idx], ids[targetIdx]] = [ids[targetIdx], ids[idx]];
  await store.reorderTasks(props.day.date, ids);
  docEditor.start('task', task.id, props.day.date);
  return false;
}

function handleBackspaceEmpty(existingTask: DailyTask | null): void {
  const targetId = existingTask?.id ?? 'new';
  if (existingTask) {
    store.requestDeleteTask(existingTask);
  }
  docEditor.moveVertical(props.day.date, 'task', targetId, -1);
}

function handleTaskDragStart(task: DailyTask, e: DragEvent): void {
  if (docEditor.isEditing('task', task.id, props.day.date) || !e.dataTransfer) return;
  draggingId.value = task.id;
  store.setDraggingTask({ id: task.id, fromDate: task.taskDate });
  e.dataTransfer.effectAllowed = 'move';
  e.dataTransfer.setData(
    'application/x-localschedule-task',
    JSON.stringify({ taskId: task.id, fromDate: task.taskDate })
  );
}

function handleTaskDragOver(targetTask: DailyTask, e: DragEvent): void {
  if (!draggingId.value || draggingId.value === targetTask.id) return;
  if (!e.dataTransfer?.types.includes('application/x-localschedule-task')) return;
  e.preventDefault();
  e.stopPropagation();
  e.dataTransfer.dropEffect = 'move';
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const position = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after';
  dropIndicator.value = { id: targetTask.id, position };
}

function handleTaskDragLeave(targetTask: DailyTask, e: DragEvent): void {
  const related = e.relatedTarget as Node | null;
  const current = e.currentTarget as HTMLElement | null;
  if (current && related && current.contains(related)) return;
  if (dropIndicator.value?.id === targetTask.id) {
    dropIndicator.value = null;
  }
}

async function handleTaskDrop(targetTask: DailyTask, e: DragEvent): Promise<void> {
  if (!draggingId.value) return;
  e.preventDefault();
  e.stopPropagation();
  const sourceId = draggingId.value;
  const indicator = dropIndicator.value;
  draggingId.value = null;
  dropIndicator.value = null;
  store.setDraggingTask(null);

  if (sourceId === targetTask.id) return;
  const ids = tasks.value.map((t) => t.id);
  const fromIdx = ids.indexOf(sourceId);
  if (fromIdx === -1) return;
  ids.splice(fromIdx, 1);
  let insertIdx = ids.indexOf(targetTask.id);
  if (insertIdx === -1) return;
  if (indicator?.position === 'after') insertIdx += 1;
  ids.splice(insertIdx, 0, sourceId);
  await store.reorderTasks(props.day.date, ids);
}

function handleTaskDragEnd(): void {
  draggingId.value = null;
  dropIndicator.value = null;
  store.setDraggingTask(null);
}
</script>

<template>
  <div
    class="tasks-zone"
    :class="{ 'is-focused-zone': isFocused }"
    @pointerdown="handleZonePointerDown"
    @click="handleBlankClick()"
  >
    <ul v-if="tasks.length > 0" class="task-list">
      <li
        v-for="task in tasks"
        :key="task.id"
        :data-drag-id="task.id"
        :draggable="!docEditor.isEditing('task', task.id, day.date)"
        class="task-row"
        :class="{
          'is-done': task.isDone,
          'is-now': statusFor(task).isNow,
          'is-overdue': statusFor(task).isOverdue,
          'is-conflict': statusFor(task).isConflict,
          'is-editing': docEditor.isEditing('task', task.id, day.date),
          'is-dragging': draggingId === task.id,
          'drag-over-before': dropIndicator?.id === task.id && dropIndicator.position === 'before',
          'drag-over-after': dropIndicator?.id === task.id && dropIndicator.position === 'after',
        }"
        @dragstart="handleTaskDragStart(task, $event)"
        @dragover="handleTaskDragOver(task, $event)"
        @dragleave="handleTaskDragLeave(task, $event)"
        @drop="handleTaskDrop(task, $event)"
        @dragend="handleTaskDragEnd"
        @click.stop="handleRowClick()"
        @dblclick.stop="handleStartEdit(task)"
      >
        <DocLineEditor
          v-if="docEditor.isEditing('task', task.id, day.date)"
          :initial-value="formatDailyTaskLine(task)"
          origin-kind="task"
          :date="day.date"
          :existing-day-tasks="tasks"
          :self-task-id="task.id"
          placeholder="【】9-10｜任务名"
          @submit="(raw, keep) => handleSubmit(raw, task, keep)"
          @blur-submit="(raw) => handleBlurSubmit(raw, task)"
          @cancel="docEditor.stop()"
          @move-vertical="(raw, delta) => handleMoveVertical(raw, task, delta)"
          @reorder="(raw, delta) => handleReorder(raw, task, delta)"
          @reschedule="(raw, delta) => handleReschedule(raw, task, delta)"
          @backspace-empty="handleBackspaceEmpty(task)"
        />

        <template v-else>
          <button
            type="button"
            class="check-box task-check"
            :class="{ checked: task.isDone }"
            :title="task.isDone ? '取消完成' : '标记完成'"
            :aria-label="task.isDone ? '取消完成' : '标记完成'"
            @click.stop="store.toggleTaskDone(task)"
            @dblclick.stop
          >
            <Check v-if="task.isDone" :size="10" :stroke-width="3" />
            <Check v-else :size="9" :stroke-width="2.5" class="check-preview" />
          </button>

          <div
            class="task-content"
            title="双击编辑 · 拖动可跨天改期或转跨周目标"
          >
            <div class="task-time-row tabular-nums">
              <span class="task-time">{{ task.startTime }}–{{ task.endTime }}</span>
              <span v-if="statusFor(task).isNow" class="status-tag is-now">· 进行中</span>
              <span v-else-if="statusFor(task).isOverdue" class="status-tag is-overdue">· 未完成</span>
            </div>
            <div class="task-title">{{ task.title }}</div>
          </div>

          <button
            type="button"
            class="row-del-btn"
            title="删除"
            aria-label="删除"
            @click.stop="store.requestDeleteTask(task)"
            @dblclick.stop
          >
            <Trash2 :size="11.5" />
          </button>
        </template>
      </li>
    </ul>

    <DocLineEditor
      v-if="isAddingNew"
      :key="`new-task-${day.date}-${newEditorNonce}`"
      initial-value="【】"
      origin-kind="task"
      :date="day.date"
      :existing-day-tasks="tasks"
      :is-new="true"
      placeholder="【】9-10｜周会（或 · 备忘 / 目标：...）"
      @submit="(raw, keep) => handleSubmit(raw, null, keep)"
      @blur-submit="(raw) => handleBlurSubmit(raw, null)"
      @cancel="docEditor.stop()"
      @move-vertical="(raw, delta) => handleMoveVertical(raw, null, delta)"
      @backspace-empty="handleBackspaceEmpty(null)"
    />

    <div v-if="tasks.length === 0 && !isAddingNew" class="empty-day">留白</div>

    <div v-if="isFocused && !isAddingNew" class="zone-hint">点击空白书写 · 【】自动预填</div>
  </div>
</template>

<style scoped>
.tasks-zone {
  flex: 1;
  min-height: 76px;
  display: flex;
  flex-direction: column;
  padding: 0 8px 8px;
}

.tasks-zone.is-focused-zone {
  cursor: text;
}

.task-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.task-row {
  position: relative;
  display: grid;
  grid-template-columns: 18px 1fr auto;
  gap: 8px;
  align-items: start;
  padding: 7px 6px;
  border-radius: 8px;
  transition: background-color 0.14s ease, opacity 0.14s ease;
}

.task-row:not(.is-editing):hover {
  background: var(--bg-hover);
}

.task-row[draggable='true'] {
  cursor: grab;
}

.task-row.is-editing {
  display: block;
  padding: 0;
  cursor: default;
}

.task-row.is-now {
  background: var(--seal-soft);
}

.task-row.is-conflict::before {
  content: '';
  position: absolute;
  left: 0;
  top: 9px;
  bottom: 9px;
  width: 2px;
  border-radius: 1px;
  background: var(--seal);
}

.task-row.is-dragging {
  opacity: 0.35;
}

.task-check {
  margin-top: 2px;
}

.task-content {
  min-width: 0;
  cursor: text;
}

.task-time-row {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 4px;
  line-height: 1.3;
}

.task-time {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--accent);
  letter-spacing: -0.01em;
}

.task-row.is-conflict .task-time {
  color: var(--seal);
}

.status-tag {
  font-size: 10.5px;
  font-family: var(--font-sans);
}

.status-tag.is-now {
  color: var(--seal);
}

.status-tag.is-overdue {
  color: var(--warning);
}

.task-title {
  margin-top: 1px;
  font-size: 13px;
  line-height: 1.42;
  color: var(--text-ink);
  word-break: break-word;
}

.task-row.is-done .task-title,
.task-row.is-done .task-time {
  color: var(--text-muted);
}

.task-row.is-done .task-title {
  text-decoration: line-through;
  text-decoration-color: var(--text-muted);
}

.row-del-btn {
  width: 20px;
  height: 20px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  opacity: 0;
  transition: opacity 0.12s ease, background-color 0.12s ease, color 0.12s ease;
}

.task-row:hover .row-del-btn {
  opacity: 1;
}

.row-del-btn:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

.empty-day {
  padding: 16px 8px;
  font-size: 12px;
  color: var(--text-muted);
  font-style: italic;
  font-family: var(--font-display);
  user-select: none;
}

.zone-hint {
  margin-top: auto;
  padding: 8px 6px 2px;
  font-size: 11px;
  color: var(--text-muted);
  opacity: 0;
  transition: opacity 0.16s ease;
  pointer-events: none;
  user-select: none;
}

.tasks-zone:hover .zone-hint {
  opacity: 1;
}
</style>
