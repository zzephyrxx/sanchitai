<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue';
import dayjs from 'dayjs';
import { getArchiveTree, isArchiveBackendAvailable, writeArchiveBlob } from '@/utils/archive-bridge';
import type { ArchiveTreeNode } from '@/utils/archive-bridge';
import { registerArchiveSaveModal } from '@/utils/archive-bus';
import type { ArchiveSaveRequest, ArchiveSaveResult } from '@/utils/archive-bus';
import {
  ARCHIVE_SOURCE_MODULE_META,
  joinRelPath,
  resolveMonthFolderName,
  resolvePeriodFolderName,
  sanitizeArchiveSegment
} from '@/utils/archive-templates';
import { saveFileWithPicker } from '@/utils/save-file';
import { useWorkDataStore } from '@/store/modules/work-data';

defineOptions({ name: 'ArchiveSaveModal' });

const workStore = useWorkDataStore();

const visible = ref(false);
const saving = ref(false);
const loadingTree = ref(false);
const backendAvailable = ref(true);
const folderOptions = ref<Array<{ label: string; value: string }>>([]);

let activeRequest: ArchiveSaveRequest | null = null;
let pendingResolve: ((res: ArchiveSaveResult) => void) | null = null;

const form = reactive({
  fileName: '',
  pathMode: 'template' as 'template' | 'existing',
  periodDir: '',
  monthDir: '',
  useTaskFolder: false,
  taskFolder: '',
  existingDir: '',
  conflictMode: 'rename' as 'rename' | 'overwrite',
  tags: [] as string[],
  note: '',
  date: ''
});

const sourceMeta = computed(() => {
  const key = activeRequest?.sourceModule ?? 'manual';
  return ARCHIVE_SOURCE_MODULE_META[key] ?? ARCHIVE_SOURCE_MODULE_META.manual;
});

const presetSubfolders = computed(() => workStore.archiveTemplateConfig.presetSubfolders);

const targetDirPath = computed(() => {
  if (form.pathMode === 'existing') {
    return joinRelPath(form.existingDir);
  }
  const period = sanitizeArchiveSegment(form.periodDir);
  const month = sanitizeArchiveSegment(form.monthDir);
  const sub = form.useTaskFolder ? sanitizeArchiveSegment(form.taskFolder) : '';
  return joinRelPath(period, month, sub);
});

const finalRelPath = computed(() => {
  const safeName = sanitizeArchiveSegment(form.fileName) || '未命名文件';
  return joinRelPath(targetDirPath.value, safeName);
});

function flattenTree(nodes: ArchiveTreeNode[], depth = 0): Array<{ label: string; value: string }> {
  const out: Array<{ label: string; value: string }> = [];
  for (const node of nodes) {
    const prefix = depth > 0 ? `${'　'.repeat(depth)}└ ` : '';
    out.push({ label: `${prefix}${node.name}`, value: node.relPath });
    if (node.children?.length) {
      out.push(...flattenTree(node.children, depth + 1));
    }
  }
  return out;
}

async function loadExistingFolders() {
  if (!backendAvailable.value) {
    folderOptions.value = [{ label: '档案柜根目录', value: '' }];
    return;
  }
  loadingTree.value = true;
  try {
    const tree = await getArchiveTree('', 4);
    folderOptions.value = [{ label: '档案柜根目录', value: '' }, ...flattenTree(tree)];
  } catch {
    folderOptions.value = [{ label: '档案柜根目录', value: '' }];
  } finally {
    loadingTree.value = false;
  }
}

function settle(res: ArchiveSaveResult) {
  visible.value = false;
  const resolve = pendingResolve;
  pendingResolve = null;
  activeRequest = null;
  resolve?.(res);
}

