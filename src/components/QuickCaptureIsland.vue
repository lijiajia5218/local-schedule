<script setup lang="ts">
import { computed, onMounted, onUnmounted, ref } from 'vue';
import { CornerDownLeft, Sparkles } from 'lucide-vue-next';
import { parseLocalDate } from '@/core/dateUtils';
import { classifyQuickCapture, detectQuickCaptureIntent } from '@/core/goalParser';
import { useGoalStore } from '@/stores/goalStore';
import { useScheduleStore } from '@/stores/scheduleStore';

const scheduleStore = useScheduleStore();
const goalStore = useGoalStore();

const inputRef = ref<HTMLInputElement | null>(null);
const text = ref('');
const isFocused = ref(false);

const intent = computed(() => detectQuickCaptureIntent(text.value));

const intentBadge = computed(() => {
  if (intent.value === 'goal') return { label: '跨周目标', cls: 'is-goal' };
  if (intent.value === 'memo') return { label: '备忘', cls: 'is-memo' };
  return { label: '待办', cls: 'is-task' };
});

const targetDate = computed(() => scheduleStore.selectedDate);

const targetDateLabel = computed(() => {
  const dt = parseLocalDate(targetDate.value);
  const weekdays = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];
  return `${dt.getMonth() + 1}/${dt.getDate()} ${weekdays[dt.getDay()]}`;
});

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
    scheduleStore.pushToast(`已添加备忘至 ${targetDateLabel.value}`, 'success');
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
  scheduleStore.pushToast(
    `已添加待办 (${classified.startTime}-${classified.endTime}) 至 ${targetDateLabel.value}`,
    'success'
  );
}

function handleGlobalShortcut(e: KeyboardEvent): void {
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
      :class="{ 'is-focused': isFocused }"
      @submit.prevent="handleSubmit"
    >
      <span class="intent-badge" :class="intentBadge.cls">
        <Sparkles v-if="intent === 'goal'" :size="11" />
        <span>{{ intentBadge.label }}</span>
      </span>

      <input
        ref="inputRef"
        v-model="text"
        type="text"
        class="capture-input"
        placeholder="速记：16-17｜评审 · - 备忘 @18:00 · 目标：标题 0/3 @月底前（按 / 聚焦）"
        @focus="
          isFocused = true;
          scheduleStore.beginInlineEdit();
        "
        @blur="
          isFocused = false;
          scheduleStore.endInlineEdit();
        "
        @keydown.esc="inputRef?.blur()"
      />

      <span v-if="intent !== 'goal'" class="target-chip tabular-nums">
        {{ targetDateLabel }}
      </span>

      <button
        type="submit"
        class="submit-btn"
        :disabled="!text.trim()"
        title="回车录入"
      >
        <CornerDownLeft :size="13.5" />
      </button>
    </form>
  </div>
</template>

<style scoped>
.capture-dock {
  position: absolute;
  left: 0;
  right: 0;
  bottom: 16px;
  z-index: 30;
  display: flex;
  justify-content: center;
  padding: 0 24px;
  pointer-events: none;
}

.capture-island {
  pointer-events: auto;
  width: min(680px, 100%);
  height: 44px;
  padding: 0 8px 0 10px;
  border-radius: 999px;
  background: rgba(252, 251, 248, 0.88);
  backdrop-filter: saturate(180%) blur(16px);
  -webkit-backdrop-filter: saturate(180%) blur(16px);
  border: 1px solid rgba(31, 36, 43, 0.11);
  box-shadow:
    0 8px 28px rgba(31, 36, 43, 0.08),
    0 1px 3px rgba(31, 36, 43, 0.05);
  display: flex;
  align-items: center;
  gap: 9px;
  transition:
    border-color 0.2s ease,
    box-shadow 0.24s var(--ease-fluid),
    transform 0.24s var(--ease-fluid),
    background-color 0.2s ease;
}

.capture-island.is-focused {
  background: rgba(255, 255, 255, 0.96);
  border-color: var(--accent-border);
  box-shadow:
    0 12px 34px rgba(74, 100, 130, 0.14),
    0 0 0 3px rgba(74, 100, 130, 0.1);
  transform: translateY(-1px);
}

.intent-badge {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 24px;
  padding: 0 9px;
  border-radius: 999px;
  font-size: 11.5px;
  font-weight: 600;
  transition: all 0.2s ease;
}

.intent-badge.is-task {
  background: var(--accent-soft);
  color: var(--accent);
}

.intent-badge.is-memo {
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.intent-badge.is-goal {
  background: var(--warning-soft);
  color: var(--warning);
}

.capture-input {
  flex: 1;
  min-width: 0;
  border: none;
  background: transparent;
  font-size: 13px;
  color: var(--text-primary);
  outline: none;
}

.capture-input::placeholder {
  color: var(--text-muted);
}

.target-chip {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--text-tertiary);
  padding: 2px 8px;
  border-radius: 999px;
  background: rgba(31, 36, 43, 0.045);
}

.submit-btn {
  width: 30px;
  height: 30px;
  flex-shrink: 0;
  border: none;
  border-radius: 50%;
  background: var(--accent);
  color: #ffffff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  cursor: pointer;
  transition: opacity 0.16s ease, transform 0.16s var(--ease-bounce);
}

.submit-btn:disabled {
  opacity: 0.3;
  cursor: default;
}

.submit-btn:hover:not(:disabled) {
  transform: scale(1.06);
}
</style>
