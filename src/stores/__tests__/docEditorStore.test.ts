import { beforeEach, describe, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { addDays, todayStr, weekStartOf } from '@/core/dateUtils';
import { useDocEditorStore } from '@/stores/docEditorStore';
import { useScheduleStore } from '@/stores/scheduleStore';

function installMemoryLocalStorage() {
  const map = new Map<string, string>();
  Object.defineProperty(globalThis, 'localStorage', {
    value: {
      get length() {
        return map.size;
      },
      clear: () => map.clear(),
      getItem: (k: string) => map.get(k) ?? null,
      key: (i: number) => Array.from(map.keys())[i] ?? null,
      removeItem: (k: string) => map.delete(k),
      setItem: (k: string, v: string) => map.set(k, String(v)),
    },
    configurable: true,
    writable: true,
  });
}

describe('docEditorStore', () => {
  beforeEach(() => {
    installMemoryLocalStorage();
    setActivePinia(createPinia());
  });

  it('navigates vertically across tasks and memos seamlessly', async () => {
    const schedule = useScheduleStore();
    const editor = useDocEditorStore();
    await schedule.init();

    const date = weekStartOf(todayStr());
    const task = await schedule.saveTask({
      taskDate: date,
      startTime: '09:00',
      endTime: '10:00',
      title: '测试待办',
      isDone: false,
    });
    const memo = await schedule.saveMemo({
      memoDate: date,
      content: '测试备忘',
    });

    const dayTasks = schedule.tasksForDate(date);
    const lastTask = dayTasks[dayTasks.length - 1];
    editor.start('task', lastTask.id, date);
    expect(editor.isEditing('task', lastTask.id, date)).toBe(true);

    // Moving down from last task lands on first memo
    const firstMemo = schedule.memosForDate(date)[0];
    editor.moveVertical(date, 'task', lastTask.id, 1);
    expect(editor.active).toEqual({ kind: 'memo', id: firstMemo.id, date });

    // Moving back up lands on last task again
    editor.moveVertical(date, 'memo', firstMemo.id, -1);
    expect(editor.active).toEqual({ kind: 'task', id: lastTask.id, date });

    // Reschedule task across days (even into next day) keeps editor focused on target date
    const nextDate = addDays(date, 1);
    await editor.rescheduleItem('task', task.id, date, 1);
    expect(editor.active).toEqual({ kind: 'task', id: task.id, date: nextDate });
    expect(schedule.tasksForDate(nextDate).some((t) => t.id === task.id)).toBe(true);

    // Cross-week reschedule of memo (Monday -> previous Sunday) moves cleanly, expands weekend, and pushes undo
    const prevSunday = addDays(date, -1);
    await editor.rescheduleItem('memo', memo.id, date, -1);
    expect(editor.active).toEqual({ kind: 'memo', id: memo.id, date: prevSunday });
    expect(schedule.isWeekWeekendExpanded(weekStartOf(prevSunday))).toBe(true);
    expect(schedule.memosForDate(prevSunday).some((m) => m.id === memo.id)).toBe(true);
    expect(schedule.memosForDate(date).some((m) => m.id === memo.id)).toBe(false);

    // stopIfSeq ignores stale async blur sessions
    const staleSeq = editor.activeSeq;
    const freshSeq = editor.start('task', task.id, nextDate);
    editor.stopIfSeq(staleSeq);
    expect(editor.isEditing('task', task.id, nextDate)).toBe(true);
    editor.stopIfSeq(freshSeq);
    expect(editor.active).toBeNull();
  });
});
