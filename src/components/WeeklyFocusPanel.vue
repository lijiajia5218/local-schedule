<script setup lang="ts">
import { computed, nextTick, onUnmounted, ref, watch } from 'vue';
import { Check, Plus, Trash2 } from 'lucide-vue-next';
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
const stripScrollRef = ref<HTMLElement | null>(null);

const isAdding = ref(false);
const addLineDraft = ref('');
const addLineError = ref('');
const addLineInput = ref<HTMLInputElement | null>(null);

const editingId = ref<string | null>(null);
const editLineDraft = ref('');
const editLineError = ref('');
const editLineInput = ref<HTMLInputElement | HTMLInputElement[] | null>(null);

const draggingId = ref<string | null>(null);
const dropIndicator = ref<{ id: string; position: 'before' | 'after' } | null>(null);

// Hover popover (Teleported to body so overflow-x never clips it)
const hoveredItem = ref<WeeklyFocus | null>(null);
const hoverAnchor = ref<{ left: number; top: number; width: number }>({ left: 0, top: 0, width: 0 });
let hoverTimer: ReturnType<typeof setTimeout> | null = null;
let addLockHeld = false;
let editLockHeld = false;
let hadInputOnPointerDown = false;

function acquireAddLock(): void {
  if (!addLockHeld) {
    addLockHeld = true;
    store.beginInlineEdit();
  }
}

function releaseAddLock(): void {
  if (addLockHeld) {
    addLockHeld = false;
    void store.endInlineEdit();
  }
}

function acquireEditLock(): void {
  if (!editLockHeld) {
    editLockHeld = true;
    store.beginInlineEdit();
  }
}

function releaseEditLock(): void {
  if (editLockHeld) {
    editLockHeld = false;
    void store.endInlineEdit();
  }
}

watch(items, (nextItems) => {
  if (!hoveredItem.value) return;
  const latest = nextItems.find((f) => f.id === hoveredItem.value?.id);
  if (!latest) {
    clearHover();
  } else {
    hoveredItem.value = latest;
  }
});

function clearHover(): void {
  if (hoverTimer) {
    clearTimeout(hoverTimer);
    hoverTimer = null;
  }
  hoveredItem.value = null;
}

function handleChipMouseEnter(item: WeeklyFocus, e: MouseEvent): void {
  if (editingId.value === item.id || draggingId.value) return;
  const el = e.currentTarget as HTMLElement | null;
  if (!el) return;
  clearHover();
  const rect = el.getBoundingClientRect();
  hoverTimer = setTimeout(() => {
    const left = Math.min(Math.max(16, rect.left), window.innerWidth - 340);
    hoverAnchor.value = { left, top: rect.bottom + 8, width: rect.width };
    hoveredItem.value = item;
  }, 180);
}

function handleChipMouseLeave(): void {
  clearHover();
}

function handleWheelScroll(e: WheelEvent): void {
  const el = stripScrollRef.value;
  if (!el) return;
  if (Math.abs(e.deltaY) > Math.abs(e.deltaX) && el.scrollWidth > el.clientWidth) {
    e.preventDefault();
    el.scrollLeft += e.deltaY;
    clearHover();
  }
}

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

function handleStripPointerDown(e: PointerEvent): void {
  const target = e.target as HTMLElement | null;
  if (target?.closest('.focus-add-box, .focus-edit-box, .focus-add-trigger')) {
    hadInputOnPointerDown = false;
    return;
  }
  hadInputOnPointerDown = isAdding.value || editingId.value !== null;
}

async function openAddForm(fromTrigger = false): Promise<void> {
  if (!fromTrigger && hadInputOnPointerDown) {
    hadInputOnPointerDown = false;
    return;
  }
  if (editingId.value || isAdding.value) return;
  clearHover();
  store.setActiveWeek(props.weekStart);
  isAdding.value = true;
  addLineDraft.value = '【】';
  addLineError.value = '';
  acquireAddLock();
  await nextTick();
  focusElAtEnd(addLineInput.value);
  if (stripScrollRef.value) {
    stripScrollRef.value.scrollLeft = stripScrollRef.value.scrollWidth;
  }
}

