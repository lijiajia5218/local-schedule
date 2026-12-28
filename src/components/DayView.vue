<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { ArrowLeft, Check, Plus, Trash2 } from 'lucide-vue-next';
import DayMemosCell from '@/components/DayMemosCell.vue';
import DocLineEditor from '@/components/DocLineEditor.vue';
import { addDays, getWeekDates, weekStartOf, type WeekDayMeta } from '@/core/dateUtils';
import { parsePersistentGoalInput } from '@/core/goalParser';
import {
  computeFreeSlots,
  computeTimelineLayout,
  currentClockMinutes,
  findConflictingTaskIds,
  getTaskStatusFlags,
  type FreeSlotItem,
  type TimelineBlockLayout,
} from '@/core/scheduleInsights';
import {
  classifyQuickLine,
  formatDailyTaskLine,
  isBlankOrBarePrefix,
  parseShorthandTask,
} from '@/core/timeParser';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const HOUR_HEIGHT = 56;
const GOAL_PREFIX_RE = /^(?:目标[:：]|goal[:：])\s*/i;

const store = useScheduleStore();
const goalStore = useGoalStore();
const today = computed(() => store.today);
const isToday = computed(() => store.selectedDate === today.value);

const nowMinutes = ref(currentClockMinutes());
let nowTimer: ReturnType<typeof setInterval> | null = null;

onMounted(() => {
  nowTimer = setInterval(() => {
    nowMinutes.value = currentClockMinutes();
  }, 60_000);
});

onUnmounted(() => {
  if (nowTimer) {
    clearInterval(nowTimer);
    nowTimer = null;
  }
});

const tasks = computed(() => store.selectedDayTasks);
const doneCount = computed(() => tasks.value.filter((t) => t.isDone).length);
const conflictIds = computed(() => findConflictingTaskIds(tasks.value));

const dayMeta = computed<WeekDayMeta>(() => {
  const ws = weekStartOf(store.selectedDate);
  const found = getWeekDates(ws, today.value).find((d) => d.date === store.selectedDate);
  if (found) return found;
  return {
    date: store.selectedDate,
    dayOfWeek: 1,
    weekdayLabel: '周一',
    shortWeekdayLabel: '周一',
    dayNum: Number(store.selectedDate.slice(8)),
    monthNum: Number(store.selectedDate.slice(5, 7)),
    isWeekend: false,
    isToday: isToday.value,
  };
});

const layout = computed(() => computeTimelineLayout(tasks.value, 8, 22));

const hours = computed(() => {
  const list: number[] = [];
  const lastSlotHour = Math.min(23, layout.value.endHour);
  for (let h = layout.value.startHour; h <= lastSlotHour; h += 1) {
    list.push(h);
  }
  return list;
});

const hasMidnightCap = computed(() => layout.value.endHour >= 24);

const nowLineTop = computed<number | null>(() => {
  if (!isToday.value) return null;
  const startMin = layout.value.startHour * 60;
  const endMin = layout.value.endHour * 60;
  if (nowMinutes.value < startMin || nowMinutes.value > endMin) return null;
  return 10 + ((nowMinutes.value - startMin) / 60) * HOUR_HEIGHT;
});

const freeSlots = computed(() =>
  computeFreeSlots(tasks.value, {
    dayStartHour: 8,
    dayEndHour: 22,
    minDurationMinutes: 30,
    clampFromMinutes: isToday.value ? nowMinutes.value : undefined,
  })
);

const editingTask = ref<DailyTask | null>(null);
const isAddingTask = ref(false);
const addInitialLine = ref('【】');
const addEditorNonce = ref(0);
const editorSeq = ref(0);

function padHour(h: number): string {
  return `${String(h).padStart(2, '0')}:00`;
}

function blockStyle(b: TimelineBlockLayout): Record<string, string> {
  const startMin = layout.value.startHour * 60;
  const top = 10 + ((b.startMinutes - startMin) / 60) * HOUR_HEIGHT;
  const height = Math.max(26, (b.durationMinutes / 60) * HOUR_HEIGHT - 4);
  const widthPct = 100 / b.colCount;
  const leftPct = b.colIndex * widthPct;
  return {
    top: `${top}px`,
    height: `${height}px`,
    left: `calc(${leftPct}% + ${b.colIndex > 0 ? 2 : 0}px)`,
    width: `calc(${widthPct}% - ${b.colCount > 1 ? 4 : 0}px)`,
  };
}

