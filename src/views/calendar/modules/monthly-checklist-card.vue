<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref } from 'vue';
import { Draggable } from '@fullcalendar/interaction';
import {
  CADENCE_LABELS,
  computeTemplateDurationMinutes,
  doesEventMatchMonthlyTemplate,
  getCadenceRangeForMonth
} from '@/constants/monthly-tasks';
import { EVENT_CATEGORY_COLORS } from '@/constants/sanchitai';
import { useAppStore } from '@/store/modules/app';
import { useWorkDataStore } from '@/store/modules/work-data';

defineOptions({ name: 'MonthlyChecklistCard' });

interface Props {
  viewYear: number;
  viewMonth: number; // 0-based (0..11)
  draggableMode?: boolean;
}

const props = withDefaults(defineProps<Props>(), {
  draggableMode: true
});

const emit = defineEmits<{
  (e: 'quickSchedule', tpl: Sct.MonthlyTaskTemplate): void;
  (e: 'manage'): void;
}>();

const appStore = useAppStore();
const workStore = useWorkDataStore();
const isEn = computed(() => appStore.locale === 'en-US');

const listElRef = ref<HTMLElement | null>(null);
let fcDraggable: Draggable | null = null;

interface ChecklistItemView {
  tpl: Sct.MonthlyTaskTemplate;
  doneCount: number;
  targetCount: number;
  completed: boolean;
  periodTag: string;
}

const enabledTemplates = computed(() => workStore.monthlyTaskTemplates.filter(t => t.enabled !== false));

const checklistItems = computed<ChecklistItemView[]>(() => {
  return enabledTemplates.value.map(tpl => {
    const range = getCadenceRangeForMonth(props.viewYear, props.viewMonth, tpl.cadence);
    const eventsInPeriod = workStore.eventsInRange(range.start, range.end);
    const doneCount = eventsInPeriod.filter(ev => doesEventMatchMonthlyTemplate(ev, tpl)).length;
    const targetCount = Math.max(1, tpl.targetCount || 1);
    return {
      tpl,
      doneCount,
      targetCount,
      completed: doneCount >= targetCount,
      periodTag:
        tpl.cadence === 'monthly'
          ? ''
          : isEn.value
            ? range.periodLabelEn
            : `${CADENCE_LABELS[tpl.cadence].shortZh}·${range.periodLabelZh}`
    };
  });
});

const completedTotal = computed(() => checklistItems.value.filter(it => it.completed).length);
const allCompleted = computed(
  () => checklistItems.value.length > 0 && completedTotal.value === checklistItems.value.length
);

const monthHeading = computed(() =>
  isEn.value ? `Month ${props.viewMonth + 1} Checklist` : `${props.viewMonth + 1}月必办`
);

function mountDraggable() {
  if (!props.draggableMode || !listElRef.value) return;
  fcDraggable?.destroy();
  fcDraggable = new Draggable(listElRef.value, {
    itemSelector: '.cal-monthly-drag-item',
    eventData: (el: HTMLElement) => {
      const tplId = el.dataset.monthlyTplId;
      const tpl = workStore.monthlyTaskTemplates.find(t => t.id === tplId);
      const mins = tpl ? computeTemplateDurationMinutes(tpl) : 90;
      const hh = String(Math.floor(mins / 60)).padStart(2, '0');
      const mm = String(mins % 60).padStart(2, '0');
      return {
        title: tpl?.title ?? '新建事项',
        duration: `${hh}:${mm}`,
        create: false
      };
    }
  });
}

onMounted(() => {
  mountDraggable();
});

onBeforeUnmount(() => {
  fcDraggable?.destroy();
  fcDraggable = null;
});
</script>

