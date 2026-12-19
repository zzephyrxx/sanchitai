<script setup lang="ts">
import { ref } from 'vue';
import { $t } from '@/locales';
import { useThemeStore } from '@/store/modules/theme';
import { useSctI18n } from '@/hooks/common/sct-i18n';
import AppearanceSettings from '@/layouts/modules/theme-drawer/modules/appearance/index.vue';
import ConfigOperation from '@/layouts/modules/theme-drawer/modules/config-operation.vue';
import GeneralSettings from '@/layouts/modules/theme-drawer/modules/general/index.vue';
import LayoutSettings from '@/layouts/modules/theme-drawer/modules/layout/index.vue';
import PresetSettings from '@/layouts/modules/theme-drawer/modules/preset/index.vue';

defineOptions({ name: 'AppearanceSettingsPanel' });

interface Props {
  showDetails?: boolean;
}

const props = withDefaults(defineProps<Props>(), {
  showDetails: false
});

const themeStore = useThemeStore();
const { bi } = useSctI18n();
const activeSubTab = ref<'appearance' | 'layout' | 'general' | 'preset'>('appearance');
</script>

<template>
  <div class="flex flex-col gap-14px">
    <NCard :bordered="false" class="settings-card">
      <NTabs v-model:value="activeSubTab" type="segment" size="small" class="mb-14px">
        <NTab name="appearance" :tab="$t('theme.tabs.appearance')" />
        <NTab name="layout" :tab="$t('theme.tabs.layout')" />
        <NTab name="general" :tab="$t('theme.tabs.general')" />
        <NTab name="preset" :tab="$t('theme.tabs.preset')" />
      </NTabs>

      <div v-if="props.showDetails" class="mb-10px text-11.5px text-[var(--sct-muted)]">
        <template v-if="activeSubTab === 'appearance'">
          {{ bi('深浅主题、皮肤、主色与字号密度', 'Theme scheme, skin, accent color & typography') }}
        </template>
        <template v-else-if="activeSubTab === 'layout'">
          {{ bi('菜单布局、标签栏、顶栏与底部栏显示', 'Menu layout, tabs, header & footer') }}
        </template>
        <template v-else-if="activeSubTab === 'general'">
          {{ bi('水印开关、文字与时间显示配置', 'Watermark visibility, text & timestamp options') }}
        </template>
        <template v-else>
          {{ bi('一键套用预设方案，保留顶栏与底部习惯', 'Apply presets while keeping toolbar & footer prefs') }}
        </template>
      </div>

      <div class="appearance-panel-body">
        <KeepAlive>
          <AppearanceSettings v-if="activeSubTab === 'appearance'" />
          <LayoutSettings v-else-if="activeSubTab === 'layout'" />
          <GeneralSettings v-else-if="activeSubTab === 'general'" />
          <PresetSettings v-else-if="activeSubTab === 'preset'" />
        </KeepAlive>
      </div>

      <div class="mt-20px border-t border-[var(--sct-border)] pt-14px">
        <div v-if="props.showDetails" class="mb-10px text-11.5px text-[var(--sct-muted)]">
          {{
            themeStore.header.tools.themeConfig
              ? bi('已启用右上角侧边主题抽屉', 'Topbar slide-out theme drawer enabled')
              : bi(
                  '如需右侧实时调色抽屉，可在「常规」开启顶栏「主题配置」按钮',
                  'Enable Theme Config under General to use the slide-out drawer'
                )
          }}
        </div>
        <ConfigOperation />
      </div>
    </NCard>
  </div>
</template>

<style scoped>
.appearance-panel-body :deep(.n-divider) {
  margin-top: 12px;
  margin-bottom: 12px;
  font-size: 13px;
}

.appearance-panel-body :deep(.n-divider:first-child) {
  margin-top: 2px;
}
</style>
