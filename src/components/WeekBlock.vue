<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { ArrowUpRight, ChevronLeft, ChevronRight, Download, PanelRightClose } from 'lucide-vue-next';
import DayMemosCell from '@/components/DayMemosCell.vue';
import DayTasksCell from '@/components/DayTasksCell.vue';
import WeeklyFocusPanel from '@/components/WeeklyFocusPanel.vue';
import { formatWeekRangeLabel, getWeekDates, todayStr } from '@/core/dateUtils';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const props = defineProps<{
  weekStart: string;
}>();

const emit = defineEmits<{
  exportWeek: [weekStart: string];
}>();

const store = useScheduleStore();
const today = todayStr();

const days = computed(() => getWeekDates(props.weekStart, today));
const showWeekend = computed(() => store.isWeekWeekendExpanded(props.weekStart));
const visibleDays = computed(() => (showWeekend.value ? days.value : days.value.slice(0, 5)));
const weekendCount = computed(() => store.weekendItemCount(props.weekStart));
const weekRangeLabel = computed(() => formatWeekRangeLabel(props.weekStart));
const isCurrentWeek = computed(() => days.value.some((d) => d.isToday));
const isActiveWeek = computed(() => store.activeWeekStart === props.weekStart);
const focusedDate = computed(() => store.focusedDateForWeek(props.weekStart));

const dragOverDate = ref<string | null>(null);
const nowTimeLabel = ref('');
let nowTimer: ReturnType<typeof setInterval> | null = null;

function updateNowLabel(): void {
  const now = new Date();
  const hh = String(now.getHours()).padStart(2, '0');
  const mm = String(now.getMinutes()).padStart(2, '0');
  nowTimeLabel.value = `${hh}:${mm}`;
}

onMounted(() => {
  updateNowLabel();
  nowTimer = setInterval(updateNowLabel, 60_000);
});

onUnmounted(() => {
  if (nowTimer) {
    clearInterval(nowTimer);
    nowTimer = null;
  }
});

const bundle = computed(() => store.weeksByStart[props.weekStart]);

const progressStats = computed(() => {
  const focuses = bundle.value?.focuses ?? [];
  const tasks = bundle.value?.tasks ?? [];
  const total = focuses.length + tasks.length;
  const done = focuses.filter((f) => f.isDone).length + tasks.filter((t) => t.isDone).length;
  const percent = total > 0 ? Math.round((done / total) * 100) : 0;

  const parts: string[] = [];
  if (focuses.length > 0) {
    parts.push(`重点 ${focuses.filter((f) => f.isDone).length}/${focuses.length}`);
  }
  if (tasks.length > 0) {
    parts.push(`任务 ${tasks.filter((t) => t.isDone).length}/${tasks.length}`);
  }
  return {
    total,
    percent,
    text: parts.join(' · '),
  };
});

function parseMinutes(hhmm: string): number {
  const [h, m] = hhmm.split(':').map(Number);
  if (!Number.isFinite(h) || !Number.isFinite(m)) return 480;
  return h * 60 + m;
}

interface DensitySegment {
  id: string;
  leftPct: number;
  widthPct: number;
  isDone: boolean;
}

function densitySegmentsForDate(date: string): DensitySegment[] {
  const dayTasks = store.tasksForDate(date);
  const START_MIN = 8 * 60; // 08:00
  const SPAN_MIN = 14 * 60; // 08:00 - 22:00
  return dayTasks.map((t) => {
    const start = Math.max(START_MIN, Math.min(START_MIN + SPAN_MIN, parseMinutes(t.startTime)));
    const end = Math.max(start + 15, Math.min(START_MIN + SPAN_MIN, parseMinutes(t.endTime)));
    const leftPct = ((start - START_MIN) / SPAN_MIN) * 100;
    const widthPct = Math.max(3, ((end - start) / SPAN_MIN) * 100);
    return {
      id: t.id,
      leftPct,
      widthPct: Math.min(100 - leftPct, widthPct),
      isDone: t.isDone,
    };
  });
}

