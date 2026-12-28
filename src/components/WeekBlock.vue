<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { ArrowUpRight, Download } from 'lucide-vue-next';
import DayMemosCell from '@/components/DayMemosCell.vue';
import DayTasksCell from '@/components/DayTasksCell.vue';
import WeeklyFocusPanel from '@/components/WeeklyFocusPanel.vue';
import { formatWeekRangeLabel, getWeekDates } from '@/core/dateUtils';
import { currentClockMinutes, timeToMinutes } from '@/core/scheduleInsights';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const props = defineProps<{
  weekStart: string;
}>();

const emit = defineEmits<{
  exportWeek: [weekStart: string];
}>();

const store = useScheduleStore();
const today = computed(() => store.today);

const days = computed(() => getWeekDates(props.weekStart, today.value));
const showWeekend = computed(() => store.isWeekWeekendExpanded(props.weekStart));
const weekRangeLabel = computed(() => formatWeekRangeLabel(props.weekStart));
const focusedDate = computed(() => store.focusedDateForWeek(props.weekStart));

const dragOverDate = ref<string | null>(null);
const nowMinutes = ref(currentClockMinutes());
let nowTimer: ReturnType<typeof setInterval> | null = null;

function updateClock(): void {
  nowMinutes.value = currentClockMinutes();
}

const nowTimeLabel = computed(() => {
  const hh = String(Math.floor(nowMinutes.value / 60)).padStart(2, '0');
  const mm = String(nowMinutes.value % 60).padStart(2, '0');
  return `${hh}:${mm}`;
});

const nowPct = computed(() => {
  const S = 8 * 60;
  const SPAN = 14 * 60;
  if (nowMinutes.value < S || nowMinutes.value > S + SPAN) return null;
  return ((nowMinutes.value - S) / SPAN) * 100;
});

function clearDragHover(): void {
  dragOverDate.value = null;
}

onMounted(() => {
  updateClock();
  nowTimer = setInterval(updateClock, 60_000);
  window.addEventListener('dragend', clearDragHover);
});

onUnmounted(() => {
  if (nowTimer) {
    clearInterval(nowTimer);
    nowTimer = null;
  }
  window.removeEventListener('dragend', clearDragHover);
});

const bundle = computed(() => store.weeksByStart[props.weekStart]);

const ribbonStats = computed(() => {
  const focuses = bundle.value?.focuses ?? [];
  const tasks = bundle.value?.tasks ?? [];
  const taskDone = tasks.filter((t) => t.isDone).length;
  const focusDone = focuses.filter((f) => f.isDone).length;

  const segments = days.value.map((day) => {
    const dayTasks = store.tasksForDate(day.date);
    const done = dayTasks.filter((t) => t.isDone).length;
    const pct = dayTasks.length > 0 ? Math.round((done / dayTasks.length) * 100) : 0;
    return {
      date: day.date,
      label: `${day.weekdayLabel} ${done}/${dayTasks.length}`,
      pct,
      isToday: day.isToday,
    };
  });

  return {
    taskDone,
    taskTotal: tasks.length,
    focusDone,
    focusTotal: focuses.length,
    segments,
  };
});

interface DensitySegment {
  id: string;
  leftPct: number;
  widthPct: number;
  isDone: boolean;
}

function densitySegmentsForDate(date: string): DensitySegment[] {
  const dayTasks = store.tasksForDate(date);
  const START_MIN = 8 * 60;
  const SPAN_MIN = 14 * 60;
  return dayTasks.map((t) => {
    const start = Math.max(START_MIN, Math.min(START_MIN + SPAN_MIN, timeToMinutes(t.startTime)));
    const end = Math.max(start + 15, Math.min(START_MIN + SPAN_MIN, timeToMinutes(t.endTime)));
    const leftPct = ((start - START_MIN) / SPAN_MIN) * 100;
    const widthPct = Math.max(2, ((end - start) / SPAN_MIN) * 100);
    return {
      id: t.id,
      leftPct,
      widthPct: Math.min(100 - leftPct, widthPct),
      isDone: t.isDone,
    };
  });
}

