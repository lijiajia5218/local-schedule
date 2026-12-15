<script setup lang="ts">
import { computed, nextTick, ref } from 'vue';
import { Check, Plus, Target, Trash2 } from 'lucide-vue-next';
import { useDragReorder } from '@/composables/useDragReorder';
import {
  formatWeeklyFocusLine,
  isBlankOrBarePrefix,
  parseWeeklyFocusLine,
} from '@/core/timeParser';
import { useScheduleStore } from '@/stores/scheduleStore';
import type { WeeklyFocus } from '@/types/schedule';

const props = defineProps<{
  weekStart: string;
}>();

const store = useScheduleStore();
const items = computed(() => store.focusesForWeek(props.weekStart));
const focusListRef = ref<HTMLUListElement | null>(null);

const isAdding = ref(false);
const addLineDraft = ref('');
const addLineError = ref('');
const addLineInput = ref<HTMLInputElement | null>(null);

const editingId = ref<string | null>(null);
const editLineDraft = ref('');
const editLineError = ref('');
const editLineInput = ref<HTMLInputElement | HTMLInputElement[] | null>(null);

const { draggingId, dropIndicator, onRowPointerDown } = useDragReorder({
  getItemIds: () => items.value.map((f) => f.id),
  getRowElements: () =>
    Array.from(focusListRef.value?.querySelectorAll<HTMLElement>('[data-drag-id]') ?? []),
  onReorder: (orderedIds) => store.reorderFocuses(props.weekStart, orderedIds),
  isDisabled: () => editingId.value !== null,
});

function focusElAtEnd(el: HTMLInputElement | null): void {
  if (!el) return;
  el.focus();
  const len = el.value.length;
  el.setSelectionRange(len, len);
}

function resolveEditInput(): HTMLInputElement | null {
  const r = editLineInput.value;
  return Array.isArray(r) ? (r[0] ?? null) : r;
}

async function openAddForm(): Promise<void> {
  if (editingId.value) return;
  store.setActiveWeek(props.weekStart);
  isAdding.value = true;
  addLineDraft.value = '【】';
  addLineError.value = '';
  await nextTick();
  focusElAtEnd(addLineInput.value);
}

function cancelAdd(): void {
  isAdding.value = false;
  addLineDraft.value = '';
  addLineError.value = '';
}

async function commitAddLine(keepOpen: boolean): Promise<void> {
  if (isBlankOrBarePrefix(addLineDraft.value)) {
    cancelAdd();
    return;
  }

  const parsed = parseWeeklyFocusLine(addLineDraft.value);
  if (!parsed.ok) {
    addLineError.value = parsed.error;
    return;
  }

  await store.saveFocus({
    weekStart: props.weekStart,
    title: parsed.title,
    targetText: parsed.targetText,
    statusNote: parsed.statusNote,
    isDone: parsed.isDone,
  });

  addLineError.value = '';
  if (keepOpen) {
    addLineDraft.value = '【】';
    await nextTick();
    focusElAtEnd(addLineInput.value);
  } else {
    cancelAdd();
  }
}

async function handleAddLineEnter(): Promise<void> {
  await commitAddLine(true);
}

async function handleAddLineBlur(): Promise<void> {
  if (!isAdding.value) return;
  await commitAddLine(false);
}

async function startEdit(item: WeeklyFocus): Promise<void> {
  store.setActiveWeek(props.weekStart);
  cancelAdd();
  editingId.value = item.id;
  editLineDraft.value = formatWeeklyFocusLine(item);
  editLineError.value = '';
  await nextTick();
  focusElAtEnd(resolveEditInput());
}

function cancelEdit(): void {
  editingId.value = null;
  editLineDraft.value = '';
  editLineError.value = '';
}

async function handleEditEnter(item: WeeklyFocus): Promise<void> {
  if (editingId.value !== item.id) return;
  if (isBlankOrBarePrefix(editLineDraft.value)) {
    cancelEdit();
    store.requestDeleteFocus(item);
    return;
  }

  const parsed = parseWeeklyFocusLine(editLineDraft.value);
  if (!parsed.ok) {
    editLineError.value = parsed.error;
    return;
  }

  await store.saveFocus({
    id: item.id,
    weekStart: item.weekStart,
    title: parsed.title,
    targetText: parsed.targetText,
    statusNote: parsed.statusNote,
    isDone: parsed.isDone,
    sortOrder: item.sortOrder,
  });
  cancelEdit();
}

