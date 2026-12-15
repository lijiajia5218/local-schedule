import { parseMemoLine, parseShorthandTask } from '@/core/timeParser';

export interface ParsedPersistentGoal {
  ok: true;
  title: string;
  currentStep: number | null;
  totalSteps: number | null;
  targetText: string | null;
}

export interface ParsedPersistentGoalError {
  ok: false;
  error: string;
}

export type ParsePersistentGoalResult = ParsedPersistentGoal | ParsedPersistentGoalError;

/**
 * Parses shorthand persistent goal input:
 * - `旧 PC 迁移 PVE`
 * - `精读三篇论文 0/3 @12/25`
 * - `精读三篇论文 [1/3] @12/25前`
 */
export function parsePersistentGoalInput(raw: string): ParsePersistentGoalResult {
  let text = raw.trim();
  if (!text) {
    return { ok: false, error: '目标标题不能为空' };
  }

  let targetText: string | null = null;
  const atMatch = text.match(/(?:^|\s)@([^\s]+)/);
  if (atMatch) {
    targetText = atMatch[1].trim() || null;
    text = text.replace(atMatch[0], ' ').trim();
  }

  let currentStep: number | null = null;
  let totalSteps: number | null = null;
  const stepMatch = text.match(/(?:^|\s)\[?(\d+)\s*\/\s*(\d+)\]?(?=\s|$)/);
  if (stepMatch) {
    const cur = Number.parseInt(stepMatch[1], 10);
    const total = Number.parseInt(stepMatch[2], 10);
    if (!Number.isFinite(total) || total < 1) {
      return { ok: false, error: '目标总步数必须大于等于 1' };
    }
    if (!Number.isFinite(cur) || cur < 0 || cur > total) {
      return { ok: false, error: `当前进度必须在 0 至 ${total} 之间` };
    }
    currentStep = cur;
    totalSteps = total;
    text = text.replace(stepMatch[0], ' ').trim();
  }

  const title = text.replace(/\s+/g, ' ').trim();
  if (!title) {
    return { ok: false, error: '目标标题不能为空' };
  }

  return {
    ok: true,
    title,
    currentStep,
    totalSteps,
    targetText,
  };
}

export type QuickCaptureIntent = 'task' | 'memo' | 'goal';

export type QuickCaptureRouteResult =
  | { kind: 'empty' }
  | { kind: 'goal'; parsed: ParsePersistentGoalResult }
  | { kind: 'memo'; content: string; reminderTime: string | null }
  | {
      kind: 'task';
      startTime: string;
      endTime: string;
      title: string;
      isDone: boolean;
    }
  | { kind: 'invalid'; error: string };

const GOAL_PREFIX_RE = /^(?:目标[:：]|goal[:：])\s*/i;
const MEMO_PREFIX_RE = /^(?:[·•]|[-－]\s+)/;

export function detectQuickCaptureIntent(raw: string): QuickCaptureIntent {
  const trimmed = raw.trimStart();
  if (GOAL_PREFIX_RE.test(trimmed)) return 'goal';
  if (MEMO_PREFIX_RE.test(trimmed)) return 'memo';
  return 'task';
}

function defaultCaptureTimeSlot(now: Date = new Date()): { startTime: string; endTime: string } {
  const hour = Math.min(Math.max(now.getHours(), 8), 21);
  const start = `${String(hour).padStart(2, '0')}:00`;
  const end = `${String(hour + 1).padStart(2, '0')}:00`;
  return { startTime: start, endTime: end };
}

/**
 * Classifies bottom QuickCaptureIsland input into:
 * - `目标：...` -> persistent goal
 * - `· ...` / `- ...` -> daily memo (with optional @HH:MM reminder)
 * - `15-16｜评审方案` or plain title -> daily task
 */
export function classifyQuickCapture(
  raw: string,
  now: Date = new Date()
): QuickCaptureRouteResult {
  const trimmed = raw.trim();
  if (!trimmed) return { kind: 'empty' };

  if (GOAL_PREFIX_RE.test(trimmed)) {
    const rest = trimmed.replace(GOAL_PREFIX_RE, '').trim();
    return { kind: 'goal', parsed: parsePersistentGoalInput(rest) };
  }

  if (MEMO_PREFIX_RE.test(trimmed)) {
    const memoRes = parseMemoLine(trimmed);
    if (!memoRes.ok) {
      return { kind: 'invalid', error: memoRes.error };
    }
    return {
      kind: 'memo',
      content: memoRes.content,
      reminderTime: memoRes.reminderTime,
    };
  }

  // If the line contains a pipe separator, strictly parse shorthand time range
  if (trimmed.includes('|') || trimmed.includes('｜')) {
    const parsed = parseShorthandTask(trimmed);
    if (!parsed.ok) {
      return { kind: 'invalid', error: parsed.error };
    }
    return {
      kind: 'task',
      startTime: parsed.startTime,
      endTime: parsed.endTime,
      title: parsed.title,
      isDone: parsed.isDone,
    };
  }

  // Plain task title without explicit time range -> assign sensible 1-hour slot
  const stripped = trimmed.replace(/^(?:【\s*[xX√✓]?\s*】|\[\s*[xX√✓]?\s*\])\s*/, '').trim();
  if (!stripped) {
    return { kind: 'empty' };
  }
  const { startTime, endTime } = defaultCaptureTimeSlot(now);
  return {
    kind: 'task',
    startTime,
    endTime,
    title: stripped,
    isDone: false,
  };
}

export interface GoalDurationInfo {
  days: number;
  label: string;
  isStale: boolean;
}

export function formatGoalDuration(
  startedAt: string,
  closedAt?: string | null,
  nowMs: number = Date.now()
): GoalDurationInfo {
  const startMs = Date.parse(startedAt);
  const endMs = closedAt ? Date.parse(closedAt) : nowMs;
  if (!Number.isFinite(startMs) || !Number.isFinite(endMs)) {
    return { days: 1, label: '1天', isStale: false };
  }
  const diffDays = Math.max(1, Math.floor((endMs - startMs) / (24 * 60 * 60 * 1000)) + 1);
  if (diffDays < 7) {
    return { days: diffDays, label: `${diffDays}天`, isStale: false };
  }
  const weeks = Math.floor((diffDays - 1) / 7) + 1;
  return {
    days: diffDays,
    label: `第${weeks}周`,
    isStale: diffDays >= 21,
  };
}
