import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
import { addDays, addWeeks, todayStr, weekStartOf } from '@/core/dateUtils';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';

function installMemoryLocalStorage() {
  const map = new Map<string, string>();
  const stub = {
    get length() {
      return map.size;
    },
    clear() {
      map.clear();
    },
    getItem(key: string) {
      return map.has(key) ? (map.get(key) ?? null) : null;
    },
    key(index: number) {
      return Array.from(map.keys())[index] ?? null;
    },
    removeItem(key: string) {
      map.delete(key);
    },
    setItem(key: string, value: string) {
      map.set(key, String(value));
    },
  };
  Object.defineProperty(globalThis, 'localStorage', {
    value: stub,
    configurable: true,
    writable: true,
  });
}

describe('scheduleStore MVP flows', () => {
  beforeEach(() => {
    installMemoryLocalStorage();
    setActivePinia(createPinia());
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('supports single-week navigation and arbitrary future weeks without hard cap', async () => {
    const store = useScheduleStore();
    await store.init();

    const current = weekStartOf(todayStr());
    expect(store.visibleWeekStarts).toEqual([current]);
    expect(store.canStepNext).toBe(true);

    await store.stepNext();
    expect(store.activeWeekStart).toBe(addWeeks(current, 1));
    expect(store.canStepNext).toBe(true);

    // Stepping into arbitrarily far future weeks works cleanly
    await store.stepNext();
    expect(store.activeWeekStart).toBe(addWeeks(current, 2));

    const farFuture = addWeeks(current, 10);
    await store.selectDate(addDays(farFuture, 3));
    expect(store.activeWeekStart).toBe(farFuture);
    expect(store.selectedDate).toBe(addDays(farFuture, 3));
  });

  it('aggregates date activity for mini calendar and promotes tasks to persistent goals with undo', async () => {
    const store = useScheduleStore();
    const goalStore = useGoalStore();
    await store.init();
    await goalStore.loadGoals();

    const current = weekStartOf(todayStr());
    const task = await store.saveTask({
      taskDate: current,
      startTime: '10:00',
      endTime: '11:00',
      title: '长期架构调研',
      isDone: false,
    });

    await store.loadDateActivity(current, addDays(current, 6));
    expect(store.activityByDate[current]?.taskCount).toBeGreaterThanOrEqual(1);

    await store.promoteTaskToGoal(task);
    expect(store.tasksForDate(current).some((t) => t.id === task.id)).toBe(false);
    expect(goalStore.activeGoals.some((g) => g.title === '长期架构调研')).toBe(true);
    expect(store.undoActions).toHaveLength(1);

    // Undo restores original task and removes promoted goal without leaving nested undo entries
    await store.executeUndoAction(store.undoActions[0].id);
    expect(store.tasksForDate(current).some((t) => t.title === '长期架构调研')).toBe(true);
    expect(goalStore.activeGoals.some((g) => g.title === '长期架构调研')).toBe(false);
    expect(store.undoActions).toHaveLength(0);
  });

  it('supports atomic task<->memo and goal conversions with clean single-step undo', async () => {
    const store = useScheduleStore();
    const goalStore = useGoalStore();
    await store.init();
    await goalStore.loadGoals();

    const date = weekStartOf(todayStr());
    const task = await store.saveTask({
      taskDate: date,
      startTime: '13:00',
      endTime: '14:00',
      title: '核对预算表',
      isDone: false,
    });

    const convertedMemo = await store.convertTaskToMemo(task, {
      memoDate: date,
      content: '核对预算表',
      reminderTime: '13:30',
    });
    expect(store.tasksForDate(date).some((t) => t.id === task.id)).toBe(false);
    expect(store.memosForDate(date).some((m) => m.id === convertedMemo.id)).toBe(true);
    expect(store.pendingDeletes).toHaveLength(0);
    expect(store.undoActions).toHaveLength(1);

    await store.executeUndoAction(store.undoActions[0].id);
    expect(store.memosForDate(date).some((m) => m.id === convertedMemo.id)).toBe(false);
    expect(store.tasksForDate(date).some((t) => t.title === '核对预算表')).toBe(true);
    expect(store.undoActions).toHaveLength(0);

    // Memo -> Goal conversion + Undo
    const memo = await store.saveMemo({ memoDate: date, content: '年度技术复盘' });
    await store.convertMemoToGoal(memo, {
      title: '年度技术复盘',
      currentStep: 0,
      totalSteps: 3,
      status: 'active',
    });
    expect(store.memosForDate(date).some((m) => m.id === memo.id)).toBe(false);
    expect(goalStore.activeGoals.some((g) => g.title === '年度技术复盘')).toBe(true);
    expect(store.undoActions).toHaveLength(1);

    await store.executeUndoAction(store.undoActions[0].id);
    expect(goalStore.activeGoals.some((g) => g.title === '年度技术复盘')).toBe(false);
    expect(store.memosForDate(date).some((m) => m.content === '年度技术复盘')).toBe(true);
    expect(store.undoActions).toHaveLength(0);
  });

  it('keeps pending-deleted items hidden when loadWeek runs within the 5-second undo window', async () => {
    const store = useScheduleStore();
    await store.init();

    const date = weekStartOf(todayStr());
    const toDelete = await store.saveTask({
      taskDate: date,
      startTime: '09:00',
      endTime: '10:00',
      title: '即将删除的旧待办',
      isDone: false,
    });

    store.requestDeleteTask(toDelete);
    expect(store.tasksForDate(date).some((t) => t.id === toDelete.id)).toBe(false);

    // Immediately creating another task triggers loadWeek before the 5s delete timer fires
    await store.saveTask({
      taskDate: date,
      startTime: '10:00',
      endTime: '11:00',
      title: '紧接着新建的待办',
      isDone: false,
    });
    expect(store.tasksForDate(date).some((t) => t.id === toDelete.id)).toBe(false);

    // After 5s expiry, item is deleted in persistence and still absent after reload
    await vi.advanceTimersByTimeAsync(5100);
    await store.loadWeek(date);
    expect(store.tasksForDate(date).some((t) => t.id === toDelete.id)).toBe(false);
    expect(store.tasksForDate(date).some((t) => t.title === '紧接着新建的待办')).toBe(true);
  });

  it('auto-expands weekend when selecting a weekend date and refreshes reactive today across midnight', async () => {
    vi.setSystemTime(new Date(2026, 10, 25, 23, 50, 0)); // Wed 2026-11-25
    const store = useScheduleStore();
    await store.init();

    const wedWeek = weekStartOf(todayStr());
    const saturday = addDays(wedWeek, 5);
    expect(store.hideWeekends).toBe(true);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(false);

    await store.selectDate(saturday);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(true);

    // Advance past midnight while app stays resident in tray
    vi.setSystemTime(new Date(2026, 10, 26, 8, 30, 0)); // Thu 2026-11-26
    store.refreshToday();
    expect(store.today).toBe('2026-11-26');
    expect(store.weekDays.find((d) => d.date === '2026-11-26')?.isToday).toBe(true);
  });

  it('sorts daily tasks by startTime and supports Saturday and Sunday identically', async () => {
    const store = useScheduleStore();
    await store.init();

    const current = weekStartOf(todayStr());
    const sunday = addDays(current, 6);

    await store.saveTask({
      taskDate: sunday,
      startTime: '21:00',
      endTime: '22:00',
      title: '周日晚总结',
      isDone: false,
    });
    await store.saveTask({
      taskDate: sunday,
      startTime: '08:30',
      endTime: '09:30',
      title: '周日晨读',
      isDone: false,
    });

    const sundayTasks = store.tasksForDate(sunday);
    expect(sundayTasks.map((t) => `${t.startTime} ${t.title}`)).toEqual([
      '08:30 周日晨读',
      '19:30 梳理下周重点待办清单',
      '21:00 周日晚总结',
    ]);
  });

  it('supports CRUD & toggle on weekly focuses and daily memos', async () => {
    const store = useScheduleStore();
    await store.init();

    const current = weekStartOf(todayStr());
    const createdFocus = await store.saveFocus({
      weekStart: current,
      title: 'MVP 里程碑验收',
      targetText: '本周五',
      statusNote: '待确认',
      isDone: false,
    });

    await store.toggleFocusDone(createdFocus);
    const updatedFocus = store.focusesForWeek(current).find((f) => f.id === createdFocus.id);
    expect(updatedFocus?.isDone).toBe(true);

    const saturday = addDays(current, 5);
    const memo = await store.saveMemo({
      memoDate: saturday,
      content: '周末补充记录',
      reminderTime: '09:00',
    });
    expect(memo.reminderTime).toBe('09:00');
    await store.saveMemo({
      id: memo.id,
      memoDate: saturday,
      content: '周末补充记录（已更新）',
      reminderTime: '10:30',
      sortOrder: memo.sortOrder,
    });
    const updatedMemo = store.memosForDate(saturday).find((m) => m.id === memo.id);
    expect(updatedMemo?.content).toBe('周末补充记录（已更新）');
    expect(updatedMemo?.reminderTime).toBe('10:30');

    await store.updateAppSettings(15, false);
    expect(store.settings.reminderLeadMinutes).toBe(15);
    expect(store.settings.closeToTray).toBe(false);
    await expect(store.updateAppSettings(-1, true)).rejects.toThrow();
  });

  it('handles 5-second undo window and commits permanent delete after expiry', async () => {
    const store = useScheduleStore();
    await store.init();

    const current = weekStartOf(todayStr());
    const task = await store.saveTask({
      taskDate: current,
      startTime: '11:00',
      endTime: '12:00',
      title: '临时待删除任务',
      isDone: false,
    });

    store.requestDeleteTask(task);
    expect(store.tasksForDate(current).some((t) => t.id === task.id)).toBe(false);
    expect(store.pendingDeletes).toHaveLength(1);

    // Undo within 5 seconds
    store.undoDelete(store.pendingDeletes[0].pendingId);
    expect(store.tasksForDate(current).some((t) => t.id === task.id)).toBe(true);
    expect(store.pendingDeletes).toHaveLength(0);

    // Delete again and let 5 seconds expire
    store.requestDeleteTask(task);
    await vi.advanceTimersByTimeAsync(5100);
    expect(store.pendingDeletes).toHaveLength(0);

    await store.loadWeek(current);
    expect(store.tasksForDate(current).some((t) => t.id === task.id)).toBe(false);
  });

  it('flushes pending deletes before Markdown/JSON export and restores JSON backup cleanly', async () => {
    const store = useScheduleStore();
    await store.init();

    const current = weekStartOf(todayStr());
    const friday = addDays(current, 4);
    const tempTask = await store.saveTask({
      taskDate: friday,
      startTime: '18:00',
      endTime: '19:00',
      title: '待导出前删除的任务',
      isDone: false,
    });

    const backupBeforeDelete = await store.exportJsonBackup();
    expect(backupBeforeDelete.payload.dailyTask.some((t) => t.id === tempTask.id)).toBe(true);

    // Delete and immediately export Markdown before 5s elapses
    store.requestDeleteTask(tempTask);
    const mdRes = await store.exportCurrentWeekMarkdown(current);
    expect(mdRes.content).not.toContain('待导出前删除的任务');
    expect(store.pendingDeletes).toHaveLength(0);

    // Restore full JSON backup and confirm deleted task comes back
    await store.restoreJsonBackup(backupBeforeDelete.payload);
    expect(store.tasksForDate(friday).some((t) => t.id === tempTask.id)).toBe(true);
  });

  it('persists custom drag-and-drop reorder across focuses, tasks, and memos', async () => {
    const store = useScheduleStore();
    await store.init();

    const current = weekStartOf(todayStr());
    const wed = addDays(current, 2);

    const tEarly = await store.saveTask({
      taskDate: wed,
      startTime: '08.30',
      endTime: '09.30',
      title: '早间沟通',
      isDone: false,
    });
    const tLate = await store.saveTask({
      taskDate: wed,
      startTime: '17.00',
      endTime: '18.00',
      title: '晚间总结',
      isDone: false,
    });
    expect(tEarly.startTime).toBe('08:30');

    const beforeIds = store.tasksForDate(wed).map((t) => t.id);
    const reversedTaskIds = [tLate.id, ...beforeIds.filter((id) => id !== tLate.id)];
    await store.reorderTasks(wed, reversedTaskIds);
    expect(store.tasksForDate(wed)[0].id).toBe(tLate.id);

    // Reload from persistence and verify custom order remains
    await store.loadWeek(current);
    expect(store.tasksForDate(wed)[0].id).toBe(tLate.id);

    // Reorder memos
    const m1 = await store.saveMemo({ memoDate: wed, content: '备忘一' });
    const m2 = await store.saveMemo({ memoDate: wed, content: '备忘二' });
    const memoIds = store.memosForDate(wed).map((m) => m.id);
    expect(memoIds).toContain(m1.id);
    expect(memoIds).toContain(m2.id);
    await store.reorderMemos(wed, [m2.id, m1.id]);
    await store.loadWeek(current);
    expect(store.memosForDate(wed).slice(0, 2).map((m) => m.id)).toEqual([m2.id, m1.id]);

    // Reorder focuses
    const focusIds = store.focusesForWeek(current).map((f) => f.id);
    if (focusIds.length >= 2) {
      const rotated = [...focusIds.slice(1), focusIds[0]];
      await store.reorderFocuses(current, rotated);
      await store.loadWeek(current);
      expect(store.focusesForWeek(current).map((f) => f.id)).toEqual(rotated);
    }
  });

  it('collapses weekends by default, supports per-week toggle, and auto-expands on weekends', async () => {
    // 2026-11-25 is Wednesday -> hideWeekends defaults to true, current week collapsed
    vi.setSystemTime(new Date(2026, 10, 25, 10, 0, 0));
    const store = useScheduleStore();
    await store.init();

    const wedWeek = weekStartOf(todayStr());
    expect(store.hideWeekends).toBe(true);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(false);

    const saturday = addDays(wedWeek, 5);
    await store.saveMemo({ memoDate: saturday, content: '周六事项' });
    expect(store.weekendItemCount(wedWeek)).toBeGreaterThanOrEqual(1);

    // Toggle only this week open, then fold it back cleanly
    store.toggleWeekWeekend(wedWeek);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(true);
    expect(store.isWeekWeekendExpanded(addWeeks(wedWeek, 1))).toBe(false);

    store.toggleWeekWeekend(wedWeek);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(false);

    // Global toggle shows all weeks and persists preference
    store.toggleHideWeekends();
    expect(store.hideWeekends).toBe(false);
    expect(store.isWeekWeekendExpanded(addWeeks(wedWeek, 1))).toBe(true);

    // Per-week collapse still works even when global mode is 7-day
    store.toggleWeekWeekend(wedWeek);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(false);

    // Toggle back to hidden -> resets per-week override
    store.toggleHideWeekends();
    expect(store.hideWeekends).toBe(true);
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(false);

    // Simulate Saturday -> current week auto-expands even when hideWeekends=true
    vi.setSystemTime(new Date(2026, 10, 28, 10, 0, 0));
    expect(store.isWeekWeekendExpanded(wedWeek)).toBe(true);
    expect(store.isWeekWeekendExpanded(addWeeks(wedWeek, 1))).toBe(false);
  });
});