function dayLoadLabel(date: string): string {
  const ts = store.tasksForDate(date);
  const ms = store.memosForDate(date);
  if (ts.length > 0) {
    return `${ts.filter((t) => t.isDone).length}/${ts.length}`;
  }
  if (ms.length > 0) {
    return `${ms.length} 备忘`;
  }
  return '';
}

function handleDayColClick(date: string, isWeekend: boolean): void {
  if (isWeekend && !showWeekend.value) {
    store.toggleWeekWeekend(props.weekStart);
    store.setFocusedDateForWeek(props.weekStart, date);
    return;
  }
  store.setFocusedDateForWeek(props.weekStart, date);
}

function handleDayHeadClick(date: string, isWeekend: boolean): void {
  if (isWeekend) {
    if (!showWeekend.value) {
      store.toggleWeekWeekend(props.weekStart);
      store.setFocusedDateForWeek(props.weekStart, date);
    } else if (focusedDate.value === date) {
      store.toggleWeekWeekend(props.weekStart);
    } else {
      store.setFocusedDateForWeek(props.weekStart, date);
    }
    return;
  }
  store.setFocusedDateForWeek(props.weekStart, date);
}

function handleExportClick(): void {
  store.setActiveWeek(props.weekStart);
  emit('exportWeek', props.weekStart);
}

function findTaskAcrossWeeks(taskId: string): DailyTask | null {
  for (const b of Object.values(store.weeksByStart)) {
    const found = b.tasks.find((t) => t.id === taskId);
    if (found) return found;
  }
  return null;
}

function handleColDragOver(date: string, isWeekend: boolean, e: DragEvent): void {
  if (!e.dataTransfer?.types.includes('application/x-localschedule-task')) return;
  if (store.draggingTask?.fromDate === date) {
    dragOverDate.value = null;
    return;
  }
  e.preventDefault();
  e.dataTransfer.dropEffect = 'move';
  dragOverDate.value = date;
  if (isWeekend && !showWeekend.value) {
    store.toggleWeekWeekend(props.weekStart);
  }
}

function handleColDragLeave(date: string, e: DragEvent): void {
  const related = e.relatedTarget as Node | null;
  const current = e.currentTarget as HTMLElement | null;
  if (current && related && current.contains(related)) return;
  if (dragOverDate.value === date) {
    dragOverDate.value = null;
  }
}

async function handleColDrop(targetDate: string, e: DragEvent): Promise<void> {
  dragOverDate.value = null;
  const raw = e.dataTransfer?.getData('application/x-localschedule-task');
  if (!raw) return;
  e.preventDefault();
  try {
    const payload = JSON.parse(raw) as { taskId: string; fromDate: string };
    if (!payload.taskId || payload.fromDate === targetDate) return;
    const task = findTaskAcrossWeeks(payload.taskId);
    if (!task) return;
    store.setFocusedDateForWeek(props.weekStart, targetDate);
    await store.moveTaskToDate(task, targetDate);
  } catch {
    // ignore malformed drag payload
  }
}
</script>

