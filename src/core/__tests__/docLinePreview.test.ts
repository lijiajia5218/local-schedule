import { describe, expect, it } from 'vitest';
import { buildDocLinePreview } from '@/core/docLinePreview';
import type { DailyTask } from '@/types/schedule';

const existing: DailyTask[] = [
  {
    id: 't-1',
    taskDate: '2026-12-25',
    startTime: '14:00',
    endTime: '15:00',
    title: '架构评审',
    isDone: false,
    sortOrder: 0,
    createdAt: '2026-12-25T00:00:00Z',
    updatedAt: '2026-12-25T00:00:00Z',
  },
];

describe('buildDocLinePreview', () => {
  it('flags overlapping conflict in real time and ignores selfTaskId when editing', () => {
    const clash = buildDocLinePreview('【】14:30-15:30｜1:1', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'task',
      existingDayTasks: existing,
    });
    expect(clash.isInvalid).toBe(false);
    expect(clash.tokens.some((t) => t.tone === 'warn' && t.label.includes('架构评审'))).toBe(true);

    const selfEdit = buildDocLinePreview('【】14:00-15:00｜架构评审（改）', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'task',
      existingDayTasks: existing,
      selfTaskId: 't-1',
    });
    expect(selfEdit.tokens.some((t) => t.tone === 'warn')).toBe(false);
  });

  it('flags invalid time range as invalid', () => {
    const res = buildDocLinePreview('【】16-15｜倒序', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'task',
      existingDayTasks: [],
    });
    expect(res.isInvalid).toBe(true);
    expect(res.tokens.some((t) => t.tone === 'warn')).toBe(true);
  });

  it('indicates cross-type conversion from task to memo or goal', () => {
    const toMemo = buildDocLinePreview('· 买咖啡豆 @18:30', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'task',
      existingDayTasks: [],
    });
    expect(toMemo.targetKind).toBe('memo');
    expect(toMemo.tokens.some((t) => t.label.includes('转为备忘'))).toBe(true);
    expect(toMemo.tokens.some((t) => t.label.includes('18:30'))).toBe(true);

    const toGoal = buildDocLinePreview('目标：读完三本书 1/3 @月底前', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'task',
      existingDayTasks: [],
    });
    expect(toGoal.targetKind).toBe('goal');
    expect(toGoal.isInvalid).toBe(false);
    expect(toGoal.tokens.some((t) => t.label === '1/3')).toBe(true);
  });

  it('allows prefixless memo fallback in memo zone while keeping task zone strict', () => {
    const memoFallback = buildDocLinePreview('给客户发纪要 @16:30', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'memo',
      existingDayTasks: [],
    });
    expect(memoFallback.isInvalid).toBe(false);
    expect(memoFallback.targetKind).toBe('memo');
    expect(memoFallback.tokens.some((t) => t.label.includes('16:30'))).toBe(true);

    const taskZonePlain = buildDocLinePreview('给客户发纪要', {
      mode: 'inline',
      date: '2026-12-25',
      originKind: 'task',
      existingDayTasks: [],
    });
    expect(taskZonePlain.isInvalid).toBe(true);
  });
});
