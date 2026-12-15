import { beforeEach, describe, expect, it } from 'vitest';
import { createPinia, setActivePinia } from 'pinia';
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

describe('goalStore', () => {
  beforeEach(() => {
    installMemoryLocalStorage();
    setActivePinia(createPinia());
  });

  it('creates, steps, transitions, and restores persistent goals with undo', async () => {
    const goalStore = useGoalStore();
    const scheduleStore = useScheduleStore();

    await goalStore.loadGoals();
    const created = await goalStore.quickAddGoal('上线 0.7.0 编辑布局 1/3 @本月底');
    expect(created).not.toBeNull();
    expect(created?.currentStep).toBe(1);
    expect(created?.totalSteps).toBe(3);

    if (!created) return;
    await goalStore.stepGoalProgress(created, 1);
    const updated = goalStore.goals.find((g) => g.id === created.id);
    expect(updated?.currentStep).toBe(2);

    await goalStore.transitionStatus(updated!, 'paused');
    expect(goalStore.pausedGoals.some((g) => g.id === created.id)).toBe(true);
    expect(scheduleStore.undoActions.length).toBeGreaterThan(0);

    const lastUndo = scheduleStore.undoActions[scheduleStore.undoActions.length - 1];
    await scheduleStore.executeUndoAction(lastUndo.id);
    expect(goalStore.activeGoals.some((g) => g.id === created.id)).toBe(true);
  });
});
