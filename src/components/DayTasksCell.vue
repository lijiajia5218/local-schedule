<script setup lang="ts">
import { computed, nextTick, ref } from 'vue';
import { Check, Trash2 } from 'lucide-vue-next';
import { weekStartOf, type WeekDayMeta } from '@/core/dateUtils';
import {
  classifyQuickLine,
  formatCompactRange,
  formatDailyTaskLine,
  isBlankOrBarePrefix,
  parseShorthandTask,
} from '@/core/timeParser';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const props = defineProps<{
  day: WeekDayMeta;
  colIndex: number;
  isLastCol?: boolean;
}>();

const store = useScheduleStore();

const tasks = computed(() => store.tasksForDate(props.day.date));
const isFocused = computed(
  () => store.focusedDateForWeek(weekStartOf(props.day.date)) === props.day.date
);

const isQuickTyping = ref(false);
const quickDraft = ref('');
const quickError = ref('');
const quickInputRef = ref<HTMLInputElement | null>(null);

const editingTaskId = ref<string | null>(null);
const editDraft = ref('');
const editError = ref('');
const editInputRef = ref<HTMLInputElement | HTMLInputElement[] | null>(null);

const draggingId = ref<string | null>(null);
const dropIndicator = ref<{ id: string; position: 'before' | 'after' } | null>(null);

function focusElAtEnd(el: HTMLInputElement | null): void {
  if (!el) return;
  el.focus();
  const len = el.value.length;
  el.setSelectionRange(len, len);
}

function resolveEditInput(): HTMLInputElement | null {
  const r = editInputRef.value;
  return Array.isArray(r) ? (r[0] ?? null) : r;
}

async function handleBlankClick(): Promise<void> {
  if (editingTaskId.value) return;
  if (!isFocused.value) return;
  isQuickTyping.value = true;
  quickDraft.value = '【】';
  quickError.value = '';
  await nextTick();
  focusElAtEnd(quickInputRef.value);
}

function closeQuickInput(): void {
  isQuickTyping.value = false;
  quickDraft.value = '';
  quickError.value = '';
}

function handleQuickInput(): void {
  quickError.value = '';
}

async function commitQuickInput(keepOpen: boolean): Promise<void> {
  if (isBlankOrBarePrefix(quickDraft.value)) {
    closeQuickInput();
    return;
  }

  const res = classifyQuickLine(quickDraft.value);
  if (res.kind === 'empty') {
    closeQuickInput();
    return;
  }

  if (res.kind === 'invalid') {
    quickError.value = res.error;
    return;
  }

  if (res.kind === 'memo') {
    await store.saveMemo({
      memoDate: props.day.date,
      content: res.content,
      reminderTime: res.reminderTime,
    });
  } else {
    if (!res.parsed.ok) {
      quickError.value = res.parsed.error;
      return;
    }
    await store.saveTask({
      taskDate: props.day.date,
      startTime: res.parsed.startTime,
      endTime: res.parsed.endTime,
      title: res.parsed.title,
      isDone: res.parsed.isDone,
    });
  }

  quickError.value = '';
  if (keepOpen) {
    quickDraft.value = '【】';
    await nextTick();
    focusElAtEnd(quickInputRef.value);
  } else {
    closeQuickInput();
  }
}

async function handleQuickEnter(): Promise<void> {
  await commitQuickInput(true);
}

async function handleQuickBlur(): Promise<void> {
  if (!isQuickTyping.value) return;
  await commitQuickInput(false);
}

async function startEditTask(task: DailyTask): Promise<void> {
  closeQuickInput();
  editingTaskId.value = task.id;
  editDraft.value = formatDailyTaskLine(task);
  editError.value = '';
  await nextTick();
  focusElAtEnd(resolveEditInput());
}

function cancelEditTask(): void {
  editingTaskId.value = null;
  editDraft.value = '';
  editError.value = '';
}

async function handleEditEnter(task: DailyTask): Promise<void> {
  if (editingTaskId.value !== task.id) return;
  if (isBlankOrBarePrefix(editDraft.value)) {
    cancelEditTask();
    store.requestDeleteTask(task);
    return;
  }

  const parsed = parseShorthandTask(editDraft.value);
  if (!parsed.ok) {
    editError.value = parsed.error;
    return;
  }

  await store.saveTask({
    id: task.id,
    taskDate: task.taskDate,
    startTime: parsed.startTime,
    endTime: parsed.endTime,
    title: parsed.title,
    isDone: parsed.isDone,
    sortOrder: task.sortOrder,
  });
  cancelEditTask();
}

