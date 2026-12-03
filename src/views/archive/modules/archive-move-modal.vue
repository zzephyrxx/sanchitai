<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import type { ArchiveTreeNode } from '@/utils/archive-bridge';

defineOptions({ name: 'ArchiveMoveModal' });

interface Props {
  show: boolean;
  tree: ArchiveTreeNode[];
  movingPaths: string[];
}

const props = defineProps<Props>();
const emit = defineEmits<{
  (e: 'update:show', val: boolean): void;
  (e: 'confirm', destDir: string): void;
}>();

const visible = computed({
  get: () => props.show,
  set: v => emit('update:show', v)
});

const selectedDest = ref('');

watch(
  () => props.show,
  open => {
    if (open) {
      selectedDest.value = '';
    }
  }
);

function isForbiddenTarget(relPath: string): boolean {
  return props.movingPaths.some(src => relPath === src || relPath.startsWith(`${src}/`));
}

interface FlatFolderOption {
  relPath: string;
  label: string;
  depth: number;
  disabled: boolean;
}

const flatFolders = computed<FlatFolderOption[]>(() => {
  const result: FlatFolderOption[] = [{ relPath: '', label: '档案柜根目录', depth: 0, disabled: false }];
  const walk = (nodes: ArchiveTreeNode[], depth: number) => {
    for (const node of nodes) {
      result.push({
        relPath: node.relPath,
        label: node.name,
        depth,
        disabled: isForbiddenTarget(node.relPath)
      });
      if (node.children?.length) {
        walk(node.children, depth + 1);
      }
    }
  };
  walk(props.tree, 1);
  return result;
});

function handleConfirm() {
  if (isForbiddenTarget(selectedDest.value)) {
    window.$message?.warning('不能移动到自身或其子文件夹中');
    return;
  }
  emit('confirm', selectedDest.value);
  visible.value = false;
}
</script>

<template>
  <NModal v-model:show="visible" preset="card" title="移动到目标文件夹" class="max-w-92vw w-460px">
    <div class="mb-8px text-12px text-[var(--sct-muted)]">
      将已选的
      <b class="text-[var(--sct-ink)]">{{ movingPaths.length }}</b>
      项移动到：
    </div>

    <div class="max-h-320px flex flex-col gap-2px overflow-y-auto rounded-10px border border-[var(--sct-border)] p-6px">
      <button
        v-for="folder in flatFolders"
        :key="folder.relPath || '__root__'"
        type="button"
        :disabled="folder.disabled"
        class="flex items-center gap-6px rounded-6px px-8px py-6px text-left text-13px transition"
        :class="{
          'bg-[var(--sct-soft)] font-bold text-[var(--sct-accent)]': selectedDest === folder.relPath,
          'text-[var(--sct-ink)] hover:bg-[var(--sct-soft)]/70': selectedDest !== folder.relPath && !folder.disabled,
          'cursor-not-allowed opacity-40': folder.disabled
        }"
        :style="{ paddingLeft: `${10 + folder.depth * 16}px` }"
        @click="selectedDest = folder.relPath"
      >
        <SvgIcon
          :icon="
            !folder.relPath
              ? 'lucide:hard-drive'
              : selectedDest === folder.relPath
                ? 'lucide:folder-open'
                : 'lucide:folder'
          "
          class="flex-shrink-0 text-15px"
          :style="{
            color: !folder.relPath
              ? '#0f766e'
              : selectedDest === folder.relPath
                ? 'var(--sct-accent, #bc0000)'
                : '#D97706'
          }"
        />
        <span class="truncate">{{ folder.label }}</span>
      </button>
    </div>

    <template #footer>
      <div class="flex justify-end gap-8px">
        <NButton size="small" @click="visible = false">取消</NButton>
        <NButton size="small" type="primary" @click="handleConfirm">
          <template #icon><SvgIcon icon="lucide:check" /></template>
          确认移动
        </NButton>
      </div>
    </template>
  </NModal>
</template>

<style scoped></style>