function flagsFor(task: DailyTask) {
  return getTaskStatusFlags(task, today.value, nowMinutes.value, conflictIds.value);
}

function startEditTask(task: DailyTask): void {
  editorSeq.value += 1;
  isAddingTask.value = false;
  editingTask.value = task;
}

function openAddForHour(hour: number): void {
  const clampedHour = Math.max(0, Math.min(23, hour));
  editorSeq.value += 1;
  editingTask.value = null;
  const endHour = Math.min(23, clampedHour + 1);
  const startLabel = `${String(clampedHour).padStart(2, '0')}:00`;
  const endLabel = clampedHour >= 23 ? '23:59' : `${String(endHour).padStart(2, '0')}:00`;
  addInitialLine.value = `【】${startLabel}-${endLabel}｜`;
  addEditorNonce.value += 1;
  isAddingTask.value = true;
}

function openBlankAdd(): void {
  editorSeq.value += 1;
  editingTask.value = null;
  addInitialLine.value = '【】';
  addEditorNonce.value += 1;
  isAddingTask.value = true;
}

function closeEditor(): void {
  editorSeq.value += 1;
  editingTask.value = null;
  isAddingTask.value = false;
}

function closeEditorIfSeq(seq: number): void {
  if (editorSeq.value === seq) {
    closeEditor();
  }
}

async function commitTimelineLine(
  raw: string,
  existing: DailyTask | null,
  targetDate: string,
  isBlur: boolean
): Promise<{ ok: boolean; kind?: 'task' | 'memo' | 'goal'; savedTask?: DailyTask; savedMemoId?: string; removed?: boolean }> {
  if (isBlankOrBarePrefix(raw)) {
    if (existing && !isBlur) {
      store.requestDeleteTask(existing);
    }
    return { ok: true, removed: true };
  }

  const trimmed = raw.trim();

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
    if (existing) {
      await store.convertTaskToGoal(existing, goalInput);
    } else {
      const createdGoal = await goalStore.saveGoal(goalInput);
      store.pushToast(`已添加跨周目标「${createdGoal.title}」`, 'success');
    }
    return { ok: true, kind: 'goal', removed: true };
  }

  const classified = classifyQuickLine(trimmed);
  if (classified.kind === 'empty') {
    if (existing && !isBlur) store.requestDeleteTask(existing);
    return { ok: true, removed: true };
  }
  if (classified.kind === 'invalid') {
    store.pushToast(classified.error, 'error');
    return { ok: false };
  }
  if (classified.kind === 'memo') {
    const memoInput = {
      memoDate: targetDate,
      content: classified.content,
      reminderTime: classified.reminderTime,
    };
    const createdMemo = existing
      ? await store.convertTaskToMemo(existing, memoInput)
      : await store.saveMemo(memoInput);
    return { ok: true, kind: 'memo', savedMemoId: createdMemo.id };
  }

  const parsed = existing ? parseShorthandTask(trimmed) : classified.parsed;
  if (!parsed.ok) {
    store.pushToast(parsed.error, 'error');
    return { ok: false };
  }

  const savedTask = await store.saveTask({
    id: existing?.id,
    taskDate: targetDate,
    startTime: parsed.startTime,
    endTime: parsed.endTime,
    title: parsed.title,
    isDone: parsed.isDone,
    sortOrder: existing?.sortOrder,
  });
  return { ok: true, kind: 'task', savedTask };
}

async function handleEditorSubmit(raw: string, isBlur: boolean): Promise<boolean> {
  const seq = editorSeq.value;
  const existing = editingTask.value;
  const date = store.selectedDate;
  const res = await commitTimelineLine(raw, existing, date, isBlur);
  if (!res.ok) {
    return false;
  }
  closeEditorIfSeq(seq);
  return true;
}

async function handleEditorReschedule(raw: string, deltaDays: -1 | 1): Promise<boolean> {
  const seq = editorSeq.value;
  const existing = editingTask.value;
  if (!existing) return false;
  const date = store.selectedDate;
  const res = await commitTimelineLine(raw, existing, date, true);
  if (!res.ok) return false;
  closeEditorIfSeq(seq);
  if (res.removed || res.kind === 'goal') return true;
  const nextDate = addDays(date, deltaDays);
  if (res.kind === 'memo' && res.savedMemoId) {
    const memo = store.memosForDate(date).find((m) => m.id === res.savedMemoId);
    if (memo) await store.moveMemoToDate(memo, nextDate);
  } else if (res.savedTask) {
    await store.moveTaskToDate(res.savedTask, nextDate);
  }
  await store.selectDate(nextDate);
  return true;
}

