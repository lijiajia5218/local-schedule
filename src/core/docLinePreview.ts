import { getWeekdayLabel, parseLocalDate } from '@/core/dateUtils';
import { classifyQuickCapture, parsePersistentGoalInput } from '@/core/goalParser';
import { timeToMinutes } from '@/core/scheduleInsights';
import {
  classifyQuickLine,
  isBlankOrBarePrefix,
  parseMemoLine,
  parseShorthandTask,
} from '@/core/timeParser';
import type { DailyTask } from '@/types/schedule';

export type PreviewTokenTone = 'task' | 'memo' | 'goal' | 'time' | 'warn' | 'neutral';

export interface PreviewToken {
  label: string;
  tone: PreviewTokenTone;
}

export interface DocLinePreviewResult {
  tokens: PreviewToken[];
  isInvalid: boolean;
  errorMessage?: string;
  targetKind?: 'task' | 'memo' | 'goal';
}

const GOAL_PREFIX_RE = /^(?:目标[:：]|goal[:：])\s*/i;

function formatShortDay(date: string): string {
  const dt = parseLocalDate(date);
  return `${getWeekdayLabel(date)} ${dt.getMonth() + 1}/${dt.getDate()}`;
}

function findConflictTask(
  startTime: string,
  endTime: string,
  existingTasks: readonly DailyTask[],
  selfTaskId?: string
): DailyTask | undefined {
  const s = timeToMinutes(startTime);
  const e = timeToMinutes(endTime);
  return existingTasks.find(
    (t) =>
      t.id !== selfTaskId &&
      s < timeToMinutes(t.endTime) &&
      timeToMinutes(t.startTime) < e
  );
}

/**
 * Shared real-time token preview builder for both inline DocLineEditor and bottom QuickCaptureIsland.
 */
