<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, onUnmounted, ref, watch } from 'vue';
import { buildDocLinePreview } from '@/core/docLinePreview';
import { isBlankOrBarePrefix, normalizeMemoBulletInput } from '@/core/timeParser';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { DailyTask } from '@/types/schedule';

const props = withDefaults(
  defineProps<{
    initialValue: string;
    originKind: 'task' | 'memo';
    date: string;
    placeholder: string;
    existingDayTasks: DailyTask[];
    selfTaskId?: string;
    isNew?: boolean;
    enableLineNav?: boolean;
    onSubmit?: (raw: string, keepOpen: boolean) => Promise<boolean | void> | boolean | void;
    onBlurSubmit?: (raw: string) => Promise<boolean | void> | boolean | void;
    onCancel?: () => void;
    onMoveVertical?: (raw: string, delta: -1 | 1) => Promise<boolean | void> | boolean | void;
    onReorder?: (raw: string, delta: -1 | 1) => Promise<boolean | void> | boolean | void;
    onReschedule?: (raw: string, deltaDays: -1 | 1) => Promise<boolean | void> | boolean | void;
    onBackspaceEmpty?: () => void;
  }>(),
  {
    enableLineNav: true,
  }
);

const scheduleStore = useScheduleStore();
const draft = ref(props.initialValue);
const textareaRef = ref<HTMLTextAreaElement | null>(null);
let lockHeld = false;
let unmounting = false;
let suppressBlur = false;

const preview = computed(() =>
  buildDocLinePreview(draft.value, {
    mode: 'inline',
    date: props.date,
    originKind: props.originKind,
    existingDayTasks: props.existingDayTasks,
    selfTaskId: props.selfTaskId,
  })
);

function autosize(): void {
  const el = textareaRef.value;
  if (!el) return;
  el.style.height = 'auto';
  el.style.height = `${el.scrollHeight}px`;
}

function handleInput(): void {
  const normalized = normalizeMemoBulletInput(draft.value);
  if (normalized.changed) {
    draft.value = normalized.value;
  }
  void nextTick(autosize);
}

async function runGuardedAction(
  action: (() => Promise<boolean | void> | boolean | void) | undefined,
  restoreFocusOnStay: boolean
): Promise<void> {
  if (!action || suppressBlur || unmounting) return;
  suppressBlur = true;
  try {
    const closed = await action();
    if (!unmounting && closed === false) {
      suppressBlur = false;
      if (restoreFocusOnStay) {
        await nextTick();
        if (!unmounting) {
          textareaRef.value?.focus();
        }
      }
    }
  } catch {
    if (!unmounting) {
      suppressBlur = false;
    }
  }
}

function handleKeydown(e: KeyboardEvent): void {
  // Strict IME composition guard (prevents Chinese/Japanese/Korean candidate confirm from submitting)
  if (e.isComposing || e.keyCode === 229) return;

  const meta = e.metaKey || e.ctrlKey;

  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    suppressBlur = true;
    props.onCancel?.();
    return;
  }

  // Cmd/Ctrl + Enter toggles 【】 <-> 【x】
  if (e.key === 'Enter' && meta) {
    e.preventDefault();
    if (/^【\s*】/.test(draft.value)) {
      draft.value = draft.value.replace(/^【\s*】/, '【x】');
    } else if (/^【\s*[xX√✓]\s*】/.test(draft.value)) {
      draft.value = draft.value.replace(/^【\s*[xX√✓]\s*】/, '【】');
    } else if (props.originKind === 'task') {
      draft.value = `【x】${draft.value}`;
    }
    return;
  }

  // Enter submits and opens next line
  if (e.key === 'Enter' && !e.shiftKey) {
    e.preventDefault();
    void runGuardedAction(() => props.onSubmit?.(draft.value, true), true);
    return;
  }

  // Backspace on blank/bare-prefix deletes line and moves up
  if (e.key === 'Backspace' && isBlankOrBarePrefix(draft.value) && props.onBackspaceEmpty) {
    const el = textareaRef.value;
    if (!el || el.selectionStart === el.value.length) {
      e.preventDefault();
      suppressBlur = true;
      props.onBackspaceEmpty();
      return;
    }
  }

  // Alt + Up/Down reorders item within day
  if (
    props.enableLineNav &&
    (e.key === 'ArrowUp' || e.key === 'ArrowDown') &&
    e.altKey &&
    !props.isNew &&
    props.onReorder
  ) {
    e.preventDefault();
    const delta = e.key === 'ArrowUp' ? -1 : 1;
    void runGuardedAction(() => props.onReorder?.(draft.value, delta), true);
    return;
  }

  // Cmd/Ctrl + Shift + Left/Right reschedules line to adjacent day
  if (
    (e.key === 'ArrowLeft' || e.key === 'ArrowRight') &&
    meta &&
    e.shiftKey &&
    !props.isNew &&
    props.onReschedule
  ) {
    e.preventDefault();
    const deltaDays = e.key === 'ArrowLeft' ? -1 : 1;
    void runGuardedAction(() => props.onReschedule?.(draft.value, deltaDays), true);
    return;
  }

  // Up/Down moves between lines
  if (
    props.enableLineNav &&
    (e.key === 'ArrowUp' || e.key === 'ArrowDown') &&
    !e.altKey &&
    !meta &&
    props.onMoveVertical
  ) {
    e.preventDefault();
    const delta = e.key === 'ArrowUp' ? -1 : 1;
    void runGuardedAction(() => props.onMoveVertical?.(draft.value, delta), true);
  }
}