function handleFreeSlotClick(slot: FreeSlotItem): void {
  store.triggerCapturePrefill(`【】${slot.startTime}-${slot.endTime}｜`, store.selectedDate);
}

function formatDurationBadge(mins: number): string {
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  if (h > 0 && m > 0) return `${h}h${m}m`;
  if (h > 0) return `${h}h`;
  return `${m}m`;
}

function handleTaskDragStart(task: DailyTask, e: DragEvent): void {
  if (!e.dataTransfer) return;
  store.setDraggingTask({ id: task.id, fromDate: task.taskDate });
  e.dataTransfer.effectAllowed = 'move';
  e.dataTransfer.setData(
    'application/x-localschedule-task',
    JSON.stringify({ taskId: task.id, fromDate: task.taskDate })
  );
}

function handleTaskDragEnd(): void {
  store.setDraggingTask(null);
}
</script>

<template>
  <section class="day-view-wrap">
    <div class="day-subbar">
      <button type="button" class="back-week-btn" @click="store.backToWeekView()">
        <ArrowLeft :size="14" :stroke-width="1.9" />
        <span>返回周视图</span>
      </button>

      <span class="day-summary tabular-nums">
        待办完成 <strong>{{ doneCount }}/{{ tasks.length }}</strong>
      </span>

      <button type="button" class="add-task-pill" @click="openBlankAdd()">
        <Plus :size="13" :stroke-width="2" />
        <span>新建待办</span>
      </button>
    </div>

    <!-- Anchored Inline Editor Bar for Creating or Editing a Timeline Task -->
    <div v-if="editingTask || isAddingTask" class="timeline-editor-bar">
      <span class="editor-bar-label">
        {{ editingTask ? '编辑待办' : '新建待办' }}
      </span>
      <div class="editor-bar-input">
        <DocLineEditor
          :key="editingTask ? `edit-${editingTask.id}` : `add-${addEditorNonce}`"
          :initial-value="editingTask ? formatDailyTaskLine(editingTask) : addInitialLine"
          origin-kind="task"
          :date="store.selectedDate"
          :existing-day-tasks="tasks"
          :self-task-id="editingTask?.id"
          :is-new="!editingTask"
          :enable-line-nav="false"
          placeholder="【】14-15｜评审会议"
          :on-submit="(raw) => handleEditorSubmit(raw, false)"
          :on-blur-submit="(raw) => handleEditorSubmit(raw, true)"
          :on-cancel="closeEditor"
          :on-reschedule="editingTask ? handleEditorReschedule : undefined"
          :on-backspace-empty="
            () => {
              if (editingTask) store.requestDeleteTask(editingTask);
              closeEditor();
            }
          "
        />
      </div>
    </div>

    <div class="day-grid-scroll">
      <div class="day-grid">
        <!-- Left: Dynamic Hourly Timeline -->
        <div class="timeline-panel">
          <div
            v-for="h in hours"
            :key="h"
            class="hour-row"
            :style="{ height: `${HOUR_HEIGHT}px` }"
            :title="`点击在 ${padHour(h)} 新建待办`"
            @click="openAddForHour(h)"
          >
            <span class="hour-label tabular-nums">{{ padHour(h) }}</span>
            <div class="hour-slot" />
          </div>

          <div v-if="hasMidnightCap" class="hour-row hour-cap-row" aria-hidden="true">
            <span class="hour-label tabular-nums">24:00</span>
            <div class="hour-slot" />
          </div>

          <div class="blocks-layer">
            <div
              v-for="b in layout.blocks"
              :key="b.task.id"
              draggable="true"
              class="timeline-block"
              :class="{
                'is-done': b.task.isDone,
                'is-now': flagsFor(b.task).isNow,
                'is-conflict': flagsFor(b.task).isConflict,
                'is-short': b.isShort,
                'is-editing': editingTask?.id === b.task.id,
              }"
              :style="blockStyle(b)"
              title="双击编辑 · 拖动至左侧月历或目标区"
              @dragstart="handleTaskDragStart(b.task, $event)"
              @dragend="handleTaskDragEnd"
              @dblclick.stop="startEditTask(b.task)"
              @click.stop
            >
              <button
                type="button"
                class="check-box block-check"
                :class="{ checked: b.task.isDone }"
                :title="b.task.isDone ? '取消完成' : '标记完成'"
                @click.stop="store.toggleTaskDone(b.task)"
                @dblclick.stop
              >
                <Check v-if="b.task.isDone" :size="9.5" :stroke-width="3" />
                <Check v-else :size="8.5" :stroke-width="2.5" class="check-preview" />
              </button>

              <div class="block-body">
                <span class="block-time tabular-nums">{{ b.task.startTime }}–{{ b.task.endTime }}</span>
                <span class="block-title">{{ b.task.title }}</span>
              </div>

              <button
                type="button"
                class="block-del-btn"
                title="删除"
                aria-label="删除"
                @click.stop="store.requestDeleteTask(b.task)"
                @dblclick.stop
              >
                <Trash2 :size="11.5" />
              </button>
            </div>
          </div>

          <div
            v-if="nowLineTop !== null"
            class="timeline-nowline"
            :style="{ top: `${nowLineTop}px` }"
            aria-hidden="true"
          />
        </div>

        <!-- Right: Free Slots & Memos -->
        <aside class="day-side">
          <section class="side-card">
            <header class="side-card-head">
              <h4>{{ isToday ? '今日剩余空闲' : '全天空闲时段' }}</h4>
              <span class="side-hint">点击填入速记</span>
            </header>
            <div v-if="freeSlots.length > 0" class="free-slot-list">
              <button
                v-for="slot in freeSlots"
                :key="`${slot.startTime}-${slot.endTime}`"
                type="button"
                class="free-slot-chip tabular-nums"
                :title="`点击排入 ${slot.startTime}-${slot.endTime}`"
                @click="handleFreeSlotClick(slot)"
              >
                <span>{{ slot.startTime }}–{{ slot.endTime }}</span>
                <small>{{ formatDurationBadge(slot.durationMinutes) }}</small>
              </button>
            </div>
            <div v-else class="side-empty">该时段已排满</div>
          </section>

          <section class="side-card side-memo-card">
            <header class="side-card-head">
              <h4>当日备忘</h4>
              <span class="side-hint">双击编辑 · 支持 @时间</span>
            </header>
            <div class="side-memo-wrap">
              <DayMemosCell :day="dayMeta" :col-index="0" />
            </div>
          </section>
        </aside>
      </div>
    </div>
  </section>
