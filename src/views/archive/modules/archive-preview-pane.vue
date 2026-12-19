<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import dayjs from 'dayjs';
import { base64ToBlob, openArchiveInOs, readArchiveFile, writeArchiveBlob } from '@/utils/archive-bridge';
import type { ArchiveEntry } from '@/utils/archive-bridge';
import { ARCHIVE_SOURCE_MODULE_META, classifyArchiveEntry, formatFileSize } from '@/utils/archive-templates';
import { ELASTIC_SPRING_TRANSITION } from '@/utils/elastic-resize';
import { useWorkDataStore } from '@/store/modules/work-data';

defineOptions({ name: 'ArchivePreviewPane' });

interface Props {
  entry: ArchiveEntry | null;
  width?: number;
  isPinned?: boolean;
  isResizing?: boolean;
  isBouncing?: boolean;
}

const props = withDefaults(defineProps<Props>(), {
  width: 352,
  isPinned: false,
  isResizing: false,
  isBouncing: false
});

const emit = defineEmits<{
  (e: 'close'): void;
  (e: 'rename', entry: ArchiveEntry): void;
  (e: 'move', entry: ArchiveEntry): void;
  (e: 'trash', entry: ArchiveEntry): void;
  (e: 'enterDir', relPath: string): void;
  (e: 'togglePin', relPath: string): void;
  (e: 'fileSaved', entry: ArchiveEntry): void;
}>();

const workStore = useWorkDataStore();

const loading = ref(false);
const errorText = ref('');
const tooLarge = ref(false);
const textContent = ref<string | null>(null);
const previewBlobUrl = ref<string | null>(null);
const mdViewMode = ref<'rendered' | 'raw'>('rendered');

// 在线编辑（.md / .txt / .csv / .json 等纯文本类文件）
const editingText = ref(false);
const draftText = ref('');
const savingText = ref(false);

// 全屏弹窗大图预览
const lightboxShow = ref(false);

// 可编辑标签与备注
const editTags = ref<string[]>([]);
const editNote = ref('');
const savingMeta = ref(false);

let loadSeq = 0;
let isUnmounted = false;

function revokeObjectUrl() {
  if (previewBlobUrl.value) {
    URL.revokeObjectURL(previewBlobUrl.value);
    previewBlobUrl.value = null;
  }
}

onBeforeUnmount(() => {
  isUnmounted = true;
  loadSeq += 1;
  revokeObjectUrl();
});

const visual = computed(() => (props.entry ? classifyArchiveEntry(props.entry) : null));
const fileLink = computed(() => (props.entry ? workStore.archiveLinkByPath(props.entry.relPath) : undefined));
const sourceMeta = computed(() => {
  if (!fileLink.value) return null;
  return ARCHIVE_SOURCE_MODULE_META[fileLink.value.sourceModule] ?? ARCHIVE_SOURCE_MODULE_META.manual;
});

const isTextEditable = computed(() => {
  if (!props.entry || props.entry.isDir) return false;
  return ['md', 'markdown', 'txt', 'csv', 'json', 'log', 'yaml', 'yml'].includes(props.entry.ext.toLowerCase());
});

const canOpenLightbox = computed(() => {
  if (!props.entry || props.entry.isDir || loading.value || tooLarge.value || errorText.value) return false;
  if (visual.value?.kind === 'pdf' || visual.value?.kind === 'image') return Boolean(previewBlobUrl.value);
  return textContent.value !== null;
});

/** 侧栏内嵌 PDF 隐藏浏览器自带暗灰工具栏，呈现干净纸面；大图弹窗保留工具栏方便缩放/打印 */
const inlinePdfUrl = computed(() => {
  if (!previewBlobUrl.value) return '';
  return `${previewBlobUrl.value}#toolbar=0&navpanes=0&scrollbar=1&view=FitH`;
});

const modalPdfUrl = computed(() => {
  if (!previewBlobUrl.value) return '';
  return `${previewBlobUrl.value}#navpanes=0&view=FitH`;
});

