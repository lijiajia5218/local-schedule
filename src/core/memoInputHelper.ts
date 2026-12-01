import { nextTick } from 'vue';
import { normalizeMemoBulletInput } from '@/core/timeParser';

/**
 * Converts a leading `- ` / `－ ` typed or pasted into an inline input into `· `
 * while preserving the user's current caret selection range.
 */
export function applyMemoBulletToInput(
  inputEl: HTMLInputElement | null,
  currentValue: string,
  setValue: (next: string) => void
): void {
  const { value, changed } = normalizeMemoBulletInput(currentValue);
  if (!changed) return;

  const selStart = inputEl?.selectionStart ?? value.length;
  const selEnd = inputEl?.selectionEnd ?? value.length;
  const delta = value.length - currentValue.length;

  setValue(value);
  if (inputEl) {
    inputEl.value = value;
  }

  void nextTick(() => {
    if (!inputEl) return;
    const nextStart = Math.max(0, selStart + delta);
    const nextEnd = Math.max(0, selEnd + delta);
    inputEl.setSelectionRange(nextStart, nextEnd);
  });
}
