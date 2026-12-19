<script setup lang="ts">
import { useFullscreen } from '@vueuse/core';
import { GLOBAL_HEADER_MENU_ID } from '@/constants/app';
import { useAppStore } from '@/store/modules/app';
import { useThemeStore } from '@/store/modules/theme';
import GlobalBreadcrumb from '../global-breadcrumb/index.vue';
import GlobalLogo from '../global-logo/index.vue';
import GlobalSearch from '../global-search/index.vue';
import BranchBadge from './components/branch-badge.vue';
import ChangelogButton from './components/changelog-button.vue';
import IdentityBadge from './components/identity-badge.vue';
import LockButton from './components/lock-button.vue';
import McpStatusPill from './components/mcp-status-pill.vue';
import OpenModeButton from './components/open-mode-button.vue';
import ThemeButton from './components/theme-button.vue';

defineOptions({
  name: 'GlobalHeader'
});

interface Props {
  /** Whether to show the logo */
  showLogo?: App.Global.HeaderProps['showLogo'];
  /** Whether to show the menu toggler */
  showMenuToggler?: App.Global.HeaderProps['showMenuToggler'];
  /** Whether to show the menu */
  showMenu?: App.Global.HeaderProps['showMenu'];
}

defineProps<Props>();

const appStore = useAppStore();
const themeStore = useThemeStore();
const { isFullscreen, toggle } = useFullscreen();
</script>

<template>
  <DarkModeContainer class="h-full flex-y-center overflow-hidden px-12px shadow-header">
    <GlobalLogo v-if="showLogo" class="h-full shrink-0" :style="{ width: themeStore.sider.width + 'px' }" />
    <MenuToggler v-if="showMenuToggler" :collapsed="appStore.siderCollapse" @click="appStore.toggleSiderCollapse" />
    <div v-if="showMenu" :id="GLOBAL_HEADER_MENU_ID" class="h-full flex-y-center flex-1-hidden"></div>
    <div v-else class="mr-8px h-full min-w-0 flex-y-center flex-1-hidden">
      <GlobalBreadcrumb v-if="!appStore.isMobile" class="ml-10px hidden md:flex" />
    </div>
    <div data-tour="header-tools" class="h-full min-w-0 flex-y-center flex-shrink-0 justify-end gap-4px">
      <div v-if="themeStore.header.tools.mcpStatus" class="inline-flex items-center">
        <McpStatusPill />
      </div>
      <div v-if="!appStore.isMobile && themeStore.header.tools.openMode" class="inline-flex items-center">
        <OpenModeButton />
      </div>
      <div v-if="themeStore.header.tools.branchBadge" class="hidden items-center sm:inline-flex">
        <BranchBadge />
      </div>
      <div v-if="themeStore.header.tools.identityBadge" class="hidden items-center md:inline-flex">
        <IdentityBadge />
      </div>
      <GlobalSearch v-if="themeStore.header.globalSearch.visible" />
      <div v-if="!appStore.isMobile && themeStore.header.tools.fullscreen" class="inline-flex items-center">
        <FullScreen :full="isFullscreen" @click="toggle" />
      </div>
      <div v-if="themeStore.header.multilingual.visible" class="inline-flex items-center">
        <LangSwitch
          :lang="appStore.locale"
          :lang-options="appStore.localeOptions"
          @change-lang="appStore.changeLocale"
        />
      </div>
      <ThemeSchemaSwitch
        v-if="themeStore.header.tools.themeSchema"
        :theme-schema="themeStore.themeScheme"
        :is-dark="themeStore.darkMode"
        @switch="(e: MouseEvent) => themeStore.toggleThemeSchemeWithTransition(e)"
      />
      <ThemeButton v-if="themeStore.header.tools.themeConfig" />
      <div v-if="themeStore.header.tools.changelog" class="inline-flex items-center">
        <ChangelogButton />
      </div>
      <LockButton v-if="themeStore.header.tools.appLock" />
    </div>
  </DarkModeContainer>
</template>

<style scoped></style>