async function handleEditBlur(item: WeeklyFocus): Promise<void> {
  if (editingId.value !== item.id) return;
  if (isBlankOrBarePrefix(editLineDraft.value)) {
    cancelEdit();
    return;
  }

  const parsed = parseWeeklyFocusLine(editLineDraft.value);
  if (!parsed.ok) {
    editLineError.value = parsed.error;
    return;
  }

  await store.saveFocus({
    id: item.id,
    weekStart: item.weekStart,
    title: parsed.title,
    targetText: parsed.targetText,
    statusNote: parsed.statusNote,
    isDone: parsed.isDone,
    sortOrder: item.sortOrder,
  });
  cancelEdit();
}
</script>

<template>
  <div class="focus-ribbon" @click="openAddForm()">
    <span class="focus-tag" @click.stop="openAddForm()">
      <Target :size="11.5" :stroke-width="2" />
      <span>周重点</span>
    </span>

    <ul v-if="items.length > 0" ref="focusListRef" class="focus-ribbon-list">
      <li
        v-for="item in items"
        :key="item.id"
        :data-drag-id="item.id"
        class="focus-chip-item"
        :class="{
          'is-done': item.isDone,
          'is-editing': editingId === item.id,
          'is-dragging': draggingId === item.id,
          'drag-over-before': dropIndicator?.id === item.id && dropIndicator.position === 'before',
          'drag-over-after': dropIndicator?.id === item.id && dropIndicator.position === 'after',
        }"
        @pointerdown="onRowPointerDown(item.id, $event)"
        @click.stop
      >
        <div v-if="editingId === item.id" class="focus-line-box" data-no-drag>
          <input
            ref="editLineInput"
            v-model="editLineDraft"
            type="text"
            class="doc-line-input"
            :class="{ 'has-error': Boolean(editLineError) }"
            placeholder="【】任务名 @目标时间 - 状态备注"
            @input="editLineError = ''"
            @keydown.enter.prevent="handleEditEnter(item)"
            @keydown.esc.stop="cancelEdit()"
            @blur="handleEditBlur(item)"
          />
          <p v-if="editLineError" class="inline-error">{{ editLineError }}</p>
        </div>

        <template v-else>
          <button
            type="button"
            class="check-box"
            :class="{ checked: item.isDone }"
            :title="item.isDone ? '取消完成' : '完成'"
            :aria-label="item.isDone ? '取消完成' : '标记完成'"
            @click.stop="store.toggleFocusDone(item)"
            @dblclick.stop
          >
            <Check v-if="item.isDone" :size="9.5" :stroke-width="3" />
            <Check v-else :size="8.5" :stroke-width="2.5" class="check-preview" />
          </button>

          <span class="focus-main" @dblclick.stop="startEdit(item)">
            <span class="focus-name">{{ item.title }}</span>
            <span v-if="item.targetText" class="target-chip">{{ item.targetText }}</span>
            <span v-if="item.statusNote" class="status-note">{{ item.statusNote }}</span>
          </span>

          <button
            type="button"
            class="chip-delete-btn"
            title="删除"
            aria-label="删除"
            @click.stop="store.requestDeleteFocus(item)"
            @dblclick.stop
          >
            <Trash2 :size="11" />
          </button>
        </template>
      </li>
    </ul>

    <div v-if="isAdding" class="focus-add-inline" @click.stop>
      <div class="focus-line-box">
        <input
          ref="addLineInput"
          v-model="addLineDraft"
          type="text"
          class="doc-line-input"
          :class="{ 'has-error': Boolean(addLineError) }"
          placeholder="【】周重点 @时间 - 备注"
          @input="addLineError = ''"
          @keydown.enter.prevent="handleAddLineEnter()"
          @keydown.esc.stop="cancelAdd()"
          @blur="handleAddLineBlur()"
        />
        <p v-if="addLineError" class="inline-error">{{ addLineError }}</p>
      </div>
    </div>

    <button
      v-else
      type="button"
      class="focus-ghost-btn"
      :class="{ 'is-empty': items.length === 0 }"
      @click.stop="openAddForm()"
    >
      <Plus :size="11.5" :stroke-width="2" />
      <span>{{ items.length === 0 ? '添加本周重点' : '添加' }}</span>
    </button>
  </div>
</template>

<style scoped>
.focus-ribbon {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 12px;
  padding: 8px 16px;
  border-bottom: 1px solid var(--border-hairline);
  background: var(--bg-focus-strip);
  cursor: text;
}

