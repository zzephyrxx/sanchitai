<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue';
import dayjs from 'dayjs';
import { createArchiveDir, openArchiveInOs, pickArchiveRoot, setArchiveRoot } from '@/utils/archive-bridge';
import type { ArchiveInfo } from '@/utils/archive-bridge';
import {
  DEFAULT_ARCHIVE_TEMPLATE_CONFIG,
  resolveCurrentPeriodMonthPaths,
  resolveMonthFolderName,
  resolvePeriodFolderName,
  resolveTaskFolderName
} from '@/utils/archive-templates';
import { useWorkDataStore } from '@/store/modules/work-data';

defineOptions({ name: 'ArchiveSettingsModal' });

interface Props {
  show: boolean;
  archiveInfo: ArchiveInfo | null;
  backendAvailable: boolean;
}

const props = defineProps<Props>();
const emit = defineEmits<{
  (e: 'update:show', val: boolean): void;
  (e: 'updated'): void;
}>();

const workStore = useWorkDataStore();

const visible = computed({
  get: () => props.show,
  set: v => emit('update:show', v)
});

const activeTab = ref<'storage' | 'template'>('template');
const busy = ref(false);
const migrateOnSwitch = ref(true);

const tplForm = reactive<Sct.ArchiveTemplateConfig>({
  scheme: 'semester',
  springStartMonth: 2,
  springEndMonth: 7,
  periodPattern: '{year}年{term}学期',
  monthPattern: '{year}年{monthPad}月工作',
  taskFolderPattern: '{date}_{title}',
  presetSubfolders: [...DEFAULT_ARCHIVE_TEMPLATE_CONFIG.presetSubfolders]
});

watch(
  () => props.show,
  open => {
    if (!open) return;
    const cfg = workStore.archiveTemplateConfig;
    Object.assign(tplForm, {
      scheme: cfg.scheme,
      springStartMonth: cfg.springStartMonth,
      springEndMonth: cfg.springEndMonth,
      periodPattern: cfg.periodPattern,
      monthPattern: cfg.monthPattern,
      taskFolderPattern: cfg.taskFolderPattern,
      presetSubfolders: [...cfg.presetSubfolders]
    });
  }
);

function handleSchemeChange(scheme: Sct.ArchivePeriodScheme) {
  tplForm.scheme = scheme;
  if (scheme === 'year' && tplForm.periodPattern.includes('{term}')) {
    tplForm.periodPattern = '{year}年度';
  } else if (scheme === 'semester' && !tplForm.periodPattern.includes('{term}')) {
    tplForm.periodPattern = '{year}年{term}学期';
  }
}

const monthOptions = Array.from({ length: 12 }, (_, idx) => ({
  label: `${idx + 1} 月`,
  value: idx + 1
}));

const samplePathPreview = computed(() => {
  const today = dayjs().format('YYYY-MM-DD');
  const p = resolvePeriodFolderName(today, tplForm);
  const m = resolveMonthFolderName(today, tplForm);
  const t = resolveTaskFolderName({ date: today, kind: '主题党日', title: '12月主题党日活动' }, tplForm);
  return `${p} / ${m} / ${t}`;
});

const currentPeriodMonthsPreview = computed(() => resolveCurrentPeriodMonthPaths(dayjs(), tplForm));

async function handlePickCustomRoot() {
  if (!props.backendAvailable || busy.value) return;
  busy.value = true;
  try {
    const picked = await pickArchiveRoot();
    if (picked.cancelled || !picked.path) return;
    if (picked.path === props.archiveInfo?.rootDir) {
      window.$message?.info('所选目录与当前档案柜根目录相同');
      return;
    }
    await setArchiveRoot('set', picked.path, migrateOnSwitch.value);
    window.$message?.success(migrateOnSwitch.value ? '已切换档案柜目录并同步复制现有档案' : '已切换档案柜存储根目录');
    emit('updated');
  } catch (err) {
    window.$message?.error(`切换档案目录失败：${(err as Error).message}`);
  } finally {
    busy.value = false;
  }
}

