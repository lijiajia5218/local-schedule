import { describe, expect, it } from 'vitest';
import {
  classifyQuickCapture,
  detectQuickCaptureIntent,
  formatGoalDuration,
  parsePersistentGoalInput,
} from '@/core/goalParser';

describe('goalParser', () => {
  it('parses persistent goal with step counter and target label', () => {
    const res = parsePersistentGoalInput('完成年度架构方案 2/5 @12/25前');
    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.title).toBe('完成年度架构方案');
      expect(res.currentStep).toBe(2);
      expect(res.totalSteps).toBe(5);
      expect(res.targetText).toBe('12/25前');
    }
  });

  it('parses persistent goal without progress ring', () => {
    const res = parsePersistentGoalInput('每周两次晚间力量训练 @持续保持');
    expect(res.ok).toBe(true);
    if (res.ok) {
      expect(res.title).toBe('每周两次晚间力量训练');
      expect(res.currentStep).toBeNull();
      expect(res.totalSteps).toBeNull();
      expect(res.targetText).toBe('持续保持');
    }
  });

  it('rejects empty or invalid step bounds', () => {
    expect(parsePersistentGoalInput('   ').ok).toBe(false);
    expect(parsePersistentGoalInput('测试目标 5/3').ok).toBe(false);
  });

  it('detects quick capture intents accurately', () => {
    expect(detectQuickCaptureIntent('目标：读完 DDIA 1/4 @月底')).toBe('goal');
    expect(detectQuickCaptureIntent('goal: 健身计划')).toBe('goal');
    expect(detectQuickCaptureIntent('- 记得取快递 @18:00')).toBe('memo');
    expect(detectQuickCaptureIntent('· 买咖啡')).toBe('memo');
    expect(detectQuickCaptureIntent('14-15｜架构评审')).toBe('task');
  });

  it('classifies quick capture payload stripping prefixes', () => {
    const goal = classifyQuickCapture('目标：交付 0.7.0 1/3');
    expect(goal.kind).toBe('goal');
    if (goal.kind === 'goal' && goal.parsed.ok) {
      expect(goal.parsed.title).toBe('交付 0.7.0');
      expect(goal.parsed.currentStep).toBe(1);
      expect(goal.parsed.totalSteps).toBe(3);
    }

    const memo = classifyQuickCapture('- 提交报销单 @17:00');
    expect(memo.kind).toBe('memo');
    if (memo.kind === 'memo') {
      expect(memo.content).toBe('提交报销单');
      expect(memo.reminderTime).toBe('17:00');
    }
  });

  it('formats goal duration in weeks', () => {
    const created = '2026-12-01T00:00:00.000Z';
    const week2 = '2026-12-10T00:00:00.000Z';
    expect(formatGoalDuration(created, week2).label).toContain('2');
  });
});