<template>
  <section class="week-stage" :data-week-start="weekStart">
    <!-- Week Progress Ribbon -->
    <div class="week-ribbon">
      <span class="ribbon-stat">
        本周完成 <strong class="tabular-nums">{{ ribbonStats.taskDone }}/{{ ribbonStats.taskTotal }}</strong>
      </span>
      <div class="ribbon-bar" aria-label="本周每日完成度">
        <div
          v-for="seg in ribbonStats.segments"
          :key="seg.date"
          class="ribbon-seg"
          :class="{ 'is-today': seg.isToday }"
          :title="seg.label"
        >
          <span class="ribbon-seg-fill" :style="{ width: `${seg.pct}%` }" />
        </div>
      </div>
      <span class="ribbon-stat">
        重点 <strong class="tabular-nums">{{ ribbonStats.focusDone }}/{{ ribbonStats.focusTotal }}</strong>
      </span>
      <button
        type="button"
        class="ribbon-export-btn"
        title="导出本周 Markdown"
        @click="handleExportClick()"
      >
        <Download :size="13" :stroke-width="1.8" />
        <span>导出</span>
      </button>
    </div>

    <!-- Scheme A: Single-Row Compact Weekly Focus Ribbon -->
    <WeeklyFocusPanel :week-start="weekStart" />

    <!-- 7-Day Elastic Board -->
    <div class="week-board-scroll" role="grid" :aria-label="`${weekRangeLabel} 日程`">
      <div class="week-board">
        <article
          v-for="(day, colIndex) in days"
          :key="day.date"
          class="day-col"
          :class="{
            'is-focused': focusedDate === day.date && (!day.isWeekend || showWeekend),
            'is-today': day.isToday,
            'is-past': day.date < today,
            'is-weekend': day.isWeekend,
            'is-weekend-collapsed': day.isWeekend && !showWeekend,
            'is-drop-target': dragOverDate === day.date,
          }"
          @click="handleDayColClick(day.date, day.isWeekend)"
          @dragover="handleColDragOver(day.date, day.isWeekend, $event)"
          @dragleave="handleColDragLeave(day.date, $event)"
          @drop="handleColDrop(day.date, $event)"
        >
          <header
            class="day-head"
            :title="day.isWeekend && !showWeekend ? '点击展开周末' : undefined"
            @click.stop="handleDayHeadClick(day.date, day.isWeekend)"
          >
            <span class="day-num tabular-nums">{{ day.dayNum }}</span>
            <span class="day-dow">{{ day.weekdayLabel }}</span>
            <span v-if="dayLoadLabel(day.date)" class="day-load tabular-nums">
              {{ dayLoadLabel(day.date) }}
            </span>
            <button
              v-if="!day.isWeekend || showWeekend"
              type="button"
              class="open-day-btn"
              title="进入日视图"
              aria-label="进入日视图"
              @click.stop="store.openDayView(day.date)"
            >
              <ArrowUpRight :size="12.5" :stroke-width="1.8" />
            </button>
          </header>

          <!-- Focused Column 08-22 Time Ruler -->
          <div
            v-if="!day.isWeekend || showWeekend"
            class="day-ruler"
            :class="{ 'is-open': focusedDate === day.date }"
            aria-hidden="true"
          >
            <div class="ruler-scale tabular-nums">
              <span>08</span><span>12</span><span>16</span><span>22</span>
            </div>
            <div class="ruler-track">
              <span
                v-for="seg in densitySegmentsForDate(day.date)"
                :key="seg.id"
                class="ruler-block"
                :class="{ 'is-done': seg.isDone }"
                :style="{ left: `${seg.leftPct}%`, width: `${seg.widthPct}%` }"
              />
              <span
                v-if="day.isToday && nowPct !== null"
                class="ruler-now"
                :data-time="nowTimeLabel"
                :style="{ left: `${nowPct}%` }"
              />
            </div>
          </div>

          <div v-if="!day.isWeekend || showWeekend" class="day-body">
            <DayTasksCell
              :day="day"
              :col-index="colIndex"
              :is-last-col="colIndex === days.length - 1"
              :now-minutes="nowMinutes"
            />
            <DayMemosCell
              :day="day"
              :col-index="colIndex"
              :is-last-col="colIndex === days.length - 1"
            />
          </div>
        </article>
      </div>
    </div>
  </section>
</template>

<style scoped>
.week-stage {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

/* Week Progress Ribbon */
.week-ribbon {
  display: flex;
  align-items: center;
  gap: 14px;
  margin-bottom: 12px;
  font-size: 12px;
  color: var(--text-tertiary);
  flex-shrink: 0;
}

.ribbon-stat strong {
  color: var(--text-ink);
  font-weight: 600;
}

.ribbon-bar {
  flex: 1;
  max-width: 380px;
  display: grid;
  grid-template-columns: repeat(7, 1fr);
  gap: 4px;
}

.ribbon-seg {
  height: 3px;
  border-radius: 2px;
  background: var(--border-strong);
  overflow: hidden;
}

.ribbon-seg-fill {
  display: block;
  height: 100%;
  background: var(--text-ink);
  transition: width 0.4s var(--ease-fluid);
}

.ribbon-seg.is-today .ribbon-seg-fill {
  background: var(--seal);
}

.ribbon-export-btn {
  margin-left: auto;
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: 24px;
  padding: 0 8px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--text-tertiary);
  font-size: 11.5px;
  transition: background-color 0.14s ease, color 0.14s ease;
}