<template>
  <NCard :bordered="false" size="small" class="rounded-16px">
    <template #header>
      <div class="flex items-center gap-6px text-14px font-bold">
        <SvgIcon icon="lucide:list-checks" class="text-15px text-[var(--sct-accent)]" />
        <span>{{ monthHeading }}</span>
      </div>
    </template>
    <template #header-extra>
      <div class="flex items-center gap-5px">
        <NTag size="tiny" :bordered="false" round :type="allCompleted ? 'success' : 'warning'">
          {{ completedTotal }}/{{ checklistItems.length }}
        </NTag>
        <NButton size="tiny" quaternary :title="isEn ? 'Manage templates' : '管理必办模板'" @click="emit('manage')">
          <template #icon><SvgIcon icon="lucide:sliders-horizontal" class="text-13px" /></template>
        </NButton>
      </div>
    </template>

    <div class="mb-7px flex items-center gap-4px text-11px text-[var(--sct-muted)]">
      <SvgIcon icon="lucide:hand" class="flex-shrink-0 text-12px" />
      <span>
        {{
          draggableMode
            ? isEn
              ? 'Drag onto calendar to schedule & edit'
              : '直接拖到左侧日历格子即可弹出编辑排期'
            : isEn
              ? 'Click + to schedule quickly'
              : '点击右侧 + 号即可快速排期'
        }}
      </span>
    </div>

    <div ref="listElRef" class="cal-monthly-list flex flex-col gap-6px">
      <div
        v-for="item in checklistItems"
        :key="item.tpl.id"
        :data-monthly-tpl-id="item.tpl.id"
        class="cal-monthly-drag-item group flex items-center gap-7px rounded-9px border border-[var(--sct-border)] bg-[var(--sct-container)] px-8px py-6px transition"
        :class="{
          'is-completed': item.completed,
          'cursor-grab active:cursor-grabbing': draggableMode
        }"
      >
        <SvgIcon
          v-if="draggableMode"
          icon="lucide:grip-vertical"
          class="flex-shrink-0 text-12px text-[var(--sct-muted)] opacity-55 transition group-hover:opacity-100"
        />

        <span
          class="h-20px w-3px flex-shrink-0 rounded-full"
          :style="{ background: EVENT_CATEGORY_COLORS[item.tpl.category]?.color ?? '#A81C24' }"
        />

        <div class="min-w-0 flex-1">
          <div class="flex items-center gap-5px">
            <span class="truncate text-12px font-semibold text-[var(--sct-ink)] group-hover:text-[var(--sct-accent)]">
              {{ item.tpl.title }}
            </span>
            <span
              v-if="item.periodTag"
              class="flex-shrink-0 rounded-full bg-[var(--sct-soft)] px-5px py-0.5px text-9.5px font-medium text-[var(--sct-muted)]"
            >
              {{ item.periodTag }}
            </span>
          </div>
        </div>

        <span
          class="flex-shrink-0 rounded-full px-6px py-1px font-mono text-10px font-bold"
          :style="
            item.completed
              ? { background: 'var(--sct-ok-soft, #e3f2e9)', color: '#16a34a' }
              : { background: 'var(--sct-warn-soft, #fcefdc)', color: '#b45309' }
          "
        >
          {{ item.completed ? `${item.doneCount}/${item.targetCount} ✓` : `${item.doneCount}/${item.targetCount}` }}
        </span>

        <button
          type="button"
          class="inline-flex size-20px flex-shrink-0 items-center justify-center rounded-5px text-[var(--sct-muted)] transition hover:bg-[var(--sct-soft)] hover:text-[var(--sct-accent)]"
          :title="isEn ? 'Quick schedule' : '点击快捷排期'"
          @click.stop="emit('quickSchedule', item.tpl)"
        >
          <SvgIcon icon="lucide:plus" class="text-12px" />
        </button>
      </div>
    </div>
  </NCard>
</template>

<style scoped>
.cal-monthly-list {
  max-height: 248px;
  overflow-y: auto;
  overflow-x: hidden;
  scrollbar-gutter: stable;
  padding: 2px 4px 2px 1px;
  margin: -2px -4px -2px -1px;
}

.cal-monthly-list::-webkit-scrollbar {
  width: 4px;
}

.cal-monthly-list::-webkit-scrollbar-thumb {
  background: rgba(148, 163, 184, 0.35);
  border-radius: 999px;
}

.cal-monthly-drag-item:hover {
  border-color: rgba(168, 28, 36, 0.42);
  box-shadow: 0 3px 10px rgba(15, 23, 42, 0.05);
}

.cal-monthly-drag-item.is-completed {
  background: color-mix(in srgb, var(--sct-soft) 65%, var(--sct-container));
}
</style>