async function handleEditBlur(task: DailyTask): Promise<void> {
  if (editingTaskId.value !== task.id) return;
  if (isBlankOrBarePrefix(editDraft.value)) {
    cancelEditTask();
    return;
  }

  const parsed = parseShorthandTask(editDraft.value);
  if (!parsed.ok) {
    editError.value = parsed.error;
    return;
  }

  await store.saveTask({
    id: task.id,
    taskDate: task.taskDate,
    startTime: parsed.startTime,
    endTime: parsed.endTime,
    title: parsed.title,
    isDone: parsed.isDone,
    sortOrder: task.sortOrder,
  });
  cancelEditTask();
}

function handleTaskDragStart(task: DailyTask, e: DragEvent): void {
  if (editingTaskId.value === task.id || !e.dataTransfer) return;
  draggingId.value = task.id;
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

  if (sourceId === targetTask.id) return;
  const ids = tasks.value.map((t) => t.id);
  const fromIdx = ids.indexOf(sourceId);
  if (fromIdx === -1) return;
  ids.splice(fromIdx, 1);
  let insertIdx = ids.indexOf(targetTask.id);
  if (insertIdx === -1) return;
  if (indicator?.position === 'after') {
    insertIdx += 1;
  }
  ids.splice(insertIdx, 0, sourceId);
  await store.reorderTasks(props.day.date, ids);
}

function handleTaskDragEnd(): void {
  draggingId.value = null;
  dropIndicator.value = null;
}
</script>

<template>
  <div
    class="tasks-cell"
    :class="{
      'is-today': day.isToday,
      'is-weekend': day.isWeekend,
    }"
    @click="handleBlankClick()"
  >
    <ul v-if="tasks.length > 0" class="task-list">
      <li
        v-for="task in tasks"
        :key="task.id"
        :data-drag-id="task.id"
        :draggable="editingTaskId !== task.id"
        class="task-card"
        :class="{
          'is-done': task.isDone,
          'is-editing': editingTaskId === task.id,
          'is-dragging': draggingId === task.id,
          'drag-over-before': dropIndicator?.id === task.id && dropIndicator.position === 'before',
          'drag-over-after': dropIndicator?.id === task.id && dropIndicator.position === 'after',
        }"
        @dragstart="handleTaskDragStart(task, $event)"
        @dragover="handleTaskDragOver(task, $event)"
        @dragleave="handleTaskDragLeave(task, $event)"
        @drop="handleTaskDrop(task, $event)"
        @dragend="handleTaskDragEnd"
        @click.stop
      >
        <div v-if="editingTaskId === task.id" class="doc-input-wrap inline-edit" data-no-drag>
          <input
            ref="editInputRef"
            v-model="editDraft"
            type="text"
            class="doc-line-input"
            :class="{ 'has-error': Boolean(editError) }"
            placeholder="【】9-10｜任务"
            @input="editError = ''"
            @keydown.enter.prevent="handleEditEnter(task)"
            @keydown.esc.stop="cancelEditTask()"
            @blur="handleEditBlur(task)"
          />
          <p v-if="editError" class="doc-feedback error">{{ editError }}</p>
        </div>

        <template v-else>
          <button
            type="button"
            class="check-box task-check"
            :class="{ checked: task.isDone }"
            :title="task.isDone ? '取消完成' : '完成'"
            :aria-label="task.isDone ? '取消完成' : '标记完成'"
            @click.stop="store.toggleTaskDone(task)"
            @dblclick.stop
          >
            <Check v-if="task.isDone" :size="10" :stroke-width="3" />
            <Check v-else :size="9" :stroke-width="2.5" class="check-preview" />
          </button>

          <div class="task-content" @dblclick.stop="startEditTask(task)">
            <div class="task-time tabular-nums">
              {{ formatCompactRange(task.startTime, task.endTime) }}
            </div>
            <div class="task-title">{{ task.title }}</div>
          </div>

          <div class="item-actions" @dblclick.stop>
            <button
              type="button"
              class="icon-btn check-action"
              :class="{ active: task.isDone }"
              :title="task.isDone ? '取消完成' : '完成'"
              :aria-label="task.isDone ? '取消完成' : '完成'"
              @click.stop="store.toggleTaskDone(task)"
            >
              <Check :size="11" :stroke-width="2.4" />
            </button>
            <button
              type="button"
              class="icon-btn danger"
              title="删除"
              aria-label="删除"
              @click.stop="store.requestDeleteTask(task)"
            >
              <Trash2 :size="11" />
            </button>
          </div>
        </template>
      </li>
    </ul>

    <div v-if="isQuickTyping" class="doc-input-wrap" @click.stop>
      <input
        ref="quickInputRef"
        v-model="quickDraft"
        type="text"
        class="doc-line-input"
        :class="{ 'has-error': Boolean(quickError) }"
        placeholder="【】9-10｜任务 或 - 备忘"
        @input="handleQuickInput()"
        @keydown.enter.prevent="handleQuickEnter()"
        @keydown.esc.stop="closeQuickInput()"
        @blur="handleQuickBlur()"
      />
      <p v-if="quickError" class="doc-feedback error">{{ quickError }}</p>
    </div>

    <div v-else class="blank-affordance">
      <span>【】9-10｜</span>
    </div>
  </div>
