import { ref } from 'vue';
import { defineStore } from 'pinia';
import { addDays, weekStartOf } from '@/core/dateUtils';
import { useScheduleStore } from '@/stores/scheduleStore';

export interface ActiveDocEditor {
  kind: 'task' | 'memo';
  id: string; // entity id or 'new'
  date: string;
}

export const useDocEditorStore = defineStore('docEditor', () => {
  const active = ref<ActiveDocEditor | null>(null);
  const activeSeq = ref(0);

  function isEditing(kind: 'task' | 'memo', id: string, date: string): boolean {
    const cur = active.value;
    return cur !== null && cur.kind === kind && cur.id === id && cur.date === date;
  }

  function start(kind: 'task' | 'memo', id: string, date: string): number {
    const schedule = useScheduleStore();
    schedule.setFocusedDateForWeek(weekStartOf(date), date);
    activeSeq.value += 1;
    active.value = { kind, id, date };
    return activeSeq.value;
  }

  function stop(): void {
    activeSeq.value += 1;
    active.value = null;
  }

  function stopIfSeq(seq: number): void {
    if (activeSeq.value === seq) {
      stop();
    }
  }

  function moveVertical(
    date: string,
    kind: 'task' | 'memo',
    currentId: string,
    delta: -1 | 1
  ): void {
    const schedule = useScheduleStore();
    const lines: Array<{ kind: 'task' | 'memo'; id: string }> = [
      ...schedule.tasksForDate(date).map((t) => ({ kind: 'task' as const, id: t.id })),
      ...schedule.memosForDate(date).map((m) => ({ kind: 'memo' as const, id: m.id })),
    ];
    if (lines.length === 0) {
      stop();
      return;
    }

    let idx = lines.findIndex((l) => l.kind === kind && l.id === currentId);
    if (idx === -1) {
      // Coming from a 'new' row
      if (kind === 'task') {
        const taskCount = schedule.tasksForDate(date).length;
        idx = delta < 0 ? taskCount : taskCount - 1;
      } else {
        idx = delta < 0 ? lines.length : -1;
      }
    }

    const next = lines[idx + delta];
    if (next) {
      start(next.kind, next.id, date);
    } else {
      stop();
    }
  }

  async function rescheduleItem(
    kind: 'task' | 'memo',
    id: string,
    fromDate: string,
    deltaDays: -1 | 1
  ): Promise<void> {
    const schedule = useScheduleStore();
    const targetDate = addDays(fromDate, deltaDays);
    if (kind === 'task') {
      const task = schedule.tasksForDate(fromDate).find((t) => t.id === id);
      if (!task) return;
      await schedule.moveTaskToDate(task, targetDate);
      await schedule.selectDate(targetDate);
      start('task', task.id, targetDate);
      return;
    }

    const memo = schedule.memosForDate(fromDate).find((m) => m.id === id);
    if (!memo) return;
    await schedule.moveMemoToDate(memo, targetDate);
    await schedule.selectDate(targetDate);
    start('memo', memo.id, targetDate);
  }

  return {
    active,
    activeSeq,
    isEditing,
    start,
    stop,
    stopIfSeq,
    moveVertical,
    rescheduleItem,
  };
});