watch(
  () => [props.entry?.relPath, props.entry?.modifiedAt] as const,
  async () => {
    loadSeq += 1;
    const seq = loadSeq;
    loading.value = false;
    revokeObjectUrl();
    errorText.value = '';
    tooLarge.value = false;
    textContent.value = null;
    editingText.value = false;
    draftText.value = '';
    lightboxShow.value = false;

    const current = props.entry;
    if (!current) {
      editTags.value = [];
      editNote.value = '';
      return;
    }

    const link = workStore.archiveLinkByPath(current.relPath);
    editTags.value = link?.tags ? [...link.tags] : [];
    editNote.value = link?.note ?? '';

    const meta = classifyArchiveEntry(current);
    if (current.isDir || !meta.previewable) {
      return;
    }

    const isBinaryMedia = meta.kind === 'image' || meta.kind === 'pdf';
    const maxBytes = isBinaryMedia ? 20 * 1024 * 1024 : 2 * 1024 * 1024;

    loading.value = true;
    try {
      const res = await readArchiveFile(current.relPath, maxBytes);
      if (isUnmounted || seq !== loadSeq) return;
      if (res.tooLarge) {
        tooLarge.value = true;
        return;
      }
      if (res.text !== null && res.text !== undefined) {
        textContent.value = res.text;
      } else if (isBinaryMedia && res.base64) {
        revokeObjectUrl();
        const blob = base64ToBlob(res.base64, res.entry.mime);
        previewBlobUrl.value = URL.createObjectURL(blob);
      } else if (!isBinaryMedia) {
        tooLarge.value = true;
      }
    } catch (err) {
      if (!isUnmounted && seq === loadSeq) {
        errorText.value = (err as Error).message || '预览读取失败';
      }
    } finally {
      if (!isUnmounted && seq === loadSeq) {
        loading.value = false;
      }
    }
  },
  { immediate: true }
);

interface PreviewBlock {
  type: 'h1' | 'h2' | 'h3' | 'ul' | 'ol' | 'quote' | 'hr' | 'p';
  text?: string;
  items?: string[];
}

function parseMarkdownBlocks(raw: string): PreviewBlock[] {
  const lines = raw.replace(/\r\n/g, '\n').split('\n');
  const blocks: PreviewBlock[] = [];
  let i = 0;
  while (i < lines.length) {
    const line = lines[i].trim();
    if (!line) {
      i += 1;
      continue;
    }
    if (/^(-{3,}|\*{3,})$/.test(line)) {
      blocks.push({ type: 'hr' });
      i += 1;
      continue;
    }
    if (line.startsWith('### ')) {
      blocks.push({ type: 'h3', text: line.slice(4).trim() });
      i += 1;
      continue;
    }
    if (line.startsWith('## ')) {
      blocks.push({ type: 'h2', text: line.slice(3).trim() });
      i += 1;
      continue;
    }
    if (line.startsWith('# ')) {
      blocks.push({ type: 'h1', text: line.slice(2).trim() });
      i += 1;
      continue;
    }
    if (line.startsWith('>')) {
      const q: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith('>')) {
        q.push(lines[i].trim().replace(/^>\s?/, ''));
        i += 1;
      }
      blocks.push({ type: 'quote', text: q.join('\n') });
      continue;
    }
    if (/^[-*•]\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^[-*•]\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^[-*•]\s+/, ''));
        i += 1;
      }
      blocks.push({ type: 'ul', items });
      continue;
    }
    if (/^\d+\.\s+/.test(line)) {
      const items: string[] = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^\d+\.\s+/, ''));
        i += 1;
      }
      blocks.push({ type: 'ol', items });
      continue;
    }
    blocks.push({ type: 'p', text: lines[i] });
    i += 1;
  }
  return blocks;
}

const mdBlocks = computed(() => {
  if (visual.value?.kind !== 'markdown' || !textContent.value) return [];
  return parseMarkdownBlocks(textContent.value);
});