function handleFocusDay(date: string): void {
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

function handleColDragOver(date: string, e: DragEvent): void {
  if (!e.dataTransfer?.types.includes('application/x-localschedule-task')) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = 'move';
  dragOverDate.value = date;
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
  <section
    class="week-block"
    :class="{ 'is-current': isCurrentWeek, 'is-active': isActiveWeek }"
    :data-week-start="weekStart"
    @mousedown="store.setActiveWeek(weekStart)"
  >
    <header class="week-block-head">
      <div class="week-title-wrap">
        <span class="week-range tabular-nums">{{ weekRangeLabel }}</span>
        <span v-if="isCurrentWeek" class="current-week-badge">本周</span>
      </div>

      <div class="week-meta">
        <div v-if="progressStats.text" class="progress-group">
          <span class="summary-text tabular-nums">{{ progressStats.text }}</span>
          <span
            class="mini-progress"
            :title="`本周完成度 ${progressStats.percent}%`"
            aria-hidden="true"
          >
            <span class="mini-progress-fill" :style="{ width: `${progressStats.percent}%` }" />
          </span>
        </div>
        <button
          type="button"
          class="icon-btn export-week-btn"
          title="导出本周 Markdown"
          @click.stop="handleExportClick()"
        >
          <Download :size="13" :stroke-width="1.8" />
        </button>
      </div>
    </header>

    <WeeklyFocusPanel :week-start="weekStart" />

    <div class="week-flex-container" role="grid" :aria-label="`${weekRangeLabel} 日程`">
      <div class="week-elastic-row">
        <div
          v-for="(day, colIndex) in visibleDays"
          :key="day.date"
          class="day-column"
          :class="{
            'is-focused': focusedDate === day.date,
            'is-today': day.isToday,
            'is-weekend': day.isWeekend,
            'is-last-col': showWeekend && colIndex === visibleDays.length - 1,
            'is-drop-target': dragOverDate === day.date,
          }"
          @click="handleFocusDay(day.date)"
          @dragover="handleColDragOver(day.date, $event)"
          @dragleave="handleColDragLeave(day.date, $event)"
          @drop="handleColDrop(day.date, $event)"
        >
          <span class="focus-hairline" aria-hidden="true" />

          <header class="day-header">
            <div class="day-heading">
              <span class="weekday-text">{{ day.weekdayLabel }}</span>
              <span class="day-number tabular-nums" :class="{ 'is-today-num': day.isToday }">
                {{ day.dayNum }}
              </span>
            </div>

            <div class="day-header-actions">
              <button
                v-if="showWeekend && colIndex === 6"
                type="button"
                class="collapse-weekend-btn"
                title="收起本周周末"
                @click.stop="store.toggleWeekWeekend(weekStart)"
              >
                <PanelRightClose :size="12" :stroke-width="1.8" />
              </button>
              <button
                type="button"
                class="open-day-btn"
                title="进入日视图"
                @click.stop="store.openDayView(day.date)"
              >
                <ArrowUpRight :size="12" :stroke-width="1.8" />
              </button>
            </div>
          </header>

          <!-- Ambient 08:00–22:00 Time Density Rhythm Strip -->
          <div class="density-strip" aria-hidden="true">
            <span
              v-for="seg in densitySegmentsForDate(day.date)"
              :key="seg.id"
              class="density-seg"
              :class="{ 'is-done': seg.isDone }"
              :style="{ left: `${seg.leftPct}%`, width: `${seg.widthPct}%` }"
            />
          </div>

          <!-- Smooth 0fr <-> 1fr Live "Now" Indicator on Today when focused -->
          <div
            v-if="day.isToday"
            class="now-indicator-wrap"
            :class="{ 'is-visible': focusedDate === day.date }"
          >
            <div class="now-indicator-inner">
              <div class="now-indicator">
                <span class="now-dot" />
                <span class="now-time tabular-nums">{{ nowTimeLabel }}</span>
                <span class="now-line" />
              </div>
            </div>
          </div>

          <DayTasksCell
            :day="day"
            :col-index="colIndex"
            :is-last-col="showWeekend && colIndex === visibleDays.length - 1"
          />

          <DayMemosCell
            :day="day"
            :col-index="colIndex"
            :is-last-col="showWeekend && colIndex === visibleDays.length - 1"
          />
        </div>

        <!-- 右侧周末展开/收起对称窄条 -->
        <button
          type="button"
          class="weekend-rail"
          :class="{
            'is-expanded': showWeekend,
            'has-items': !showWeekend && weekendCount > 0,
          }"
          :title="
            showWeekend
              ? '收起本周周末'
              : weekendCount > 0
                ? `展开周末（${weekendCount} 条记录）`
                : '展开本周周末'
          "
          @click.stop="store.toggleWeekWeekend(weekStart)"
        >
          <ChevronRight v-if="showWeekend" :size="12" :stroke-width="1.9" class="rail-chevron" />
          <ChevronLeft v-else :size="12" :stroke-width="1.9" class="rail-chevron" />
          <span class="rail-label">{{ showWeekend ? '收起' : '周末' }}</span>
          <span v-if="!showWeekend && weekendCount > 0" class="rail-badge tabular-nums">
            {{ weekendCount }}
          </span>
        </button>
      </div>
    </div>
  </section>
