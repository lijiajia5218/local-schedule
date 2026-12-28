<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { CornerDownLeft, Plus } from 'lucide-vue-next';
import { addDays, getWeekdayLabel, parseLocalDate } from '@/core/dateUtils';
import { buildDocLinePreview } from '@/core/docLinePreview';
import { classifyQuickCapture } from '@/core/goalParser';
import { normalizeMemoBulletInput } from '@/core/timeParser';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';
import { useSyncStore } from '@/stores/syncStore';

const scheduleStore = useScheduleStore();
const goalStore = useGoalStore();
const syncStore = useSyncStore();

const inputRef = ref<HTMLInputElement | null>(null);
const text = ref('');
const isFocused = ref(false);
const explicitTargetDate = ref<string | null>(null);

const today = computed(() => scheduleStore.today);
const tomorrow = computed(() => addDays(today.value, 1));
const dayAfter = computed(() => addDays(today.value, 2));

const targetDate = computed(() => explicitTargetDate.value ?? scheduleStore.selectedDate);

watch(
  () => scheduleStore.selectedDate,
  () => {
    // Follow newly focused day unless user explicitly clicked a chip while typing
    if (!isFocused.value) {
      explicitTargetDate.value = null;
    }
  }
);

watch(
  () => scheduleStore.capturePrefillSignal,
  async (signal) => {
    if (!signal) return;
    if (signal.date) {
      explicitTargetDate.value = signal.date;
    }
    if (signal.text) {
      text.value = signal.text;
    }
    await nextTick();
    const el = inputRef.value;
    if (el) {
      el.focus();
      const len = el.value.length;
      el.setSelectionRange(len, len);
    }
  }
);

const dayChips = computed(() => {
  const base: Array<{ label: string; date: string }> = [
    { label: '今天', date: today.value },
    { label: '明天', date: tomorrow.value },
    { label: '后天', date: dayAfter.value },
  ];
  const sel = targetDate.value;
  if (!base.some((c) => c.date === sel)) {
    const dt = parseLocalDate(sel);
    base.unshift({
      label: `${dt.getMonth() + 1}/${dt.getDate()} ${getWeekdayLabel(sel)}`,
      date: sel,
    });
  }
  return base;
});

const preview = computed(() =>
  buildDocLinePreview(text.value, {
    mode: 'capture',
    date: targetDate.value,
    existingDayTasks: scheduleStore.tasksForDate(targetDate.value),
  })
);

function targetDateLabel(date: string): string {
  const dt = parseLocalDate(date);
  return `${dt.getMonth() + 1}/${dt.getDate()} ${getWeekdayLabel(date)}`;
}

function handleInput(): void {
  const norm = normalizeMemoBulletInput(text.value);
  if (norm.changed) {
    text.value = norm.value;
  }
}

function selectChip(date: string): void {
  explicitTargetDate.value = date;
  inputRef.value?.focus();
}

async function handleSubmit(): Promise<void> {
  const raw = text.value.trim();
  if (!raw) return;

  const classified = classifyQuickCapture(raw);
  if (classified.kind === 'empty') return;

  if (classified.kind === 'invalid') {
    scheduleStore.pushToast(classified.error, 'error');
    return;
  }

  if (classified.kind === 'goal') {
    if (!classified.parsed.ok) {
      scheduleStore.pushToast(classified.parsed.error, 'error');
      return;
    }
    const created = await goalStore.saveGoal({
      title: classified.parsed.title,
      targetText: classified.parsed.targetText,
      currentStep: classified.parsed.currentStep,
      totalSteps: classified.parsed.totalSteps,
      status: 'active',
    });
    text.value = '';
    explicitTargetDate.value = null;
    scheduleStore.pushToast(`已添加跨周目标「${created.title}」`, 'success');
    return;
  }

  const date = targetDate.value;
  if (classified.kind === 'memo') {
    await scheduleStore.saveMemo({
      memoDate: date,
      content: classified.content,
      reminderTime: classified.reminderTime,
    });
    text.value = '';
    explicitTargetDate.value = null;
    scheduleStore.pushToast(`已添加备忘至 ${targetDateLabel(date)}`, 'success');
    return;
  }

  await scheduleStore.saveTask({
    taskDate: date,
    startTime: classified.startTime,
    endTime: classified.endTime,
    title: classified.title,
    isDone: classified.isDone,
  });
  text.value = '';
  explicitTargetDate.value = null;
  scheduleStore.pushToast(
    `已添加待办 (${classified.startTime}-${classified.endTime}) 至 ${targetDateLabel(date)}`,
    'success'
  );
}

function handleInputKeydown(e: KeyboardEvent): void {
  if (e.isComposing || e.keyCode === 229) return;
  if (e.key === 'Escape') {
    e.preventDefault();
    inputRef.value?.blur();
  }
}

function hasModalOverlayOpen(): boolean {
  if (goalStore.showArchiveDrawer || syncStore.showFirstSyncModal) return true;
  if (typeof document !== 'undefined' && document.querySelector('.modal-backdrop')) return true;
  return false;
}