async function openModal(req: ArchiveSaveRequest): Promise<ArchiveSaveResult> {
  if (pendingResolve) {
    settle({ status: 'cancelled' });
  }
  activeRequest = req;
  backendAvailable.value = isArchiveBackendAvailable();

  const cfg = workStore.archiveTemplateConfig;
  const dateStr = req.date || dayjs().format('YYYY-MM-DD');

  form.fileName = sanitizeArchiveSegment(req.suggestedName) || '工作档案';
  form.date = dateStr;
  form.pathMode = 'template';
  form.periodDir = resolvePeriodFolderName(dateStr, cfg);
  form.monthDir = resolveMonthFolderName(dateStr, cfg);
  form.taskFolder = req.suggestedTaskFolder ? sanitizeArchiveSegment(req.suggestedTaskFolder) : '';
  form.useTaskFolder = Boolean(req.defaultUseTaskFolder && form.taskFolder);
  form.existingDir = joinRelPath(form.periodDir, form.monthDir);
  form.conflictMode = 'rename';
  form.tags = req.defaultTags ? [...req.defaultTags] : [];
  form.note = req.defaultNote ?? '';

  visible.value = true;
  void loadExistingFolders();

  return new Promise<ArchiveSaveResult>(resolve => {
    pendingResolve = resolve;
  });
}

function applyPresetSubfolder(name: string) {
  form.useTaskFolder = true;
  form.taskFolder = name;
}

function handleCancel() {
  if (saving.value) return;
  settle({ status: 'cancelled' });
}

async function handleExportExternal() {
  if (!activeRequest || saving.value) return;
  saving.value = true;
  try {
    const res = await saveFileWithPicker(activeRequest.blobOrFactory, {
      suggestedName: form.fileName.trim() || activeRequest.suggestedName,
      types: activeRequest.types
    });
    if (res.status === 'saved') {
      window.$message?.success(`已导出：${res.fileName || form.fileName.trim() || activeRequest.suggestedName}`);
      settle({ status: 'exported', fileName: res.fileName });
    }
  } catch (err) {
    window.$message?.error(`导出失败：${(err as Error).message}`);
  } finally {
    saving.value = false;
  }
}

async function handleConfirmArchive() {
  if (!activeRequest || saving.value) return;
  const safeName = sanitizeArchiveSegment(form.fileName);
  if (!safeName) {
    window.$message?.warning('请输入有效的文件名');
    return;
  }
  if (!backendAvailable.value) {
    window.$message?.warning('纯网页模式无法直接写入本地档案柜，请点击左下角「导出到外部」或使用桌面版');
    return;
  }

  saving.value = true;
  try {
    const blob =
      typeof activeRequest.blobOrFactory === 'function'
        ? await activeRequest.blobOrFactory()
        : activeRequest.blobOrFactory;
    const targetPath = joinRelPath(targetDirPath.value, safeName);
    const savedEntry = await writeArchiveBlob(targetPath, blob, form.conflictMode);

    await workStore.upsertArchiveLink({
      relPath: savedEntry.relPath,
      sourceModule: activeRequest.sourceModule,
      sourceId: activeRequest.sourceId,
      sourceLabel: activeRequest.sourceLabel,
      eventDate: form.date,
      tags: form.tags,
      note: form.note
    });

    window.$message?.success(`已存入档案柜：${savedEntry.relPath}`);
    settle({ status: 'archived', relPath: savedEntry.relPath, fileName: savedEntry.name });
  } catch (err) {
    window.$message?.error(`存入档案柜失败：${(err as Error).message}`);
  } finally {
    saving.value = false;
  }
}

let unregister: (() => void) | null = null;
onMounted(() => {
  unregister = registerArchiveSaveModal(openModal);
});
onBeforeUnmount(() => {
  unregister?.();
  if (pendingResolve) {
    settle({ status: 'cancelled' });
  }
});
</script>

