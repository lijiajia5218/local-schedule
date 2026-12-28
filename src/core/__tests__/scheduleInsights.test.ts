import { describe, expect, it } from 'vitest';
import {
  computeFreeSlots,
  computeTimelineLayout,
  findConflictingTaskIds,
  getTaskStatusFlags,
} from '@/core/scheduleInsights';
import type { DailyTask } from '@/types/schedule';

function makeTask(
  id: string,
  taskDate: string,
  startTime: string,
  endTime: string,
  isDone = false
): DailyTask {
  return {
    id,
    taskDate,
    startTime,
    endTime,
    title: `Task ${id}`,
    isDone,
    sortOrder: 0,
    createdAt: '2026-12-25T00:00:00Z',
    updatedAt: '2026-12-25T00:00:00Z',
  };
}

describe('scheduleInsights', () => {
  it('detects overlapping conflicts while treating adjacent boundary intervals as non-conflicting', () => {
    const tasks = [
      makeTask('a', '2026-12-25', '09:00', '10:00'),
      makeTask('b', '2026-12-25', '10:00', '11:00'),
      makeTask('c', '2026-12-25', '14:00', '15:00'),
      makeTask('d', '2026-12-25', '14:30', '15:30'),
    ];
    const conflicts = findConflictingTaskIds(tasks);
    expect(conflicts.has('a')).toBe(false);
    expect(conflicts.has('b')).toBe(false);
    expect(conflicts.has('c')).toBe(true);
    expect(conflicts.has('d')).toBe(true);
  });

  it('classifies now, overdue, and done task flags accurately', () => {
    const nowMin = 15 * 60 + 20; // 15:20
    const tPastDay = makeTask('1', '2026-12-24', '16:00', '17:00', false);
    const tPastToday = makeTask('2', '2026-12-25', '10:00', '11:00', false);
    const tNow = makeTask('3', '2026-12-25', '14:30', '16:00', false);
    const tDone = makeTask('4', '2026-12-25', '14:30', '16:00', true);
    const tFuture = makeTask('5', '2026-12-25', '16:30', '17:30', false);

    const conflicts = new Set(['3', '4']);
    expect(getTaskStatusFlags(tPastDay, '2026-12-25', nowMin, conflicts)).toEqual({
      isNow: false,
      isOverdue: true,
      isConflict: false,
    });
    expect(getTaskStatusFlags(tPastToday, '2026-12-25', nowMin, conflicts)).toEqual({
      isNow: false,
      isOverdue: true,
      isConflict: false,
    });
    expect(getTaskStatusFlags(tNow, '2026-12-25', nowMin, conflicts)).toEqual({
      isNow: true,
      isOverdue: false,
      isConflict: true,
    });
    expect(getTaskStatusFlags(tDone, '2026-12-25', nowMin, conflicts)).toEqual({
      isNow: false,
      isOverdue: false,
      isConflict: true,
    });
    expect(getTaskStatusFlags(tFuture, '2026-12-25', nowMin, conflicts)).toEqual({
      isNow: false,
      isOverdue: false,
      isConflict: false,
    });
  });

  it('computes free slots >= 30min and clamps to current time when requested', () => {
    const tasks = [
      makeTask('1', '2026-12-25', '09:30', '10:00'),
      makeTask('2', '2026-12-25', '14:30', '16:00'),
      makeTask('3', '2026-12-25', '16:30', '17:30'),
    ];
    const slots = computeFreeSlots(tasks, { clampFromMinutes: 15 * 60 + 20 });
    expect(slots).toEqual([
      { startTime: '16:00', endTime: '16:30', durationMinutes: 30 },
      { startTime: '17:30', endTime: '22:00', durationMinutes: 270 },
    ]);
  });

  it('expands timeline window for early/late tasks and assigns side-by-side columns for overlapping clusters', () => {
    const tasks = [
      makeTask('early', '2026-12-25', '06:30', '07:15'),
      makeTask('c1', '2026-12-25', '14:00', '16:00'),
      makeTask('c2', '2026-12-25', '14:30', '15:30'),
      makeTask('c3', '2026-12-25', '15:00', '15:30'),
      makeTask('late', '2026-12-25', '22:30', '23:30'),
    ];
    const layout = computeTimelineLayout(tasks);
    expect(layout.startHour).toBe(6);
    expect(layout.endHour).toBe(24);

    const byId = new Map(layout.blocks.map((b) => [b.task.id, b]));
    expect(byId.get('early')?.colCount).toBe(1);
    expect(byId.get('late')?.colCount).toBe(1);
    expect(byId.get('c1')?.colCount).toBe(3);
    expect(byId.get('c2')?.colCount).toBe(3);
    expect(byId.get('c3')?.colCount).toBe(3);
    expect(new Set([byId.get('c1')?.colIndex, byId.get('c2')?.colIndex, byId.get('c3')?.colIndex]).size).toBe(3);
    expect(byId.get('c3')?.isShort).toBe(true);
  });
});