function parseCsvRows(raw: string, maxRows = 40): string[][] {
  const cleaned = raw.replace(/^\uFEFF/, '').replace(/\r\n/g, '\n');
  const rows: string[][] = [];
  let curRow: string[] = [];
  let curCell = '';
  let inQuotes = false;

  for (let i = 0; i < cleaned.length; i += 1) {
    const ch = cleaned[i];
    if (inQuotes) {
      if (ch === '"' && cleaned[i + 1] === '"') {
        curCell += '"';
        i += 1;
      } else if (ch === '"') {
        inQuotes = false;
      } else {
        curCell += ch;
      }
    } else if (ch === '"') {
      inQuotes = true;
    } else if (ch === ',') {
      curRow.push(curCell);
      curCell = '';
    } else if (ch === '\n') {
      curRow.push(curCell);
      if (curRow.some(c => c.trim().length > 0)) {
        rows.push(curRow);
      }
      curRow = [];
      curCell = '';
      if (rows.length >= maxRows) break;
    } else {
      curCell += ch;
    }
  }
  if ((curCell.length > 0 || curRow.length > 0) && rows.length < maxRows) {
    curRow.push(curCell);
    rows.push(curRow);
  }
  return rows;
}

const csvRows = computed(() => {
  if (props.entry?.ext !== 'csv' || !textContent.value) return [];
  return parseCsvRows(textContent.value, 40);
});

const modalCsvRows = computed(() => {
  if (props.entry?.ext !== 'csv' || !textContent.value) return [];
  return parseCsvRows(textContent.value, 200);
});

function startEditText() {
  draftText.value = textContent.value ?? '';
  editingText.value = true;
}

function cancelEditText() {
  editingText.value = false;
  draftText.value = '';
}

async function saveEditText() {
  const target = props.entry;
  if (!target || savingText.value) return;
  const draftSnapshot = draftText.value;
  savingText.value = true;
  try {
    const isCsv = target.ext.toLowerCase() === 'csv';
    const content = isCsv && !draftSnapshot.startsWith('\uFEFF') ? `\uFEFF${draftSnapshot}` : draftSnapshot;
    const blob = new Blob([content], { type: target.mime || 'text/plain; charset=utf-8' });
    const saved = await writeArchiveBlob(target.relPath, blob, 'overwrite');
    if (!isUnmounted && props.entry?.relPath === target.relPath) {
      textContent.value = draftSnapshot;
      editingText.value = false;
    }
    window.$message?.success('文件内容已保存');
    emit('fileSaved', saved);
  } catch (err) {
    window.$message?.error(`保存失败：${(err as Error).message}`);
  } finally {
    savingText.value = false;
  }
}

async function handleOpenDefault() {
  if (!props.entry) return;
  try {
    await openArchiveInOs(props.entry.relPath, false);
  } catch (err) {
    window.$message?.error(`打开失败：${(err as Error).message}`);
  }
}

async function handleRevealInOs() {
  if (!props.entry) return;
  try {
    await openArchiveInOs(props.entry.relPath, true);
  } catch (err) {
    window.$message?.error(`定位失败：${(err as Error).message}`);
  }
}

async function saveMeta() {
  const target = props.entry;
  if (!target || savingMeta.value) return;
  savingMeta.value = true;
  try {
    await workStore.upsertArchiveLink({
      relPath: target.relPath,
      sourceModule: fileLink.value?.sourceModule ?? 'manual',
      sourceId: fileLink.value?.sourceId,
      sourceLabel: fileLink.value?.sourceLabel,
      eventDate: fileLink.value?.eventDate,
      tags: editTags.value,
      note: editNote.value
    });
    window.$message?.success('档案标签与备注已保存');
  } catch (err) {
    window.$message?.error(`保存档案标签失败：${(err as Error).message}`);
  } finally {
    savingMeta.value = false;
  }
}
</script>