</template>

<style scoped>
.day-view-wrap {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 0 26px;
}

.day-subbar {
  display: flex;
  align-items: center;
  gap: 14px;
  margin-bottom: 12px;
  flex-shrink: 0;
}

.back-week-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 10px;
  border-radius: 8px;
  border: 1px solid var(--border-hairline);
  background: var(--bg-surface);
  color: var(--text-secondary);
  font-size: 12px;
  transition: border-color 0.14s ease, color 0.14s ease;
}

.back-week-btn:hover {
  border-color: var(--border-strong);
  color: var(--text-ink);
}

.day-summary {
  font-size: 12px;
  color: var(--text-tertiary);
}

.day-summary strong {
  color: var(--text-ink);
  font-weight: 600;
}

.add-task-pill {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 28px;
  padding: 0 11px;
  border-radius: 8px;
  border: 1px dashed var(--border-strong);
  background: transparent;
  color: var(--text-secondary);
  font-size: 12px;
}

.add-task-pill:hover {
  border-color: var(--accent);
  color: var(--accent);
  background: var(--accent-soft);
}

.timeline-editor-bar {
  display: flex;
  align-items: flex-start;
  gap: 10px;
  margin-bottom: 12px;
  padding: 8px 12px;
  border-radius: var(--radius-md);
  background: var(--bg-surface);
  border: 1px solid var(--accent-border);
  flex-shrink: 0;
}

.editor-bar-label {
  padding-top: 9px;
  font-size: 11.5px;
  font-weight: 600;
  color: var(--accent);
  white-space: nowrap;
}

.editor-bar-input {
  flex: 1;
  min-width: 0;
}

.day-grid-scroll {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding-bottom: 92px;
}

.day-grid {
  display: grid;
  grid-template-columns: 1fr 310px;
  gap: 18px;
  align-items: start;
}

.timeline-panel {
  position: relative;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-lg);
  padding: 10px 0 14px;
}