.ribbon-export-btn:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

/* Elastic 7-Day Paper Board */
.week-board-scroll {
  flex: 1;
  min-height: 0;
  overflow: auto;
  padding-bottom: 84px;
}

.week-board {
  display: flex;
  min-height: 100%;
  min-width: 780px;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-task-card);
  overflow: hidden;
}

.day-col {
  position: relative;
  flex: 1 1 0;
  min-width: 112px;
  display: flex;
  flex-direction: column;
  border-left: 1px solid var(--border-hairline);
  transition: flex-grow 0.42s var(--ease-fluid), background-color 0.2s ease;
  will-change: flex-grow;
}

.day-col:first-child {
  border-left: none;
}

.day-col.is-focused {
  flex-grow: 2.1;
}

.day-col.is-today {
  background: linear-gradient(180deg, var(--seal-soft), transparent 150px);
}

.day-col.is-weekend-collapsed {
  flex: 0 0 60px;
  min-width: 60px;
  background: repeating-linear-gradient(
    135deg,
    transparent 0 6px,
    var(--border-subtle) 6px 7px
  );
  cursor: pointer;
}

.day-col.is-weekend-collapsed:hover {
  background-color: var(--bg-hover);
}

.day-col.is-drop-target {
  background: var(--accent-soft);
}

.day-head {
  display: flex;
  align-items: baseline;
  gap: 7px;
  padding: 13px 12px 9px;
  user-select: none;
  cursor: pointer;
}

.day-num {
  font-family: var(--font-display);
  font-size: 25px;
  line-height: 1;
  letter-spacing: -0.02em;
  color: var(--text-ink);
}

.day-dow {
  font-size: 12px;
  color: var(--text-tertiary);
}

.day-col.is-past .day-num {
  color: var(--text-tertiary);
}

.day-col.is-today .day-num,
.day-col.is-today .day-dow {
  color: var(--seal);
}

.day-load {
  margin-left: auto;
  font-size: 11px;
  color: var(--text-muted);
}

.open-day-btn {
  width: 22px;
  height: 22px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  opacity: 0;
  transition: opacity 0.14s ease, background-color 0.14s ease, color 0.14s ease;
}

.day-col:hover .open-day-btn,
.day-col.is-focused .open-day-btn {
  opacity: 1;
}

.open-day-btn:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.day-col.is-weekend-collapsed .day-head {
  flex-direction: column;
  align-items: center;
  gap: 4px;
  padding: 14px 4px;
}

.day-col.is-weekend-collapsed .day-load {
  margin: 6px 0 0;
  text-align: center;
}

/* Focused Time Ruler */
.day-ruler {
  margin: 0 12px;
  height: 0;
  opacity: 0;
  overflow: hidden;
  transition: height 0.34s var(--ease-fluid), opacity 0.24s ease, margin-bottom 0.34s var(--ease-fluid);
}

.day-ruler.is-open {
  height: 40px;
  opacity: 1;
  margin-bottom: 8px;
}

.ruler-scale {
  display: flex;
  justify-content: space-between;
  font-family: var(--font-mono);
  font-size: 9.5px;
  color: var(--text-muted);
}

.ruler-track {
  position: relative;
  height: 9px;
  margin-top: 3px;
  border-radius: 3px;
  background: var(--border-hairline);
}

.ruler-block {
  position: absolute;
  top: 0;
  bottom: 0;
  border-radius: 2px;
  background: var(--accent);
  opacity: 0.78;
}

.ruler-block.is-done {
  background: var(--success);
  opacity: 0.58;
}

.ruler-now {
  position: absolute;
  top: -3px;
  bottom: -3px;
  width: 2px;
  background: var(--seal);
  border-radius: 1px;
}

.ruler-now::after {
  content: attr(data-time);
  position: absolute;
  top: 14px;
  left: 50%;
  transform: translateX(-50%);
  font-family: var(--font-mono);
  font-size: 9.5px;
  color: var(--seal);
  white-space: nowrap;
}

.day-body {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}
</style>