</template>

<style scoped>
.week-block {
  scroll-margin-top: 16px;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  border-radius: var(--radius-lg);
  box-shadow: var(--shadow-xs);
  overflow: hidden;
  transition: border-color 0.2s ease, box-shadow 0.2s ease;
}

.week-block.is-current {
  border-color: var(--accent-border);
  box-shadow: 0 6px 24px rgba(74, 100, 130, 0.08), 0 1px 2px rgba(28, 32, 38, 0.03);
}

.week-block-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 16px;
  background: var(--bg-surface-subtle);
  border-bottom: 1px solid var(--border-subtle);
}

.week-block.is-current .week-block-head {
  background: #f5f7fa;
}

.week-title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
}

.week-range {
  font-size: var(--text-md);
  font-weight: var(--weight-medium);
  color: var(--text-ink);
}

.current-week-badge {
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  padding: 1.5px 8px;
  border-radius: var(--radius-pill);
  background: var(--accent-soft);
  border: 1px solid var(--accent-border);
  color: var(--accent);
}

.week-meta {
  display: flex;
  align-items: center;
  gap: 10px;
}

.progress-group {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.summary-text {
  font-size: 12px;
  color: var(--text-tertiary);
}

.mini-progress {
  width: 44px;
  height: 4px;
  border-radius: var(--radius-pill);
  background: var(--bg-muted);
  overflow: hidden;
}

.mini-progress-fill {
  display: block;
  height: 100%;
  border-radius: var(--radius-pill);
  background: var(--success);
  transition: width 0.28s var(--ease-fluid);
}

.export-week-btn {
  opacity: 0;
  transition: opacity 0.14s ease, background-color 0.12s ease, color 0.12s ease;
}

.week-block:hover .export-week-btn {
  opacity: 0.9;
}

.week-flex-container {
  width: 100%;
  overflow-x: auto;
}

.week-elastic-row {
  display: flex;
  align-items: stretch;
  min-width: 780px;
}

.day-column {
  position: relative;
  flex: 1 1 0%;
  min-width: 118px;
  display: flex;
  flex-direction: column;
  background: var(--bg-surface);
  border-right: 1px solid var(--border-subtle);
  transition:
    flex-grow 0.44s var(--ease-fluid),
    background-color 0.25s ease;
  will-change: flex-grow;
}

.day-column.is-last-col {
  border-right: none;
}

.day-column.is-weekend {
  background: var(--bg-weekend);
}

.day-column.is-today {
  background: var(--bg-today);
}

.day-column.is-focused {
  flex-grow: 2.35;
  background: #ffffff;
}

.day-column.is-focused.is-today {
  background: #f9fbfe;
}

.day-column.is-drop-target {
  background: rgba(74, 100, 130, 0.085);
  box-shadow: inset 0 0 0 1.5px var(--accent-border);
}

.focus-hairline {
  position: absolute;
  top: 0;
  left: 0;
  right: 0;
  height: 2.5px;
  background: var(--accent);
  transform: scaleX(0);
  transform-origin: center;
  transition: transform 0.36s var(--ease-fluid);
  z-index: 2;
}

.day-column.is-focused .focus-hairline,
.day-column.is-today .focus-hairline {
  transform: scaleX(1);
}

.day-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 9px 11px 7px;
  cursor: pointer;
  user-select: none;
}