export function buildDocLinePreview(
  raw: string,
  options: {
    mode: 'inline' | 'capture';
    date: string;
    originKind?: 'task' | 'memo';
    existingDayTasks: readonly DailyTask[];
    selfTaskId?: string;
  }
): DocLinePreviewResult {
  const trimmed = raw.trim();
  const dayLabel = formatShortDay(options.date);

  if (!trimmed || (options.mode === 'inline' && isBlankOrBarePrefix(trimmed))) {
    return {
      tokens:
        options.mode === 'inline'
          ? [{ label: '空行回车删除 · 失焦静默收起', tone: 'neutral' }]
          : [],
      isInvalid: false,
    };
  }

  // 1. Goal syntax (supported in both inline & quick capture)
  if (GOAL_PREFIX_RE.test(trimmed)) {
    const rest = trimmed.replace(GOAL_PREFIX_RE, '').trim();
    const parsed = parsePersistentGoalInput(rest);
    if (!parsed.ok) {
      return {
        tokens: [
          { label: '跨周目标', tone: 'goal' },
          { label: parsed.error, tone: 'warn' },
        ],
        isInvalid: true,
        errorMessage: parsed.error,
        targetKind: 'goal',
      };
    }
    const tokens: PreviewToken[] = [
      { label: '跨周目标', tone: 'goal' },
      { label: parsed.title, tone: 'neutral' },
    ];
    if (parsed.totalSteps != null && parsed.currentStep != null) {
      tokens.push({ label: `${parsed.currentStep}/${parsed.totalSteps}`, tone: 'time' });
    }
    if (parsed.targetText) {
      tokens.push({ label: `@${parsed.targetText}`, tone: 'goal' });
    }
    if (options.mode === 'inline') {
      tokens.push({ label: '→ 移入左侧目标', tone: 'neutral' });
    }
    return { tokens, isInvalid: false, targetKind: 'goal' };
  }

  // 2. Capture mode (plain title without time range gets a default 1h slot)
  if (options.mode === 'capture') {
    const routed = classifyQuickCapture(trimmed);
    if (routed.kind === 'empty') {
      return { tokens: [], isInvalid: false };
    }
    if (routed.kind === 'invalid') {
      return {
        tokens: [{ label: routed.error, tone: 'warn' }],
        isInvalid: true,
        errorMessage: routed.error,
      };
    }
    if (routed.kind === 'memo') {
      const tokens: PreviewToken[] = [
        { label: '备忘', tone: 'memo' },
        { label: dayLabel, tone: 'neutral' },
        { label: routed.content, tone: 'neutral' },
      ];
      if (routed.reminderTime) {
        tokens.push({ label: `⏰ ${routed.reminderTime}`, tone: 'time' });
      }
      return { tokens, isInvalid: false, targetKind: 'memo' };
    }
    if (routed.kind === 'task') {
      const tokens: PreviewToken[] = [
        { label: '待办', tone: 'task' },
        { label: dayLabel, tone: 'neutral' },
        { label: `${routed.startTime}–${routed.endTime}`, tone: 'time' },
      ];
      const clash = findConflictTask(
        routed.startTime,
        routed.endTime,
        options.existingDayTasks
      );
      if (clash) {
        tokens.push({ label: `与「${clash.title}」冲突`, tone: 'warn' });
      }
      tokens.push({ label: routed.title, tone: 'neutral' });
      return { tokens, isInvalid: false, targetKind: 'task' };
    }
    return { tokens: [], isInvalid: false };
  }

  // 3. Inline mode: classify memo vs shorthand task strictly
  const line = classifyQuickLine(trimmed);
  if (line.kind === 'memo') {
    const tokens: PreviewToken[] = [
      { label: '备忘', tone: 'memo' },
      { label: line.content, tone: 'neutral' },
    ];
    if (line.reminderTime) {
      tokens.push({ label: `⏰ ${line.reminderTime}`, tone: 'time' });
    }
    if (options.originKind === 'task') {
      tokens.push({ label: '→ 将转为备忘', tone: 'neutral' });
    }
    return { tokens, isInvalid: false, targetKind: 'memo' };
  }

  if (line.kind === 'invalid') {
    if (
      options.originKind === 'memo' &&
      !trimmed.startsWith('【') &&
      !trimmed.startsWith('[') &&
      !trimmed.includes('|') &&
      !trimmed.includes('｜')
    ) {
      const memoRes = parseMemoLine(`· ${trimmed}`);
      if (memoRes.ok) {
        const tokens: PreviewToken[] = [
          { label: '备忘', tone: 'memo' },
          { label: memoRes.content, tone: 'neutral' },
        ];
        if (memoRes.reminderTime) {
          tokens.push({ label: `⏰ ${memoRes.reminderTime}`, tone: 'time' });
        }
        return { tokens, isInvalid: false, targetKind: 'memo' };
      }
      return {
        tokens: [
          { label: '备忘', tone: 'memo' },
          { label: memoRes.error, tone: 'warn' },
        ],
        isInvalid: true,
        errorMessage: memoRes.error,
        targetKind: 'memo',
      };
    }
    return {
      tokens: [{ label: line.error, tone: 'warn' }],
      isInvalid: true,
      errorMessage: line.error,
    };
  }

  if (line.kind === 'task') {
    if (!line.parsed.ok) {
      return {
        tokens: [
          { label: '待办', tone: 'task' },
          { label: line.parsed.error, tone: 'warn' },
        ],
        isInvalid: true,
        errorMessage: line.parsed.error,
        targetKind: 'task',
      };
    }

    const { startTime, endTime, title, isDone } = line.parsed;
    const tokens: PreviewToken[] = [
      { label: isDone ? '已完成' : '待办', tone: 'task' },
      { label: `${startTime}–${endTime}`, tone: 'time' },
    ];
    const clash = findConflictTask(
      startTime,
      endTime,
      options.existingDayTasks,
      options.selfTaskId
    );
    if (clash) {
      tokens.push({ label: `与「${clash.title}」冲突`, tone: 'warn' });
    }
    tokens.push({ label: title, tone: 'neutral' });
    if (options.originKind === 'memo') {
      tokens.push({ label: '→ 将转为待办', tone: 'neutral' });
    }
    return { tokens, isInvalid: false, targetKind: 'task' };
  }

  // Fallback check via parseShorthandTask
  const parsed = parseShorthandTask(trimmed);
  if (!parsed.ok) {
    return {
      tokens: [{ label: parsed.error, tone: 'warn' }],
      isInvalid: true,
      errorMessage: parsed.error,
    };
  }
  return { tokens: [], isInvalid: false };
}