</template>

<style scoped>
.tasks-cell {
  flex: 1;
  min-height: 98px;
  min-width: 0;
  padding: 6px 10px 8px;
  display: flex;
  flex-direction: column;
  gap: 5px;
  background: transparent;
  border-bottom: 1px dashed rgba(31, 36, 43, 0.09);
  cursor: text;
  transition: background-color 0.14s ease;
}

.task-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.task-card {
  position: relative;
  display: flex;
  align-items: flex-start;
  gap: 7px;
  padding: 6px 8px;
  background: var(--bg-surface);
  border: 1px solid var(--border-task-card);
  border-left: 2.5px solid var(--accent-border);
  border-radius: var(--radius-sm);
  box-shadow: var(--shadow-task-card);
  transition: background-color 0.14s ease, border-color 0.14s ease, box-shadow 0.14s ease;
  cursor: grab;
}

.task-card:active {
  cursor: grabbing;
}

.task-card.is-editing {
  padding: 0;
  background: transparent;
  border: none;
  box-shadow: none;
  cursor: default;
}

.task-card:hover:not(.is-editing) {
  background: #fcfcfd;
  border-color: var(--accent-border);
  border-left-color: var(--accent);
  box-shadow: var(--shadow-xs);
}

.tasks-cell.is-today .task-card:hover:not(.is-editing) {
  background: #f8fbff;
}

.task-card.is-done {
  background: var(--success-soft);
  border-color: var(--success-border);
  border-left-color: var(--success);
  opacity: 0.88;
}

.task-card.is-done:hover:not(.is-editing) {
  background: #e5f1eb;
  border-color: var(--success-border);
  border-left-color: var(--success);
}

.task-check {
  margin-top: 2px;
  width: 15px;
  height: 15px;
}

.task-content {
  flex: 1;
  min-width: 0;
}

.task-time {
  display: inline-block;
  font-family: var(--font-mono);
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  letter-spacing: 0;
  color: var(--accent);
  background: var(--accent-soft);
  border: 1px solid rgba(74, 100, 130, 0.14);
  padding: 1.5px 6px;
  border-radius: 4px;
  margin-bottom: 3px;
  line-height: 1.25;
}

.task-card.is-done .task-time {
  background: rgba(255, 255, 255, 0.68);
  border-color: transparent;
  color: var(--text-tertiary);
  text-decoration: line-through;
}

.task-title {
  font-size: var(--text-base);
  font-weight: var(--weight-regular);
  line-height: 1.5;
  letter-spacing: 0;
  color: var(--text-ink);
  word-break: break-word;
}

.task-card.is-done .task-title {
  color: var(--text-tertiary);
  font-weight: var(--weight-regular);
  text-decoration: line-through;
}

.item-actions {
  position: absolute;
  top: 4px;
  right: 4px;
  opacity: 0;
  display: flex;
  align-items: center;
  gap: 1px;
  background: rgba(255, 255, 255, 0.96);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-xs);
  padding: 1px;
  box-shadow: var(--shadow-xs);
  transition: opacity 0.12s ease;
}

.item-actions .icon-btn {
  width: 20px;
  height: 20px;
}

.task-card:hover .item-actions {
  opacity: 1;
}

.doc-input-wrap {
  margin-top: 2px;
  padding: 4px 6px;
  border-radius: var(--radius-xs);
  background: var(--bg-surface);
  border: 1px solid var(--accent-border);
  box-shadow: 0 0 0 2.5px var(--accent-ring);
  width: 100%;
}

.doc-input-wrap.inline-edit {
  margin-top: 0;
}

.doc-line-input {
  width: 100%;
  border: none;
  background: transparent;
  padding: 2px 0;
  font-size: var(--text-base);
  line-height: 1.45;
  color: var(--text-primary);
  outline: none;
}

.doc-line-input::placeholder {
  color: var(--text-tertiary);
}

.doc-line-input.has-error {
  color: var(--danger);
}

.doc-feedback {
  margin: 2px 0 0;
  font-size: var(--text-xs);
  line-height: 1.35;
  color: var(--text-tertiary);
}

.doc-feedback.error {
  color: var(--danger);
}

.blank-affordance {
  margin-top: auto;
  padding: 4px 4px 0;
  font-size: var(--text-xs);
  color: var(--text-placeholder);
  opacity: 0;
  transition: opacity 0.14s ease;
  user-select: none;
}

.tasks-cell:hover .blank-affordance {
  opacity: 1;
}
</style>