.day-heading {
  display: flex;
  align-items: center;
  gap: 5px;
  min-width: 0;
  white-space: nowrap;
}

.weekday-text {
  font-size: var(--text-sm);
  font-weight: var(--weight-medium);
  color: var(--text-tertiary);
}

.day-column.is-focused .weekday-text,
.day-column.is-today .weekday-text {
  color: var(--accent);
  font-weight: var(--weight-semibold);
}

.day-number {
  font-size: var(--text-md);
  font-weight: var(--weight-semibold);
  color: var(--text-primary);
  line-height: 1;
}

.day-number.is-today-num {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 24px;
  height: 24px;
  padding: 0 5px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  color: #ffffff;
  font-size: var(--text-sm);
  box-shadow: 0 1px 2px rgba(74, 100, 130, 0.28);
}

.day-header-actions {
  display: inline-flex;
  align-items: center;
  gap: 2px;
}

.collapse-weekend-btn,
.open-day-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 20px;
  height: 20px;
  border: none;
  border-radius: var(--radius-xs);
  background: transparent;
  color: var(--text-tertiary);
  cursor: pointer;
  transition: opacity 0.14s ease, background-color 0.12s ease, color 0.12s ease;
}

.open-day-btn {
  opacity: 0;
}

.day-column:hover .open-day-btn,
.day-column.is-focused .open-day-btn {
  opacity: 0.85;
}

.collapse-weekend-btn:hover,
.open-day-btn:hover {
  background: rgba(31, 36, 43, 0.08);
  color: var(--text-primary);
  opacity: 1;
}

.density-strip {
  position: relative;
  height: 4px;
  margin: 0 10px 6px;
  border-radius: 999px;
  background: rgba(31, 36, 43, 0.055);
  overflow: hidden;
}

.density-seg {
  position: absolute;
  top: 0;
  bottom: 0;
  border-radius: 999px;
  background: rgba(74, 100, 130, 0.55);
  transition: left 0.24s ease, width 0.24s ease, background-color 0.2s ease;
}

.density-seg.is-done {
  background: rgba(70, 131, 103, 0.65);
}

.now-indicator-wrap {
  display: grid;
  grid-template-rows: 0fr;
  opacity: 0;
  transition:
    grid-template-rows 0.34s var(--ease-fluid),
    opacity 0.24s ease;
}

.now-indicator-wrap.is-visible {
  grid-template-rows: 1fr;
  opacity: 1;
}

.now-indicator-inner {
  overflow: hidden;
}

.now-indicator {
  display: flex;
  align-items: center;
  gap: 5px;
  padding: 0 10px 6px;
}

.now-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: var(--warning);
  flex-shrink: 0;
}

.now-time {
  font-family: var(--font-mono);
  font-size: 10.5px;
  font-weight: 600;
  color: var(--warning);
}

.now-line {
  flex: 1;
  height: 1px;
  background: linear-gradient(90deg, rgba(184, 123, 40, 0.5) 0%, rgba(184, 123, 40, 0.08) 100%);
}

.weekend-rail {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 6px;
  width: 32px;
  flex-shrink: 0;
  padding: 8px 2px;
  border: none;
  border-left: 1px solid var(--border-subtle);
  background: var(--bg-weekend);
  color: var(--text-tertiary);
  cursor: pointer;
  user-select: none;
  transition: background-color 0.14s ease, color 0.14s ease;
}

.weekend-rail.is-expanded {
  width: 26px;
  background: var(--bg-surface-subtle);
}

.weekend-rail:hover {
  background: var(--bg-hover);
  color: var(--text-primary);
}

.weekend-rail.has-items {
  background: var(--accent-soft);
  color: var(--accent);
}

.weekend-rail.has-items:hover {
  background: var(--bg-today-hover);
}

.rail-chevron {
  opacity: 0.7;
  flex-shrink: 0;
}

.rail-label {
  writing-mode: vertical-rl;
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  letter-spacing: 0.1em;
}

.rail-badge {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  min-width: 16px;
  height: 16px;
  padding: 0 4px;
  border-radius: var(--radius-pill);
  background: var(--accent);
  color: #ffffff;
  font-size: var(--text-xs);
  font-weight: var(--weight-medium);
  line-height: 1;
}
</style>