async function handleResetDefaultRoot() {
  if (!props.backendAvailable || busy.value) return;
  busy.value = true;
  try {
    await setArchiveRoot('reset_default', undefined, migrateOnSwitch.value);
    window.$message?.success('已恢复为默认档案目录（跟随三尺台数据目录）');
    emit('updated');
  } catch (err) {
    window.$message?.error(`恢复默认目录失败：${(err as Error).message}`);
  } finally {
    busy.value = false;
  }
}

async function handleOpenRootInOs() {
  try {
    await openArchiveInOs('', false);
  } catch (err) {
    window.$message?.error(`打开目录失败：${(err as Error).message}`);
  }
}

watch(
  () => tplForm.springStartMonth,
  start => {
    if (tplForm.springEndMonth < start) {
      tplForm.springEndMonth = Math.min(11, start);
    }
  }
);

async function handleSaveTemplate() {
  try {
    await workStore.saveArchiveTemplateConfig({
      ...tplForm,
      springEndMonth: Math.max(tplForm.springStartMonth, tplForm.springEndMonth),
      presetSubfolders: [...tplForm.presetSubfolders],
      pinnedFolders: [...(workStore.archiveTemplateConfig.pinnedFolders ?? [])]
    });
    window.$message?.success('目录结构模板已保存');
    emit('updated');
    visible.value = false;
  } catch (err) {
    window.$message?.error(`保存模板失败：${(err as Error).message}`);
  }
}

async function handleResetTemplate() {
  try {
    const prevPinned = [...(workStore.archiveTemplateConfig.pinnedFolders ?? [])];
    await workStore.saveArchiveTemplateConfig({
      ...DEFAULT_ARCHIVE_TEMPLATE_CONFIG,
      presetSubfolders: [...DEFAULT_ARCHIVE_TEMPLATE_CONFIG.presetSubfolders],
      pinnedFolders: prevPinned
    });
    Object.assign(tplForm, {
      ...DEFAULT_ARCHIVE_TEMPLATE_CONFIG,
      presetSubfolders: [...DEFAULT_ARCHIVE_TEMPLATE_CONFIG.presetSubfolders]
    });
    window.$message?.success('已恢复系统默认目录模板');
    emit('updated');
  } catch (err) {
    window.$message?.error(`恢复默认模板失败：${(err as Error).message}`);
  }
}

