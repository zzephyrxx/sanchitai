<script setup lang="ts">
import { computed } from 'vue';
import { useMcpStore } from '@/store/modules/mcp';
import { useSctI18n } from '@/hooks/common/sct-i18n';

defineOptions({ name: 'McpStatusPill' });

const mcpStore = useMcpStore();
const { bi } = useSctI18n();

const visible = computed(() => mcpStore.available && mcpStore.enabled);
const isFullMode = computed(() => !mcpStore.privacyProtection);
const isReadOnly = computed(() => !mcpStore.allowWrite);
const isPausedByLock = computed(() => Boolean(mcpStore.status?.appLockedNow));

const pillLabel = computed(() => {
  if (isPausedByLock.value) return bi('MCP已暂停', 'MCP Paused');
  return bi('MCP启用中', 'MCP Active');
});

const pillButtonType = computed<'default' | 'warning' | 'success'>(() => {
  if (isPausedByLock.value) return 'default';
  return isFullMode.value ? 'warning' : 'success';
});

const statusDotClass = computed(() => {
  if (isPausedByLock.value) return 'bg-[#94a3b8]';
  if (isFullMode.value) return 'bg-[#d97706] shadow-[0_0_0_3px_rgba(217,119,6,0.22)]';
  return 'bg-[#16a34a] shadow-[0_0_0_3px_rgba(22,163,74,0.22)]';
});

const tooltipText = computed(() => {
  if (isPausedByLock.value) {
    return bi(
      '应用锁已锁定，MCP 已自动暂停，解锁后恢复。点击查看调用记录',
      'App Lock is active — MCP is paused until unlocked. Click to open activity log.'
    );
  }
  const count = mcpStore.activeToolCount;
  const privacyLabel = isFullMode.value ? bi('完整模式', 'Full mode') : bi('隐私保护', 'Privacy protected');
  const writeLabel = isReadOnly.value
    ? bi('只读', 'Read-only')
    : mcpStore.allowDelete
      ? bi('可读写/可删', 'Read/Write/Delete')
      : bi('可读写', 'Read/Write');
  return bi(
    `MCP 运行中（${privacyLabel} · ${writeLabel} · 已开放 ${count} 项能力），点击查看调用记录或暂停`,
    `MCP active (${privacyLabel} · ${writeLabel} · ${count} tools). Click to view logs or pause.`
  );
});
</script>

<template>
  <NTooltip v-if="visible" placement="bottom">
    <template #trigger>
      <NButton
        size="small"
        secondary
        :type="pillButtonType"
        class="mcp-pill-btn shrink-0"
        @click="mcpStore.openAuditDrawer()"
      >
        <span class="mr-6px inline-block h-7px w-7px rounded-full" :class="statusDotClass" />
        <span class="text-12px font-medium">{{ pillLabel }}</span>
      </NButton>
    </template>
    {{ tooltipText }}
  </NTooltip>
</template>

<style scoped>
.mcp-pill-btn {
  height: 30px;
  padding: 0 10px;
}
</style>
