import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
import {
  addDays,
  addWeeks,
  getWeekDates,
  isWeekendDate,
  todayStr,
  weekStartOf,
} from '@/core/dateUtils';
import { generateWeekMarkdown } from '@/core/markdownExport';
import {
  scheduleApi,
  type UpsertFocusInput,
  type UpsertMemoInput,
  type UpsertTaskInput,
} from '@/services/scheduleApi';
import { useGoalStore } from '@/stores/goalStore';
import type {
  AppSettings,
  BackupPayload,
  DailyMemo,
  DailyTask,
  DateActivitySummary,
  PendingDeleteItem,
  ToastNotice,
  UndoActionItem,
  UpsertPersistentGoalInput,
  ViewMode,
  WeekBundle,
  WeeklyFocus,
} from '@/types/schedule';

const UNDO_WINDOW_MS = 5000;
const PREF_HIDE_WEEKENDS_KEY = 'local_schedule_pref_hide_weekends';

function buildDefaultWeekWindow(centerWeekStart: string): string[] {
  return [centerWeekStart];
}

function readHideWeekendsPref(): boolean {
  try {
    if (typeof localStorage === 'undefined') return true;
    const raw = localStorage.getItem(PREF_HIDE_WEEKENDS_KEY);
    return raw === null ? true : raw === 'true';
  } catch {
    return true;
  }
}

