import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
import { parsePersistentGoalInput } from '@/core/goalParser';
import { scheduleApi } from '@/services/scheduleApi';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { GoalStatus, PersistentGoal, UpsertPersistentGoalInput } from '@/types/schedule';

const PREF_SPINE_COLLAPSED_KEY = 'local_schedule_pref_spine_collapsed';

function readSpineCollapsedPref(): boolean {
  try {
    if (typeof localStorage === 'undefined') return false;
    return localStorage.getItem(PREF_SPINE_COLLAPSED_KEY) === 'true';
  } catch {
    return false;
  }
}

export const useGoalStore = defineStore('goals', () => {
  const goals = ref<PersistentGoal[]>([]);
  const loading = ref(false);
  const expandedGoalId = ref<string | null>(null);
  const completingGoalIds = ref<Record<string, boolean>>({});
  const showArchiveDrawer = ref(false);
  const archiveTab = ref<Exclude<GoalStatus, 'active'>>('paused');
  const spineCollapsed = ref<boolean>(readSpineCollapsedPref());

  const activeGoals = computed(() =>
    goals.value
      .filter((g) => g.status === 'active' || Boolean(completingGoalIds.value[g.id]))
      .sort((a, b) => a.sortOrder - b.sortOrder || a.createdAt.localeCompare(b.createdAt))
  );

  const pausedGoals = computed(() =>
    goals.value
      .filter((g) => g.status === 'paused')
      .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
  );

  const doneGoals = computed(() =>
    goals.value
      .filter((g) => g.status === 'done' && !completingGoalIds.value[g.id])
      .sort((a, b) => (b.closedAt ?? b.updatedAt).localeCompare(a.closedAt ?? a.updatedAt))
  );

  const droppedGoals = computed(() =>
    goals.value
      .filter((g) => g.status === 'dropped')
      .sort((a, b) => (b.closedAt ?? b.updatedAt).localeCompare(a.closedAt ?? a.updatedAt))
  );

  const archivedCount = computed(
    () => pausedGoals.value.length + doneGoals.value.length + droppedGoals.value.length
  );

  function toggleSpineCollapsed(next?: boolean): void {
    spineCollapsed.value = typeof next === 'boolean' ? next : !spineCollapsed.value;
    if (spineCollapsed.value) {
      expandedGoalId.value = null;
    }
    try {
      if (typeof localStorage !== 'undefined') {
        localStorage.setItem(PREF_SPINE_COLLAPSED_KEY, String(spineCollapsed.value));
      }
    } catch {
      // ignore storage errors
    }
  }

  function toggleGoalAccordion(goalId: string): void {
    expandedGoalId.value = expandedGoalId.value === goalId ? null : goalId;
  }

  function openArchiveDrawer(tab?: Exclude<GoalStatus, 'active'>): void {
    if (tab) {
      archiveTab.value = tab;
    } else if (pausedGoals.value.length > 0) {
      archiveTab.value = 'paused';
    } else if (doneGoals.value.length > 0) {
      archiveTab.value = 'done';
    } else if (droppedGoals.value.length > 0) {
      archiveTab.value = 'dropped';
    }
    showArchiveDrawer.value = true;
  }

  function closeArchiveDrawer(): void {
    showArchiveDrawer.value = false;
  }

  function upsertLocal(goal: PersistentGoal): void {
    const idx = goals.value.findIndex((g) => g.id === goal.id);
    if (idx !== -1) {
      goals.value[idx] = goal;
    } else {
      goals.value.push(goal);
    }
  }

  async function loadGoals(): Promise<void> {
    loading.value = true;
    try {
      goals.value = await scheduleApi.listPersistentGoals();
    } catch (err) {
      const scheduleStore = useScheduleStore();
      scheduleStore.pushToast(err instanceof Error ? err.message : '加载跨周目标失败', 'error');
    } finally {
      loading.value = false;
    }
  }

  async function saveGoal(input: UpsertPersistentGoalInput): Promise<PersistentGoal> {
    const saved = await scheduleApi.upsertPersistentGoal(input);
    upsertLocal(saved);
    return saved;
  }

  async function quickAddGoal(rawText: string): Promise<PersistentGoal | null> {
    const parsed = parsePersistentGoalInput(rawText);
    const scheduleStore = useScheduleStore();
    if (!parsed.ok) {
      scheduleStore.pushToast(parsed.error, 'error');
      return null;
    }
    const created = await saveGoal({
      title: parsed.title,
      targetText: parsed.targetText,
      currentStep: parsed.currentStep,
      totalSteps: parsed.totalSteps,
      status: 'active',
    });
    scheduleStore.pushToast(`已添加跨周目标「${created.title}」`, 'success');
    return created;
  }

  async function stepGoalProgress(goal: PersistentGoal, delta: number): Promise<void> {
    if (goal.totalSteps == null || goal.currentStep == null) return;
    const prevStep = goal.currentStep;
    const prevStatus = goal.status;
    const nextStep = Math.max(0, Math.min(goal.totalSteps, goal.currentStep + delta));
    if (nextStep === prevStep) return;

    const reachedEnd = nextStep === goal.totalSteps && delta > 0 && goal.status === 'active';
    const scheduleStore = useScheduleStore();

    if (reachedEnd) {
      // Smoothly animate ring to 100% and fade into archive after 520ms
      completingGoalIds.value = { ...completingGoalIds.value, [goal.id]: true };
      const saved = await saveGoal({
        id: goal.id,
        title: goal.title,
        note: goal.note,
        targetText: goal.targetText,
        currentStep: nextStep,
        totalSteps: goal.totalSteps,
        status: 'done',
        sortOrder: goal.sortOrder,
        startedAt: goal.startedAt,
      });

      setTimeout(() => {
        const nextMap = { ...completingGoalIds.value };
        delete nextMap[goal.id];
        completingGoalIds.value = nextMap;
        if (expandedGoalId.value === goal.id) {
          expandedGoalId.value = null;
        }
      }, 520);

      scheduleStore.pushUndoAction(`已完成跨周目标「${saved.title}」`, async () => {
        const nextMap = { ...completingGoalIds.value };
        delete nextMap[goal.id];
        completingGoalIds.value = nextMap;
        await saveGoal({
          id: saved.id,
          title: saved.title,
          note: saved.note,
          targetText: saved.targetText,
          currentStep: prevStep,
          totalSteps: saved.totalSteps,
          status: prevStatus,
          sortOrder: saved.sortOrder,
          startedAt: saved.startedAt,
        });
      });
      return;
    }

    await saveGoal({
      id: goal.id,
      title: goal.title,
      note: goal.note,
      targetText: goal.targetText,
      currentStep: nextStep,
      totalSteps: goal.totalSteps,
      status: goal.status,
      sortOrder: goal.sortOrder,
      startedAt: goal.startedAt,
    });
  }

  async function transitionStatus(
    goal: PersistentGoal,
    nextStatus: GoalStatus,
    withUndo = true
  ): Promise<void> {
    const prevStatus = goal.status;
    if (prevStatus === nextStatus) return;

    const updated = await scheduleApi.transitionGoalStatus(goal.id, nextStatus);
    upsertLocal(updated);
    if (expandedGoalId.value === goal.id && nextStatus !== 'active') {
      expandedGoalId.value = null;
    }

    const scheduleStore = useScheduleStore();
    const labelMap: Record<GoalStatus, string> = {
      active: '已恢复进行中',
      paused: '已暂搁目标',
      done: '已完成目标',
      dropped: '已放弃目标',
    };

    if (withUndo) {
      scheduleStore.pushUndoAction(`${labelMap[nextStatus]}「${goal.title}」`, async () => {
        const restored = await scheduleApi.transitionGoalStatus(goal.id, prevStatus);
        upsertLocal(restored);
      });
    } else {
      scheduleStore.pushToast(`${labelMap[nextStatus]}「${goal.title}」`, 'success');
    }
  }

  async function deleteGoalPermanently(
    goal: PersistentGoal,
    withUndo = true
  ): Promise<void> {
    const backup = { ...goal };
    goals.value = goals.value.filter((g) => g.id !== goal.id);
    if (expandedGoalId.value === goal.id) {
      expandedGoalId.value = null;
    }

    const scheduleStore = useScheduleStore();
    try {
      await scheduleApi.deletePersistentGoal(goal.id);
      if (withUndo) {
        scheduleStore.pushUndoAction(`已永久删除「${goal.title}」`, async () => {
          const recreated = await scheduleApi.upsertPersistentGoal({
            title: backup.title,
            note: backup.note,
            targetText: backup.targetText,
            currentStep: backup.currentStep,
            totalSteps: backup.totalSteps,
            status: backup.status,
            sortOrder: backup.sortOrder,
            startedAt: backup.startedAt,
          });
          upsertLocal(recreated);
        });
      }
    } catch (err) {
      upsertLocal(backup);
      if (withUndo) {
        scheduleStore.pushToast(err instanceof Error ? err.message : '删除跨周目标失败', 'error');
      } else {
        throw err;
      }
    }
  }

  async function reorderActiveGoals(orderedIds: string[]): Promise<void> {
    const orderMap = new Map(orderedIds.map((id, idx) => [id, idx]));
    for (const g of goals.value) {
      const nextOrder = orderMap.get(g.id);
      if (nextOrder !== undefined) g.sortOrder = nextOrder;
    }
    try {
      await scheduleApi.reorderPersistentGoals(orderedIds);
    } catch (err) {
      const scheduleStore = useScheduleStore();
      scheduleStore.pushToast(err instanceof Error ? err.message : '保存目标排序失败', 'error');
      await loadGoals();
    }
  }

  return {
    goals,
    loading,
    expandedGoalId,
    completingGoalIds,
    showArchiveDrawer,
    archiveTab,
    spineCollapsed,
    activeGoals,
    pausedGoals,
    doneGoals,
    droppedGoals,
    archivedCount,
    toggleSpineCollapsed,
    toggleGoalAccordion,
    openArchiveDrawer,
    closeArchiveDrawer,
    loadGoals,
    saveGoal,
    quickAddGoal,
    stepGoalProgress,
    transitionStatus,
    deleteGoalPermanently,
    reorderActiveGoals,
  };
});
