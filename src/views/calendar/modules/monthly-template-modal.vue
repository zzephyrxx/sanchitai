<script setup lang="ts">
import { computed, reactive, ref } from 'vue';
import { nanoid } from '@sa/utils';
import { CADENCE_LABELS, hhmmToMinutes, normalizeStrictHHMM } from '@/constants/monthly-tasks';
import { EVENT_CATEGORY_COLORS, EVENT_CATEGORY_OPTIONS } from '@/constants/sanchitai';
import { useWorkDataStore } from '@/store/modules/work-data';

defineOptions({ name: 'MonthlyTemplateModal' });

interface Props {
  show: boolean;
}

const props = defineProps<Props>();
const emit = defineEmits<{
  (e: 'update:show', value: boolean): void;
}>();

const workStore = useWorkDataStore();

const visible = computed({
  get: () => props.show,
  set: v => emit('update:show', v)
});

const KIND_OPTIONS = [
  '支委会',
  '党员大会',
  '党小组会',
  '党课',
  '主题党日',
  '组织生活会',
  '民主评议',
  '书记例会',
  '集中培训',
  '发展节点',
  '材料节点',
  '日常事务',
  '其他'
].map(v => ({ label: v, value: v }));

const CADENCE_OPTIONS = (Object.keys(CADENCE_LABELS) as Sct.MonthlyTaskCadence[]).map(k => ({
  label: CADENCE_LABELS[k].zh,
  value: k
}));

const editorOpen = ref(false);
const editingId = ref<string | null>(null);

const form = reactive({
  title: '',
  category: '组织生活' as Sct.EventCategory,
  kind: '支委会',
  cadence: 'monthly' as Sct.MonthlyTaskCadence,
  targetCount: 1,
  defaultStart: '14:00',
  defaultEnd: '16:00',
  defaultLocation: '',
  defaultAgenda: [] as string[],
  note: ''
});

function openCreate() {
  editingId.value = null;
  Object.assign(form, {
    title: '',
    category: '组织生活',
    kind: '日常事务',
    cadence: 'monthly',
    targetCount: 1,
    defaultStart: '14:00',
    defaultEnd: '15:30',
    defaultLocation: '',
    defaultAgenda: [],
    note: ''
  });
  editorOpen.value = true;
}

function openEdit(tpl: Sct.MonthlyTaskTemplate) {
  editingId.value = tpl.id;
  Object.assign(form, {
    title: tpl.title,
    category: tpl.category,
    kind: tpl.kind,
    cadence: tpl.cadence,
    targetCount: tpl.targetCount,
    defaultStart: tpl.defaultStart,
    defaultEnd: tpl.defaultEnd,
    defaultLocation: tpl.defaultLocation ?? '',
    defaultAgenda: tpl.defaultAgenda ? [...tpl.defaultAgenda] : [],
    note: tpl.note ?? ''
  });
  editorOpen.value = true;
}

async function handleSaveForm() {
  const cleanTitle = form.title.trim();
  if (!cleanTitle) {
    window.$message?.warning('请填写事项名称');
    return;
  }
  const cleanStart = normalizeStrictHHMM(form.defaultStart, '');
  const cleanEnd = normalizeStrictHHMM(form.defaultEnd, '');
  const sMin = cleanStart ? hhmmToMinutes(cleanStart) : null;
  const eMin = cleanEnd ? hhmmToMinutes(cleanEnd) : null;
  if (sMin === null || eMin === null) {
    window.$message?.warning('请选择有效的默认起止时间（HH:mm）');
    return;
  }
  if (eMin <= sMin) {
    window.$message?.warning('结束时间必须晚于开始时间');
    return;
  }
  const current = workStore.monthlyTaskTemplates;
  const record: Sct.MonthlyTaskTemplate = {
    id: editingId.value || `mt-${nanoid(6)}`,
    title: cleanTitle,
    category: form.category,
    kind: form.kind || '其他',
    cadence: form.cadence,
    targetCount: Math.max(1, Math.round(form.targetCount || 1)),
    defaultStart: cleanStart,
    defaultEnd: cleanEnd,
    defaultLocation: form.defaultLocation.trim() || undefined,
    defaultAgenda: form.defaultAgenda.map(s => s.trim()).filter(Boolean),
    note: form.note.trim() || undefined,
    builtin: editingId.value ? current.find(t => t.id === editingId.value)?.builtin : false,
    enabled: editingId.value ? (current.find(t => t.id === editingId.value)?.enabled ?? true) : true
  };

  const next = editingId.value ? current.map(t => (t.id === editingId.value ? record : t)) : [...current, record];
  await workStore.saveMonthlyTaskTemplates(next);
  editorOpen.value = false;
  window.$message?.success(editingId.value ? '必办模板已更新' : '已新增必办事项模板');
}

async function handleToggle(tpl: Sct.MonthlyTaskTemplate, enabled: boolean) {
  const next = workStore.monthlyTaskTemplates.map(t => (t.id === tpl.id ? { ...t, enabled } : t));
  await workStore.saveMonthlyTaskTemplates(next);
}

async function handleDelete(tpl: Sct.MonthlyTaskTemplate) {
  const next = workStore.monthlyTaskTemplates.filter(t => t.id !== tpl.id);
  if (next.length === 0) {
    window.$message?.warning('至少保留一项模板，或使用「恢复默认」');
    return;
  }
  await workStore.saveMonthlyTaskTemplates(next);
  window.$message?.success(`已移除「${tpl.title}」`);
}

async function handleReset() {
  await workStore.resetMonthlyTaskTemplates();
  window.$message?.success('已恢复系统默认月度必办清单');
}
</script>

