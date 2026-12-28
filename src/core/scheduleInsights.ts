import type { DailyTask } from '@/types/schedule';

export function timeToMinutes(hhmm: string): number {
  const [h, m] = hhmm.split(':').map(Number);
  if (!Number.isFinite(h) || !Number.isFinite(m)) return 0;
  return h * 60 + m;
}

export function minutesToTime(totalMinutes: number): string {
  const clamped = Math.max(0, Math.min(24 * 60, Math.round(totalMinutes)));
  const hh = Math.floor(clamped / 60);
  const mm = clamped % 60;
  return `${String(hh).padStart(2, '0')}:${String(mm).padStart(2, '0')}`;
}

export function currentClockMinutes(now: Date = new Date()): number {
  return now.getHours() * 60 + now.getMinutes();
}

/**
 * Returns the set of task IDs on the same day whose [startTime, endTime) intervals strictly overlap.
 */
export function findConflictingTaskIds(tasks: readonly DailyTask[]): Set<string> {
  const ids = new Set<string>();
  for (let i = 0; i < tasks.length; i += 1) {
    const aStart = timeToMinutes(tasks[i].startTime);
    const aEnd = timeToMinutes(tasks[i].endTime);
    for (let j = i + 1; j < tasks.length; j += 1) {
      const bStart = timeToMinutes(tasks[j].startTime);
      const bEnd = timeToMinutes(tasks[j].endTime);
      if (aStart < bEnd && bStart < aEnd) {
        ids.add(tasks[i].id);
        ids.add(tasks[j].id);
      }
    }
  }
  return ids;
}

export interface TaskStatusFlags {
  isNow: boolean;
  isOverdue: boolean;
  isConflict: boolean;
}

export function getTaskStatusFlags(
  task: DailyTask,
  todayDate: string,
  nowMinutes: number,
  conflictIds: ReadonlySet<string>
): TaskStatusFlags {
  const start = timeToMinutes(task.startTime);
  const end = timeToMinutes(task.endTime);
  const isConflict = conflictIds.has(task.id);

  if (task.isDone) {
    return { isNow: false, isOverdue: false, isConflict };
  }

  const isNow = task.taskDate === todayDate && start <= nowMinutes && nowMinutes < end;
  const isOverdue =
    task.taskDate < todayDate || (task.taskDate === todayDate && end <= nowMinutes);

  return { isNow, isOverdue, isConflict };
}

export interface FreeSlotItem {
  startTime: string;
  endTime: string;
  durationMinutes: number;
}

/**
 * Computes free slots >= minDurationMinutes within [dayStartHour, dayEndHour] (default 08:00-22:00).
 * If clampFromMinutes is provided (e.g. today's current clock), ignores past time.
 */
export function computeFreeSlots(
  tasks: readonly DailyTask[],
  options?: {
    dayStartHour?: number;
    dayEndHour?: number;
    minDurationMinutes?: number;
    clampFromMinutes?: number;
  }
): FreeSlotItem[] {
  const dayStart = (options?.dayStartHour ?? 8) * 60;
  const dayEnd = (options?.dayEndHour ?? 22) * 60;
  const minDur = options?.minDurationMinutes ?? 30;
  const floorStart =
    options?.clampFromMinutes !== undefined
      ? Math.max(dayStart, Math.min(dayEnd, options.clampFromMinutes))
      : dayStart;

  const intervals = tasks
    .map((t) => ({
      start: Math.max(floorStart, timeToMinutes(t.startTime)),
      end: Math.min(dayEnd, timeToMinutes(t.endTime)),
    }))
    .filter((iv) => iv.end > iv.start)
    .sort((a, b) => a.start - b.start || a.end - b.end);

  const slots: FreeSlotItem[] = [];
  let cursor = floorStart;

  for (const iv of intervals) {
    if (iv.start - cursor >= minDur) {
      slots.push({
        startTime: minutesToTime(cursor),
        endTime: minutesToTime(iv.start),
        durationMinutes: iv.start - cursor,
      });
    }
    cursor = Math.max(cursor, iv.end);
  }

  if (dayEnd - cursor >= minDur) {
    slots.push({
      startTime: minutesToTime(cursor),
      endTime: minutesToTime(dayEnd),
      durationMinutes: dayEnd - cursor,
    });
  }

  return slots;
}

export interface TimelineBlockLayout {
  task: DailyTask;
  startMinutes: number;
  endMinutes: number;
  durationMinutes: number;
  colIndex: number;
  colCount: number;
  isShort: boolean;
}

export interface TimelineLayoutResult {
  startHour: number;
  endHour: number;
  blocks: TimelineBlockLayout[];
}

/**
 * Computes a dynamic hour window (default 08..22, expanding to cover 00..24 if tasks lie outside)
 * and assigns side-by-side columns to overlapping tasks so no two blocks occlude each other.
 */
export function computeTimelineLayout(
  tasks: readonly DailyTask[],
  defaultStartHour = 8,
  defaultEndHour = 22
): TimelineLayoutResult {
  let startHour = defaultStartHour;
  let endHour = defaultEndHour;

  const sorted = [...tasks]
    .map((task) => {
      const startMinutes = timeToMinutes(task.startTime);
      const endMinutes = Math.max(startMinutes + 15, timeToMinutes(task.endTime));
      return { task, startMinutes, endMinutes };
    })
    .sort((a, b) => a.startMinutes - b.startMinutes || b.endMinutes - a.endMinutes);

  for (const item of sorted) {
    const sh = Math.floor(item.startMinutes / 60);
    const eh = Math.min(24, Math.ceil(item.endMinutes / 60));
    if (sh < startHour) startHour = sh;
    if (eh > endHour) endHour = eh;
  }

  // Group into connected overlap clusters so column counts are local to each cluster
  const blocks: TimelineBlockLayout[] = [];
  let cluster: typeof sorted = [];
  let clusterEnd = -1;

  const flushCluster = () => {
    if (cluster.length === 0) return;
    const colEnds: number[] = [];
    const placed: Array<{ item: (typeof sorted)[number]; colIndex: number }> = [];

    for (const item of cluster) {
      let colIndex = colEnds.findIndex((end) => end <= item.startMinutes);
      if (colIndex === -1) {
        colIndex = colEnds.length;
        colEnds.push(item.endMinutes);
      } else {
        colEnds[colIndex] = item.endMinutes;
      }
      placed.push({ item, colIndex });
    }

    const colCount = Math.max(1, colEnds.length);
    for (const p of placed) {
      const durationMinutes = p.item.endMinutes - p.item.startMinutes;
      blocks.push({
        task: p.item.task,
        startMinutes: p.item.startMinutes,
        endMinutes: p.item.endMinutes,
        durationMinutes,
        colIndex: p.colIndex,
        colCount,
        isShort: durationMinutes < 45,
      });
    }
    cluster = [];
    clusterEnd = -1;
  };

  for (const item of sorted) {
    if (cluster.length > 0 && item.startMinutes >= clusterEnd) {
      flushCluster();
    }
    cluster.push(item);
    clusterEnd = Math.max(clusterEnd, item.endMinutes);
  }
  flushCluster();

  return { startHour, endHour, blocks };
}