<template>
  <NModal
    :show="visible"
    preset="card"
    title="存入档案柜"
    class="max-w-94vw w-580px"
    :mask-closable="false"
    @update:show="val => !val && handleCancel()"
  >
    <div class="flex flex-col gap-12px">
      <NAlert v-if="!backendAvailable" type="warning" :show-icon="true">
        当前为纯网页预览模式，无法直接读写本机档案目录；可使用三尺台桌面版，或点击下方「改为导出到外部」。
      </NAlert>

      <!-- 来源与最终路径预览条 -->
      <div class="rounded-10px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-9px">
        <div class="flex flex-wrap items-center justify-between gap-6px">
          <span
            class="inline-flex items-center gap-5px rounded-full px-8px py-2px text-11px font-semibold"
            :style="{ background: sourceMeta.soft, color: sourceMeta.color }"
          >
            <SvgIcon :icon="sourceMeta.icon" class="text-12px" />
            <span>来源：{{ sourceMeta.labelZh }}</span>
          </span>
          <span class="font-mono text-11px text-[var(--sct-muted)]">{{ form.date }}</span>
        </div>
        <div class="mt-6px flex items-center gap-5px break-all font-mono text-12px text-[var(--sct-ink)]">
          <SvgIcon icon="lucide:folder-tree" class="flex-shrink-0 text-13px text-[#0f766e]" />
          <span>档案柜 / {{ finalRelPath }}</span>
        </div>
      </div>

      <NForm label-placement="left" label-width="96" size="small">
        <NFormItem label="文件名称" required>
          <NInput v-model:value="form.fileName" placeholder="请输入保存文件名（含扩展名）" />
        </NFormItem>

        <NFormItem label="归档位置">
          <NRadioGroup v-model:value="form.pathMode" size="small">
            <NRadioButton value="template">按学期/月度模板</NRadioButton>
            <NRadioButton value="existing">选择已有目录</NRadioButton>
          </NRadioGroup>
        </NFormItem>

        <template v-if="form.pathMode === 'template'">
          <NFormItem label="周期 / 月份">
            <div class="w-full flex items-center gap-6px">
              <NInput v-model:value="form.periodDir" class="flex-1" placeholder="如：2026年秋季学期" />
              <span class="text-12px text-[var(--sct-muted)]">/</span>
              <NInput v-model:value="form.monthDir" class="flex-1" placeholder="如：2026年12月工作" />
            </div>
          </NFormItem>

          <NFormItem label="事项子文件夹">
            <div class="w-full flex flex-col gap-6px">
              <div class="flex items-center gap-8px">
                <NSwitch v-model:value="form.useTaskFolder" size="small" />
                <span class="text-12px text-[var(--sct-muted)]">
                  某项活动或任务包含多份文件时，建议归入独立子文件夹
                </span>
              </div>
              <NInput
                v-if="form.useTaskFolder"
                v-model:value="form.taskFolder"
                placeholder="如：2026-12-15_主题党日 或 发展党员"
              />
              <div v-if="presetSubfolders.length" class="flex flex-wrap items-center gap-5px">
                <span class="text-11px text-[var(--sct-muted)]">快捷分类：</span>
                <button
                  v-for="sub in presetSubfolders"
                  :key="sub"
                  type="button"
                  class="rounded-full border border-[var(--sct-border)] bg-[var(--sct-soft)] px-8px py-1px text-11px text-[var(--sct-ink)] transition hover:border-[var(--sct-accent)]"
                  @click="applyPresetSubfolder(sub)"
                >
                  {{ sub }}
                </button>
              </div>
            </div>
          </NFormItem>
        </template>

        <NFormItem v-else label="选择目录">
          <NSelect
            v-model:value="form.existingDir"
            :options="folderOptions"
            :loading="loadingTree"
            filterable
            placeholder="选择档案柜中的已有文件夹"
          />
        </NFormItem>

        <NFormItem label="同名处理">
          <NRadioGroup v-model:value="form.conflictMode" size="small">
            <NRadio value="rename">自动重命名保留两份</NRadio>
            <NRadio value="overwrite">覆盖同名文件</NRadio>
          </NRadioGroup>
        </NFormItem>

        <NFormItem label="标签 / 备注">
          <div class="w-full flex flex-col gap-6px">
            <NDynamicTags v-model:value="form.tags" size="small" :max="6" />
            <NInput v-model:value="form.note" placeholder="可选：补充材料说明或归档备注" />
          </div>
        </NFormItem>
      </NForm>
    </div>

    <template #footer>
      <div class="flex flex-wrap items-center justify-between gap-8px">
        <NButton size="small" quaternary :disabled="saving" @click="handleExportExternal">
          <template #icon><SvgIcon icon="lucide:download" /></template>
          改为导出到外部
        </NButton>
        <div class="flex items-center gap-8px">
          <NButton size="small" :disabled="saving" @click="handleCancel">取消</NButton>
          <NButton
            size="small"
            type="primary"
            :loading="saving"
            :disabled="!backendAvailable"
            @click="handleConfirmArchive"
          >
            <template #icon><SvgIcon icon="lucide:folder-check" /></template>
            确认存入档案柜
          </NButton>
        </div>
      </div>
    </template>
  </NModal>
</template>

<style scoped></style>