.focus-tag {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 22px;
  padding: 0 8px;
  border-radius: var(--radius-pill);
  background: rgba(74, 100, 130, 0.085);
  color: var(--accent);
  font-size: 11px;
  font-weight: 600;
  white-space: nowrap;
  flex-shrink: 0;
  cursor: pointer;
}

.focus-ribbon-list {
  list-style: none;
  margin: 0;
  padding: 0;
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px 10px;
}

.focus-chip-item {
  position: relative;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-height: 26px;
  padding: 2px 8px 2px 6px;
  border-radius: var(--radius-pill);
  border: 1px solid transparent;
  background: transparent;
  cursor: grab;
  transition:
    background-color 0.16s ease,
    border-color 0.16s ease,
    box-shadow 0.16s ease;
}

.focus-chip-item:active {
  cursor: grabbing;
}

.focus-chip-item:hover:not(.is-editing) {
  background: rgba(255, 255, 255, 0.88);
  border-color: var(--border-hairline);
  box-shadow: 0 1px 2px rgba(28, 32, 38, 0.03);
}

.focus-chip-item.is-editing {
  padding: 0;
  border-radius: var(--radius-sm);
  cursor: default;
}

.focus-chip-item .check-box {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
}

.focus-main {
  display: inline-flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 6px;
}

.focus-name {
  font-size: 13px;
  font-weight: 500;
  line-height: 1.4;
  color: var(--text-ink);
}

.focus-chip-item.is-done .focus-name {
  color: var(--text-tertiary);
  text-decoration: line-through;
}

.target-chip {
  display: inline-flex;
  align-items: center;
  padding: 0 6px;
  height: 18px;
  border-radius: var(--radius-pill);
  background: var(--accent-soft);
  color: var(--accent);
  font-size: 10.5px;
  font-weight: 500;
}

.focus-chip-item.is-done .target-chip {
  background: var(--bg-muted);
  color: var(--text-tertiary);
  text-decoration: line-through;
}

.status-note {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 0 6px;
  height: 18px;
  border-radius: var(--radius-pill);
  background: var(--warning-soft);
  color: var(--warning);
  font-size: 10.5px;
  font-weight: 500;
}

.status-note::before {
  content: '';
  width: 4.5px;
  height: 4.5px;
  border-radius: 50%;
  background: var(--warning);
}

.focus-chip-item.is-done .status-note {
  background: var(--bg-muted);
  color: var(--text-tertiary);
  text-decoration: line-through;
}

.focus-chip-item.is-done .status-note::before {
  background: var(--text-tertiary);
}

.chip-delete-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 18px;
  height: 18px;
  margin-left: 1px;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--text-muted);
  opacity: 0;
  cursor: pointer;
  transition: opacity 0.14s ease, background-color 0.14s ease, color 0.14s ease;
}

.focus-chip-item:hover .chip-delete-btn {
  opacity: 1;
}

.chip-delete-btn:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

.focus-ghost-btn {
  display: inline-flex;
  align-items: center;
  gap: 3px;
  height: 22px;
  padding: 0 8px;
  border: 1px dashed transparent;
  border-radius: var(--radius-pill);
  background: transparent;
  color: var(--text-placeholder);
  font-size: 11.5px;
  cursor: pointer;
  opacity: 0;
  transition: opacity 0.16s ease, color 0.16s ease, border-color 0.16s ease, background-color 0.16s ease;
}

.focus-ghost-btn.is-empty {
  opacity: 0.85;
}

.focus-ribbon:hover .focus-ghost-btn {
  opacity: 1;
  color: var(--text-tertiary);
}

.focus-ghost-btn:hover {
  color: var(--accent);
  border-color: var(--accent-border);
  background: rgba(255, 255, 255, 0.7);
}

.focus-add-inline {
  min-width: 210px;
  max-width: 340px;
  flex: 1 1 210px;
}

.focus-line-box {
  min-width: 200px;
  padding: 2px 8px;
  border-radius: var(--radius-sm);
  background: var(--bg-surface);
  border: 1px solid var(--accent-border);
  box-shadow: 0 0 0 2.5px var(--accent-ring);
  display: flex;
  flex-direction: column;
  gap: 2px;
}

.doc-line-input {
  width: 100%;
  border: none;
  background: transparent;
  padding: 1px 0;
  font-size: 12.5px;
  color: var(--text-primary);
  outline: none;
}

.doc-line-input::placeholder {
  color: var(--text-tertiary);
}

.doc-line-input.has-error {
  color: var(--danger);
}

.inline-error {
  margin: 0;
  font-size: 11px;
  color: var(--danger);
}
</style>
