<script setup lang="ts">
import { computed, ref } from 'vue';
import type { ArchiveTreeNode } from '@/utils/archive-bridge';

defineOptions({ name: 'ArchiveTreeNodeItem' });

interface Props {
  node: ArchiveTreeNode;
  activePath: string;
  expandedPaths: Set<string>;
  pinnedPaths: Set<string>;
  depth?: number;
}

const props = withDefaults(defineProps<Props>(), {
  depth: 0
});

const emit = defineEmits<{
  (e: 'select', relPath: string): void;
  (e: 'toggle', relPath: string): void;
  (e: 'togglePin', relPath: string): void;
  (e: 'dropItems', srcPaths: string[], destDir: string): void;
}>();

const isDragOver = ref(false);

const isActive = computed(() => props.activePath === props.node.relPath);
const isExpanded = computed(() => props.expandedPaths.has(props.node.relPath));
const isPinned = computed(() => props.pinnedPaths.has(props.node.relPath));
const hasExpandable = computed(() => props.node.hasChildren || props.node.children.length > 0);

function handleRowClick() {
  emit('select', props.node.relPath);
}

function handleToggle(e: MouseEvent) {
  e.stopPropagation();
  emit('toggle', props.node.relPath);
}

function handleTogglePin(e: MouseEvent) {
  e.stopPropagation();
  emit('togglePin', props.node.relPath);
}

function handleDragOver(e: DragEvent) {
  if (!e.dataTransfer?.types.includes('application/x-sct-archive-paths')) return;
  e.preventDefault();
  if (e.dataTransfer) {
    e.dataTransfer.dropEffect = 'move';
  }
  isDragOver.value = true;
}

function handleDragLeave() {
  isDragOver.value = false;
}

function handleDrop(e: DragEvent) {
  isDragOver.value = false;
  const raw = e.dataTransfer?.getData('application/x-sct-archive-paths');
  if (!raw) return;
  e.preventDefault();
  e.stopPropagation();
  try {
    const paths = JSON.parse(raw) as string[];
    if (Array.isArray(paths) && paths.length > 0) {
      emit('dropItems', paths, props.node.relPath);
    }
  } catch {
    /* ignore malformed payload */
  }
}
</script>

<template>
  <div class="archive-tree-branch">
    <div
      class="archive-tree-row group flex cursor-pointer select-none items-center gap-6px rounded-6px px-8px text-13px transition"
      :class="{
        'is-active': isActive,
        'is-drag-over': isDragOver,
        'opacity-60': node.isHidden
      }"
      :style="{ paddingLeft: `${8 + depth * 16}px` }"
      @click="handleRowClick"
      @dragover="handleDragOver"
      @dragleave="handleDragLeave"
      @drop="handleDrop"
    >
      <button
        v-if="hasExpandable"
        type="button"
        class="inline-flex size-18px flex-shrink-0 items-center justify-center rounded-4px text-[var(--sct-muted)] hover:bg-black/5 hover:text-[var(--sct-ink)]"
        @click="handleToggle"
      >
        <SvgIcon :icon="isExpanded ? 'lucide:chevron-down' : 'lucide:chevron-right'" class="text-13px" />
      </button>
      <span v-else class="inline-block size-18px flex-shrink-0" />

      <SvgIcon
        :icon="isExpanded || isActive ? 'lucide:folder-open' : 'lucide:folder'"
        class="flex-shrink-0 text-15px transition-colors"
        :style="{ color: isExpanded || isActive ? 'var(--sct-accent, #bc0000)' : '#D97706' }"
      />
      <span class="min-w-0 flex-1 truncate font-medium">{{ node.name }}</span>

      <button
        type="button"
        class="inline-flex size-20px flex-shrink-0 items-center justify-center rounded-4px transition hover:bg-black/6"
        :class="
          isPinned
            ? 'text-[var(--sct-accent)] opacity-100'
            : 'text-[var(--sct-muted)] opacity-0 group-hover:opacity-100'
        "
        :title="isPinned ? '取消置顶' : '置顶文件夹'"
        @click="handleTogglePin"
      >
        <SvgIcon :icon="isPinned ? 'lucide:pin-off' : 'lucide:pin'" class="text-12px" />
      </button>
    </div>

    <div v-if="isExpanded && node.children.length" class="flex flex-col gap-1px">
      <ArchiveTreeNodeItem
        v-for="child in node.children"
        :key="child.relPath"
        :node="child"
        :active-path="activePath"
        :expanded-paths="expandedPaths"
        :pinned-paths="pinnedPaths"
        :depth="depth + 1"
        @select="p => emit('select', p)"
        @toggle="p => emit('toggle', p)"
        @toggle-pin="p => emit('togglePin', p)"
        @drop-items="(srcs, dest) => emit('dropItems', srcs, dest)"
      />
    </div>
  </div>
</template>

<style scoped>
.archive-tree-row {
  padding-top: calc(6px * var(--sct-density-scale, 1));
  padding-bottom: calc(6px * var(--sct-density-scale, 1));
  color: var(--sct-ink);
}

.archive-tree-row:hover {
  background-color: var(--sct-soft);
}

.archive-tree-row.is-active {
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 12%, transparent);
  color: var(--sct-accent, #a81c24);
  font-weight: 700;
}

.archive-tree-row.is-drag-over {
  outline: 1.5px dashed var(--sct-accent, #a81c24);
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 16%, transparent);
}
</style>
