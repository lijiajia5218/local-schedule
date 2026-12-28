<script setup lang="ts">
import WeekBlock from '@/components/WeekBlock.vue';
import { useScheduleStore } from '@/stores/scheduleStore';

const emit = defineEmits<{
  openExport: [];
}>();

const store = useScheduleStore();
</script>

<template>
  <div class="week-canvas-wrap">
    <WeekBlock :week-start="store.activeWeekStart" @export-week="emit('openExport')" />
  </div>
</template>

<style scoped>
.week-canvas-wrap {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  padding: 0 26px;
}

@media (max-width: 960px) {
  .week-canvas-wrap {
    padding: 0 14px;
  }
}
</style>