async function handleInitCurrentSemester() {
  if (!props.backendAvailable || busy.value) return;
  busy.value = true;
  try {
    const normalizedTpl = {
      ...tplForm,
      springEndMonth: Math.max(tplForm.springStartMonth, tplForm.springEndMonth),
      presetSubfolders: [...tplForm.presetSubfolders],
      pinnedFolders: [...(workStore.archiveTemplateConfig.pinnedFolders ?? [])]
    };
    await workStore.saveArchiveTemplateConfig(normalizedTpl);
    const { periodDir, monthDirs } = resolveCurrentPeriodMonthPaths(dayjs(), workStore.archiveTemplateConfig);
    for (const dir of monthDirs) {
      await createArchiveDir(dir);
    }
    window.$message?.success(`已初始化「${periodDir}」下 ${monthDirs.length} 个月度工作目录`);
    emit('updated');
  } catch (err) {
    window.$message?.error(`初始化目录失败：${(err as Error).message}`);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <NModal v-model:show="visible" preset="card" title="档案柜设置与目录模板" class="max-w-94vw w-620px">
    <NTabs v-model:value="activeTab" type="segment" size="small" animated>
      <!-- Tab 1: 目录结构模板 -->
      <NTabPane name="template" tab="目录结构模板">
        <div class="mt-10px flex flex-col gap-12px">
          <div class="rounded-10px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-9px text-12px">
            <div class="text-11px font-semibold text-[var(--sct-muted)]">实时路径预览（以今日事项为例）</div>
            <div class="mt-4px flex items-center gap-6px font-mono text-12px font-semibold text-[var(--sct-ink)]">
              <SvgIcon icon="lucide:folder-tree" class="text-14px text-[var(--sct-accent)]" />
              <span>档案柜 / {{ samplePathPreview }}</span>
            </div>
          </div>

          <NForm label-placement="left" label-width="110" size="small">
            <NFormItem label="一级周期划分">
              <NRadioGroup :value="tplForm.scheme" size="small" @update:value="handleSchemeChange">
                <NRadioButton value="semester">高校学期制（春/秋）</NRadioButton>
                <NRadioButton value="year">自然年度制</NRadioButton>
                <NRadioButton value="custom">自定义模板</NRadioButton>
              </NRadioGroup>
            </NFormItem>

            <NFormItem v-if="tplForm.scheme !== 'year'" label="春季学期月份">
              <div class="w-full flex items-center gap-8px">
                <NSelect v-model:value="tplForm.springStartMonth" :options="monthOptions.slice(0, 6)" class="w-110px" />
                <span class="text-12px text-[var(--sct-muted)]">至</span>
                <NSelect
                  v-model:value="tplForm.springEndMonth"
                  :options="monthOptions.filter(m => m.value >= tplForm.springStartMonth && m.value <= 11)"
                  class="w-110px"
                />
                <span class="text-11px text-[var(--sct-muted)]">其余月份自动归入秋季学期</span>
              </div>
            </NFormItem>

            <NFormItem label="一级目录命名">
              <div class="w-full flex flex-col gap-3px">
                <NInput v-model:value="tplForm.periodPattern" placeholder="{year}年{term}学期" />
                <span class="text-11px text-[var(--sct-muted)]">
                  可用变量：
                  <code>{year}</code>
                  年份、
                  <code>{nextYear}</code>
                  次年、
                  <code>{term}</code>
                  春季/秋季
                </span>
              </div>
            </NFormItem>

            <NFormItem label="月度目录命名">
              <div class="w-full flex flex-col gap-3px">
                <NInput v-model:value="tplForm.monthPattern" placeholder="{year}年{monthPad}月工作" />
                <span class="text-11px text-[var(--sct-muted)]">
                  可用变量：
                  <code>{year}</code>
                  年份、
                  <code>{month}</code>
                  月份、
                  <code>{monthPad}</code>
                  补零月份（如 03）
                </span>
              </div>
            </NFormItem>

            <NFormItem label="事项子目录命名">
              <div class="w-full flex flex-col gap-3px">
                <NInput v-model:value="tplForm.taskFolderPattern" placeholder="{date}_{title}" />
                <span class="text-11px text-[var(--sct-muted)]">
                  可用变量：
                  <code>{date}</code>
                  日期、
                  <code>{kind}</code>
                  类型、
                  <code>{title}</code>
                  事项名称
                </span>
              </div>
            </NFormItem>

            <NFormItem label="快捷分类目录">
              <NDynamicTags v-model:value="tplForm.presetSubfolders" size="small" :max="10" />
            </NFormItem>
          </NForm>

          <div
            class="flex flex-wrap items-center justify-between gap-8px rounded-10px border border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-12px py-9px"
          >
            <div class="text-12px">
              <div class="font-semibold text-[var(--sct-ink)]">
                一键生成「{{ currentPeriodMonthsPreview.periodDir }}」月度骨架
              </div>
              <div class="mt-2px text-11px text-[var(--sct-muted)]">
                将按当前模板补齐 {{ currentPeriodMonthsPreview.monthDirs.length }} 个月度目录（已有目录和文件不受影响）
              </div>
            </div>
            <NPopconfirm @positive-click="handleInitCurrentSemester">
              <template #trigger>
                <NButton size="small" secondary type="primary" :loading="busy" :disabled="!backendAvailable">
                  <template #icon><SvgIcon icon="lucide:folder-plus" /></template>
                  立即初始化
                </NButton>
              </template>
              确定按当前模板创建「{{ currentPeriodMonthsPreview.periodDir }}」下
              {{ currentPeriodMonthsPreview.monthDirs.length }} 个月度目录吗？已有目录和文件不受影响。
            </NPopconfirm>
          </div>
        </div>
      </NTabPane>

      <!-- Tab 2: 存储位置 -->
      <NTabPane name="storage" tab="本机存储位置">
        <div class="mt-10px flex flex-col gap-12px">
          <NAlert v-if="!backendAvailable" type="warning" :show-icon="true">
            当前为纯网页预览模式，仅三尺台桌面版及桌面版唤起的浏览器支持本机档案目录配置。
          </NAlert>

          <div class="rounded-10px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-12px">
            <div class="flex items-center justify-between gap-8px">
              <span class="text-12px font-bold text-[var(--sct-ink)]">当前档案柜根目录</span>
              <NTag size="tiny" :bordered="false" :type="archiveInfo?.isCustom ? 'success' : 'default'">
                {{ archiveInfo?.isCustom ? '自定义独立目录' : '默认（跟随数据目录）' }}
              </NTag>
            </div>
            <div
              class="mt-6px break-all rounded-6px bg-[var(--sct-container)] px-10px py-7px font-mono text-11.5px text-[var(--sct-ink)]"
            >
              {{ archiveInfo?.rootDir || '未连接桌面端档案服务' }}
            </div>
            <div
              v-if="archiveInfo"
              class="mt-8px flex flex-wrap items-center gap-12px text-11.5px text-[var(--sct-muted)]"
            >
              <span>文件夹 {{ archiveInfo.totalDirs }} 个</span>
              <span>文件 {{ archiveInfo.totalFiles }} 个</span>
              <span>回收站 {{ archiveInfo.trashCount }} 项</span>
            </div>
          </div>

          <div class="flex items-center gap-8px text-12px text-[var(--sct-ink)]">
            <NCheckbox v-model:checked="migrateOnSwitch">
              切换目录时，自动将当前档案柜里的已有文件复制到新目录（推荐）
            </NCheckbox>
          </div>

          <div class="flex flex-wrap gap-8px">
            <NButton
              size="small"
              type="primary"
              :loading="busy"
              :disabled="!backendAvailable"
              @click="handlePickCustomRoot"
            >
              <template #icon><SvgIcon icon="lucide:folder-cog" /></template>
              指定本机其他文件夹
            </NButton>
            <NPopconfirm v-if="archiveInfo?.isCustom" @positive-click="handleResetDefaultRoot">
              <template #trigger>
                <NButton size="small" secondary :loading="busy" :disabled="!backendAvailable">
                  <template #icon><SvgIcon icon="lucide:rotate-ccw" /></template>
                  恢复默认（跟随数据目录）
                </NButton>
              </template>
              确定恢复为默认档案目录（跟随三尺台数据目录）吗？
            </NPopconfirm>
            <NButton size="small" secondary :disabled="!backendAvailable" @click="handleOpenRootInOs">
              <template #icon><SvgIcon icon="lucide:external-link" /></template>
              在系统文件管理器中打开
            </NButton>
          </div>

          <div class="text-11.5px leading-relaxed text-[var(--sct-muted)]">
            提示：你可以将档案根目录指向本机的
            iCloud、OneDrive、坚果云或常用文档文件夹，实现跨设备网盘同步；所有文件均为真实磁盘文件，可随时用 Word /
            Excel / 访达 / 资源管理器直接访问。
          </div>
        </div>
      </NTabPane>
    </NTabs>

    <template #footer>
      <div class="flex items-center justify-between gap-8px">
        <NPopconfirm v-if="activeTab === 'template'" @positive-click="handleResetTemplate">
          <template #trigger>
            <NButton size="small" quaternary>恢复默认模板</NButton>
          </template>
          确定恢复为系统默认目录结构模板？（自定义命名规则与预设子目录将被覆盖，已置顶文件夹不受影响）
        </NPopconfirm>
        <span v-else />
        <div class="flex items-center gap-8px">
          <NButton size="small" @click="visible = false">关闭</NButton>
          <NButton v-if="activeTab === 'template'" size="small" type="primary" @click="handleSaveTemplate">
            保存模板设置
          </NButton>
        </div>
      </div>
    </template>
  </NModal>
</template>

<style scoped></style>
