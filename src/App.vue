<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, watch } from 'vue';
import { NConfigProvider, darkTheme } from 'naive-ui';
import type { WatermarkProps } from 'naive-ui';
import { schedulePushToBridge, useDesktopBridge } from './utils/desktop-bridge';
import { naiveDateLocales, naiveLocales } from './locales/naive';
import { useAppStore } from './store/modules/app';
import { useMcpStore } from './store/modules/mcp';
import { useThemeStore } from './store/modules/theme';
import { useUpdaterStore } from './store/modules/updater';
import { useWorkDataStore } from './store/modules/work-data';
import UpdateNotifier from './components/common/update-notifier.vue';
import AppLockOverlay from './components/custom/app-lock-overlay.vue';
import ArchiveSaveModal from './components/custom/archive-save-modal.vue';
import CloseConfirmModal from './components/custom/close-confirm-modal.vue';
import McpAuditDrawer from './components/custom/mcp-audit-drawer.vue';
import OnboardingGuideModal from './components/custom/onboarding-guide-modal.vue';

defineOptions({
  name: 'App'
});

const appStore = useAppStore();
const mcpStore = useMcpStore();
const themeStore = useThemeStore();
const workStore = useWorkDataStore();
const updaterStore = useUpdaterStore();
const desktopBridge = useDesktopBridge();

function handleGlobalContextMenu(e: MouseEvent) {
  // 已被页面自定义右键菜单处理（如档案柜、标签页等）时直接放行
  if (e.defaultPrevented) return;
  const rawTarget = e.target;
  const el = rawTarget instanceof Element ? rawTarget : rawTarget instanceof Node ? rawTarget.parentElement : null;
  if (!el) {
    e.preventDefault();
    return;
  }
  // 输入框 / 文本域 / 富文本可编辑区放行原生右键，方便复制粘贴
  if (
    el.tagName === 'INPUT' ||
    el.tagName === 'TEXTAREA' ||
    (el instanceof HTMLElement && el.isContentEditable) ||
    Boolean(
      el.closest(
        'input, textarea, [contenteditable=""], [contenteditable="true"], [contenteditable="plaintext-only"], [data-allow-contextmenu]'
      )
    )
  ) {
    return;
  }
  // 仅当右键落在已划选文字区域内时，放行原生复制右键菜单
  const sel = window.getSelection();
  if (sel && !sel.isCollapsed && sel.toString().trim().length > 0 && sel.containsNode(el, true)) {
    return;
  }
  e.preventDefault();
}

onMounted(() => {
  updaterStore.scheduleAutoCheck();
  void mcpStore.init();
  window.addEventListener('contextmenu', handleGlobalContextMenu);
});

onBeforeUnmount(() => {
  window.removeEventListener('contextmenu', handleGlobalContextMenu);
});

// 当桌面端本机桥接启用时，业务数据发生变更后防抖推送至本机磁盘同步文件
watch(
  () => [
    workStore.branchName,
    workStore.members,
    workStore.seatMaps,
    workStore.calEvents,
    workStore.devStages,
    workStore.feeRecords,
    workStore.talks,
    workStore.docTemplates,
    workStore.docsList,
    workStore.attendance,
    workStore.pointRecords,
    workStore.pointVetoes,
    workStore.pointRules,
    workStore.transferRecords,
    workStore.volunteerActivities,
    workStore.workspaceConfig,
    workStore.partyGroupNames,
    workStore.committeeSlots,
    workStore.monthlyTaskTemplates,
    workStore.archiveTemplateConfig,
    workStore.archiveLinks
  ],
  () => {
    schedulePushToBridge();
  }
);

const naiveDarkTheme = computed(() => (themeStore.darkMode ? darkTheme : undefined));

const naiveLocale = computed(() => {
  return naiveLocales[appStore.locale];
});

const naiveDateLocale = computed(() => {
  return naiveDateLocales[appStore.locale];
});

const watermarkProps = computed<WatermarkProps>(() => {
  return {
    content: themeStore.watermarkContent,
    cross: true,
    fullscreen: true,
    fontSize: 16,
    lineHeight: 16,
    width: 384,
    height: 384,
    xOffset: 12,
    yOffset: 60,
    rotate: -15,
    zIndex: 9999
  };
});
</script>

<template>
  <NConfigProvider
    :theme="naiveDarkTheme"
    :theme-overrides="themeStore.naiveTheme"
    :locale="naiveLocale"
    :date-locale="naiveDateLocale"
    class="h-full"
  >
    <AppProvider>
      <div
        v-if="desktopBridge.diskNewerSchemaWarning.value"
        class="fixed left-1/2 top-12px z-9600 max-w-620px -translate-x-1/2 rounded-10px border border-[#fca5a5] bg-[#fef2f2] px-14px py-10px text-12px font-medium text-[#991b1b] shadow-lg"
      >
        {{ desktopBridge.diskNewerSchemaWarning.value }}
      </div>
      <RouterView class="bg-layout" />
      <NWatermark v-if="themeStore.watermark.visible" v-bind="watermarkProps" />
      <!-- 三尺台：应用锁锁屏（设置中启用后生效） -->
      <AppLockOverlay />
      <!-- 三尺台：桌面端首次关闭窗口行为确认弹窗 -->
      <CloseConfirmModal />
      <!-- 三尺台：全局统一「存入档案柜」归档确认弹窗 -->
      <ArchiveSaveModal />
      <!-- 三尺台：MCP 外部 AI 控制审计日志与一键急停/回滚抽屉 -->
      <McpAuditDrawer />
      <!-- 三尺台：GitHub Release 右上角更新提示弹窗 -->
      <UpdateNotifier />
      <!-- 三尺台：首次两段式全屏画册引导 & 10 项核心秘籍 -->
      <OnboardingGuideModal />
    </AppProvider>
  </NConfigProvider>
</template>

<style scoped></style>