<template>
  <NModal v-model:show="visible" preset="card" title="管理「本月必办」排期模板" class="max-w-94vw w-620px">
    <div v-if="!editorOpen" class="flex flex-col gap-10px">
      <div class="flex items-center justify-between gap-8px">
        <span class="text-12px text-[var(--sct-muted)]">
          启用的事项会显示在台历右侧栏，支持直接拖入日历格子快速排期。
        </span>
        <NButton size="small" type="primary" @click="openCreate">
          <template #icon><SvgIcon icon="lucide:plus" /></template>
          新增必办项
        </NButton>
      </div>

      <div class="max-h-360px flex flex-col gap-6px overflow-y-auto pr-2px">
        <div
          v-for="tpl in workStore.monthlyTaskTemplates"
          :key="tpl.id"
          class="flex items-center justify-between gap-10px rounded-10px border border-[var(--sct-border)] bg-[var(--sct-soft)]/50 px-10px py-8px"
        >
          <div class="min-w-0 flex flex-1 items-center gap-8px">
            <span
              class="h-26px w-3.5px flex-shrink-0 rounded-full"
              :style="{ background: EVENT_CATEGORY_COLORS[tpl.category]?.color ?? '#A81C24' }"
            />
            <div class="min-w-0 flex-1">
              <div class="flex flex-wrap items-center gap-6px">
                <span class="truncate text-13px font-bold text-[var(--sct-ink)]">{{ tpl.title }}</span>
                <NTag size="tiny" :bordered="false">
                  {{ CADENCE_LABELS[tpl.cadence].shortZh }} ×{{ tpl.targetCount }}
                </NTag>
                <NTag size="tiny" :bordered="false" type="info">{{ tpl.kind }}</NTag>
              </div>
              <div class="mt-2px flex items-center gap-10px text-11px text-[var(--sct-muted)]">
                <span class="font-mono">{{ tpl.defaultStart }}–{{ tpl.defaultEnd }}</span>
                <span v-if="tpl.defaultLocation" class="truncate">{{ tpl.defaultLocation }}</span>
              </div>
            </div>
          </div>

          <div class="flex flex-shrink-0 items-center gap-6px">
            <NSwitch :value="tpl.enabled !== false" size="small" @update:value="v => handleToggle(tpl, v)" />
            <NButton size="tiny" quaternary @click="openEdit(tpl)">
              <template #icon><SvgIcon icon="lucide:pencil" /></template>
            </NButton>
            <NPopconfirm @positive-click="handleDelete(tpl)">
              <template #trigger>
                <NButton size="tiny" quaternary type="error">
                  <template #icon><SvgIcon icon="lucide:trash-2" /></template>
                </NButton>
              </template>
              确定移除模板「{{ tpl.title }}」吗？
            </NPopconfirm>
          </div>
        </div>
      </div>
    </div>

    <!-- 新建 / 编辑子表单 -->
    <div v-else class="flex flex-col gap-10px">
      <NForm label-placement="left" label-width="92" size="small">
        <NFormItem label="事项名称" required>
          <NInput v-model:value="form.title" placeholder="如：支部委员会 / 主题党日活动" />
        </NFormItem>
        <div class="grid grid-cols-2 gap-10px">
          <NFormItem label="日程类型">
            <NSelect v-model:value="form.category" :options="EVENT_CATEGORY_OPTIONS" />
          </NFormItem>
          <NFormItem label="细分类型">
            <NSelect v-model:value="form.kind" :options="KIND_OPTIONS" filterable tag />
          </NFormItem>
        </div>
        <div class="grid grid-cols-2 gap-10px">
          <NFormItem label="排期周期">
            <NSelect v-model:value="form.cadence" :options="CADENCE_OPTIONS" />
          </NFormItem>
          <NFormItem label="目标次数">
            <NInputNumber v-model:value="form.targetCount" :min="1" :max="12" class="w-full" />
          </NFormItem>
        </div>
        <NFormItem label="默认时段">
          <div class="w-full flex items-center gap-8px">
            <NTimePicker
              v-model:formatted-value="form.defaultStart"
              value-format="HH:mm"
              format="HH:mm"
              placeholder="14:00"
              class="flex-1"
            />
            <span class="text-12px text-[var(--sct-muted)]">至</span>
            <NTimePicker
              v-model:formatted-value="form.defaultEnd"
              value-format="HH:mm"
              format="HH:mm"
              placeholder="16:00"
              class="flex-1"
            />
          </div>
        </NFormItem>
        <NFormItem label="默认地点">
          <NInput v-model:value="form.defaultLocation" placeholder="可选，如：教六1115" />
        </NFormItem>
        <NFormItem label="默认议程">
          <NDynamicInput v-model:value="form.defaultAgenda" placeholder="拖入排期时自动预填的议程" />
        </NFormItem>
        <NFormItem label="备注说明">
          <NInput v-model:value="form.note" type="textarea" :rows="2" placeholder="可选备注" />
        </NFormItem>
      </NForm>
    </div>

    <template #footer>
      <div class="flex items-center justify-between gap-8px">
        <NPopconfirm v-if="!editorOpen" @positive-click="handleReset">
          <template #trigger>
            <NButton size="small" quaternary>恢复系统默认</NButton>
          </template>
          确定恢复为系统预设的 7 项党务常规必办模板吗？
        </NPopconfirm>
        <NButton v-else size="small" @click="editorOpen = false">返回列表</NButton>

        <div class="flex items-center gap-8px">
          <NButton v-if="!editorOpen" size="small" type="primary" @click="visible = false">完成</NButton>
          <NButton v-else size="small" type="primary" @click="handleSaveForm">保存模板</NButton>
        </div>
      </div>
    </template>
  </NModal>
</template>

<style scoped></style>