function handleBlur(): void {
  if (unmounting || suppressBlur) return;
  if (
    typeof document !== 'undefined' &&
    typeof document.hasFocus === 'function' &&
    !document.hasFocus()
  ) {
    return;
  }
  void runGuardedAction(() => props.onBlurSubmit?.(draft.value), false);
}

watch(
  () => props.initialValue,
  (val) => {
    draft.value = val;
    suppressBlur = false;
    void nextTick(() => {
      autosize();
      const el = textareaRef.value;
      if (el) {
        el.focus();
        const n = el.value.length;
        el.setSelectionRange(n, n);
      }
    });
  }
);

onMounted(() => {
  lockHeld = true;
  scheduleStore.beginInlineEdit();
  void nextTick(() => {
    autosize();
    const el = textareaRef.value;
    if (el) {
      el.focus();
      const n = el.value.length;
      el.setSelectionRange(n, n);
    }
  });
});

onBeforeUnmount(() => {
  unmounting = true;
});

onUnmounted(() => {
  if (lockHeld) {
    lockHeld = false;
    void scheduleStore.endInlineEdit();
  }
});
</script>

<template>
  <div class="doc-line-editor" data-no-drag @click.stop @dblclick.stop>
    <textarea
      ref="textareaRef"
      v-model="draft"
      rows="1"
      spellcheck="false"
      class="doc-line-input"
      :class="{
        'is-memo': originKind === 'memo',
        'is-invalid': preview.isInvalid,
      }"
      :placeholder="placeholder"
      @input="handleInput"
      @keydown="handleKeydown"
      @blur="handleBlur"
    />

    <div v-if="preview.tokens.length > 0" class="doc-line-tokens" aria-live="polite">
      <span
        v-for="(tok, idx) in preview.tokens"
        :key="`${tok.tone}-${idx}`"
        class="doc-tok"
        :class="`tone-${tok.tone}`"
      >
        {{ tok.label }}
      </span>
    </div>
  </div>
</template>

<style scoped>
.doc-line-editor {
  padding: 3px 2px 5px;
}

.doc-line-input {
  width: 100%;
  display: block;
  resize: none;
  overflow: hidden;
  border: none;
  outline: none;
  border-radius: 8px;
  padding: 7px 9px;
  font-family: var(--font-sans);
  font-size: 13px;
  line-height: 1.45;
  color: var(--text-ink);
  background: var(--bg-surface-raised);
  box-shadow:
    inset 0 0 0 1.5px var(--accent),
    var(--shadow-sm);
  transition: box-shadow 0.14s ease;
}

.doc-line-input.is-memo {
  font-size: 12.5px;
}

.doc-line-input.is-invalid {
  box-shadow:
    inset 0 0 0 1.5px var(--seal),
    var(--shadow-sm);
}

.doc-line-input::placeholder {
  color: var(--text-placeholder);
}

.doc-line-tokens {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  padding: 5px 2px 0;
}

.doc-tok {
  font-size: 10.5px;
  line-height: 1.45;
  padding: 1px 6px;
  border-radius: 5px;
  background: var(--bg-muted);
  color: var(--text-secondary);
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.doc-tok.tone-task {
  background: var(--accent-soft);
  color: var(--accent);
}

.doc-tok.tone-memo {
  background: var(--bg-muted);
  color: var(--text-secondary);
}

.doc-tok.tone-goal {
  background: var(--warning-soft);
  color: var(--warning);
}

.doc-tok.tone-time {
  font-family: var(--font-mono);
}

.doc-tok.tone-warn {
  background: var(--seal-soft);
  color: var(--seal);
}
</style>
