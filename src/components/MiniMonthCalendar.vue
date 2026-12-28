<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { ChevronLeft, ChevronRight } from 'lucide-vue-next';
import {
  addDays,
  getMonthGridDates,
  parseLocalDate,
  weekStartOf,
} from '@/core/dateUtils';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const store = useScheduleStore();

const initialDate = parseLocalDate(store.activeWeekStart);
const viewYear = ref(initialDate.getFullYear());
const viewMonth = ref(initialDate.getMonth() + 1); // 1..12
const dragOverDate = ref<string | null>(null);

const MONTH_NAMES = [
  '一月',
  '二月',
  '三月',
  '四月',
  '五月',
  '六月',
  '七月',
  '八月',
  '九月',
  '十月',
  '十一月',
  '十二月',
] as const;

const DOW_LABELS = ['一', '二', '三', '四', '五', '六', '日'] as const;

const monthHeading = computed(() => {
  const curYear = new Date().getFullYear();
  const mName = MONTH_NAMES[viewMonth.value - 1] ?? `${viewMonth.value}月`;
  return viewYear.value === curYear ? mName : `${viewYear.value} · ${mName}`;
});

const activeWeekStart = computed(() => store.activeWeekStart);
const activeWeekEnd = computed(() => addDays(store.activeWeekStart, 6));

const cells = computed(() => getMonthGridDates(viewYear.value, viewMonth.value, store.today));

watch(
  () => store.activeWeekStart,
  (nextWeekStart) => {
    // Sync displayed month when active week moves outside current displayed month
    const mon = parseLocalDate(nextWeekStart);
    const sun = parseLocalDate(addDays(nextWeekStart, 6));
    const inView =
      (mon.getFullYear() === viewYear.value && mon.getMonth() + 1 === viewMonth.value) ||
      (sun.getFullYear() === viewYear.value && sun.getMonth() + 1 === viewMonth.value);
    if (!inView) {
      viewYear.value = mon.getFullYear();
      viewMonth.value = mon.getMonth() + 1;
    }
  }
);

watch(
  cells,
  (grid) => {
    if (grid.length > 0) {
      void store.loadDateActivity(grid[0].date, grid[grid.length - 1].date);
    }
  },
  { immediate: true }
);

function stepMonth(delta: number): void {
  const next = new Date(viewYear.value, viewMonth.value - 1 + delta, 1);
  viewYear.value = next.getFullYear();
  viewMonth.value = next.getMonth() + 1;
}

function isInActiveWeek(date: string): boolean {
  return date >= activeWeekStart.value && date <= activeWeekEnd.value;
}

function activityStatsFor(date: string): {
  taskCount: number;
  doneTaskCount: number;
  memoCount: number;
} | null {
  const ws = weekStartOf(date);
  const bucket = store.weeksByStart[ws];
  if (bucket) {
    const dayTasks = bucket.tasks.filter((t) => t.taskDate === date);
    const dayMemos = bucket.memos.filter((m) => m.memoDate === date);
    return {
      taskCount: dayTasks.length,
      doneTaskCount: dayTasks.filter((t) => t.isDone).length,
      memoCount: dayMemos.length,
    };
  }
  const act = store.activityByDate[date];
  return act ?? null;
}

function hasActivity(date: string): boolean {
  const act = activityStatsFor(date);
  return Boolean(act && (act.taskCount > 0 || act.memoCount > 0));
}

function cellTitle(date: string): string {
  const act = activityStatsFor(date);
  if (!act || (act.taskCount === 0 && act.memoCount === 0)) return date;
  const parts: string[] = [];
  if (act.taskCount > 0) parts.push(`待办 ${act.doneTaskCount}/${act.taskCount}`);
  if (act.memoCount > 0) parts.push(`备忘 ${act.memoCount}`);
  return `${date} · ${parts.join(' · ')}`;
}

async function handleSelectDate(date: string): Promise<void> {
  await store.selectDate(date);
}

function findTaskInStore(taskId: string): DailyTask | null {
  for (const bundle of Object.values(store.weeksByStart)) {
    const found = bundle.tasks.find((t) => t.id === taskId);
    if (found) return found;
  }
  return null;
}

function handleCellDragOver(date: string, e: DragEvent): void {
  if (!e.dataTransfer?.types.includes('application/x-localschedule-task')) return;
  if (store.draggingTask?.fromDate === date) {
    dragOverDate.value = null;
    return;
  }
  e.preventDefault();
  e.dataTransfer.dropEffect = 'move';
  dragOverDate.value = date;
}

function handleCellDragLeave(date: string, e: DragEvent): void {
  const related = e.relatedTarget as Node | null;
  const current = e.currentTarget as HTMLElement | null;
  if (current && related && current.contains(related)) return;
  if (dragOverDate.value === date) {
    dragOverDate.value = null;
  }
}

