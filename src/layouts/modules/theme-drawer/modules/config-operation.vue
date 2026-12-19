<script setup lang="ts">
import { $t } from '@/locales';
import { useThemeStore } from '@/store/modules/theme';
import { useSctI18n } from '@/hooks/common/sct-i18n';

defineOptions({
  name: 'ConfigOperation'
});

const themeStore = useThemeStore();
const { bi } = useSctI18n();

function getClipboardText() {
  const reg = /"\w+":/g;

  const json = themeStore.settingsJson;

  return json.replace(reg, match => match.replace(/"/g, ''));
}

async function handleCopyConfig() {
  const text = getClipboardText();
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
    } else {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      document.execCommand('copy');
      document.body.removeChild(ta);
    }
    window.$message?.success($t('theme.configOperation.copySuccessMsg'));
  } catch {
    window.$message?.error(bi('复制失败，请检查剪贴板权限', 'Failed to copy configuration'));
  }
}

function handleReset() {
  themeStore.resetStore();

  setTimeout(() => {
    window.$message?.success($t('theme.configOperation.resetSuccessMsg'));
  }, 50);
}
</script>

<template>
  <div class="w-full flex justify-between">
    <NPopconfirm
      :positive-text="bi('确认重置', 'Confirm Reset')"
      :negative-text="bi('取消', 'Cancel')"
      @positive-click="handleReset"
    >
      <template #trigger>
        <NButton type="error" ghost>{{ $t('theme.configOperation.resetConfig') }}</NButton>
      </template>
      {{
        bi(
          '确认将全部主题配置（含皮肤、深浅模式、布局与颜色）恢复为默认值吗？',
          'Reset all theme settings (skin, dark mode, layout & colors) to defaults?'
        )
      }}
    </NPopconfirm>
    <NButton type="primary" @click="handleCopyConfig">{{ $t('theme.configOperation.copyConfig') }}</NButton>
  </div>
</template>

<style scoped></style>