export const useScheduleStore = defineStore('schedule', () => {
  const initialToday = todayStr();
  const initialWeek = weekStartOf(initialToday);

  const today = ref<string>(initialToday);
  const viewMode = ref<ViewMode>('week');
  const selectedDate = ref<string>(initialToday);
  const activeWeekStart = ref<string>(initialWeek);
  const currentWeekStart = computed(() => activeWeekStart.value);

  const visibleWeekStarts = ref<string[]>(buildDefaultWeekWindow(initialWeek));
  const weeksByStart = ref<Record<string, WeekBundle>>({});
  const activityByDate = ref<Record<string, DateActivitySummary>>({});
  const activeActivityRange = ref<{ startDate: string; endDate: string } | null>(null);
  const draggingTask = ref<{ id: string; fromDate: string } | null>(null);
  const capturePrefillSignal = ref<{ text: string; date?: string; seq: number } | null>(null);
  let capturePrefillSeq = 0;
  const scrollToWeekSignal = ref<{ weekStart: string; seq: number } | null>(null);
  let scrollSeq = 0;

  const settings = ref<AppSettings>({
    dataDir: '~/Documents/本地日程',
    dbPath: '~/Documents/本地日程/data.sqlite',
    exportsDir: '~/Documents/本地日程/exports',
    schemaVersion: 4,
    reminderLeadMinutes: 10,
    closeToTray: true,
  });

  const loading = ref(false);
  const pendingDeletes = ref<PendingDeleteItem[]>([]);
  const undoActions = ref<UndoActionItem[]>([]);
  const toasts = ref<ToastNotice[]>([]);
  const activeInlineEditCount = ref(0);
  const pendingRemoteRefresh = ref(false);

  const hideWeekends = ref<boolean>(readHideWeekendsPref());
  const expandedWeekendWeeks = ref<Record<string, boolean>>({});
  const focusedDayByWeek = ref<Record<string, string>>({
    [initialWeek]: initialToday,
  });

  const deleteTimers = new Map<string, ReturnType<typeof setTimeout>>();
  const undoTimers = new Map<string, ReturnType<typeof setTimeout>>();

  function refreshToday(): string {
    const cur = todayStr();
    if (today.value !== cur) {
      today.value = cur;
    }
    return cur;
  }

  function setDraggingTask(meta: { id: string; fromDate: string } | null): void {
    draggingTask.value = meta;
  }

  const weekData = computed(() => weeksByStart.value[activeWeekStart.value] ?? null);
  const weekDays = computed(() => getWeekDates(activeWeekStart.value, today.value));
  const canStepNext = computed(() => true);

  function toggleHideWeekends(): void {
    hideWeekends.value = !hideWeekends.value;
    expandedWeekendWeeks.value = {};
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem(PREF_HIDE_WEEKENDS_KEY, String(hideWeekends.value));
      }
    } catch {
      // ignore storage errors
    }
  }

  function isWeekWeekendExpanded(weekStart: string): boolean {
    const override = expandedWeekendWeeks.value[weekStart];
    if (override !== undefined) return override;
    if (!hideWeekends.value) return true;
    const curToday = refreshToday();
    if (weekStartOf(curToday) === weekStart && isWeekendDate(curToday)) {
      return true;
    }
    return false;
  }

  function toggleWeekWeekend(weekStart: string): void {
    const nextExpanded = !isWeekWeekendExpanded(weekStart);
    expandedWeekendWeeks.value = {
      ...expandedWeekendWeeks.value,
      [weekStart]: nextExpanded,
    };
    if (!nextExpanded) {
      const currentFocus = focusedDayByWeek.value[weekStart];
      if (currentFocus && isWeekendDate(currentFocus)) {
        focusedDayByWeek.value = {
          ...focusedDayByWeek.value,
          [weekStart]: addDays(weekStart, 4),
        };
      }
    }
  }

  function weekendItemCount(weekStart: string): number {
    const bundle = weeksByStart.value[weekStart];
    if (!bundle) return 0;
    const sat = addDays(weekStart, 5);
    const sun = addDays(weekStart, 6);
    const taskCount = bundle.tasks.filter((t) => t.taskDate === sat || t.taskDate === sun).length;
    const memoCount = bundle.memos.filter((m) => m.memoDate === sat || m.memoDate === sun).length;
    return taskCount + memoCount;
  }

  function focusesForWeek(weekStart: string): WeeklyFocus[] {
    const items = weeksByStart.value[weekStart]?.focuses ?? [];
    return [...items].sort(
      (a, b) => a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt)
    );
  }

  const focuses = computed(() => focusesForWeek(activeWeekStart.value));

  function tasksForDate(date: string): DailyTask[] {
    const weekStart = weekStartOf(date);
    const items = weeksByStart.value[weekStart]?.tasks ?? [];
    return items
      .filter((t) => t.taskDate === date)
      .sort(
        (a, b) =>
          a.sortOrder - b.sortOrder ||
          a.startTime.localeCompare(b.startTime) ||
          a.endTime.localeCompare(b.endTime) ||
          a.createdAt.localeCompare(b.createdAt)
      );
  }

  function memosForDate(date: string): DailyMemo[] {
    const weekStart = weekStartOf(date);
    const items = weeksByStart.value[weekStart]?.memos ?? [];
    return items
      .filter((m) => m.memoDate === date)
      .sort((a, b) => a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt));
  }

  const selectedDayTasks = computed(() => tasksForDate(selectedDate.value));
  const selectedDayMemos = computed(() => memosForDate(selectedDate.value));

  function markdownForWeek(weekStart: string): string {
    const bundle = weeksByStart.value[weekStart];
    if (!bundle) return '';
    return generateWeekMarkdown(bundle, useGoalStore().activeGoals);
  }

  const currentWeekMarkdown = computed(() => markdownForWeek(activeWeekStart.value));

  function pushToast(message: string, tone: ToastNotice['tone'] = 'info'): void {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    toasts.value.push({ id, message, tone });
    setTimeout(() => {
      toasts.value = toasts.value.filter((t) => t.id !== id);
    }, 3200);
  }

  function pushUndoAction(message: string, onUndo: () => Promise<void> | void): string {
    const id = `undo-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    const timer = setTimeout(() => {
      undoTimers.delete(id);
      undoActions.value = undoActions.value.filter((a) => a.id !== id);
    }, UNDO_WINDOW_MS);
    undoTimers.set(id, timer);
    undoActions.value.push({
      id,
      message,
      expiresAt: Date.now() + UNDO_WINDOW_MS,
      onUndo,
    });
    return id;
  }

  async function executeUndoAction(id: string): Promise<void> {
    const entry = undoActions.value.find((a) => a.id === id);
    if (!entry) return;
    const timer = undoTimers.get(id);
    if (timer) {
      clearTimeout(timer);
      undoTimers.delete(id);
    }
    undoActions.value = undoActions.value.filter((a) => a.id !== id);
    try {
      await entry.onUndo();
      pushToast('已撤销操作', 'success');
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '撤销失败', 'error');
    }
  }

  function focusedDateForWeek(weekStart: string): string {
    const existing = focusedDayByWeek.value[weekStart];
    if (existing) return existing;
    const curToday = refreshToday();
    if (weekStartOf(curToday) === weekStart) return curToday;
    return weekStart;
  }

  function ensureWeekendExpandedForDate(date: string): void {
    if (!isWeekendDate(date)) return;
    const ws = weekStartOf(date);
    if (!isWeekWeekendExpanded(ws)) {
      expandedWeekendWeeks.value = {
        ...expandedWeekendWeeks.value,
        [ws]: true,
      };
    }
  }

  function setFocusedDateForWeek(weekStart: string, date: string): void {
    ensureWeekendExpandedForDate(date);
    focusedDayByWeek.value = {
      ...focusedDayByWeek.value,
      [weekStart]: date,
    };
    selectedDate.value = date;
    activeWeekStart.value = weekStartOf(date);
  }

  function triggerScrollToWeek(weekStart: string): void {
    scrollSeq += 1;
    scrollToWeekSignal.value = { weekStart, seq: scrollSeq };
  }

  function stripPendingDeletesFromBundle(bundle: WeekBundle): WeekBundle {
    if (pendingDeletes.value.length === 0) return bundle;
    const pendingFocusIds = new Set<string>();
    const pendingTaskIds = new Set<string>();
    const pendingMemoIds = new Set<string>();
    for (const p of pendingDeletes.value) {
      if (p.kind === 'focus') pendingFocusIds.add(p.item.id);
      else if (p.kind === 'task') pendingTaskIds.add(p.item.id);
      else pendingMemoIds.add(p.item.id);
    }
    return {
      ...bundle,
      focuses:
        pendingFocusIds.size > 0
          ? bundle.focuses.filter((f) => !pendingFocusIds.has(f.id))
          : bundle.focuses,
      tasks:
        pendingTaskIds.size > 0
          ? bundle.tasks.filter((t) => !pendingTaskIds.has(t.id))
          : bundle.tasks,
      memos:
        pendingMemoIds.size > 0
          ? bundle.memos.filter((m) => !pendingMemoIds.has(m.id))
          : bundle.memos,
    };
  }

  async function loadWeek(dateInWeek = activeWeekStart.value): Promise<void> {
    const weekStart = weekStartOf(dateInWeek);
    const bundle = stripPendingDeletesFromBundle(await scheduleApi.getWeek(weekStart));
    weeksByStart.value = {
      ...weeksByStart.value,
      [weekStart]: bundle,
    };
  }

  async function loadWeeks(weekStarts: string[]): Promise<void> {
    if (weekStarts.length === 0) return;
    loading.value = true;
    try {
      const bundles = await Promise.all(weekStarts.map((w) => scheduleApi.getWeek(w)));
      const nextMap = { ...weeksByStart.value };
      for (const bundle of bundles) {
        nextMap[bundle.weekStart] = stripPendingDeletesFromBundle(bundle);
      }
      weeksByStart.value = nextMap;
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '加载周数据失败', 'error');
    } finally {
      loading.value = false;
    }
  }

  function triggerCapturePrefill(text: string, date?: string): void {
    capturePrefillSeq += 1;
    capturePrefillSignal.value = { text, date, seq: capturePrefillSeq };
  }

  async function loadDateActivity(startDate: string, endDate: string): Promise<void> {
    activeActivityRange.value = { startDate, endDate };
    try {
      const list = await scheduleApi.listDateActivity(startDate, endDate);
      const next: Record<string, DateActivitySummary> = {};
      for (const item of list) {
        next[item.date] = item;
      }
      activityByDate.value = next;
    } catch {
      // keep existing indicators if query fails
    }
  }

  async function refreshActiveDateActivity(): Promise<void> {
    const range = activeActivityRange.value;
    if (!range) return;
    await loadDateActivity(range.startDate, range.endDate);
  }

  async function reloadVisibleData(): Promise<void> {
    const targetWeeks = Array.from(new Set([activeWeekStart.value, ...visibleWeekStarts.value]));
    await Promise.all([
      loadWeeks(targetWeeks),
      refreshActiveDateActivity(),
      scheduleApi
        .getSettings()
        .then((s) => {
          settings.value = s;
        })
        .catch(() => {}),
    ]);
  }

  function isEditingInline(): boolean {
    if (activeInlineEditCount.value > 0) return true;
    if (typeof document === 'undefined') return false;
    const active = document.activeElement as HTMLElement | null;
    if (!active) return false;
    const isInput =
      active.tagName === 'INPUT' || active.tagName === 'TEXTAREA' || active.isContentEditable;
    return isInput && Boolean(active.closest('.app-main, .editorial-spine'));
  }

  function beginInlineEdit(): void {
    activeInlineEditCount.value += 1;
  }

  async function endInlineEdit(): Promise<void> {
    activeInlineEditCount.value = Math.max(0, activeInlineEditCount.value - 1);
    if (activeInlineEditCount.value === 0 && pendingRemoteRefresh.value) {
      pendingRemoteRefresh.value = false;
      await Promise.all([reloadVisibleData(), useGoalStore().loadGoals()]);
    }
  }

  async function init(): Promise<void> {
    await reloadVisibleData();
    triggerScrollToWeek(activeWeekStart.value);
  }

  function setActiveWeek(weekStart: string): void {
    activeWeekStart.value = weekStartOf(weekStart);
  }

  async function loadEarlierWeeks(count = 2): Promise<void> {
    const last =
      visibleWeekStarts.value[visibleWeekStarts.value.length - 1] ?? activeWeekStart.value;
    const added: string[] = [];
    for (let i = 1; i <= count; i += 1) {
      added.push(addWeeks(last, -i));
    }
    visibleWeekStarts.value = [...visibleWeekStarts.value, ...added];
    await loadWeeks(added);
  }

  async function ensureWeekVisible(weekStart: string): Promise<void> {
    const target = weekStartOf(weekStart);
    visibleWeekStarts.value = [target];
    if (!weeksByStart.value[target]) {
      await loadWeeks([target]);
    }
  }

  async function selectDate(date: string): Promise<void> {
    ensureWeekendExpandedForDate(date);
    selectedDate.value = date;
    const targetWeek = weekStartOf(date);
    activeWeekStart.value = targetWeek;
    focusedDayByWeek.value = {
      ...focusedDayByWeek.value,
      [targetWeek]: date,
    };
    await ensureWeekVisible(targetWeek);
  }

  async function goToday(): Promise<void> {
    const curToday = refreshToday();
    ensureWeekendExpandedForDate(curToday);
    const todayWeek = weekStartOf(curToday);
    selectedDate.value = curToday;
    activeWeekStart.value = todayWeek;
    focusedDayByWeek.value = {
      ...focusedDayByWeek.value,
      [todayWeek]: curToday,
    };
    await ensureWeekVisible(todayWeek);
    triggerScrollToWeek(todayWeek);
  }

  async function jumpToWeek(weekStart: string): Promise<void> {
    const target = weekStartOf(weekStart);
    activeWeekStart.value = target;
    selectedDate.value = focusedDateForWeek(target);
    await ensureWeekVisible(target);
    triggerScrollToWeek(target);
  }

  async function stepPrev(): Promise<void> {
    if (viewMode.value === 'week') {
      const target = addWeeks(activeWeekStart.value, -1);
      activeWeekStart.value = target;
      selectedDate.value = target;
      await ensureWeekVisible(target);
      triggerScrollToWeek(target);
    } else {
      await selectDate(addDays(selectedDate.value, -1));
    }
  }

  async function stepNext(): Promise<void> {
    if (!canStepNext.value) return;
    if (viewMode.value === 'week') {
      const target = addWeeks(activeWeekStart.value, 1);
      activeWeekStart.value = target;
      selectedDate.value = target;
      await ensureWeekVisible(target);
      triggerScrollToWeek(target);
    } else {
      await selectDate(addDays(selectedDate.value, 1));
    }
  }

  async function openDayView(date: string): Promise<void> {
    await selectDate(date);
    viewMode.value = 'day';
  }

  function backToWeekView(): void {
    viewMode.value = 'week';
    triggerScrollToWeek(activeWeekStart.value);
  }

  function setViewMode(mode: ViewMode): void {
    viewMode.value = mode;
    if (mode === 'week') {
      triggerScrollToWeek(activeWeekStart.value);
    }
  }

  async function saveFocus(input: UpsertFocusInput): Promise<WeeklyFocus> {
    const saved = await scheduleApi.upsertFocus(input);
    const bucket = weeksByStart.value[saved.weekStart];
    if (bucket) {
      const idx = bucket.focuses.findIndex((f) => f.id === saved.id);
      if (idx !== -1) {
        bucket.focuses[idx] = saved;
      } else {
        bucket.focuses.push(saved);
      }
    } else {
      await loadWeek(saved.weekStart);
    }
    return saved;
  }

  async function toggleFocusDone(focus: WeeklyFocus): Promise<void> {
    await saveFocus({
      id: focus.id,
      weekStart: focus.weekStart,
      title: focus.title,
      targetText: focus.targetText,
      statusNote: focus.statusNote,
      isDone: !focus.isDone,
      sortOrder: focus.sortOrder,
    });
  }

  async function saveTask(input: UpsertTaskInput): Promise<DailyTask> {
    const saved = await scheduleApi.upsertTask(input);
    const weekStart = weekStartOf(saved.taskDate);
    if (!input.id || !weeksByStart.value[weekStart]) {
      await loadWeek(weekStart);
      void refreshActiveDateActivity();
      return saved;
    }
    const bucket = weeksByStart.value[weekStart];
    const idx = bucket.tasks.findIndex((t) => t.id === saved.id);
    if (idx !== -1) {
      bucket.tasks[idx] = saved;
    } else {
      bucket.tasks.push(saved);
    }
    void refreshActiveDateActivity();
    return saved;
  }

  async function toggleTaskDone(task: DailyTask): Promise<void> {
    await saveTask({
      id: task.id,
      taskDate: task.taskDate,
      startTime: task.startTime,
      endTime: task.endTime,
      title: task.title,
      isDone: !task.isDone,
      sortOrder: task.sortOrder,
    });
  }

  async function reorderFocuses(weekStart: string, orderedIds: string[]): Promise<void> {
    const bucket = weeksByStart.value[weekStart];
    if (bucket) {
      const orderMap = new Map(orderedIds.map((id, idx) => [id, idx]));
      for (const item of bucket.focuses) {
        const nextOrder = orderMap.get(item.id);
        if (nextOrder !== undefined) item.sortOrder = nextOrder;
      }
    }
    try {
      await scheduleApi.reorderItems('focus', orderedIds);
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '保存周重点排序失败', 'error');
      await loadWeek(weekStart);
    }
  }

  async function reorderTasks(date: string, orderedIds: string[]): Promise<void> {
    const weekStart = weekStartOf(date);
    const bucket = weeksByStart.value[weekStart];
    if (bucket) {
      const orderMap = new Map(orderedIds.map((id, idx) => [id, idx]));
      for (const item of bucket.tasks) {
        const nextOrder = orderMap.get(item.id);
        if (nextOrder !== undefined) item.sortOrder = nextOrder;
      }
    }
    try {
      await scheduleApi.reorderItems('task', orderedIds);
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '保存待办排序失败', 'error');
      await loadWeek(weekStart);
    }
  }

  async function moveTaskToDate(
    task: DailyTask,
    targetDate: string,
    targetSortOrder?: number,
    withUndo = true
  ): Promise<void> {
    if (task.taskDate === targetDate && targetSortOrder === undefined) return;
    const prevDate = task.taskDate;
    const prevSortOrder = task.sortOrder;
    const sourceWeek = weekStartOf(prevDate);
    const destWeek = weekStartOf(targetDate);

    const sourceBucket = weeksByStart.value[sourceWeek];
    if (sourceBucket) {
      sourceBucket.tasks = sourceBucket.tasks.filter((t) => t.id !== task.id);
    }
    const optimistic: DailyTask = {
      ...task,
      taskDate: targetDate,
      sortOrder: targetSortOrder ?? task.sortOrder,
    };
    const destBucket = weeksByStart.value[destWeek];
    if (destBucket) {
      destBucket.tasks = [...destBucket.tasks.filter((t) => t.id !== task.id), optimistic];
    }

    try {
      const saved = await scheduleApi.moveTaskToDate(task.id, targetDate, targetSortOrder);
      await loadWeeks(sourceWeek === destWeek ? [sourceWeek] : [sourceWeek, destWeek]);
      void refreshActiveDateActivity();
      if (withUndo) {
        pushUndoAction(`已改期「${saved.title}」至 ${targetDate}`, async () => {
          await scheduleApi.moveTaskToDate(saved.id, prevDate, prevSortOrder);
          await loadWeeks(sourceWeek === destWeek ? [sourceWeek] : [sourceWeek, destWeek]);
          void refreshActiveDateActivity();
        });
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '跨天移动待办失败', 'error');
      await loadWeeks(sourceWeek === destWeek ? [sourceWeek] : [sourceWeek, destWeek]);
    }
  }

  /**
   * Upgrades a DailyTask into a PersistentGoal safely:
   * 1) Persist new PersistentGoal first (aborts without deleting task on error)
   * 2) Delete original DailyTask (records sync tombstone)
   * 3) Push 5s composite Undo action to roll back both sides cleanly
   */
  async function convertTaskToGoal(
    task: DailyTask,
    goalInput: UpsertPersistentGoalInput
  ): Promise<void> {
    const goalStore = useGoalStore();
    const createdGoal = await goalStore.saveGoal(goalInput);

    const sourceWeek = weekStartOf(task.taskDate);
    try {
      await scheduleApi.deleteTask(task.id);
      const bucket = weeksByStart.value[sourceWeek];
      if (bucket) {
        bucket.tasks = bucket.tasks.filter((t) => t.id !== task.id);
      }
      void refreshActiveDateActivity();
    } catch (err) {
      await goalStore.deleteGoalPermanently(createdGoal, false).catch(() => {});
      pushToast(err instanceof Error ? err.message : '转为跨周目标失败', 'error');
      throw err;
    }

    pushUndoAction(`已将「${createdGoal.title}」转为跨周目标`, async () => {
      await goalStore.deleteGoalPermanently(createdGoal, false);
      await saveTask({
        taskDate: task.taskDate,
        startTime: task.startTime,
        endTime: task.endTime,
        title: task.title,
        isDone: task.isDone,
        sortOrder: task.sortOrder,
      });
    });
  }

  async function promoteTaskToGoal(task: DailyTask): Promise<void> {
    const note = `源自 ${task.taskDate} ${task.startTime}-${task.endTime}`;
    await convertTaskToGoal(task, {
      title: task.title,
      note,
      status: 'active',
    }).catch(() => {});
  }

  /**
   * Upgrades a WeeklyFocus into a PersistentGoal with the same safe 2-step + Undo guarantee.
   */
  async function promoteFocusToGoal(focus: WeeklyFocus): Promise<void> {
    const goalStore = useGoalStore();
    const createdGoal = await goalStore.saveGoal({
      title: focus.title,
      targetText: focus.targetText,
      note: focus.statusNote ?? '',
      status: 'active',
    });

    try {
      await scheduleApi.deleteFocus(focus.id);
      const bucket = weeksByStart.value[focus.weekStart];
      if (bucket) {
        bucket.focuses = bucket.focuses.filter((f) => f.id !== focus.id);
      }
    } catch (err) {
      await goalStore.deleteGoalPermanently(createdGoal, false).catch(() => {});
      pushToast(err instanceof Error ? err.message : '转为跨周目标失败', 'error');
      return;
    }

    pushUndoAction(`已将周重点「${focus.title}」转为跨周目标`, async () => {
      await goalStore.deleteGoalPermanently(createdGoal, false);
      await saveFocus({
        weekStart: focus.weekStart,
        title: focus.title,
        targetText: focus.targetText,
        statusNote: focus.statusNote,
        isDone: focus.isDone,
        sortOrder: focus.sortOrder,
      });
    });
  }

  async function convertTaskToMemo(
    task: DailyTask,
    memoInput: Omit<UpsertMemoInput, 'id'>
  ): Promise<DailyMemo> {
    const createdMemo = await saveMemo(memoInput);
    const sourceWeek = weekStartOf(task.taskDate);
    try {
      await scheduleApi.deleteTask(task.id);
      const bucket = weeksByStart.value[sourceWeek];
      if (bucket) {
        bucket.tasks = bucket.tasks.filter((t) => t.id !== task.id);
      }
      void refreshActiveDateActivity();
    } catch (err) {
      await scheduleApi.deleteMemo(createdMemo.id).catch(() => {});
      const memoWeek = weekStartOf(createdMemo.memoDate);
      const memoBucket = weeksByStart.value[memoWeek];
      if (memoBucket) {
        memoBucket.memos = memoBucket.memos.filter((m) => m.id !== createdMemo.id);
      }
      pushToast(err instanceof Error ? err.message : '转为备忘失败', 'error');
      throw err;
    }

    pushUndoAction(`已将「${task.title}」转为备忘`, async () => {
      await scheduleApi.deleteMemo(createdMemo.id);
      const memoWeek = weekStartOf(createdMemo.memoDate);
      const memoBucket = weeksByStart.value[memoWeek];
      if (memoBucket) {
        memoBucket.memos = memoBucket.memos.filter((m) => m.id !== createdMemo.id);
      }
      await saveTask({
        taskDate: task.taskDate,
        startTime: task.startTime,
        endTime: task.endTime,
        title: task.title,
        isDone: task.isDone,
        sortOrder: task.sortOrder,
      });
    });
    return createdMemo;
  }

  async function convertMemoToGoal(
    memo: DailyMemo,
    goalInput: UpsertPersistentGoalInput
  ): Promise<void> {
    const goalStore = useGoalStore();
    const createdGoal = await goalStore.saveGoal(goalInput);
    const sourceWeek = weekStartOf(memo.memoDate);
    try {
      await scheduleApi.deleteMemo(memo.id);
      const bucket = weeksByStart.value[sourceWeek];
      if (bucket) {
        bucket.memos = bucket.memos.filter((m) => m.id !== memo.id);
      }
      void refreshActiveDateActivity();
    } catch (err) {
      await goalStore.deleteGoalPermanently(createdGoal, false).catch(() => {});
      pushToast(err instanceof Error ? err.message : '转为跨周目标失败', 'error');
      throw err;
    }

    pushUndoAction(`已将备忘「${createdGoal.title}」转为跨周目标`, async () => {
      await goalStore.deleteGoalPermanently(createdGoal, false);
      await saveMemo({
        memoDate: memo.memoDate,
        content: memo.content,
        reminderTime: memo.reminderTime,
        sortOrder: memo.sortOrder,
      });
    });
  }

  async function convertMemoToTask(
    memo: DailyMemo,
    taskInput: Omit<UpsertTaskInput, 'id'>
  ): Promise<DailyTask> {
    const createdTask = await saveTask(taskInput);
    const sourceWeek = weekStartOf(memo.memoDate);
    try {
      await scheduleApi.deleteMemo(memo.id);
      const bucket = weeksByStart.value[sourceWeek];
      if (bucket) {
        bucket.memos = bucket.memos.filter((m) => m.id !== memo.id);
      }
      void refreshActiveDateActivity();
    } catch (err) {
      await scheduleApi.deleteTask(createdTask.id).catch(() => {});
      const taskWeek = weekStartOf(createdTask.taskDate);
      const taskBucket = weeksByStart.value[taskWeek];
      if (taskBucket) {
        taskBucket.tasks = taskBucket.tasks.filter((t) => t.id !== createdTask.id);
      }
      pushToast(err instanceof Error ? err.message : '转为待办失败', 'error');
      throw err;
    }

    pushUndoAction(`已将备忘转为待办「${createdTask.title}」`, async () => {
      await scheduleApi.deleteTask(createdTask.id);
      const taskWeek = weekStartOf(createdTask.taskDate);
      const taskBucket = weeksByStart.value[taskWeek];
      if (taskBucket) {
        taskBucket.tasks = taskBucket.tasks.filter((t) => t.id !== createdTask.id);
      }
      await saveMemo({
        memoDate: memo.memoDate,
        content: memo.content,
        reminderTime: memo.reminderTime,
        sortOrder: memo.sortOrder,
      });
    });
    return createdTask;
  }

  async function reorderMemos(date: string, orderedIds: string[]): Promise<void> {
    const weekStart = weekStartOf(date);
    const bucket = weeksByStart.value[weekStart];
    if (bucket) {
      const orderMap = new Map(orderedIds.map((id, idx) => [id, idx]));
      for (const item of bucket.memos) {
        const nextOrder = orderMap.get(item.id);
        if (nextOrder !== undefined) item.sortOrder = nextOrder;
      }
    }
    try {
      await scheduleApi.reorderItems('memo', orderedIds);
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '保存备忘排序失败', 'error');
      await loadWeek(weekStart);
    }
  }

  async function saveMemo(input: UpsertMemoInput): Promise<DailyMemo> {
    const saved = await scheduleApi.upsertMemo(input);
    const weekStart = weekStartOf(saved.memoDate);
    if (input.id) {
      for (const [ws, b] of Object.entries(weeksByStart.value)) {
        if (ws !== weekStart && b.memos.some((m) => m.id === saved.id)) {
          b.memos = b.memos.filter((m) => m.id !== saved.id);
        }
      }
    }
    const bucket = weeksByStart.value[weekStart];
    if (bucket) {
      const idx = bucket.memos.findIndex((m) => m.id === saved.id);
      if (idx !== -1) {
        bucket.memos[idx] = saved;
      } else {
        bucket.memos.push(saved);
      }
    } else {
      await loadWeek(weekStart);
    }
    void refreshActiveDateActivity();
    return saved;
  }

  async function moveMemoToDate(
    memo: DailyMemo,
    targetDate: string,
    withUndo = true
  ): Promise<void> {
    if (memo.memoDate === targetDate) return;
    const prevDate = memo.memoDate;
    const prevSortOrder = memo.sortOrder;
    const sourceWeek = weekStartOf(prevDate);
    const destWeek = weekStartOf(targetDate);

    try {
      const saved = await scheduleApi.upsertMemo({
        id: memo.id,
        memoDate: targetDate,
        content: memo.content,
        reminderTime: memo.reminderTime,
      });
      await loadWeeks(sourceWeek === destWeek ? [sourceWeek] : [sourceWeek, destWeek]);
      void refreshActiveDateActivity();
      if (withUndo) {
        pushUndoAction(`已改期备忘「${saved.content}」至 ${targetDate}`, async () => {
          await scheduleApi.upsertMemo({
            id: saved.id,
            memoDate: prevDate,
            content: saved.content,
            reminderTime: saved.reminderTime,
            sortOrder: prevSortOrder,
          });
          await loadWeeks(sourceWeek === destWeek ? [sourceWeek] : [sourceWeek, destWeek]);
          void refreshActiveDateActivity();
        });
      }
    } catch (err) {
      pushToast(err instanceof Error ? err.message : '跨天移动备忘失败', 'error');
      await loadWeeks(sourceWeek === destWeek ? [sourceWeek] : [sourceWeek, destWeek]);
    }
  }

  function schedulePendingDelete(entry: PendingDeleteItem): void {
    const timer = setTimeout(async () => {
      deleteTimers.delete(entry.pendingId);
      pendingDeletes.value = pendingDeletes.value.filter((p) => p.pendingId !== entry.pendingId);
      if (entry.kind === 'focus') {
        const b = weeksByStart.value[entry.item.weekStart];
        if (b) b.focuses = b.focuses.filter((f) => f.id !== entry.item.id);
      } else if (entry.kind === 'task') {
        const b = weeksByStart.value[weekStartOf(entry.item.taskDate)];
        if (b) b.tasks = b.tasks.filter((t) => t.id !== entry.item.id);
      } else {
        const b = weeksByStart.value[weekStartOf(entry.item.memoDate)];
        if (b) b.memos = b.memos.filter((m) => m.id !== entry.item.id);
      }
      try {
        if (entry.kind === 'focus') {
          await scheduleApi.deleteFocus(entry.item.id);
        } else if (entry.kind === 'task') {
          await scheduleApi.deleteTask(entry.item.id);
          void refreshActiveDateActivity();
        } else {
          await scheduleApi.deleteMemo(entry.item.id);
          void refreshActiveDateActivity();
        }
      } catch (err) {
        pushToast(err instanceof Error ? err.message : '删除持久化失败', 'error');
        await loadWeeks(visibleWeekStarts.value);
      }
    }, UNDO_WINDOW_MS);

    deleteTimers.set(entry.pendingId, timer);
    pendingDeletes.value.push(entry);
  }

  function requestDeleteFocus(focus: WeeklyFocus): void {
    const bucket = weeksByStart.value[focus.weekStart];
    if (bucket) {
      bucket.focuses = bucket.focuses.filter((f) => f.id !== focus.id);
    }
    schedulePendingDelete({
      pendingId: `del-focus-${focus.id}-${Date.now()}`,
      kind: 'focus',
      label: focus.title,
      item: focus,
      expiresAt: Date.now() + UNDO_WINDOW_MS,
    });
  }

  function requestDeleteTask(task: DailyTask): void {
    const bucket = weeksByStart.value[weekStartOf(task.taskDate)];
    if (bucket) {
      bucket.tasks = bucket.tasks.filter((t) => t.id !== task.id);
    }
    schedulePendingDelete({
      pendingId: `del-task-${task.id}-${Date.now()}`,
      kind: 'task',
      label: `${task.startTime}-${task.endTime} ${task.title}`,
      item: task,
      expiresAt: Date.now() + UNDO_WINDOW_MS,
    });
  }

  function requestDeleteMemo(memo: DailyMemo): void {
    const bucket = weeksByStart.value[weekStartOf(memo.memoDate)];
    if (bucket) {
      bucket.memos = bucket.memos.filter((m) => m.id !== memo.id);
    }
    schedulePendingDelete({
      pendingId: `del-memo-${memo.id}-${Date.now()}`,
      kind: 'memo',
      label: memo.content,
      item: memo,
      expiresAt: Date.now() + UNDO_WINDOW_MS,
    });
  }

  function undoDelete(pendingId: string): void {
    const entry = pendingDeletes.value.find((p) => p.pendingId === pendingId);
    if (!entry) return;

    const timer = deleteTimers.get(pendingId);
    if (timer) {
      clearTimeout(timer);
      deleteTimers.delete(pendingId);
    }
    pendingDeletes.value = pendingDeletes.value.filter((p) => p.pendingId !== pendingId);

    if (entry.kind === 'focus') {
      weeksByStart.value[entry.item.weekStart]?.focuses.push(entry.item);
    } else if (entry.kind === 'task') {
      weeksByStart.value[weekStartOf(entry.item.taskDate)]?.tasks.push(entry.item);
    } else {
      weeksByStart.value[weekStartOf(entry.item.memoDate)]?.memos.push(entry.item);
    }
    pushToast('已撤销删除', 'success');
  }

  async function flushPendingDeletes(): Promise<void> {
    if (pendingDeletes.value.length === 0) return;
    const queued = [...pendingDeletes.value];
    pendingDeletes.value = [];
    for (const entry of queued) {
      const timer = deleteTimers.get(entry.pendingId);
      if (timer) {
        clearTimeout(timer);
        deleteTimers.delete(entry.pendingId);
      }
      if (entry.kind === 'focus') {
        await scheduleApi.deleteFocus(entry.item.id);
      } else if (entry.kind === 'task') {
        await scheduleApi.deleteTask(entry.item.id);
      } else {
        await scheduleApi.deleteMemo(entry.item.id);
      }
    }
  }

  async function updateDataDir(newDir: string): Promise<AppSettings> {
    const updated = await scheduleApi.updateDataDir(newDir);
    settings.value = updated;
    pushToast('数据目录已更新', 'success');
    return updated;
  }

  async function updateAppSettings(
    reminderLeadMinutes: number,
    closeToTray: boolean
  ): Promise<AppSettings> {
    const updated = await scheduleApi.updateAppSettings(reminderLeadMinutes, closeToTray);
    settings.value = updated;
    pushToast('已更新提醒与托盘设置', 'success');
    return updated;
  }

  async function exportCurrentWeekMarkdown(weekStart = activeWeekStart.value): Promise<{
    path?: string;
    content: string;
  }> {
    await flushPendingDeletes();
    return scheduleApi.exportWeekMarkdown(weekStart);
  }

  async function exportJsonBackup(): Promise<{ path?: string; payload: BackupPayload }> {
    await flushPendingDeletes();
    return scheduleApi.exportJsonBackup();
  }

  async function restoreJsonBackup(payload: BackupPayload): Promise<void> {
    for (const [id, timer] of deleteTimers.entries()) {
      clearTimeout(timer);
      deleteTimers.delete(id);
    }
    pendingDeletes.value = [];

    for (const [id, timer] of undoTimers.entries()) {
      clearTimeout(timer);
      undoTimers.delete(id);
    }
    undoActions.value = [];
    weeksByStart.value = {};

    await scheduleApi.restoreJsonBackup(payload);
    await Promise.all([reloadVisibleData(), useGoalStore().loadGoals()]);
    pushToast('已从 JSON 备份恢复全部数据', 'success');
  }

  return {
    today,
    viewMode,
    selectedDate,
    activeWeekStart,
    currentWeekStart,
    visibleWeekStarts,
    weeksByStart,
    activityByDate,
    draggingTask,
    capturePrefillSignal,
    scrollToWeekSignal,
    weekData,
    weekDays,
    focuses,
    selectedDayTasks,
    selectedDayMemos,
    currentWeekMarkdown,
    settings,
    loading,
    pendingDeletes,
    undoActions,
    toasts,
    activeInlineEditCount,
    pendingRemoteRefresh,
    hideWeekends,
    focusedDayByWeek,
    canStepNext,
    toggleHideWeekends,
    isWeekWeekendExpanded,
    toggleWeekWeekend,
    weekendItemCount,
    focusesForWeek,
    tasksForDate,
    memosForDate,
    markdownForWeek,
    focusedDateForWeek,
    setFocusedDateForWeek,
    pushToast,
    pushUndoAction,
    executeUndoAction,
    refreshToday,
    setDraggingTask,
    init,
    reloadVisibleData,
    isEditingInline,
    beginInlineEdit,
    endInlineEdit,
    flushPendingDeletes,
    loadWeek,
    loadWeeks,
    loadDateActivity,
    refreshActiveDateActivity,
    triggerCapturePrefill,
    loadEarlierWeeks,
    setActiveWeek,
    selectDate,
    goToday,
    jumpToWeek,
    stepPrev,
    stepNext,
    openDayView,
    backToWeekView,
    setViewMode,
    saveFocus,
    toggleFocusDone,
    requestDeleteFocus,
    reorderFocuses,
    saveTask,
    toggleTaskDone,
    requestDeleteTask,
    reorderTasks,
    moveTaskToDate,
    promoteTaskToGoal,
    promoteFocusToGoal,
    convertTaskToGoal,
    convertTaskToMemo,
    convertMemoToGoal,
    convertMemoToTask,
    saveMemo,
    moveMemoToDate,
    requestDeleteMemo,
    reorderMemos,
    undoDelete,
    updateDataDir,
    updateAppSettings,
    exportCurrentWeekMarkdown,
    exportJsonBackup,
    restoreJsonBackup,
  };
});