<template>
  <div
    class="archive-inspector h-full flex flex-shrink-0 flex-col overflow-hidden bg-[var(--sct-container)]"
    :style="{
      width: `${width}px`,
      transition: props.isBouncing && !props.isResizing ? ELASTIC_SPRING_TRANSITION : undefined
    }"
  >
    <div class="archive-inspector-head flex items-center justify-between border-b border-[var(--sct-border)]">
      <div class="flex items-center gap-6px text-14px font-bold text-[var(--sct-ink)]">
        <SvgIcon icon="lucide:panel-right-open" class="text-15px text-[var(--sct-ink)]" />
        <span>快速预览与属性</span>
      </div>
      <NButton size="small" quaternary title="收起预览栏" @click="emit('close')">
        <template #icon><SvgIcon icon="lucide:x" class="text-15px" /></template>
      </NButton>
    </div>

    <div v-if="!entry" class="flex flex-1 flex-col items-center justify-center gap-10px p-24px text-center">
      <SvgIcon icon="lucide:eye" class="text-28px text-[var(--sct-muted)] opacity-60" />
      <div class="text-14px font-semibold text-[var(--sct-ink)]">未选中档案项</div>
      <div class="text-12px leading-relaxed text-[var(--sct-muted)]">
        单击任意文件或文件夹可在此查看预览、属性与业务留痕标签（按空格键快速开关）
      </div>
    </div>

    <div v-else class="archive-inspector-body min-h-0 flex-1 overflow-y-auto">
      <!-- 顶部文件标识（无底色，文件夹打开态用主色，文件按类型着色） -->
      <div class="flex items-start gap-10px">
        <span
          class="mt-2px flex flex-shrink-0 items-center justify-center"
          :style="{ color: entry.isDir ? 'var(--sct-accent, #bc0000)' : visual?.color }"
        >
          <SvgIcon :icon="entry.isDir ? 'lucide:folder-open' : visual?.icon || 'lucide:file'" class="text-26px" />
        </span>
        <div class="min-w-0 flex-1">
          <div class="break-all text-14px font-bold leading-snug text-[var(--sct-ink)]">{{ entry.name }}</div>
          <div class="mt-4px flex flex-wrap items-center gap-6px text-12px text-[var(--sct-muted)]">
            <span>{{ visual?.labelZh }}</span>
            <span>·</span>
            <span class="font-mono">
              {{ entry.isDir ? `${entry.childCount ?? 0} 项` : formatFileSize(entry.size) }}
            </span>
          </div>
        </div>
      </div>

      <!-- 自适应紧凑操作栏（窄宽或大字号下自动安全换行，杜绝删除图标越界裁切） -->
      <div
        class="mt-12px flex flex-wrap items-center justify-between gap-x-6px gap-y-6px border-y border-[var(--sct-border)] py-8px"
      >
        <NButton
          v-if="entry.isDir"
          size="small"
          secondary
          class="flex-shrink-0"
          @click="emit('enterDir', entry.relPath)"
        >
          <template #icon><SvgIcon icon="lucide:folder-open" /></template>
          打开
        </NButton>
        <NButton v-else size="small" secondary class="flex-shrink-0" @click="handleOpenDefault">
          <template #icon><SvgIcon icon="lucide:external-link" /></template>
          默认程序打开
        </NButton>

        <div class="flex flex-wrap items-center gap-2px">
          <NButton v-if="canOpenLightbox" size="small" quaternary title="弹窗放大预览" @click="lightboxShow = true">
            <template #icon><SvgIcon icon="lucide:maximize-2" class="text-15px" /></template>
          </NButton>
          <NButton
            v-if="entry.isDir"
            size="small"
            quaternary
            :title="isPinned ? '取消置顶' : '置顶文件夹'"
            @click="emit('togglePin', entry.relPath)"
          >
            <template #icon>
              <SvgIcon
                :icon="isPinned ? 'lucide:pin-off' : 'lucide:pin'"
                class="text-15px"
                :class="isPinned ? 'text-[var(--sct-accent)]' : ''"
              />
            </template>
          </NButton>
          <NButton size="small" quaternary title="在系统文件管理器中定位" @click="handleRevealInOs">
            <template #icon><SvgIcon icon="lucide:folder-search" class="text-15px" /></template>
          </NButton>
          <NButton size="small" quaternary title="重命名" @click="emit('rename', entry)">
            <template #icon><SvgIcon icon="lucide:pencil" class="text-15px" /></template>
          </NButton>
          <NButton size="small" quaternary title="移动到" @click="emit('move', entry)">
            <template #icon><SvgIcon icon="lucide:folder-input" class="text-15px" /></template>
          </NButton>
          <NButton size="small" quaternary type="error" title="移入回收站" @click="emit('trash', entry)">
            <template #icon><SvgIcon icon="lucide:trash-2" class="text-15px" /></template>
          </NButton>
        </div>
      </div>

      <!-- 快速预览区 -->
      <div class="mt-12px">
        <div
          v-if="loading"
          class="flex items-center justify-center rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] py-36px"
        >
          <NSpin size="small" />
        </div>

        <div
          v-else-if="errorText"
          class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-12px text-13px text-[#dc2626]"
        >
          {{ errorText }}
        </div>

        <div
          v-else-if="tooLarge"
          class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-12px text-center text-13px text-[var(--sct-muted)]"
        >
          文件体积较大，已跳过内嵌预览，请点击上方「默认程序打开」。
        </div>

        <!-- 图片预览 -->
        <div
          v-else-if="visual?.kind === 'image' && previewBlobUrl"
          class="overflow-hidden rounded-8px border border-[var(--sct-border)] bg-[var(--sct-page)]"
        >
          <div
            class="flex items-center justify-between border-b border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-10px py-6px"
          >
            <span class="text-12px font-medium text-[var(--sct-muted)]">图片预览</span>
            <NButton size="tiny" quaternary @click="lightboxShow = true">
              <template #icon><SvgIcon icon="lucide:maximize-2" class="text-13px" /></template>
              查看大图
            </NButton>
          </div>
          <div class="cursor-zoom-in p-8px text-center" @click="lightboxShow = true">
            <img :src="previewBlobUrl" :alt="entry.name" class="max-h-320px max-w-full rounded-4px object-contain" />
          </div>
        </div>

        <!-- PDF 预览（隐藏浏览器默认暗灰条，自适应加高视口 + 弹窗大图入口） -->
        <div
          v-else-if="visual?.kind === 'pdf' && previewBlobUrl"
          class="overflow-hidden rounded-8px border border-[var(--sct-border)] bg-[var(--sct-page)]"
        >
          <div
            class="flex items-center justify-between border-b border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-10px py-6px"
          >
            <span class="text-12px font-medium text-[var(--sct-muted)]">PDF 文档预览</span>
            <NButton size="tiny" quaternary @click="lightboxShow = true">
              <template #icon><SvgIcon icon="lucide:maximize-2" class="text-13px" /></template>
              放大预览
            </NButton>
          </div>
          <div class="relative bg-[var(--sct-page)]">
            <iframe
              :src="inlinePdfUrl"
              title="PDF Preview"
              class="block h-420px w-full border-0 bg-white"
              :class="{ 'pointer-events-none': isResizing }"
            />
          </div>
        </div>

        <!-- 文本 / Markdown / CSV 在线编辑模式 -->
        <div
          v-else-if="editingText && isTextEditable"
          class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-page)] p-10px"
        >
          <div class="mb-8px flex items-center justify-between">
            <span class="text-12px font-semibold text-[var(--sct-ink)]">正在编辑文件内容</span>
            <div class="flex items-center gap-6px">
              <NButton size="tiny" quaternary @click="cancelEditText">取消</NButton>
              <NButton size="tiny" type="primary" :loading="savingText" @click="saveEditText">保存</NButton>
            </div>
          </div>
          <NInput
            v-model:value="draftText"
            type="textarea"
            size="small"
            class="font-mono text-12px"
            :autosize="{ minRows: 10, maxRows: 20 }"
            placeholder="输入文件内容..."
          />
        </div>

        <!-- Markdown 预览 -->
        <div
          v-else-if="visual?.kind === 'markdown' && textContent !== null"
          class="overflow-hidden rounded-8px border border-[var(--sct-border)] bg-[var(--sct-page)]"
        >
          <div
            class="flex items-center justify-between border-b border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-10px py-6px"
          >
            <span class="text-12px font-medium text-[var(--sct-muted)]">Markdown 预览</span>
            <div class="flex items-center gap-2px">
              <NButton size="tiny" quaternary @click="mdViewMode = mdViewMode === 'rendered' ? 'raw' : 'rendered'">
                {{ mdViewMode === 'rendered' ? '源码' : '排版' }}
              </NButton>
              <NButton size="tiny" quaternary @click="startEditText">编辑</NButton>
              <NButton size="tiny" quaternary title="放大查看" @click="lightboxShow = true">
                <template #icon><SvgIcon icon="lucide:maximize-2" class="text-13px" /></template>
              </NButton>
            </div>
          </div>
          <div
            v-if="mdViewMode === 'rendered'"
            class="max-h-340px overflow-y-auto p-12px text-13px leading-relaxed text-[var(--sct-ink)]"
          >
            <div v-if="!mdBlocks.length" class="text-12px text-[var(--sct-muted)]">
              文件暂无内容，点击右上角「编辑」开始撰写。
            </div>
            <template v-for="(blk, idx) in mdBlocks" :key="idx">
              <div v-if="blk.type === 'h1'" class="mb-6px text-15px font-extrabold">{{ blk.text }}</div>
              <div v-else-if="blk.type === 'h2'" class="mb-4px mt-8px text-14px font-bold text-[var(--sct-accent)]">
                {{ blk.text }}
              </div>
              <div v-else-if="blk.type === 'h3'" class="mb-2px mt-6px text-13px font-bold">{{ blk.text }}</div>
              <div
                v-else-if="blk.type === 'quote'"
                class="my-4px border-l-3 border-[var(--sct-accent)] bg-[var(--sct-soft)] px-8px py-4px text-12px text-[var(--sct-muted)]"
              >
                {{ blk.text }}
              </div>
              <ul v-else-if="blk.type === 'ul'" class="my-4px pl-16px">
                <li v-for="(li, liIdx) in blk.items" :key="liIdx">{{ li }}</li>
              </ul>
              <ol v-else-if="blk.type === 'ol'" class="my-4px pl-16px">
                <li v-for="(li, liIdx) in blk.items" :key="liIdx">{{ li }}</li>
              </ol>
              <hr v-else-if="blk.type === 'hr'" class="my-6px border-0 border-t border-[var(--sct-border)]" />
              <p v-else class="my-3px whitespace-pre-wrap">{{ blk.text }}</p>
            </template>
          </div>
          <pre
            v-else
            class="ma-0 max-h-340px overflow-auto whitespace-pre-wrap p-12px font-mono text-12px text-[var(--sct-ink)]"
            >{{ textContent }}</pre>
        </div>

        <!-- CSV 表格预览 -->
        <div
          v-else-if="entry.ext === 'csv' && textContent !== null"
          class="overflow-hidden rounded-8px border border-[var(--sct-border)] bg-[var(--sct-page)]"
        >
          <div
            class="flex items-center justify-between border-b border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-10px py-6px"
          >
            <span class="text-12px font-medium text-[var(--sct-muted)]">CSV 表格预览</span>
            <div class="flex items-center gap-2px">
              <NButton size="tiny" quaternary @click="startEditText">编辑</NButton>
              <NButton size="tiny" quaternary title="放大查看" @click="lightboxShow = true">
                <template #icon><SvgIcon icon="lucide:maximize-2" class="text-13px" /></template>
              </NButton>
            </div>
          </div>
          <div class="max-h-300px overflow-auto">
            <table v-if="csvRows.length" class="w-full border-collapse text-12px">
              <thead>
                <tr class="bg-[var(--sct-soft)]">
                  <th
                    v-for="(hCell, hIdx) in csvRows[0]"
                    :key="hIdx"
                    class="whitespace-nowrap border-b border-r border-[var(--sct-border)] px-8px py-5px text-left font-semibold text-[var(--sct-ink)]"
                  >
                    {{ hCell }}
                  </th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="(row, rIdx) in csvRows.slice(1)" :key="rIdx">
                  <td
                    v-for="(cell, cIdx) in row"
                    :key="cIdx"
                    class="max-w-130px truncate whitespace-nowrap border-b border-r border-[var(--sct-border)] px-8px py-4px text-[var(--sct-muted)]"
                  >
                    {{ cell }}
                  </td>
                </tr>
              </tbody>
            </table>
            <div v-else class="p-12px text-12px text-[var(--sct-muted)]">空 CSV 表格，点击右上角「编辑」填写内容。</div>
          </div>
        </div>

        <!-- 纯文本 / JSON / HTML -->
        <div
          v-else-if="textContent !== null"
          class="overflow-hidden rounded-8px border border-[var(--sct-border)] bg-[var(--sct-page)]"
        >
          <div
            class="flex items-center justify-between border-b border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-10px py-6px"
          >
            <span class="text-12px font-medium text-[var(--sct-muted)]">文本预览</span>
            <div class="flex items-center gap-2px">
              <NButton v-if="isTextEditable" size="tiny" quaternary @click="startEditText">编辑</NButton>
              <NButton size="tiny" quaternary title="放大查看" @click="lightboxShow = true">
                <template #icon><SvgIcon icon="lucide:maximize-2" class="text-13px" /></template>
              </NButton>
            </div>
          </div>
          <pre
            class="ma-0 max-h-320px overflow-auto whitespace-pre-wrap p-12px font-mono text-12px leading-relaxed text-[var(--sct-ink)]"
            >{{
              textContent ? textContent.slice(0, 12000) : '（空白文档，点击右上角「编辑」可直接在右侧输入保存）'
            }}</pre>
        </div>

        <!-- 非内嵌预览格式（docx/xlsx/pptx 等） -->
        <div
          v-else-if="!entry.isDir"
          class="rounded-8px border border-dashed border-[var(--sct-border)] bg-[var(--sct-soft)]/70 p-16px text-center"
        >
          <SvgIcon :icon="visual?.icon || 'lucide:file'" class="text-28px" :style="{ color: visual?.color }" />
          <div class="mt-8px text-13px font-semibold text-[var(--sct-ink)]">{{ visual?.labelZh }}</div>
          <div class="mt-4px text-12px text-[var(--sct-muted)]">
            支持通过 Word / WPS / Excel / PowerPoint 等本机默认应用直接打开编辑
          </div>
          <NButton size="small" type="primary" class="mt-10px" @click="handleOpenDefault">用系统默认应用打开</NButton>
        </div>
      </div>

      <!-- 基础属性 -->
      <div class="mt-16px border-t border-[var(--sct-border)] pt-12px">
        <div class="mb-8px text-12px font-bold text-[var(--sct-muted)]">档案信息</div>
        <div class="flex flex-col gap-6px text-13px">
          <div class="flex items-start justify-between gap-8px">
            <span class="flex-shrink-0 text-[var(--sct-muted)]">位置</span>
            <span class="break-all text-right font-mono text-12px text-[var(--sct-ink)]">{{ entry.relPath }}</span>
          </div>
          <div class="flex items-center justify-between gap-8px">
            <span class="text-[var(--sct-muted)]">修改时间</span>
            <span class="font-mono text-12px text-[var(--sct-ink)]">
              {{ entry.modifiedAt ? dayjs(entry.modifiedAt).format('YYYY-MM-DD HH:mm') : '—' }}
            </span>
          </div>
          <div v-if="sourceMeta" class="flex items-center justify-between gap-8px">
            <span class="text-[var(--sct-muted)]">留痕来源</span>
            <span
              class="inline-flex items-center gap-4px rounded-full px-8px py-2px text-12px font-semibold"
              :style="{ background: sourceMeta.soft, color: sourceMeta.color }"
            >
              <SvgIcon :icon="sourceMeta.icon" class="text-12px" />
              {{ sourceMeta.labelZh }}
            </span>
          </div>
          <div v-if="fileLink?.sourceLabel" class="flex items-start justify-between gap-8px">
            <span class="flex-shrink-0 text-[var(--sct-muted)]">关联事项</span>
            <span class="text-right text-[var(--sct-ink)]">{{ fileLink.sourceLabel }}</span>
          </div>
        </div>
      </div>

      <!-- 标签与备注编辑 -->
      <div class="mt-14px border-t border-[var(--sct-border)] pt-12px">
        <div class="mb-8px flex items-center justify-between">
          <span class="text-12px font-bold text-[var(--sct-muted)]">标签与归档备注</span>
          <NButton size="small" type="primary" secondary :loading="savingMeta" @click="saveMeta">保存</NButton>
        </div>
        <div class="flex flex-col gap-8px">
          <NDynamicTags v-model:value="editTags" size="small" :max="6" />
          <NInput
            v-model:value="editNote"
            type="textarea"
            size="small"
            :rows="2"
            placeholder="补充该文件的归档说明、报送去向等..."
          />
        </div>
      </div>
    </div>

    <!-- 弹窗大图预览器（Lightbox） -->
    <NModal v-model:show="lightboxShow" preset="card" :title="entry?.name || '文件预览'" class="max-w-94vw w-1060px">
      <template #header-extra>
        <div class="mr-8px flex items-center gap-6px">
          <NButton size="small" secondary @click="handleOpenDefault">
            <template #icon><SvgIcon icon="lucide:external-link" /></template>
            默认程序打开
          </NButton>
          <NButton size="small" quaternary @click="handleRevealInOs">
            <template #icon><SvgIcon icon="lucide:folder-search" /></template>
            系统定位
          </NButton>
        </div>
      </template>

      <div
        v-if="visual?.kind === 'pdf' && previewBlobUrl"
        class="h-76vh overflow-hidden rounded-6px border border-[var(--sct-border)]"
      >
        <iframe :src="modalPdfUrl" title="PDF Full Preview" class="h-full w-full border-0 bg-white" />
      </div>

      <div
        v-else-if="visual?.kind === 'image' && previewBlobUrl"
        class="flex max-h-76vh items-center justify-center overflow-auto rounded-6px bg-[var(--sct-soft)] p-16px"
      >
        <img :src="previewBlobUrl" :alt="entry?.name" class="max-h-72vh max-w-full rounded-4px object-contain" />
      </div>

      <div
        v-else-if="visual?.kind === 'markdown' && textContent !== null"
        class="max-h-76vh overflow-y-auto rounded-6px border border-[var(--sct-border)] bg-[var(--sct-page)] p-20px text-14px leading-relaxed text-[var(--sct-ink)]"
      >
        <template v-for="(blk, idx) in mdBlocks" :key="idx">
          <div v-if="blk.type === 'h1'" class="mb-10px text-20px font-extrabold">{{ blk.text }}</div>
          <div v-else-if="blk.type === 'h2'" class="mb-6px mt-12px text-16px font-bold text-[var(--sct-accent)]">
            {{ blk.text }}
          </div>
          <div v-else-if="blk.type === 'h3'" class="mb-4px mt-8px text-15px font-bold">{{ blk.text }}</div>
          <div
            v-else-if="blk.type === 'quote'"
            class="my-8px border-l-3 border-[var(--sct-accent)] bg-[var(--sct-soft)] px-12px py-6px text-13px text-[var(--sct-muted)]"
          >
            {{ blk.text }}
          </div>
          <ul v-else-if="blk.type === 'ul'" class="my-6px pl-20px">
            <li v-for="(li, liIdx) in blk.items" :key="liIdx">{{ li }}</li>
          </ul>
          <ol v-else-if="blk.type === 'ol'" class="my-6px pl-20px">
            <li v-for="(li, liIdx) in blk.items" :key="liIdx">{{ li }}</li>
          </ol>
          <hr v-else-if="blk.type === 'hr'" class="my-10px border-0 border-t border-[var(--sct-border)]" />
          <p v-else class="my-4px whitespace-pre-wrap">{{ blk.text }}</p>
        </template>
      </div>

      <div
        v-else-if="entry?.ext === 'csv' && modalCsvRows.length > 0"
        class="max-h-76vh overflow-auto rounded-6px border border-[var(--sct-border)] bg-[var(--sct-page)]"
      >
        <table class="w-full border-collapse text-13px">
          <thead>
            <tr class="bg-[var(--sct-soft)]">
              <th
                v-for="(hCell, hIdx) in modalCsvRows[0]"
                :key="hIdx"
                class="whitespace-nowrap border-b border-r border-[var(--sct-border)] px-10px py-7px text-left font-semibold text-[var(--sct-ink)]"
              >
                {{ hCell }}
              </th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="(row, rIdx) in modalCsvRows.slice(1)" :key="rIdx">
              <td
                v-for="(cell, cIdx) in row"
                :key="cIdx"
                class="whitespace-nowrap border-b border-r border-[var(--sct-border)] px-10px py-6px text-[var(--sct-ink)]"
              >
                {{ cell }}
              </td>
            </tr>
          </tbody>
        </table>
      </div>

      <pre
        v-else-if="textContent !== null"
        class="ma-0 max-h-76vh overflow-auto whitespace-pre-wrap rounded-6px border border-[var(--sct-border)] bg-[var(--sct-page)] p-16px font-mono text-13px leading-relaxed text-[var(--sct-ink)]"
        >{{ textContent }}</pre>
    </NModal>
  </div>
</template>

<style scoped>
.archive-inspector-head {
  padding: calc(11px * var(--sct-density-scale, 1)) calc(14px * var(--sct-density-scale, 1));
}

.archive-inspector-body {
  padding: calc(14px * var(--sct-density-scale, 1));
}
</style>