function clearDragHover(): void {
  dragOverDate.value = null;
}

onMounted(() => {
  window.addEventListener('dragend', clearDragHover);
});

onUnmounted(() => {
  window.removeEventListener('dragend', clearDragHover);
});

async function handleCellDrop(targetDate: string, e: DragEvent): Promise<void> {
  dragOverDate.value = null;
  const raw = e.dataTransfer?.getData('application/x-localschedule-task');
  if (!raw) return;
  e.preventDefault();
  try {
    const payload = JSON.parse(raw) as { taskId: string; fromDate: string };
    if (!payload.taskId || payload.fromDate === targetDate) return;
    const task = findTaskInStore(payload.taskId);
    if (!task) return;
    await store.moveTaskToDate(task, targetDate);
  } catch {
    // ignore malformed drag payload
  }
}
</script>

<template>
  <section class="mini-cal" aria-label="迷你月历">
    <div class="mini-head">
      <strong class="mini-title">{{ monthHeading }}</strong>
      <div class="mini-arrows">
        <button type="button" class="mini-nav-btn" title="上一月" aria-label="上一月" @click="stepMonth(-1)">
          <ChevronLeft :size="13" :stroke-width="2" />
        </button>
        <button type="button" class="mini-nav-btn" title="下一月" aria-label="下一月" @click="stepMonth(1)">
          <ChevronRight :size="13" :stroke-width="2" />
        </button>
      </div>
    </div>

    <div class="mini-grid tabular-nums">
      <span v-for="dow in DOW_LABELS" :key="dow" class="mini-dow">{{ dow }}</span>

      <button
        v-for="cell in cells"
        :key="cell.date"
        type="button"
        class="mini-day"
        :class="{
          'is-out': !cell.inCurrentMonth,
          'is-inweek': isInActiveWeek(cell.date),
          'is-week-start': cell.date === activeWeekStart,
          'is-week-end': cell.date === activeWeekEnd,
          'is-selected': cell.date === store.selectedDate,
          'is-today': cell.isToday,
          'has-activity': hasActivity(cell.date),
          'is-drop-target': dragOverDate === cell.date,
        }"
        :title="dragOverDate === cell.date ? `松开改期至 ${cell.date}` : cellTitle(cell.date)"
        @click="handleSelectDate(cell.date)"
        @dragover="handleCellDragOver(cell.date, $event)"
        @dragleave="handleCellDragLeave(cell.date, $event)"
        @drop="handleCellDrop(cell.date, $event)"
      >
        <span>{{ cell.dayNum }}</span>
      </button>
    </div>
  </section>
</template>

<style scoped>
.mini-cal {
  user-select: none;
  -webkit-user-select: none;
}

.mini-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 8px;
}

.mini-title {
  font-family: var(--font-display);
  font-size: 15px;
  font-weight: 500;
  color: var(--text-ink);
  letter-spacing: -0.01em;
}

.mini-arrows {
  display: inline-flex;
  gap: 2px;
}

.mini-nav-btn {
  width: 22px;
  height: 22px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: background-color 0.14s ease, color 0.14s ease;
}

.mini-nav-btn:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.mini-grid {
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  row-gap: 2px;
  text-align: center;
  font-size: 11.5px;
}

.mini-dow {
  color: var(--text-muted);
  font-size: 10.5px;
  padding-bottom: 4px;
}

.mini-day {
  position: relative;
  height: 26px;
  border: none;
  background: transparent;
  color: var(--text-secondary);
  border-radius: 6px;
  font-size: 11.5px;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: background-color 0.14s ease, color 0.14s ease, box-shadow 0.14s ease;
}

.mini-day span {
  pointer-events: none;
}

.mini-day:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.mini-day.is-out {
  color: var(--text-muted);
}

.mini-day.is-inweek {
  background: var(--bg-surface);
  color: var(--text-ink);
  border-radius: 0;
}

.mini-day.is-inweek.is-week-start {
  border-radius: 6px 0 0 6px;
}

.mini-day.is-inweek.is-week-end {
  border-radius: 0 6px 6px 0;
}

.mini-day.is-selected:not(.is-today) {
  font-weight: 600;
  box-shadow: inset 0 0 0 1px var(--border-strong);
}

.mini-day.is-today {
  color: var(--seal);
  font-weight: 600;
}

.mini-day.has-activity::after {
  content: '';
  position: absolute;
  left: 50%;
  bottom: 3px;
  width: 3px;
  height: 3px;
  margin-left: -1.5px;
  border-radius: 50%;
  background: var(--text-muted);
}

.mini-day.is-today.has-activity::after {
  background: var(--seal);
}

.mini-day.is-drop-target {
  background: var(--accent-soft) !important;
  color: var(--accent) !important;
  border-radius: 6px !important;
  box-shadow: inset 0 0 0 1.5px var(--accent);
  font-weight: 600;
}
</style>