.hour-row {
  display: grid;
  grid-template-columns: 64px 1fr;
  cursor: pointer;
}

.hour-row.hour-cap-row {
  height: 0;
  cursor: default;
  pointer-events: none;
}

.hour-row:hover .hour-slot {
  background: var(--bg-hover);
}

.hour-label {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--text-muted);
  text-align: right;
  padding-right: 12px;
  transform: translateY(-7px);
  user-select: none;
}

.hour-slot {
  border-top: 1px solid var(--border-hairline);
  transition: background-color 0.12s ease;
}

.blocks-layer {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 74px;
  right: 16px;
  pointer-events: none;
}

.timeline-block {
  position: absolute;
  pointer-events: auto;
  display: flex;
  align-items: flex-start;
  gap: 8px;
  padding: 6px 9px;
  border-radius: 9px;
  background: var(--accent-soft);
  border-left: 3px solid var(--accent);
  overflow: hidden;
  cursor: grab;
  transition: background-color 0.14s ease, box-shadow 0.14s ease;
}

.timeline-block:hover {
  box-shadow: var(--shadow-xs);
}

.timeline-block.is-now {
  background: var(--seal-soft);
  border-left-color: var(--seal);
}

.timeline-block.is-conflict {
  border-left-color: var(--seal);
}

.timeline-block.is-done {
  background: var(--success-soft);
  border-left-color: var(--success);
}

.timeline-block.is-editing {
  box-shadow: 0 0 0 2px var(--accent);
}

.timeline-block.is-short {
  align-items: center;
  padding-top: 0;
  padding-bottom: 0;
}

.block-check {
  margin-top: 2px;
}

.timeline-block.is-short .block-check {
  margin-top: 0;
}

.block-body {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 1px;
}

.timeline-block.is-short .block-body {
  flex-direction: row;
  align-items: center;
  gap: 8px;
}

.block-time {
  font-family: var(--font-mono);
  font-size: 10.5px;
  color: var(--accent);
  white-space: nowrap;
}

.timeline-block.is-now .block-time,
.timeline-block.is-conflict .block-time {
  color: var(--seal);
}

.timeline-block.is-done .block-time {
  color: var(--success);
}

.block-title {
  font-size: 12.5px;
  font-weight: 500;
  color: var(--text-ink);
  line-height: 1.35;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.timeline-block.is-done .block-title {
  color: var(--text-tertiary);
  text-decoration: line-through;
}

.block-del-btn {
  flex-shrink: 0;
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

.timeline-block:hover .block-del-btn {
  opacity: 1;
}

.block-del-btn:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

.timeline-nowline {
  position: absolute;
  left: 64px;
  right: 0;
  height: 0;
  border-top: 1.5px solid var(--seal);
  pointer-events: none;
}

.timeline-nowline::before {
  content: '';
  position: absolute;
  left: -4px;
  top: -5px;
  width: 8px;
  height: 8px;
  border-radius: 50%;
  background: var(--seal);
}

/* Right Sidebar Cards */
.day-side {
  display: flex;
  flex-direction: column;
  gap: 14px;
}

.side-card {
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-lg);
  padding: 14px;
}

.side-card-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 10px;
}

.side-card-head h4 {
  margin: 0;
  font-size: 11px;
  letter-spacing: 0.08em;
  color: var(--text-tertiary);
  font-weight: 500;
}

.side-hint {
  font-size: 10.5px;
  color: var(--text-muted);
}

.free-slot-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.free-slot-chip {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  font-family: var(--font-mono);
  font-size: 11px;
  padding: 4px 8px;
  border-radius: 7px;
  border: 1px solid transparent;
  background: var(--success-soft);
  color: var(--success);
  transition: border-color 0.14s ease, transform 0.12s ease;
}

.free-slot-chip:hover {
  border-color: var(--success-border);
  transform: translateY(-1px);
}

.free-slot-chip small {
  opacity: 0.78;
  font-size: 10px;
}

.side-empty {
  font-size: 12px;
  color: var(--text-muted);
  font-style: italic;
}

.side-memo-wrap :deep(.memo-zone) {
  border-top: none;
  padding: 0;
  min-height: 90px;
}

@media (max-width: 960px) {
  .day-view-wrap {
    padding: 0 14px;
  }
  .day-grid {
    grid-template-columns: 1fr;
  }
}
</style>
