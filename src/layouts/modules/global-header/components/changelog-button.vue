<script setup lang="ts">
import { ref } from 'vue';
import { APP_VERSION, hasUnreadChangelog, markChangelogSeen } from '@/constants/changelog';
import { useSctI18n } from '@/hooks/common/sct-i18n';
import ChangelogViewer from '@/components/custom/changelog-viewer.vue';

defineOptions({ name: 'ChangelogButton' });

const { bi } = useSctI18n();

const show = ref(false);
const openCount = ref(0);

function handleUpdateShow(val: boolean) {
  show.value = val;
  if (val) {
    openCount.value += 1;
    if (hasUnreadChangelog.value) {
      markChangelogSeen();
    }
  }
}
</script>

<template>
  <NPopover
    :show="show"
    trigger="click"
    placement="bottom-end"
    :width="468"
    :show-arrow="true"
    @update:show="handleUpdateShow"
  >
    <template #trigger>
      <NTooltip placement="bottom" :disabled="show">
        <template #trigger>
          <button
            type="button"
            class="changelog-trigger relative flex-center rounded-6px p-6px text-18px transition-colors hover:bg-[var(--sct-soft)]"
            :aria-label="bi('更新内容', 'What’s New')"
          >
            <SvgIcon icon="lucide:sparkles" />
            <span v-if="hasUnreadChangelog" class="changelog-dot" />
          </button>
        </template>
        {{ bi(`更新内容（${APP_VERSION}）`, `What's New (${APP_VERSION})`) }}
      </NTooltip>
    </template>

    <div class="p-4px">
      <ChangelogViewer :reset-trigger="openCount" @close="show = false" />
    </div>
  </NPopover>
</template>

<style scoped>
.changelog-trigger {
  color: inherit;
  cursor: pointer;
}
.changelog-dot {
  position: absolute;
  top: 4px;
  right: 4px;
  width: 6px;
  height: 6px;
  border-radius: 999px;
  background: #a81c24;
}
</style>
