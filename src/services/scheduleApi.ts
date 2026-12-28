import { invoke } from '@tauri-apps/api/core';
import { addDays, todayStr, weekStartOf } from '@/core/dateUtils';
import { generateWeekMarkdown } from '@/core/markdownExport';
import { parseTimePart } from '@/core/timeParser';
import type {
  AppSettings,
  BackupPayload,
  DailyMemo,
  DailyTask,
  DateActivitySummary,
  DayBundle,
  GoalStatus,
  McpConfigInfo,
  PersistentGoal,
  UpsertPersistentGoalInput,
  WeekBundle,
  WeeklyFocus,
} from '@/types/schedule';

const STORAGE_KEY = 'local_schedule_v2';
const SETTINGS_KEY = 'local_schedule_settings_v1';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

interface LocalDbSchema {
  weeklyFocus: WeeklyFocus[];
  dailyTask: DailyTask[];
  dailyMemo: DailyMemo[];
  persistentGoals: PersistentGoal[];
}

function createUuid(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return 'xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx'.replace(/[xy]/g, (c) => {
    const r = (Math.random() * 16) | 0;
    const v = c === 'x' ? r : (r & 0x3) | 0x8;
    return v.toString(16);
  });
}

function buildSeedData(): LocalDbSchema {
  const today = todayStr();
  const monday = weekStartOf(today);
  const prevMonday = addDays(monday, -7);
  const nextMonday = addDays(monday, 7);

  const prevTue = addDays(prevMonday, 1);
  const prevThu = addDays(prevMonday, 3);
  const prevSat = addDays(prevMonday, 5);

  const tue = addDays(monday, 1);
  const wed = addDays(monday, 2);
  const thu = addDays(monday, 3);
  const fri = addDays(monday, 4);
  const sat = addDays(monday, 5);
  const sun = addDays(monday, 6);

  const nextMon = nextMonday;
  const nextWed = addDays(nextMonday, 2);
  const nextFri = addDays(nextMonday, 4);

  const now = new Date().toISOString();

  return {
    weeklyFocus: [
      {
        id: createUuid(),
        weekStart: prevMonday,
        title: '完成结构化周报模板梳理',
        targetText: '上周五',
        statusNote: '已归档',
        isDone: true,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        weekStart: monday,
        title: '产品方案评审与文档定稿',
        targetText: '本周五',
        statusNote: null,
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        weekStart: monday,
        title: '季度规划专题同步会',
        targetText: '下周初',
        statusNote: '待排期',
        isDone: false,
        sortOrder: 1,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        weekStart: nextMonday,
        title: '桌面客户端安装包构建与验证',
        targetText: '下周三',
        statusNote: null,
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
    ],
    dailyTask: [
      {
        id: createUuid(),
        taskDate: prevMonday,
        startTime: '09:30',
        endTime: '10:30',
        title: '需求调研与表结构讨论',
        isDone: true,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: prevTue,
        startTime: '14:00',
        endTime: '16:00',
        title: '整理多周视图交互方案',
        isDone: true,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: prevThu,
        startTime: '10:00',
        endTime: '11:30',
        title: 'SQLite 存储方案确认',
        isDone: true,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: monday,
        startTime: '09:00',
        endTime: '10:00',
        title: '周例会与重点任务对齐',
        isDone: true,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: monday,
        startTime: '14:00',
        endTime: '16:30',
        title: '梳理核心模块功能清单',
        isDone: true,
        sortOrder: 1,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: tue,
        startTime: '09:30',
        endTime: '11:00',
        title: '客户端界面设计与联调',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: tue,
        startTime: '14:30',
        endTime: '15:30',
        title: '技术架构评审会',
        isDone: false,
        sortOrder: 1,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: wed,
        startTime: '10:00',
        endTime: '11:30',
        title: '专题同步会材料准备',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: thu,
        startTime: '15:00',
        endTime: '17:00',
        title: 'SQLite 导出与恢复测试',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: fri,
        startTime: '16:00',
        endTime: '17:00',
        title: '周度工作复盘与归档',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: sat,
        startTime: '10:00',
        endTime: '11:30',
        title: '阅读技术书籍与整理笔记',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: sun,
        startTime: '19:30',
        endTime: '20:30',
        title: '梳理下周重点待办清单',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: nextMon,
        startTime: '09:00',
        endTime: '10:00',
        title: '下周工作计划同步',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: nextWed,
        startTime: '14:00',
        endTime: '15:30',
        title: '阶段成果回顾与需求复核',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        taskDate: nextFri,
        startTime: '16:30',
        endTime: '17:30',
        title: 'Markdown 周报归档',
        isDone: false,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
    ],
    dailyMemo: [
      {
        id: createUuid(),
        memoDate: prevSat,
        content: '上周复盘：周六周末列需与工作日同等支持录入',
        reminderTime: null,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        memoDate: monday,
        content: '七日网格结构已核对，确认支持完整周一至周日',
        reminderTime: null,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        memoDate: tue,
        content: '点击空白处输入「【】9-10｜任务」或「- 备忘 @9:00」',
        reminderTime: null,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
      {
        id: createUuid(),
        memoDate: sat,
        content: '周末条目与工作日同等可勾选、编辑和导出',
        reminderTime: null,
        sortOrder: 0,
        createdAt: now,
        updatedAt: now,
      },
    ],
    persistentGoals: [
      {
        id: createUuid(),
        title: '完成 0.7.0 杂志级排版与交互重构',
        note: '聚焦左侧编辑书脊、跨周目标与 60fps 弹性焦点列',
        targetText: '本月底前',
        currentStep: 2,
        totalSteps: 4,
        status: 'active',
        sortOrder: 0,
        startedAt: now,
        createdAt: now,
        updatedAt: now,
        closedAt: null,
      },
      {
        id: createUuid(),
        title: '每周两次晚间力量训练与拉伸',
        note: '',
        targetText: '持续保持',
        currentStep: null,
        totalSteps: null,
        status: 'active',
        sortOrder: 1,
        startedAt: now,
        createdAt: now,
        updatedAt: now,
        closedAt: null,
      },
    ],
  };
}

function readLocalDb(): LocalDbSchema {
  if (typeof localStorage === 'undefined') {
    return buildSeedData();
  }
  const raw = localStorage.getItem(STORAGE_KEY);
  if (!raw) {
    const seed = buildSeedData();
    localStorage.setItem(STORAGE_KEY, JSON.stringify(seed));
    return seed;
  }
  try {
    const parsed = JSON.parse(raw) as Partial<LocalDbSchema>;
    const rawTasks = Array.isArray(parsed.dailyTask) ? parsed.dailyTask : [];
    const normalizedTasks = rawTasks.map((t, idx) => ({
      ...t,
      sortOrder: typeof t.sortOrder === 'number' ? t.sortOrder : idx,
    }));
    const rawMemos = Array.isArray(parsed.dailyMemo) ? parsed.dailyMemo : [];
    const normalizedMemos = rawMemos.map((m, idx) => ({
      ...m,
      reminderTime: typeof m.reminderTime === 'string' && m.reminderTime ? m.reminderTime : null,
      sortOrder: typeof m.sortOrder === 'number' ? m.sortOrder : idx,
    }));
    const rawGoals = Array.isArray(parsed.persistentGoals) ? parsed.persistentGoals : [];
    const normalizedGoals: PersistentGoal[] = rawGoals.map((g, idx) => {
      const legacy = g as PersistentGoal & { targetLabel?: string | null };
      const rawTarget = legacy.targetText ?? legacy.targetLabel;
      return {
        ...g,
        note: typeof g.note === 'string' ? g.note.trim() : '',
        targetText: typeof rawTarget === 'string' && rawTarget.trim() ? rawTarget.trim() : null,
        currentStep: typeof g.currentStep === 'number' ? g.currentStep : null,
        totalSteps: typeof g.totalSteps === 'number' ? g.totalSteps : null,
        status: g.status ?? 'active',
        sortOrder: typeof g.sortOrder === 'number' ? g.sortOrder : idx,
        startedAt: typeof g.startedAt === 'string' && g.startedAt ? g.startedAt : g.createdAt,
        closedAt: typeof g.closedAt === 'string' ? g.closedAt : null,
      };
    });
    return {
      weeklyFocus: Array.isArray(parsed.weeklyFocus) ? parsed.weeklyFocus : [],
      dailyTask: normalizedTasks,
      dailyMemo: normalizedMemos,
      persistentGoals: normalizedGoals,
    };
  } catch {
    const seed = buildSeedData();
    localStorage.setItem(STORAGE_KEY, JSON.stringify(seed));
    return seed;
  }
}

function writeLocalDb(db: LocalDbSchema): void {
  if (typeof localStorage !== 'undefined') {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(db));
  }
}

function defaultLocalSettings(dataDir = '~/Documents/本地日程'): AppSettings {
  return {
    dataDir,
    dbPath: `${dataDir}/data.sqlite`,
    exportsDir: `${dataDir}/exports`,
    schemaVersion: 5,
    reminderLeadMinutes: 10,
    closeToTray: true,
  };
}

function readLocalSettings(): AppSettings {
  const initial = defaultLocalSettings();
  if (typeof localStorage === 'undefined') {
    return initial;
  }
  const raw = localStorage.getItem(SETTINGS_KEY);
  if (!raw) {
    localStorage.setItem(SETTINGS_KEY, JSON.stringify(initial));
    return initial;
  }
  try {
    const parsed = JSON.parse(raw) as Partial<AppSettings>;
    return {
      dataDir: parsed.dataDir ?? initial.dataDir,
      dbPath: parsed.dbPath ?? initial.dbPath,
      exportsDir: parsed.exportsDir ?? initial.exportsDir,
      schemaVersion: typeof parsed.schemaVersion === 'number' ? parsed.schemaVersion : 4,
      reminderLeadMinutes:
        typeof parsed.reminderLeadMinutes === 'number' ? parsed.reminderLeadMinutes : 10,
      closeToTray: typeof parsed.closeToTray === 'boolean' ? parsed.closeToTray : true,
    };
  } catch {
    return initial;
  }
}

export interface UpsertFocusInput {
  id?: string;
  weekStart: string;
  title: string;
  targetText?: string | null;
  statusNote?: string | null;
  isDone: boolean;
  sortOrder?: number;
}

export interface UpsertTaskInput {
  id?: string;
  taskDate: string;
  startTime: string;
  endTime: string;
  title: string;
  isDone: boolean;
  sortOrder?: number;
}

export interface UpsertMemoInput {
  id?: string;
  memoDate: string;
  content: string;
  reminderTime?: string | null;
  sortOrder?: number;
}

export const scheduleApi = {
  async getWeek(date: string): Promise<WeekBundle> {
    if (isTauriRuntime()) {
      return invoke<WeekBundle>('get_week', { date });
    }
    const db = readLocalDb();
    const weekStart = weekStartOf(date);
    const weekEnd = addDays(weekStart, 6);
    return {
      weekStart,
      weekEnd,
      focuses: db.weeklyFocus
        .filter((f) => f.weekStart === weekStart)
        .sort((a, b) => a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt)),
      tasks: db.dailyTask
        .filter((t) => t.taskDate >= weekStart && t.taskDate <= weekEnd)
        .sort(
          (a, b) =>
            a.taskDate.localeCompare(b.taskDate) ||
            a.sortOrder - b.sortOrder ||
            a.startTime.localeCompare(b.startTime) ||
            a.endTime.localeCompare(b.endTime) ||
            a.createdAt.localeCompare(b.createdAt)
        ),
      memos: db.dailyMemo
        .filter((m) => m.memoDate >= weekStart && m.memoDate <= weekEnd)
        .sort(
          (a, b) =>
            a.memoDate.localeCompare(b.memoDate) ||
            a.sortOrder - b.sortOrder ||
            a.createdAt.localeCompare(b.createdAt)
        ),
    };
  },

  async getDay(date: string): Promise<DayBundle> {
    if (isTauriRuntime()) {
      return invoke<DayBundle>('get_day', { date });
    }
    const db = readLocalDb();
    return {
      date,
      tasks: db.dailyTask
        .filter((t) => t.taskDate === date)
        .sort(
          (a, b) =>
            a.sortOrder - b.sortOrder ||
            a.startTime.localeCompare(b.startTime) ||
            a.endTime.localeCompare(b.endTime) ||
            a.createdAt.localeCompare(b.createdAt)
        ),
      memos: db.dailyMemo
        .filter((m) => m.memoDate === date)
        .sort((a, b) => a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt)),
    };
  },

  async listDateActivity(startDate: string, endDate: string): Promise<DateActivitySummary[]> {
    if (isTauriRuntime()) {
      return invoke<DateActivitySummary[]>('list_date_activity', { startDate, endDate });
    }
    const db = readLocalDb();
    const map = new Map<string, DateActivitySummary>();
    for (const task of db.dailyTask) {
      if (task.taskDate < startDate || task.taskDate > endDate) continue;
      const cur = map.get(task.taskDate) ?? {
        date: task.taskDate,
        taskCount: 0,
        doneTaskCount: 0,
        memoCount: 0,
      };
      cur.taskCount += 1;
      if (task.isDone) cur.doneTaskCount += 1;
      map.set(task.taskDate, cur);
    }
    for (const memo of db.dailyMemo) {
      if (memo.memoDate < startDate || memo.memoDate > endDate) continue;
      const cur = map.get(memo.memoDate) ?? {
        date: memo.memoDate,
        taskCount: 0,
        doneTaskCount: 0,
        memoCount: 0,
      };
      cur.memoCount += 1;
      map.set(memo.memoDate, cur);
    }
    return Array.from(map.values()).sort((a, b) => a.date.localeCompare(b.date));
  },

  async upsertFocus(input: UpsertFocusInput): Promise<WeeklyFocus> {
    if (isTauriRuntime()) {
      return invoke<WeeklyFocus>('upsert_focus', {
        id: input.id ?? null,
        weekStart: input.weekStart,
        title: input.title,
        targetText: input.targetText ?? null,
        statusNote: input.statusNote ?? null,
        isDone: input.isDone,
        sortOrder: input.sortOrder ?? null,
      });
    }

    const title = input.title.trim();
    if (!title) throw new Error('周重点待办任务名不能为空');

    const db = readLocalDb();
    const weekStart = weekStartOf(input.weekStart);
    const now = new Date().toISOString();
    const targetText = input.targetText?.trim() || null;
    const statusNote = input.statusNote?.trim() || null;

    const existingIdx = input.id ? db.weeklyFocus.findIndex((f) => f.id === input.id) : -1;
    if (existingIdx !== -1) {
      const updated: WeeklyFocus = {
        ...db.weeklyFocus[existingIdx],
        weekStart,
        title,
        targetText,
        statusNote,
        isDone: input.isDone,
        sortOrder: input.sortOrder ?? db.weeklyFocus[existingIdx].sortOrder,
        updatedAt: now,
      };
      db.weeklyFocus[existingIdx] = updated;
      writeLocalDb(db);
      return updated;
    }

    const maxOrder = db.weeklyFocus
      .filter((f) => f.weekStart === weekStart)
      .reduce((max, f) => Math.max(max, f.sortOrder), -1);

    const created: WeeklyFocus = {
      id: input.id ?? createUuid(),
      weekStart,
      title,
      targetText,
      statusNote,
      isDone: input.isDone,
      sortOrder: input.sortOrder ?? maxOrder + 1,
      createdAt: now,
      updatedAt: now,
    };
    db.weeklyFocus.push(created);
    writeLocalDb(db);
    return created;
  },

  async deleteFocus(id: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>('delete_focus', { id });
    }
    const db = readLocalDb();
    db.weeklyFocus = db.weeklyFocus.filter((f) => f.id !== id);
    writeLocalDb(db);
  },

  async upsertTask(input: UpsertTaskInput): Promise<DailyTask> {
    if (isTauriRuntime()) {
      return invoke<DailyTask>('upsert_task', {
        id: input.id ?? null,
        taskDate: input.taskDate,
        startTime: input.startTime,
        endTime: input.endTime,
        title: input.title,
        isDone: input.isDone,
        sortOrder: input.sortOrder ?? null,
      });
    }

    const title = input.title.trim();
    if (!title) throw new Error('任务名不能为空');

    const startRes = parseTimePart(input.startTime);
    if (!startRes.ok) throw new Error(startRes.error);
    const endRes = parseTimePart(input.endTime);
    if (!endRes.ok) throw new Error(endRes.error);
    if (endRes.minutes <= startRes.minutes) {
      throw new Error('结束时间必须晚于起始时间，且不支持跨天');
    }

    const db = readLocalDb();
    const now = new Date().toISOString();
    const existingIdx = input.id ? db.dailyTask.findIndex((t) => t.id === input.id) : -1;

    if (existingIdx !== -1) {
      const updated: DailyTask = {
        ...db.dailyTask[existingIdx],
        taskDate: input.taskDate,
        startTime: startRes.normalized,
        endTime: endRes.normalized,
        title,
        isDone: input.isDone,
        sortOrder: input.sortOrder ?? db.dailyTask[existingIdx].sortOrder,
        updatedAt: now,
      };
      db.dailyTask[existingIdx] = updated;
      writeLocalDb(db);
      return updated;
    }

    let orderVal = input.sortOrder;
    if (orderVal === undefined) {
      const siblings = db.dailyTask
        .filter((t) => t.taskDate === input.taskDate)
        .sort(
          (a, b) =>
            a.sortOrder - b.sortOrder ||
            a.startTime.localeCompare(b.startTime) ||
            a.endTime.localeCompare(b.endTime) ||
            a.createdAt.localeCompare(b.createdAt)
        );
      const insertIdx = siblings.findIndex((t) => t.startTime > startRes.normalized);
      orderVal = insertIdx === -1 ? siblings.length : insertIdx;
      siblings.forEach((sib, idx) => {
        sib.sortOrder = idx >= (orderVal as number) ? idx + 1 : idx;
      });
    }

    const created: DailyTask = {
      id: input.id ?? createUuid(),
      taskDate: input.taskDate,
      startTime: startRes.normalized,
      endTime: endRes.normalized,
      title,
      isDone: input.isDone,
      sortOrder: orderVal,
      createdAt: now,
      updatedAt: now,
    };
    db.dailyTask.push(created);
    writeLocalDb(db);
    return created;
  },

  async reorderItems(kind: 'focus' | 'task' | 'memo' | 'goal', orderedIds: string[]): Promise<void> {
    if (orderedIds.length === 0) return;
    if (isTauriRuntime()) {
      return invoke<void>('reorder_items', { kind, orderedIds });
    }
    const db = readLocalDb();
    const now = new Date().toISOString();
    const orderMap = new Map(orderedIds.map((id, idx) => [id, idx]));
    const list =
      kind === 'focus'
        ? db.weeklyFocus
        : kind === 'task'
          ? db.dailyTask
          : kind === 'memo'
            ? db.dailyMemo
            : db.persistentGoals;
    for (const item of list) {
      const nextOrder = orderMap.get(item.id);
      if (nextOrder !== undefined) {
        item.sortOrder = nextOrder;
        item.updatedAt = now;
      }
    }
    writeLocalDb(db);
  },

  async moveTaskToDate(id: string, targetDate: string, targetSortOrder?: number): Promise<DailyTask> {
    if (isTauriRuntime()) {
      return invoke<DailyTask>('move_task_to_date', {
        id,
        targetDate,
        targetSortOrder: targetSortOrder ?? null,
      });
    }
    const db = readLocalDb();
    const idx = db.dailyTask.findIndex((t) => t.id === id);
    if (idx === -1) throw new Error('待办事项不存在');
    const current = db.dailyTask[idx];
    const now = new Date().toISOString();

    let orderVal = targetSortOrder;
    if (orderVal === undefined) {
      const siblings = db.dailyTask
        .filter((t) => t.taskDate === targetDate && t.id !== id)
        .sort(
          (a, b) =>
            a.sortOrder - b.sortOrder ||
            a.startTime.localeCompare(b.startTime) ||
            a.endTime.localeCompare(b.endTime)
        );
      const insertIdx = siblings.findIndex((t) => t.startTime > current.startTime);
      orderVal = insertIdx === -1 ? siblings.length : insertIdx;
      siblings.forEach((sib, i) => {
        sib.sortOrder = i >= (orderVal as number) ? i + 1 : i;
      });
    }

    const updated: DailyTask = {
      ...current,
      taskDate: targetDate,
      sortOrder: orderVal,
      updatedAt: now,
    };
    db.dailyTask[idx] = updated;
    writeLocalDb(db);
    return updated;
  },

  async listPersistentGoals(status?: GoalStatus): Promise<PersistentGoal[]> {
    if (isTauriRuntime()) {
      return invoke<PersistentGoal[]>('list_persistent_goals', {
        status: status ?? null,
      });
    }
    const db = readLocalDb();
    return db.persistentGoals
      .filter((g) => !status || g.status === status)
      .sort((a, b) => a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt));
  },

  async upsertPersistentGoal(input: UpsertPersistentGoalInput): Promise<PersistentGoal> {
    if (isTauriRuntime()) {
      return invoke<PersistentGoal>('upsert_persistent_goal', {
        id: input.id ?? null,
        title: input.title,
        currentStep: input.currentStep ?? null,
        totalSteps: input.totalSteps ?? null,
        targetText: input.targetText ?? null,
        note: input.note ?? null,
        status: input.status ?? null,
        sortOrder: input.sortOrder ?? null,
        startedAt: input.startedAt ?? null,
      });
    }

    const title = input.title.trim();
    if (!title) throw new Error('跨周目标标题不能为空');
    if ((input.currentStep == null) !== (input.totalSteps == null)) {
      throw new Error('进度计数需同时提供当前步数与总步数');
    }
    if (input.totalSteps != null && input.currentStep != null) {
      if (input.totalSteps < 1 || input.totalSteps > 99) {
        throw new Error('总步数需在 1 至 99 之间');
      }
      if (input.currentStep < 0 || input.currentStep > input.totalSteps) {
        throw new Error('当前步数需在 0 至总步数之间');
      }
    }

    const db = readLocalDb();
    const now = new Date().toISOString();
    const note = input.note?.trim() ?? '';
    const targetText = input.targetText?.trim() || null;
    const existingIdx = input.id ? db.persistentGoals.findIndex((g) => g.id === input.id) : -1;

    if (existingIdx !== -1) {
      const prev = db.persistentGoals[existingIdx];
      const nextStatus: GoalStatus = input.status ?? prev.status;
      const nextClosedAt =
        nextStatus === 'done' || nextStatus === 'dropped'
          ? prev.closedAt ?? now
          : null;
      const updated: PersistentGoal = {
        ...prev,
        title,
        note,
        targetText,
        currentStep: input.currentStep ?? null,
        totalSteps: input.totalSteps ?? null,
        status: nextStatus,
        sortOrder: input.sortOrder ?? prev.sortOrder,
        startedAt: input.startedAt ?? prev.startedAt,
        updatedAt: now,
        closedAt: nextClosedAt,
      };
      db.persistentGoals[existingIdx] = updated;
      writeLocalDb(db);
      return updated;
    }

    const status: GoalStatus = input.status ?? 'active';
    const maxOrder = db.persistentGoals
      .filter((g) => g.status === status)
      .reduce((max, g) => Math.max(max, g.sortOrder), -1);

    const startedAt = input.startedAt?.trim() || now;
    const created: PersistentGoal = {
      id: input.id ?? createUuid(),
      title,
      note,
      targetText,
      currentStep: input.currentStep ?? null,
      totalSteps: input.totalSteps ?? null,
      status,
      sortOrder: input.sortOrder ?? maxOrder + 1,
      startedAt,
      createdAt: now,
      updatedAt: now,
      closedAt: status === 'done' || status === 'dropped' ? now : null,
    };
    db.persistentGoals.push(created);
    writeLocalDb(db);
    return created;
  },

  async transitionGoalStatus(id: string, status: GoalStatus): Promise<PersistentGoal> {
    if (isTauriRuntime()) {
      return invoke<PersistentGoal>('transition_goal_status', { id, status });
    }
    const db = readLocalDb();
    const idx = db.persistentGoals.findIndex((g) => g.id === id);
    if (idx === -1) throw new Error('跨周目标不存在');
    const now = new Date().toISOString();
    const prev = db.persistentGoals[idx];
    const updated: PersistentGoal = {
      ...prev,
      status,
      updatedAt: now,
      closedAt: status === 'done' || status === 'dropped' ? now : null,
    };
    db.persistentGoals[idx] = updated;
    writeLocalDb(db);
    return updated;
  },

  async reorderPersistentGoals(orderedIds: string[]): Promise<void> {
    if (orderedIds.length === 0) return;
    if (isTauriRuntime()) {
      return invoke<void>('reorder_persistent_goals', { orderedIds });
    }
    await this.reorderItems('goal', orderedIds);
  },

  async deletePersistentGoal(id: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>('delete_persistent_goal', { id });
    }
    const db = readLocalDb();
    db.persistentGoals = db.persistentGoals.filter((g) => g.id !== id);
    writeLocalDb(db);
  },

  async deleteTask(id: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>('delete_task', { id });
    }
    const db = readLocalDb();
    db.dailyTask = db.dailyTask.filter((t) => t.id !== id);
    writeLocalDb(db);
  },

  async upsertMemo(input: UpsertMemoInput): Promise<DailyMemo> {
    if (isTauriRuntime()) {
      return invoke<DailyMemo>('upsert_memo', {
        id: input.id ?? null,
        memoDate: input.memoDate,
        content: input.content,
        reminderTime: input.reminderTime ?? null,
        sortOrder: input.sortOrder ?? null,
      });
    }

    const content = input.content.trim();
    if (!content) throw new Error('备忘内容不能为空');

    let reminderTime: string | null = null;
    if (input.reminderTime && input.reminderTime.trim()) {
      const rt = parseTimePart(input.reminderTime.trim());
      if (!rt.ok) throw new Error(rt.error);
      reminderTime = rt.normalized;
    }

    const db = readLocalDb();
    const now = new Date().toISOString();
    const existingIdx = input.id ? db.dailyMemo.findIndex((m) => m.id === input.id) : -1;

    if (existingIdx !== -1) {
      const prev = db.dailyMemo[existingIdx];
      let nextSortOrder = input.sortOrder;
      if (nextSortOrder === undefined) {
        if (prev.memoDate !== input.memoDate) {
          const maxOnTarget = db.dailyMemo
            .filter((m) => m.memoDate === input.memoDate && m.id !== prev.id)
            .reduce((max, m) => Math.max(max, m.sortOrder), -1);
          nextSortOrder = maxOnTarget + 1;
        } else {
          nextSortOrder = prev.sortOrder;
        }
      }
      const updated: DailyMemo = {
        ...prev,
        memoDate: input.memoDate,
        content,
        reminderTime,
        sortOrder: nextSortOrder,
        updatedAt: now,
      };
      db.dailyMemo[existingIdx] = updated;
      writeLocalDb(db);
      return updated;
    }

    const maxOrder = db.dailyMemo
      .filter((m) => m.memoDate === input.memoDate)
      .reduce((max, m) => Math.max(max, m.sortOrder), -1);

    const created: DailyMemo = {
      id: input.id ?? createUuid(),
      memoDate: input.memoDate,
      content,
      reminderTime,
      sortOrder: input.sortOrder ?? maxOrder + 1,
      createdAt: now,
      updatedAt: now,
    };
    db.dailyMemo.push(created);
    writeLocalDb(db);
    return created;
  },

  async deleteMemo(id: string): Promise<void> {
    if (isTauriRuntime()) {
      return invoke<void>('delete_memo', { id });
    }
    const db = readLocalDb();
    db.dailyMemo = db.dailyMemo.filter((m) => m.id !== id);
    writeLocalDb(db);
  },

  async getSettings(): Promise<AppSettings> {
    if (isTauriRuntime()) {
      return invoke<AppSettings>('get_settings');
    }
    return readLocalSettings();
  },

  async updateDataDir(newDir: string): Promise<AppSettings> {
    if (isTauriRuntime()) {
      return invoke<AppSettings>('update_data_dir', { newDir });
    }
    const trimmed = newDir.trim().replace(/\/+$/, '');
    if (!trimmed) throw new Error('数据目录路径不能为空');
    const prev = readLocalSettings();
    const next: AppSettings = {
      ...prev,
      dataDir: trimmed,
      dbPath: `${trimmed}/data.sqlite`,
      exportsDir: `${trimmed}/exports`,
    };
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(SETTINGS_KEY, JSON.stringify(next));
    }
    return next;
  },

  async updateAppSettings(
    reminderLeadMinutes: number,
    closeToTray: boolean
  ): Promise<AppSettings> {
    if (
      !Number.isInteger(reminderLeadMinutes) ||
      reminderLeadMinutes < 0 ||
      reminderLeadMinutes > 1440
    ) {
      throw new Error('提前提醒时间需在 0 至 1440 分钟之间');
    }
    if (isTauriRuntime()) {
      return invoke<AppSettings>('update_app_settings', {
        reminderLeadMinutes,
        closeToTray,
      });
    }
    const prev = readLocalSettings();
    const next: AppSettings = {
      ...prev,
      reminderLeadMinutes,
      closeToTray,
    };
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(SETTINGS_KEY, JSON.stringify(next));
    }
    return next;
  },

  async getNotificationDeliveryError(): Promise<string | null> {
    if (isTauriRuntime()) {
      return invoke<string | null>('get_notification_delivery_error');
    }
    return null;
  },

  async getMcpConfigInfo(): Promise<McpConfigInfo> {
    if (isTauriRuntime()) {
      return invoke<McpConfigInfo>('get_mcp_config_info');
    }
    const settings = readLocalSettings();
    const binaryPath = '/Applications/本地日程.app/Contents/MacOS/local-schedule-mcp';
    const configSnippet = JSON.stringify(
      {
        mcpServers: {
          'local-schedule': {
            command: binaryPath,
          },
        },
      },
      null,
      2
    );
    return {
      binaryPath,
      binaryExists: false,
      dataDir: settings.dataDir,
      configSnippet,
    };
  },

  async exportWeekMarkdown(weekStart: string): Promise<{ path?: string; content: string }> {
    const [week, activeGoals] = await Promise.all([
      this.getWeek(weekStart),
      this.listPersistentGoals('active'),
    ]);
    const content = generateWeekMarkdown(week, activeGoals);
    if (isTauriRuntime()) {
      const path = await invoke<string>('export_week_markdown', { weekStart });
      return { path, content };
    }
    return { content };
  },

  async exportJsonBackup(): Promise<{ path?: string; payload: BackupPayload }> {
    if (isTauriRuntime()) {
      const [path, payload] = await invoke<[string, BackupPayload]>('export_json_backup');
      return { path, payload };
    }
    const db = readLocalDb();
    const payload: BackupPayload = {
      exportedAt: new Date().toISOString(),
      schemaVersion: 5,
      weeklyFocus: db.weeklyFocus,
      dailyTask: db.dailyTask,
      dailyMemo: db.dailyMemo,
      persistentGoals: db.persistentGoals,
    };
    return { payload };
  },

  async restoreJsonBackup(payload: BackupPayload): Promise<void> {
    if (
      !payload ||
      !Array.isArray(payload.weeklyFocus) ||
      !Array.isArray(payload.dailyTask) ||
      !Array.isArray(payload.dailyMemo)
    ) {
      throw new Error('JSON 备份格式无效，缺少 weeklyFocus / dailyTask / dailyMemo 字段');
    }
    if (isTauriRuntime()) {
      return invoke<void>('restore_json_backup', { payload });
    }
    writeLocalDb({
      weeklyFocus: payload.weeklyFocus,
      dailyTask: payload.dailyTask,
      dailyMemo: payload.dailyMemo,
      persistentGoals: Array.isArray(payload.persistentGoals) ? payload.persistentGoals : [],
    });
  },
};