function handleGlobalShortcut(e: KeyboardEvent): void {
  if (hasModalOverlayOpen()) return;
  const target = e.target as HTMLElement | null;
  const isTyping =
    target &&
    (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA' || target.isContentEditable);

  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'j') {
    e.preventDefault();
    inputRef.value?.focus();
    return;
  }

  if (e.key === '/' && !isTyping && !e.metaKey && !e.ctrlKey && !e.altKey) {
    e.preventDefault();
    inputRef.value?.focus();
  }
}

onMounted(() => {
  window.addEventListener('keydown', handleGlobalShortcut);
});

onUnmounted(() => {
  window.removeEventListener('keydown', handleGlobalShortcut);
});
</script>

<template>
  <div class="capture-dock">
    <form
      class="capture-island"
      :class="{ 'is-focused': isFocused, 'is-invalid': isFocused && preview.isInvalid }"
      @submit.prevent="handleSubmit"
    >
      <div v-if="isFocused && preview.tokens.length > 0" class="capture-preview" aria-live="polite">
        <span
          v-for="(tok, idx) in preview.tokens"
          :key="`${tok.tone}-${idx}`"
          class="cap-tok"
          :class="`tone-${tok.tone}`"
        >
          {{ tok.label }}
        </span>
      </div>

      <div class="capture-row">
        <Plus :size="16" :stroke-width="1.8" class="capture-plus" />

        <input
          ref="inputRef"
          v-model="text"
          type="text"
          class="capture-input"
          placeholder="9-10｜周会　· 买咖啡豆 @18:00　目标：读完 3 本书 0/3"
          @input="handleInput"
          @keydown="handleInputKeydown"
          @focus="
            isFocused = true;
            scheduleStore.beginInlineEdit();
          "
          @blur="
            isFocused = false;
            if (!text.trim()) explicitTargetDate = null;
            scheduleStore.endInlineEdit();
          "
        />

        <div class="day-chips" @mousedown.prevent>
          <button
            v-for="chip in dayChips"
            :key="chip.date"
            type="button"
            class="day-chip"
            :class="{ active: chip.date === targetDate }"
            @click="selectChip(chip.date)"
          >
            {{ chip.label }}
          </button>
        </div>

        <button
          type="submit"
          class="capture-enter-btn"
          :disabled="!text.trim()"
          title="回车录入"
          aria-label="回车录入"
        >
          <CornerDownLeft :size="12.5" :stroke-width="2" />
        </button>
      </div>
    </form>
  </div>
</template>

<style scoped>
.capture-dock {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 18px;
  display: flex;
  justify-content: center;
  padding: 0 24px;
  pointer-events: none;
  z-index: 25;
}

.capture-island {
  pointer-events: auto;
  width: min(680px, 100%);
  background: var(--bg-surface-raised);
  border: 1px solid var(--border-hairline);
  border-radius: 16px;
  box-shadow: var(--shadow-float);
  transition: transform 0.28s var(--ease-fluid), border-color 0.16s ease;
}

.capture-island.is-focused {
  transform: translateY(-3px);
  border-color: var(--accent-border);
}

.capture-island.is-invalid {
  border-color: var(--seal);
}

.capture-preview {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  padding: 10px 14px 0;
}

.cap-tok {
  font-size: 11px;
  line-height: 1.45;
  padding: 2px 8px;
  border-radius: 6px;
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.cap-tok.tone-task {
  background: var(--accent-soft);
  color: var(--accent);
}

.cap-tok.tone-memo {
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.cap-tok.tone-goal {
  background: var(--warning-soft);
  color: var(--warning);
}

.cap-tok.tone-time {
  font-family: var(--font-mono);
}

.cap-tok.tone-warn {
  background: var(--seal-soft);
  color: var(--seal);
}

.capture-row {
  display: flex;
  align-items: center;
  gap: 9px;
  padding: 9px 10px 9px 14px;
}

.capture-plus {
  color: var(--text-tertiary);
  flex-shrink: 0;
}

.capture-input {
  flex: 1;
  min-width: 0;
  border: none;
  outline: none;
  background: transparent;
  font-size: 13.5px;
  color: var(--text-ink);
}

.capture-input::placeholder {
  color: var(--text-placeholder);
}

.day-chips {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

.day-chip {
  border: none;
  background: transparent;
  color: var(--text-tertiary);
  font-size: 11.5px;
  padding: 3px 8px;
  border-radius: 6px;
  white-space: nowrap;
  transition: background-color 0.14s ease, color 0.14s ease;
}

.day-chip:hover {
  background: var(--bg-hover);
  color: var(--text-ink);
}

.day-chip.active {
  background: var(--text-ink);
  color: var(--bg-surface);
  font-weight: 500;
}

.capture-enter-btn {
  flex-shrink: 0;
  width: 26px;
  height: 24px;
  border-radius: 6px;
  border: 1px solid var(--border-strong);
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: all 0.14s ease;
}

.capture-enter-btn:hover:not(:disabled) {
  border-color: var(--accent);
  background: var(--accent-soft);
  color: var(--accent);
}

.capture-enter-btn:disabled {
  opacity: 0.4;
  cursor: default;
}
</style>