function cancelAdd(): void {
  isAdding.value = false;
  addLineDraft.value = '';
  addLineError.value = '';
  releaseAddLock();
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

async function handleAddLineEnter(e: KeyboardEvent): Promise<void> {
  if (e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
  await commitAddLine(true);
}

async function handleAddLineBlur(): Promise<void> {
  if (!isAdding.value) return;
  if (
    typeof document !== 'undefined' &&
    typeof document.hasFocus === 'function' &&
    !document.hasFocus()
  ) {
    return;
  }
  await commitAddLine(false);
}

async function startEdit(item: WeeklyFocus): Promise<void> {
  clearHover();
  store.setActiveWeek(props.weekStart);
  if (isAdding.value) {
    cancelAdd();
  }
  editingId.value = item.id;
  editLineDraft.value = formatWeeklyFocusLine(item);
  editLineError.value = '';
  acquireEditLock();
  await nextTick();
  focusElAtEnd(resolveEditInput());
}

function cancelEdit(): void {
  editingId.value = null;
  editLineDraft.value = '';
  editLineError.value = '';
  releaseEditLock();
}

async function handleEditEnter(item: WeeklyFocus, e: KeyboardEvent): Promise<void> {
  if (e.isComposing || e.keyCode === 229) return;
  e.preventDefault();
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
  if (
    typeof document !== 'undefined' &&
    typeof document.hasFocus === 'function' &&
    !document.hasFocus()
  ) {
    return;
  }
  if (isBlankOrBarePrefix(editLineDraft.value)) {
    cancelEdit();
    return;
  }

  const parsed = parseWeeklyFocusLine(editLineDraft.value);
  if (!parsed.ok) {
    editLineError.value = parsed.error;
    store.pushToast(parsed.error, 'error');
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
  if (editingId.value === item.id) {
    cancelEdit();
  }
}

function handleDeleteFocus(item: WeeklyFocus): void {
  clearHover();
  store.requestDeleteFocus(item);
}

// HTML5 Drag: supports both horizontal reorder AND dragging to left Persistent Goals rail
function handleDragStart(item: WeeklyFocus, e: DragEvent): void {
  if (editingId.value === item.id || !e.dataTransfer) return;
  clearHover();
  draggingId.value = item.id;
  e.dataTransfer.effectAllowed = 'move';
  e.dataTransfer.setData(
    'application/x-localschedule-focus',
    JSON.stringify({ focusId: item.id, weekStart: item.weekStart })
  );
}

function handleDragOver(target: WeeklyFocus, e: DragEvent): void {
  if (!draggingId.value || draggingId.value === target.id) return;
  if (!e.dataTransfer?.types.includes('application/x-localschedule-focus')) return;
  e.preventDefault();
  e.dataTransfer.dropEffect = 'move';
  const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
  const position = e.clientX < rect.left + rect.width / 2 ? 'before' : 'after';
  dropIndicator.value = { id: target.id, position };
}

function handleDragLeave(target: WeeklyFocus): void {
  if (dropIndicator.value?.id === target.id) {
    dropIndicator.value = null;
  }
}

async function handleDrop(target: WeeklyFocus, e: DragEvent): Promise<void> {
  if (!draggingId.value) return;
  e.preventDefault();
  const sourceId = draggingId.value;
  const indicator = dropIndicator.value;
  draggingId.value = null;
  dropIndicator.value = null;

  if (sourceId === target.id) return;
  const ids = items.value.map((f) => f.id);
  const fromIdx = ids.indexOf(sourceId);
  if (fromIdx === -1) return;
  ids.splice(fromIdx, 1);
  let insertIdx = ids.indexOf(target.id);
  if (insertIdx === -1) return;
  if (indicator?.position === 'after') insertIdx += 1;
  ids.splice(insertIdx, 0, sourceId);
  await store.reorderFocuses(props.weekStart, ids);
}

function handleDragEnd(): void {
  draggingId.value = null;
  dropIndicator.value = null;
}

onUnmounted(() => {
  clearHover();
  releaseAddLock();
  releaseEditLock();
});
</script>

<template>
  <section class="focus-strip-bar" aria-label="本周重点">
    <div
      ref="stripScrollRef"
      class="focus-scroll-row"
      @wheel="handleWheelScroll"
      @pointerdown="handleStripPointerDown"
      @click="openAddForm(false)"
    >
      <span class="focus-eyebrow" @click.stop="openAddForm(true)">周重点</span>

      <ul v-if="items.length > 0" class="focus-list">
        <li
          v-for="(item, idx) in items"
          :key="item.id"
          :draggable="editingId !== item.id"
          class="focus-chip"
          :class="{
            'is-done': item.isDone,
            'is-editing': editingId === item.id,
            'is-dragging': draggingId === item.id,
            'drop-before': dropIndicator?.id === item.id && dropIndicator.position === 'before',
            'drop-after': dropIndicator?.id === item.id && dropIndicator.position === 'after',
          }"
          @dragstart="handleDragStart(item, $event)"
          @dragover="handleDragOver(item, $event)"
          @dragleave="handleDragLeave(item)"
          @drop="handleDrop(item, $event)"
          @dragend="handleDragEnd"
          @mouseenter="handleChipMouseEnter(item, $event)"
          @mouseleave="handleChipMouseLeave"
          @click.stop
          @dblclick.stop="editingId !== item.id && startEdit(item)"
        >
          <div v-if="editingId === item.id" class="focus-edit-box">
            <input
              ref="editLineInput"
              v-model="editLineDraft"
              type="text"
              class="focus-inline-input"
              :class="{ 'is-error': Boolean(editLineError) }"
              placeholder="【】周重点 @目标时间 - 状态备注"
              @input="editLineError = ''"
              @keydown.enter="handleEditEnter(item, $event)"
              @keydown.esc.stop="cancelEdit()"
              @blur="handleEditBlur(item)"
            />
            <span v-if="editLineError" class="focus-inline-err">{{ editLineError }}</span>
          </div>

          <template v-else>
            <button
              type="button"
              class="focus-num-btn tabular-nums"
              :class="{ 'is-done': item.isDone }"
              :title="item.isDone ? '取消完成' : '标记完成'"
              @click.stop="store.toggleFocusDone(item)"
              @dblclick.stop
            >
              <Check v-if="item.isDone" :size="11.5" :stroke-width="2.8" />
              <span v-else>{{ String(idx + 1).padStart(2, '0') }}</span>
            </button>

            <div class="focus-text-slot">
              <span class="focus-title">{{ item.title }}</span>
              <span v-if="item.targetText" class="focus-meta-tag">{{ item.targetText }}</span>
              <span v-else-if="item.statusNote" class="focus-meta-note">{{ item.statusNote }}</span>
            </div>

            <button
              type="button"
              class="focus-del-btn"
              title="删除"
              aria-label="删除"
              @click.stop="handleDeleteFocus(item)"
              @dblclick.stop
            >
              <Trash2 :size="11" />
            </button>
          </template>
        </li>
      </ul>

      <div v-if="isAdding" class="focus-add-box" @click.stop>
        <input
          ref="addLineInput"
          v-model="addLineDraft"
          type="text"
          class="focus-inline-input"
          :class="{ 'is-error': Boolean(addLineError) }"
          placeholder="【】周重点 @目标时间 - 备注"
          @input="addLineError = ''"
          @keydown.enter="handleAddLineEnter($event)"
          @keydown.esc.stop="cancelAdd()"
          @blur="handleAddLineBlur()"
        />
        <span v-if="addLineError" class="focus-inline-err">{{ addLineError }}</span>
      </div>

      <button v-else type="button" class="focus-add-trigger" @click.stop="openAddForm(true)">
        <Plus :size="12" :stroke-width="2" />
        <span>{{ items.length === 0 ? '添加本周重点' : '重点' }}</span>
      </button>
    </div>

    <Teleport to="body">
      <div
        v-if="hoveredItem"
        class="focus-hover-popover"
        :style="{ left: `${hoverAnchor.left}px`, top: `${hoverAnchor.top}px` }"
        role="tooltip"
      >
        <div class="pop-title" :class="{ 'is-done': hoveredItem.isDone }">
          {{ hoveredItem.title }}
        </div>
        <div v-if="hoveredItem.targetText || hoveredItem.statusNote" class="pop-meta">
          <span v-if="hoveredItem.targetText" class="pop-target">@{{ hoveredItem.targetText }}</span>
          <span v-if="hoveredItem.statusNote" class="pop-note">{{ hoveredItem.statusNote }}</span>
        </div>
        <div class="pop-hint">双击编辑 · 拖至左侧可转为跨周目标</div>
      </div>
    </Teleport>
  </section>
</template>

<style scoped>
.focus-strip-bar {
  position: relative;
  margin-bottom: 14px;
  flex-shrink: 0;
}

.focus-scroll-row {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 8px;
  overflow-x: auto;
  overflow-y: hidden;
  padding: 2px 2px 4px;
  scrollbar-width: thin;
  cursor: text;
}

.focus-scroll-row::-webkit-scrollbar {
  height: 4px;
}

.focus-eyebrow {
  flex-shrink: 0;
  font-size: 11px;
  letter-spacing: 0.08em;
  color: var(--text-tertiary);
  padding-right: 4px;
  user-select: none;
}

.focus-list {
  display: flex;
  flex-wrap: nowrap;
  align-items: center;
  gap: 8px;
  list-style: none;
  margin: 0;
  padding: 0;
}

.focus-chip {
  flex: 0 0 auto;
  display: inline-flex;
  align-items: center;
  gap: 8px;
  height: 34px;
  max-width: 280px;
  padding: 0 10px;
  border-radius: 10px;
  background: var(--bg-surface);
  border: 1px solid var(--border-hairline);
  transition: border-color 0.16s ease, background-color 0.16s ease, opacity 0.16s ease;
  cursor: grab;
}

.focus-chip:hover {
  border-color: var(--border-strong);
}

.focus-chip.is-editing {
  max-width: none;
  cursor: default;
  padding: 0 4px;
  border-color: var(--accent);
  background: var(--bg-surface-raised);
}

.focus-chip.is-dragging {
  opacity: 0.4;
}

.focus-chip.drop-before {
  box-shadow: inset 2px 0 0 var(--accent);
}

.focus-chip.drop-after {
  box-shadow: inset -2px 0 0 var(--accent);
}

.focus-num-btn {
  flex-shrink: 0;
  min-width: 20px;
  height: 20px;
  padding: 0 2px;
  border: none;
  border-radius: 6px;
  background: transparent;
  font-family: var(--font-display);
  font-size: 14px;
  line-height: 1;
  color: var(--text-muted);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition: color 0.14s ease, background-color 0.14s ease;
}

.focus-num-btn:hover {
  background: var(--success-soft);
  color: var(--success);
}

.focus-num-btn.is-done {
  color: var(--success);
}

.focus-text-slot {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  min-width: 0;
  overflow: hidden;
  cursor: text;
}

.focus-title {
  font-size: 13px;
  font-weight: 500;
  color: var(--text-ink);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.focus-chip.is-done .focus-title {
  color: var(--text-tertiary);
  text-decoration: line-through;
  text-decoration-color: var(--text-muted);
}

.focus-meta-tag {
  flex-shrink: 0;
  font-size: 11px;
  color: var(--warning);
  white-space: nowrap;
}

.focus-meta-note {
  flex-shrink: 0;
  max-width: 72px;
  font-size: 11px;
  color: var(--text-tertiary);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.focus-del-btn {
  flex-shrink: 0;
  width: 20px;
  height: 20px;
  border: none;
  border-radius: 5px;
  background: transparent;
  color: var(--text-tertiary);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  opacity: 0;
  transition: opacity 0.12s ease, background-color 0.12s ease, color 0.12s ease;
}

.focus-chip:hover .focus-del-btn {
  opacity: 1;
}

.focus-del-btn:hover {
  background: var(--danger-soft);
  color: var(--danger);
}

.focus-edit-box,
.focus-add-box {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  flex-shrink: 0;
}

.focus-inline-input {
  width: 260px;
  height: 26px;
  padding: 0 8px;
  border: 1px solid var(--accent);
  border-radius: 7px;
  background: var(--bg-surface-raised);
  color: var(--text-ink);
  font-size: 12.5px;
  outline: none;
}

.focus-inline-input.is-error {
  border-color: var(--seal);
}

.focus-inline-err {
  font-size: 11px;
  color: var(--seal);
  white-space: nowrap;
}

.focus-add-trigger {
  flex-shrink: 0;
  display: inline-flex;
  align-items: center;
  gap: 4px;
  height: 34px;
  padding: 0 12px;
  border-radius: 10px;
  border: 1px dashed var(--border-strong);
  background: transparent;
  color: var(--text-tertiary);
  font-size: 12px;
  white-space: nowrap;
  transition: border-color 0.14s ease, color 0.14s ease, background-color 0.14s ease;
}

.focus-add-trigger:hover {
  border-color: var(--text-muted);
  color: var(--text-ink);
  background: var(--bg-surface);
}
</style>

<style>
.focus-hover-popover {
  position: fixed;
  z-index: 90;
  max-width: 320px;
  padding: 10px 12px;
  border-radius: 10px;
  background: var(--bg-surface-raised);
  border: 1px solid var(--border-hairline);
  box-shadow: var(--shadow-md);
  pointer-events: none;
  display: flex;
  flex-direction: column;
  gap: 5px;
}

.focus-hover-popover .pop-title {
  font-size: 13px;
  font-weight: 500;
  line-height: 1.45;
  color: var(--text-ink);
  word-break: break-word;
}

.focus-hover-popover .pop-title.is-done {
  color: var(--text-tertiary);
  text-decoration: line-through;
}

.focus-hover-popover .pop-meta {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
  font-size: 11.5px;
  line-height: 1.4;
}

.focus-hover-popover .pop-target {
  color: var(--warning);
}

.focus-hover-popover .pop-note {
  color: var(--text-secondary);
}

.focus-hover-popover .pop-hint {
  padding-top: 4px;
  border-top: 1px solid var(--border-subtle);
  font-size: 10.5px;
  color: var(--text-tertiary);
}
</style>
