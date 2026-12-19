<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import dayjs from 'dayjs';
import { APP_VERSION } from '@/constants/changelog';
import { isMacPlatform, pushToBridge, useDesktopBridge } from '@/utils/desktop-bridge';
import type { CloseBehaviorPref, OpenModePref, PickedDirInfo } from '@/utils/desktop-bridge';
import { buildHandoverHtml } from '@/utils/handover';
import { onTourCommand } from '@/utils/onboarding-bus';
import { notifyExportSaved, saveFileWithPicker } from '@/utils/save-file';
import { applySctPackImport, exportSctPackBytes, inspectImportBytes } from '@/utils/sctpack';
import type { ExportCategoryKey, SctPackPayload, SctPackSummary } from '@/utils/sctpack';
import { useAppLockStore, LOCK_QUESTIONS } from '@/store/modules/applock';
import { useMcpStore } from '@/store/modules/mcp';
import { useThemeStore } from '@/store/modules/theme';
import { useUpdaterStore } from '@/store/modules/updater';
import { useWorkDataStore } from '@/store/modules/work-data';
import { useSctI18n } from '@/hooks/common/sct-i18n';
import ChangelogViewer from '@/components/custom/changelog-viewer.vue';
import {
  BACKUP_RING_SIZE,
  clearAllData,
  db,
  deleteBackupSnapshot,
  exportBackup,
  importBackup,
  listBackupRing,
  pushBackupRing
} from '@/db/db';
import { resetToSeed } from '@/db/seed';
import { themeSettings } from '@/theme/settings';
import AppearanceSettingsPanel from './modules/appearance-settings-panel.vue';
import McpSettingsCard from './modules/mcp-settings-card.vue';

defineOptions({ name: 'SettingsPage' });

type SettingsTabKey = 'general' | 'appearance' | 'data' | 'security' | 'ai' | 'about';

const SHOW_DETAILS_KEY = 'sct:settings-show-details';

const route = useRoute();
const router = useRouter();
const appLock = useAppLockStore();
const mcpStore = useMcpStore();
const themeStore = useThemeStore();
const workStore = useWorkDataStore();
const updaterStore = useUpdaterStore();
const { bi } = useSctI18n();
const desktopBridge = useDesktopBridge();

const VALID_TABS: SettingsTabKey[] = ['general', 'appearance', 'data', 'security', 'ai', 'about'];

function normalizeTabParam(raw: unknown): SettingsTabKey | null {
  if (typeof raw !== 'string') return null;
  if (raw === 'mcp') return 'ai';
  return VALID_TABS.includes(raw as SettingsTabKey) ? (raw as SettingsTabKey) : null;
}

function parseInitialTab(): SettingsTabKey {
  return normalizeTabParam(route.query.tab) ?? 'general';
}

const activeTab = ref<SettingsTabKey>(parseInitialTab());
const showDetails = ref<boolean>(typeof localStorage !== 'undefined' && localStorage.getItem(SHOW_DETAILS_KEY) === '1');
const changelogModalShow = ref(false);
const changelogOpenSeq = ref(0);

function selectTab(key: SettingsTabKey) {
  activeTab.value = key;
  const nextTab = key === 'general' ? undefined : key;
  if (route.query.tab !== nextTab) {
    const nextQuery = { ...route.query };
    if (nextTab) {
      nextQuery.tab = nextTab;
    } else {
      delete nextQuery.tab;
    }
    void router.replace({ query: nextQuery });
  }
}

function openChangelogModal() {
  changelogOpenSeq.value += 1;
  changelogModalShow.value = true;
}

watch(showDetails, val => {
  try {
    localStorage.setItem(SHOW_DETAILS_KEY, val ? '1' : '0');
  } catch {
    /* ignore storage quota */
  }
});

watch(
  () => route.query.tab,
  tab => {
    const normalized = normalizeTabParam(tab);
    if (normalized) {
      activeTab.value = normalized;
    }
  }
);

const navItems = computed<Array<{ key: SettingsTabKey; label: string; icon: string }>>(() => [
  { key: 'general', label: bi('常规', 'General'), icon: 'lucide:sliders-horizontal' },
  { key: 'appearance', label: bi('外观与界面', 'Appearance'), icon: 'lucide:palette' },
  { key: 'data', label: bi('数据与备份', 'Data & Backup'), icon: 'lucide:database' },
  { key: 'security', label: bi('隐私与安全', 'Security'), icon: 'lucide:shield' },
  { key: 'ai', label: 'MCP', icon: 'lucide:cpu' },
  { key: 'about', label: bi('关于', 'About'), icon: 'lucide:info' }
]);

type HeaderToolToggleItem = {
  id: string;
  label: string;
  detail: string;
  get: () => boolean;
  set: (v: boolean) => void;
};

const headerToolItems = computed<HeaderToolToggleItem[]>(() => [
  {
    id: 'mcpStatus',
    label: bi('MCP 状态胶囊', 'MCP Status Pill'),
    detail: bi('开启 MCP 后显示「MCP启用中」', 'Shows MCP active pill when enabled'),
    get: () => themeStore.header.tools.mcpStatus,
    set: v => {
      themeStore.header.tools.mcpStatus = v;
    }
  },
  {
    id: 'branchBadge',
    label: bi('支部名称', 'Branch Badge'),
    detail: bi('显示当前党支部名称', 'Displays branch name badge'),
    get: () => themeStore.header.tools.branchBadge,
    set: v => {
      themeStore.header.tools.branchBadge = v;
    }
  },
  {
    id: 'identityBadge',
    label: bi('身份角色', 'Identity Role'),
    detail: bi('显示当前操作者身份标签', 'Displays operator role badge'),
    get: () => themeStore.header.tools.identityBadge,
    set: v => {
      themeStore.header.tools.identityBadge = v;
    }
  },
  {
    id: 'globalSearch',
    label: bi('全局搜索', 'Global Search'),
    detail: bi('快捷搜索页面与功能入口', 'Quick page & command search'),
    get: () => themeStore.header.globalSearch.visible,
    set: v => {
      themeStore.header.globalSearch.visible = v;
    }
  },
  {
    id: 'themeSchema',
    label: bi('浅色 / 深色切换', 'Light / Dark Toggle'),
    detail: bi('一键切换浅色、深色或跟随系统', 'Switch light, dark, or system theme'),
    get: () => themeStore.header.tools.themeSchema,
    set: v => {
      themeStore.header.tools.themeSchema = v;
    }
  },
  {
    id: 'appLock',
    label: bi('应用锁', 'App Lock Button'),
    detail: bi('一键锁屏快捷按钮', 'Quick lock screen button'),
    get: () => themeStore.header.tools.appLock,
    set: v => {
      themeStore.header.tools.appLock = v;
    }
  },
  {
    id: 'openMode',
    label: bi('浏览器打开 / 返回桌面端', 'Browser / Desktop Switch'),
    detail: bi('在桌面窗口与浏览器之间切换', 'Switch desktop & browser modes'),
    get: () => themeStore.header.tools.openMode,
    set: v => {
      themeStore.header.tools.openMode = v;
    }
  },
  {
    id: 'fullscreen',
    label: bi('全屏切换', 'Fullscreen Toggle'),
    detail: bi('切换全屏视图', 'Toggle fullscreen view'),
    get: () => themeStore.header.tools.fullscreen,
    set: v => {
      themeStore.header.tools.fullscreen = v;
    }
  },
  {
    id: 'multilingual',
    label: bi('语言切换', 'Language Switch'),
    detail: bi('切换中文 / English', 'Switch Chinese / English'),
    get: () => themeStore.header.multilingual.visible,
    set: v => {
      themeStore.header.multilingual.visible = v;
    }
  },
  {
    id: 'themeConfig',
    label: bi('主题配置（侧边抽屉）', 'Theme Config Drawer'),
    detail: bi('开启后启用右上角侧边调色抽屉', 'Enables slide-out theme drawer'),
    get: () => themeStore.header.tools.themeConfig,
    set: v => {
      themeStore.header.tools.themeConfig = v;
    }
  },
  {
    id: 'changelog',
    label: bi('更新内容', 'Release Notes'),
    detail: bi('顶栏快速查看版本日志', 'Quick release notes in topbar'),
    get: () => themeStore.header.tools.changelog,
    set: v => {
      themeStore.header.tools.changelog = v;
    }
  }
]);

function resetHeaderToolsToDefault() {
  themeStore.header.multilingual.visible = themeSettings.header.multilingual.visible;
  themeStore.header.globalSearch.visible = themeSettings.header.globalSearch.visible;
  themeStore.header.tools = { ...themeSettings.header.tools };
  window.$message?.success(bi('已恢复顶部右侧菜单默认显示项', 'Restored default topbar items'));
}

// ---------------- 自定义数据存储路径（桌面端） ----------------
const dirBusy = ref(false);
const dirConflictModalShow = ref(false);
const pendingPickedDir = ref<PickedDirInfo | null>(null);

const isDesktopManaged = computed(() => desktopBridge.runtimeMode.value !== 'web-standalone');

async function handlePickDataDir() {
  if (dirBusy.value) return;
  dirBusy.value = true;
  try {
    const res = await desktopBridge.pickDataDir();
    if (res.error) {
      window.$message?.warning(res.error);
      return;
    }
    if (res.cancelled || !res.info) return;
    if (res.info.path === desktopBridge.dataDirInfo.value?.currentDir) {
      window.$message?.info('所选目录与当前数据目录一致，无需变更');
      return;
    }
    if (res.info.hasSyncData) {
      pendingPickedDir.value = res.info;
      dirConflictModalShow.value = true;
    } else {
      await applyDataDirChange('migrate', res.info.path, true);
    }
  } catch (err) {
    window.$message?.error(`选择数据存储目录失败：${(err as Error).message}`);
  } finally {
    dirBusy.value = false;
  }
}

async function applyDataDirChange(
  mode: 'migrate' | 'load_existing' | 'reset_default',
  targetDir?: string,
  fromPicker = false
) {
  if (!fromPicker && dirBusy.value) return;
  dirBusy.value = true;
  try {
    const res = await desktopBridge.changeDataDir(mode, targetDir);
    if (!res.ok) {
      window.$message?.error(res.error || '更改数据存储路径失败');
      return;
    }
    dirConflictModalShow.value = false;
    pendingPickedDir.value = null;
    await Promise.all([listSnapshots(), mcpStore.refreshStatus(), mcpStore.refreshAudit()]);
    if (mode === 'load_existing') {
      window.$message?.success('已切换到目标数据目录并加载该目录已有数据（建议刷新页面以同步主题习惯）');
    } else if (mode === 'reset_default') {
      window.$message?.success('已迁移并恢复为默认数据存储目录');
    } else {
      window.$message?.success('数据、快照与偏好已完整迁移至新目录并生效');
    }
  } catch (err) {
    window.$message?.error(`更改数据存储路径失败：${(err as Error).message}`);
  } finally {
    dirBusy.value = false;
  }
}

async function handleOpenDataDir() {
  const ok = await desktopBridge.openDataDir();
  if (!ok) {
    window.$message?.info('纯网页模式下数据保存在浏览器 IndexedDB 中，桌面端支持直接打开本机数据目录');
  }
}

// ---------------- 默认打开方式（桌面端 / 浏览器） ----------------
const runtimeStatusLabel = computed(() => {
  if (desktopBridge.runtimeMode.value === 'tauri-desktop') {
    return bi('桌面端窗口（已开启本机同步）', 'Desktop App (Local Sync Active)');
  }
  if (desktopBridge.runtimeMode.value === 'tauri-browser') {
    return bi('浏览器模式（已连接桌面端实时同步）', 'Browser Mode (Synced with Desktop)');
  }
  return bi('纯网页模式（桌面安装包支持与浏览器无缝双向同步）', 'Standalone Web Mode');
});

const browserSelectOptions = computed(() =>
  desktopBridge.installedBrowsers.value.map(b => ({ label: b.name, value: b.id }))
);

async function handleOpenModeChange(mode: OpenModePref) {
  await desktopBridge.setDefaultOpenMode(mode);
  window.$message?.success(
    mode === 'browser' ? '默认打开方式已设为「浏览器」（下次启动桌面端生效）' : '默认打开方式已设为「桌面端」'
  );
}

async function handlePreferredBrowserChange(browserId: string) {
  await desktopBridge.setPreferredBrowser(browserId);
  const label = desktopBridge.installedBrowsers.value.find(b => b.id === browserId)?.name ?? '系统默认浏览器';
  window.$message?.success(`已将默认浏览器设为「${label}」`);
}

const closeMinimizeLabel = computed(() =>
  isMacPlatform ? bi('收起至程序坞', 'Hide to Dock') : bi('最小化到任务栏', 'Minimize to Taskbar')
);

async function handleCloseBehaviorChange(behavior: CloseBehaviorPref) {
  await desktopBridge.setCloseBehavior(behavior);
  const labelMap: Record<CloseBehaviorPref, string> = {
    ask: '每次点击关闭时询问',
    minimize: isMacPlatform ? '仅关闭窗口（收起至程序坞）' : '仅关闭窗口（最小化到任务栏）',
    exit: '直接退出软件'
  };
  window.$message?.success(`关闭窗口行为已设为「${labelMap[behavior]}」`);
}

async function copyBridgeUrl() {
  const url = desktopBridge.bridgeUrl.value;
  if (!url) return;
  try {
    await navigator.clipboard.writeText(`${url}/`);
    window.$message?.success(`已复制本机访问地址：${url}/`);
  } catch {
    window.$message?.info(`本机访问地址：${url}/`);
  }
}

// ---------------- 专属格式 .sctpack 按模块勾选导出 & 交接文档 ----------------
const handoverBusy = ref(false);
const exportModalShow = ref(false);
const exportMode = ref<'backup' | 'handover'>('handover');
const exportCategories = ref<ExportCategoryKey[]>(['core', 'library']);
const exportUsePassphrase = ref(false);
const exportPassphrase = ref('');
const exportPassphraseConfirm = ref('');
const exportingPack = ref(false);

const EXPORT_CATEGORY_OPTIONS: Array<{
  key: ExportCategoryKey;
  title: string;
  desc: string;
}> = [
  {
    key: 'core',
    title: '核心党务台账',
    desc: '人员档案、党员发展、党费收缴、谈心谈话、党员积分与否决、三会一课/考勤、台历事件、党小组与团委席位'
  },
  {
    key: 'library',
    title: '材料库、资料库与流程图',
    desc: '内置与自定义材料模板、归档材料、知识库自定义条目、政策法规卡片与附件、学院版发展流程图'
  },
  {
    key: 'preferences',
    title: '个人界面与排版习惯',
    desc: '主题皮肤、深浅模式、界面密度、字号缩放、统计总览组件编排、表格列宽记忆、政治生日贺卡草稿'
  }
];

function openExportPackModal(mode: 'backup' | 'handover') {
  exportMode.value = mode;
  exportCategories.value = mode === 'backup' ? ['core', 'library', 'preferences'] : ['core', 'library'];
  exportUsePassphrase.value = false;
  exportPassphrase.value = '';
  exportPassphraseConfirm.value = '';
  exportModalShow.value = true;
}

async function confirmExportSctPack() {
  if (!exportCategories.value.length) {
    window.$message?.warning('请至少勾选一个要导出的模块分组');
    return;
  }
  if (exportUsePassphrase.value) {
    if (exportPassphrase.value.trim().length < 4) {
      window.$message?.warning('自定义交接口令至少需要 4 位字符');
      return;
    }
    if (exportPassphrase.value !== exportPassphraseConfirm.value) {
      window.$message?.warning('两次输入的交接口令不一致');
      return;
    }
  }
  exportingPack.value = true;
  try {
    const todayStr = dayjs().format('YYYY-MM-DD');
    const suggestedName =
      exportMode.value === 'handover' ? `三尺台交接包_${todayStr}.sctpack` : `三尺台备份_${todayStr}.sctpack`;
    const res = await saveFileWithPicker(
      async () => {
        const { bytes } = await exportSctPackBytes({
          categories: exportCategories.value,
          passphrase: exportUsePassphrase.value ? exportPassphrase.value : undefined
        });
        return new Blob([new Uint8Array(bytes)], { type: 'application/octet-stream' });
      },
      {
        suggestedName,
        types: [
          {
            description: '三尺台专属数据包 (.sctpack)',
            mime: 'application/octet-stream',
            extensions: ['.sctpack']
          }
        ]
      }
    );
    if (res.status === 'saved') {
      exportModalShow.value = false;
      notifyExportSaved(
        res,
        exportMode.value === 'handover' ? '工作交接包已导出' : '数据备份已导出',
        exportUsePassphrase.value ? '已启用自定义交接口令加密保护' : '已采用内置加密封装 (.sctpack)'
      );
    }
  } catch (err) {
    window.$message?.error(`导出失败：${(err as Error).message}`);
  } finally {
    exportingPack.value = false;
  }
}

async function exportHandoverDoc() {
  if (handoverBusy.value) return;
  handoverBusy.value = true;
  try {
    const res = await saveFileWithPicker(
      async () => {
        const shape = await exportBackup();
        const html = buildHandoverHtml(shape, workStore.branchName);
        return new Blob([html], { type: 'text/html;charset=utf-8' });
      },
      {
        suggestedName: `支部工作交接文档_${dayjs().format('YYYYMMDD')}.html`,
        types: [{ description: 'HTML 网页文档', mime: 'text/html', extensions: ['.html'] }]
      }
    );
    if (res.status === 'saved') {
      notifyExportSaved(res, '交接文档已导出', '浏览器或 Word 打开即可打印');
    }
  } catch (err) {
    window.$message?.error(`导出交接文档失败：${(err as Error).message}`);
  } finally {
    handoverBusy.value = false;
  }
}

// ---------------- 统一导入流程（支持 .sctpack 与历史 .json + 口令解包 + 导入前预览） ----------------
const fileInput = ref<HTMLInputElement>();
const restoring = ref(false);
const pendingImportBytes = ref<Uint8Array | null>(null);
const pendingImportFilename = ref('');
const passphraseModalShow = ref(false);
const importPassphrase = ref('');
const passphraseError = ref('');
const passphraseBusy = ref(false);

const importPreviewShow = ref(false);
const previewPayload = ref<SctPackPayload | null>(null);
const previewSummary = ref<SctPackSummary | null>(null);
const previewSelectedCats = ref<ExportCategoryKey[]>([]);
const applyingImport = ref(false);

function pickImportFile() {
  fileInput.value?.click();
}

async function processImportBytes(bytes: Uint8Array, passphrase?: string) {
  const result = await inspectImportBytes(bytes, passphrase);
  if (result.status === 'need-passphrase') {
    passphraseError.value = '';
    importPassphrase.value = '';
    passphraseModalShow.value = true;
    return;
  }
  if (result.status === 'wrong-passphrase') {
    passphraseError.value = result.message;
    passphraseModalShow.value = true;
    return;
  }
  if (result.status === 'invalid') {
    window.$message?.error(result.message);
    pendingImportBytes.value = null;
    return;
  }

  passphraseModalShow.value = false;
  previewPayload.value = result.payload;
  previewSummary.value = result.summary;
  previewSelectedCats.value = [...result.summary.categories];
  importPreviewShow.value = true;
}

async function handleFileChange(e: Event) {
  const input = e.target as HTMLInputElement;
  const file = input.files?.[0];
  if (!file) return;
  restoring.value = true;
  try {
    const buf = await file.arrayBuffer();
    const bytes = new Uint8Array(buf);
    pendingImportBytes.value = bytes;
    pendingImportFilename.value = file.name;
    await processImportBytes(bytes);
  } catch (err) {
    window.$message?.error(`读取文件失败：${(err as Error).message}`);
  } finally {
    restoring.value = false;
    input.value = '';
  }
}

async function submitImportPassphrase() {
  if (!pendingImportBytes.value || passphraseBusy.value) return;
  if (!importPassphrase.value.trim()) {
    passphraseError.value = '请输入交接口令';
    return;
  }
  passphraseBusy.value = true;
  passphraseError.value = '';
  try {
    await processImportBytes(pendingImportBytes.value, importPassphrase.value);
  } catch (err) {
    passphraseError.value = `解包失败：${(err as Error).message}`;
  } finally {
    passphraseBusy.value = false;
  }
}

async function confirmApplyImport() {
  if (applyingImport.value) return;
  if (!previewPayload.value || !previewSelectedCats.value.length) {
    window.$message?.warning('请至少勾选一个要导入的模块');
    return;
  }
  applyingImport.value = true;
  try {
    const { prefsApplied } = await applySctPackImport(previewPayload.value, previewSelectedCats.value);
    importPreviewShow.value = false;
    previewPayload.value = null;
    previewSummary.value = null;
    pendingImportBytes.value = null;
    await pushToBridge(true).catch(() => false);
    await Promise.all([listSnapshots(), mcpStore.refreshStatus()]);
    if (prefsApplied > 0) {
      window.$message?.success('数据包已导入（含个人界面习惯，建议刷新页面以完整应用外观设置）');
    } else {
      window.$message?.success('数据包已精准导入（导入前已自动快照当前数据）');
    }
  } catch (err) {
    window.$message?.error(`导入失败：${(err as Error).message}`);
  } finally {
    applyingImport.value = false;
  }
}

// ---------------- 应用锁 ----------------
const lockSetupShow = ref(false);
const lockDisableShow = ref(false);
const lockPwdShow = ref(false);
const lockForm = reactive({
  pwd: '',
  confirm: '',
  question: LOCK_QUESTIONS[0],
  customQuestion: '',
  answer: '',
  idle: 0
});
const disablePwd = ref('');
const pwdForm = reactive({ old: '', new: '', confirm: '' });

const questionOptions = [
  ...LOCK_QUESTIONS.map(v => ({ label: v, value: v })),
  { label: '自定义问题…', value: '__custom__' }
];

const IDLE_OPTIONS = [
  { label: '不自动锁定', value: 0 },
  { label: '5 分钟无操作后锁定', value: 5 },
  { label: '15 分钟无操作后锁定', value: 15 },
  { label: '30 分钟无操作后锁定', value: 30 }
];

function toggleLock(enabled: boolean) {
  if (enabled) {
    Object.assign(lockForm, {
      pwd: '',
      confirm: '',
      question: LOCK_QUESTIONS[0],
      customQuestion: '',
      answer: '',
      idle: 0
    });
    lockSetupShow.value = true;
  } else {
    disablePwd.value = '';
    lockDisableShow.value = true;
  }
}

async function handleLockSetup() {
  if (lockForm.pwd !== lockForm.confirm) {
    window.$message?.warning('两次输入的密码不一致');
    return;
  }
  const q = lockForm.question === '__custom__' ? lockForm.customQuestion : lockForm.question;
  const ok = await appLock.enable(lockForm.pwd, q, lockForm.answer, lockForm.idle);
  if (ok) {
    lockSetupShow.value = false;
    window.$message?.success('应用锁已开启：重启或手动锁定后生效');
  }
}

async function handleLockDisable() {
  const ok = await appLock.disable(disablePwd.value);
  if (ok) {
    lockDisableShow.value = false;
    window.$message?.success('应用锁已关闭');
  }
}

async function handlePwdChange() {
  if (pwdForm.new !== pwdForm.confirm) {
    window.$message?.warning('两次输入的新密码不一致');
    return;
  }
  const ok = await appLock.changePassword(pwdForm.old, pwdForm.new);
  if (ok) {
    lockPwdShow.value = false;
    Object.assign(pwdForm, { old: '', new: '', confirm: '' });
    window.$message?.success('锁屏密码已修改');
  }
}

// ---------------- 快照（自动 10 份 + 手动 10 份独立环形，桌面端同步落盘） ----------------
interface SnapItem {
  key: string;
  kind: 'auto' | 'manual';
  ts: string;
  label?: string;
  counts: string;
}
const autoSnapshots = ref<SnapItem[]>([]);
const manualSnapshots = ref<SnapItem[]>([]);
const snapshotTab = ref<'auto' | 'manual'>('auto');
const snapshotsLoading = ref(false);
const creatingSnap = ref(false);

function toSnapItem(r: Awaited<ReturnType<typeof listBackupRing>>[number]): SnapItem {
  const ptsCount = r.shape.point_records?.length ?? 0;
  return {
    key: r.key,
    kind: r.kind,
    ts: r.ts,
    label:
      typeof r.shape.snapshot_label === 'string' && r.shape.snapshot_label.trim()
        ? r.shape.snapshot_label.trim()
        : undefined,
    counts: `人员 ${r.shape.members?.length ?? 0} · 事项 ${r.shape.cal_events?.length ?? 0} · 党费 ${r.shape.fee_records?.length ?? 0}${ptsCount ? ` · 积分 ${ptsCount}` : ''}`
  };
}

async function listSnapshots() {
  if (snapshotsLoading.value) return;
  snapshotsLoading.value = true;
  try {
    const [autoRing, manualRing] = await Promise.all([listBackupRing('auto'), listBackupRing('manual')]);
    autoSnapshots.value = autoRing.map(toSnapItem);
    manualSnapshots.value = manualRing.map(toSnapItem);
    void desktopBridge.refreshDataDirInfo();
  } catch (err) {
    window.$message?.error(`读取快照列表失败：${(err as Error).message}`);
  } finally {
    snapshotsLoading.value = false;
  }
}

async function createManualSnapshot() {
  if (creatingSnap.value) return;
  creatingSnap.value = true;
  try {
    await pushBackupRing('manual');
    await listSnapshots();
    snapshotTab.value = 'manual';
    window.$message?.success(`手动快照已创建（环形保留最近 ${BACKUP_RING_SIZE} 份）`);
  } catch (err) {
    window.$message?.error(`创建手动快照失败：${(err as Error).message}`);
  } finally {
    creatingSnap.value = false;
  }
}

const restoreSnapModalShow = ref(false);
const pendingRestoreSnap = ref<SnapItem | null>(null);
const restoringSnap = ref(false);

function openRestoreSnapshotConfirm(item: SnapItem) {
  pendingRestoreSnap.value = item;
  restoreSnapModalShow.value = true;
}

async function confirmRestoreSnapshot() {
  if (!pendingRestoreSnap.value || restoringSnap.value) return;
  restoringSnap.value = true;
  try {
    const ring = await listBackupRing();
    const target = ring.find(r => r.key === pendingRestoreSnap.value?.key);
    if (!target) {
      window.$message?.warning('未找到该本地快照，请刷新快照列表后重试');
      restoreSnapModalShow.value = false;
      pendingRestoreSnap.value = null;
      return;
    }
    await importBackup(target.shape);
    restoreSnapModalShow.value = false;
    pendingRestoreSnap.value = null;
    await listSnapshots();
    window.$message?.success('已恢复所选快照（恢复前已自动快照当前数据）');
  } catch (err) {
    window.$message?.error(`恢复快照失败：${(err as Error).message}`);
  } finally {
    restoringSnap.value = false;
  }
}

const deleteSnapModalShow = ref(false);
const pendingDeleteSnap = ref<SnapItem | null>(null);
const deletingSnap = ref(false);

function openDeleteSnapshotConfirm(item: SnapItem) {
  pendingDeleteSnap.value = item;
  deleteSnapModalShow.value = true;
}

async function confirmDeleteSnapshot() {
  if (!pendingDeleteSnap.value || deletingSnap.value) return;
  deletingSnap.value = true;
  try {
    await deleteBackupSnapshot(pendingDeleteSnap.value.key);
    deleteSnapModalShow.value = false;
    pendingDeleteSnap.value = null;
    await listSnapshots();
    window.$message?.success('快照已删除');
  } catch (err) {
    window.$message?.error(`删除快照失败：${(err as Error).message}`);
  } finally {
    deletingSnap.value = false;
  }
}

// ---------------- 演示数据（严格二次确认） ----------------
const DANGER_CONFIRM_PHRASE = '我已知晓该操作危险性，确认清除全部数据';
const dangerModalShow = ref(false);
const dangerAction = ref<'reset' | 'clear' | null>(null);
const dangerInput = ref('');
const dangerBusy = ref(false);
const resetting = ref(false);

const canConfirmDanger = computed(() => dangerInput.value.trim() === DANGER_CONFIRM_PHRASE);

function openDangerConfirm(action: 'reset' | 'clear') {
  dangerAction.value = action;
  dangerInput.value = '';
  dangerModalShow.value = true;
}

async function confirmDangerAction() {
  if (!canConfirmDanger.value || !dangerAction.value || dangerBusy.value) return;
  dangerBusy.value = true;
  try {
    if (dangerAction.value === 'reset') {
      resetting.value = true;
      await resetToSeed();
      await db.meta.delete('academy-flow');
      window.$message?.success('已重置为演示种子数据');
    } else {
      await clearAllData();
      window.$message?.success('业务数据已清空（本地备份快照与 14 套内置公文模板已保留）');
    }
    dangerModalShow.value = false;
    dangerAction.value = null;
    dangerInput.value = '';
    await pushToBridge(true).catch(() => false);
    await Promise.all([listSnapshots(), mcpStore.refreshStatus()]);
  } catch (err) {
    window.$message?.error(`操作失败：${(err as Error).message}`);
  } finally {
    resetting.value = false;
    dangerBusy.value = false;
  }
}

function handleSnapshotsUpdated() {
  void listSnapshots();
}

let unlistenTour: (() => void) | null = null;

onMounted(() => {
  void listSnapshots();
  window.addEventListener('sct-snapshots-updated', handleSnapshotsUpdated);
  unlistenTour = onTourCommand(cmd => {
    if (cmd === 'tour:settings-data') activeTab.value = 'data';
    if (cmd === 'tour:settings-ai') activeTab.value = 'ai';
  });
});

onBeforeUnmount(() => {
  window.removeEventListener('sct-snapshots-updated', handleSnapshotsUpdated);
  unlistenTour?.();
  unlistenTour = null;
});
</script>

<template>
  <div class="settings-container">
    <div class="settings-shell">
      <!-- 左侧轻量分类菜单（整体居中，左侧自然留白不贴边） -->
      <aside class="settings-nav">
        <nav class="settings-nav-list">
          <button
            v-for="item in navItems"
            :key="item.key"
            type="button"
            class="settings-nav-item flex cursor-pointer items-center justify-between gap-8px rounded-8px border-0 px-12px py-8px text-left text-13px transition-colors"
            :class="
              activeTab === item.key
                ? 'settings-nav-item--active font-semibold'
                : 'bg-transparent text-[var(--sct-muted)] hover:bg-[var(--sct-soft)] hover:text-[var(--sct-ink)]'
            "
            @click="selectTab(item.key)"
          >
            <span class="flex items-center gap-8px whitespace-nowrap">
              <SvgIcon :icon="item.icon" class="shrink-0 text-15px" />
              <span>{{ item.label }}</span>
            </span>
            <span
              v-if="item.key === 'ai' && mcpStore.available && mcpStore.enabled"
              class="h-6px w-6px shrink-0 rounded-full"
              :class="mcpStore.privacyProtection ? 'bg-[#16a34a]' : 'bg-[#d97706]'"
            />
          </button>
        </nav>

        <!-- 详细说明全局开关 -->
        <div class="settings-nav-footer">
          <span class="text-12px text-[var(--sct-muted)]">{{ bi('详细说明', 'Show Details') }}</span>
          <NSwitch v-model:value="showDetails" size="small" />
        </div>
      </aside>

      <!-- 右侧单列主内容区 -->
      <section class="settings-stage">
        <div class="flex flex-col gap-16px">
          <!-- 1. 常规 -->
          <template v-if="activeTab === 'general'">
            <header class="px-2px">
              <h2 class="m-0 text-17px font-semibold text-[var(--sct-ink)]">{{ bi('常规', 'General') }}</h2>
            </header>

            <NCard :bordered="false" class="settings-card">
              <div class="flex flex-col divide-y divide-[var(--sct-border)]">
                <div class="flex flex-wrap items-center justify-between gap-12px pb-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('启动时默认使用', 'Launch Mode') }}
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('启动时打开桌面窗口或浏览器', 'Open desktop window or browser on launch') }}
                    </div>
                  </div>
                  <NRadioGroup
                    :value="desktopBridge.defaultOpenMode.value"
                    size="small"
                    @update:value="v => handleOpenModeChange(v as OpenModePref)"
                  >
                    <NRadioButton value="desktop">{{ bi('桌面端', 'Desktop') }}</NRadioButton>
                    <NRadioButton value="browser">{{ bi('浏览器', 'Browser') }}</NRadioButton>
                  </NRadioGroup>
                </div>

                <div class="flex flex-wrap items-center justify-between gap-12px py-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('指定打开浏览器', 'Preferred Browser') }}
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('浏览器模式下使用的目标浏览器', 'Browser used in browser mode') }}
                    </div>
                  </div>
                  <div class="w-200px">
                    <NSelect
                      :value="desktopBridge.preferredBrowser.value"
                      :options="browserSelectOptions"
                      size="small"
                      @update:value="v => handlePreferredBrowserChange(String(v))"
                    />
                  </div>
                </div>

                <div class="flex flex-wrap items-center justify-between gap-12px py-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('关闭窗口行为', 'Close Window Action') }}
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('后台保留时可继续同步与使用 MCP', 'Background mode keeps sync & MCP alive') }}
                    </div>
                  </div>
                  <NRadioGroup
                    :value="desktopBridge.closeBehavior.value"
                    size="small"
                    @update:value="v => handleCloseBehaviorChange(v as CloseBehaviorPref)"
                  >
                    <NRadioButton value="ask">{{ bi('每次询问', 'Ask') }}</NRadioButton>
                    <NRadioButton value="minimize">{{ closeMinimizeLabel }}</NRadioButton>
                    <NRadioButton value="exit">{{ bi('直接退出', 'Quit') }}</NRadioButton>
                  </NRadioGroup>
                </div>

                <div class="flex flex-wrap items-center justify-between gap-12px pt-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">{{ bi('运行环境', 'Runtime') }}</div>
                    <div class="mt-2px flex flex-wrap items-center gap-8px text-12px text-[var(--sct-muted)]">
                      <span>{{ runtimeStatusLabel }}</span>
                      <NButton
                        v-if="desktopBridge.bridgeUrl.value"
                        size="tiny"
                        text
                        type="primary"
                        @click="copyBridgeUrl"
                      >
                        {{ desktopBridge.bridgeUrl.value }}/
                      </NButton>
                    </div>
                  </div>
                  <NButton
                    v-if="desktopBridge.runtimeMode.value === 'tauri-browser'"
                    size="small"
                    type="primary"
                    secondary
                    @click="desktopBridge.returnToDesktopMode()"
                  >
                    <template #icon><SvgIcon icon="lucide:monitor" /></template>
                    {{ bi('返回桌面端', 'Desktop') }}
                  </NButton>
                  <NButton v-else size="small" secondary @click="desktopBridge.openInBrowserMode()">
                    <template #icon><SvgIcon icon="lucide:external-link" /></template>
                    {{ bi('浏览器打开', 'Open Browser') }}
                  </NButton>
                </div>
              </div>
            </NCard>

            <!-- 顶部右侧菜单自定义 -->
            <NCard :bordered="false" class="settings-card">
              <div class="mb-10px flex items-center justify-between gap-8px">
                <div class="text-14px font-semibold text-[var(--sct-ink)]">
                  {{ bi('顶部右侧栏显示项', 'Top-Right Toolbar Items') }}
                </div>
                <NButton size="tiny" quaternary @click="resetHeaderToolsToDefault">
                  <template #icon><SvgIcon icon="lucide:rotate-ccw" /></template>
                  {{ bi('恢复默认', 'Reset') }}
                </NButton>
              </div>

              <div class="flex flex-col divide-y divide-[var(--sct-border)]">
                <div
                  v-for="item in headerToolItems"
                  :key="item.id"
                  class="flex items-center justify-between gap-12px py-9px first:pt-2px last:pb-2px"
                >
                  <div class="min-w-0 flex-1">
                    <div class="text-13px font-medium text-[var(--sct-ink)]">{{ item.label }}</div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">{{ item.detail }}</div>
                  </div>
                  <NSwitch :value="item.get()" size="small" @update:value="item.set" />
                </div>
              </div>
            </NCard>
          </template>

          <!-- 2. 外观与界面（原主题配置迁移） -->
          <template v-else-if="activeTab === 'appearance'">
            <header class="px-2px">
              <h2 class="m-0 text-17px font-semibold text-[var(--sct-ink)]">{{ bi('外观与界面', 'Appearance') }}</h2>
            </header>

            <AppearanceSettingsPanel :show-details="showDetails" />
          </template>

          <!-- 3. 数据与备份 -->
          <template v-else-if="activeTab === 'data'">
            <header class="px-2px">
              <h2 class="m-0 text-17px font-semibold text-[var(--sct-ink)]">{{ bi('数据与备份', 'Data & Backup') }}</h2>
            </header>

            <!-- 备份、导入与快照 -->
            <NCard :bordered="false" class="settings-card" data-tour="settings-backup">
              <div class="flex flex-col gap-14px">
                <div class="flex flex-wrap items-center justify-between gap-10px">
                  <div class="text-14px font-semibold text-[var(--sct-ink)]">
                    {{ bi('备份与快照', 'Backup & Snapshots') }}
                  </div>
                  <NButton size="tiny" quaternary :loading="snapshotsLoading" @click="listSnapshots">
                    <template #icon><SvgIcon icon="lucide:refresh-cw" /></template>
                    {{ bi('刷新', 'Refresh') }}
                  </NButton>
                </div>

                <div class="flex flex-wrap items-center gap-8px">
                  <NButton type="primary" size="small" @click="openExportPackModal('backup')">
                    <template #icon><SvgIcon icon="lucide:download" /></template>
                    {{ bi('导出备份 (.sctpack)', 'Export .sctpack') }}
                  </NButton>
                  <NButton :loading="restoring" size="small" secondary @click="pickImportFile">
                    <template #icon><SvgIcon icon="lucide:upload" /></template>
                    {{ bi('导入 / 恢复…', 'Import / Restore…') }}
                  </NButton>
                  <NButton size="small" secondary :loading="creatingSnap" @click="createManualSnapshot">
                    <template #icon><SvgIcon icon="lucide:camera" /></template>
                    {{ bi('创建手动快照', 'Save Snapshot') }}
                  </NButton>
                  <input
                    ref="fileInput"
                    type="file"
                    accept=".sctpack,.json,application/json,application/octet-stream"
                    class="hidden"
                    @change="handleFileChange"
                  />
                </div>

                <!-- 自动 / 手动快照单列分标签展示 -->
                <div class="border-t border-[var(--sct-border)] pt-12px">
                  <NTabs v-model:value="snapshotTab" size="small" type="segment" animated>
                    <NTabPane
                      name="auto"
                      :tab="`${bi('自动快照', 'Auto')} (${autoSnapshots.length}/${BACKUP_RING_SIZE})`"
                    >
                      <div v-if="!autoSnapshots.length" class="py-18px text-center text-12px text-[var(--sct-muted)]">
                        {{ bi('暂无自动快照', 'No auto snapshots yet') }}
                      </div>
                      <div v-else class="mt-10px max-h-280px flex flex-col gap-6px overflow-y-auto pr-2px">
                        <div
                          v-for="s in autoSnapshots"
                          :key="s.key"
                          class="flex items-center justify-between gap-10px overflow-hidden rounded-8px bg-[var(--sct-soft)] px-11px py-8px"
                        >
                          <div class="min-w-0 flex-1 overflow-hidden">
                            <div class="flex min-w-0 items-center gap-6px">
                              <span class="shrink-0 font-mono text-12px font-semibold text-[var(--sct-ink)]">
                                {{ s.ts.replace('T', ' ').slice(0, 19) }}
                              </span>
                              <NTooltip v-if="s.label" trigger="hover" placement="top" :style="{ maxWidth: '360px' }">
                                <template #trigger>
                                  <span class="snap-label-pill">
                                    {{ s.label }}
                                  </span>
                                </template>
                                <span class="break-all text-12px">{{ s.label }}</span>
                              </NTooltip>
                            </div>
                            <div class="mt-2px truncate text-11.5px text-[var(--sct-muted)]">{{ s.counts }}</div>
                          </div>
                          <div class="flex shrink-0 items-center gap-6px">
                            <NButton size="tiny" secondary type="primary" @click="openRestoreSnapshotConfirm(s)">
                              {{ bi('恢复', 'Restore') }}
                            </NButton>
                            <NButton size="tiny" quaternary type="error" @click="openDeleteSnapshotConfirm(s)">
                              {{ bi('删除', 'Delete') }}
                            </NButton>
                          </div>
                        </div>
                      </div>
                    </NTabPane>

                    <NTabPane
                      name="manual"
                      :tab="`${bi('手动快照', 'Manual')} (${manualSnapshots.length}/${BACKUP_RING_SIZE})`"
                    >
                      <div v-if="!manualSnapshots.length" class="py-18px text-center text-12px text-[var(--sct-muted)]">
                        {{ bi('暂无手动快照', 'No manual snapshots yet') }}
                      </div>
                      <div v-else class="mt-10px max-h-280px flex flex-col gap-6px overflow-y-auto pr-2px">
                        <div
                          v-for="s in manualSnapshots"
                          :key="s.key"
                          class="flex items-center justify-between gap-10px overflow-hidden rounded-8px bg-[var(--sct-soft)] px-11px py-8px"
                        >
                          <div class="min-w-0 flex-1 overflow-hidden">
                            <div class="font-mono text-12px font-semibold text-[var(--sct-ink)]">
                              {{ s.ts.replace('T', ' ').slice(0, 19) }}
                            </div>
                            <div class="mt-2px truncate text-11.5px text-[var(--sct-muted)]">{{ s.counts }}</div>
                          </div>
                          <div class="flex shrink-0 items-center gap-6px">
                            <NButton size="tiny" secondary type="primary" @click="openRestoreSnapshotConfirm(s)">
                              {{ bi('恢复', 'Restore') }}
                            </NButton>
                            <NButton size="tiny" quaternary type="error" @click="openDeleteSnapshotConfirm(s)">
                              {{ bi('删除', 'Delete') }}
                            </NButton>
                          </div>
                        </div>
                      </div>
                    </NTabPane>
                  </NTabs>
                </div>
              </div>
            </NCard>

            <!-- 数据存储路径 -->
            <NCard :bordered="false" class="settings-card">
              <div class="flex flex-col gap-12px">
                <div class="flex items-center justify-between gap-8px">
                  <div class="text-14px font-semibold text-[var(--sct-ink)]">
                    {{ bi('本地存储目录', 'Local Storage Directory') }}
                  </div>
                  <NTag
                    v-if="desktopBridge.dataDirInfo.value"
                    size="tiny"
                    :type="desktopBridge.dataDirInfo.value.isCustom ? 'success' : 'default'"
                    :bordered="false"
                    round
                  >
                    {{ desktopBridge.dataDirInfo.value.isCustom ? bi('自定义', 'Custom') : bi('默认', 'Default') }}
                  </NTag>
                </div>

                <template v-if="isDesktopManaged && desktopBridge.dataDirInfo.value">
                  <div class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-9px">
                    <div class="break-all font-mono text-12px text-[var(--sct-ink)]">
                      {{ desktopBridge.dataDirInfo.value.currentDir }}
                    </div>
                    <div v-if="showDetails" class="mt-6px flex flex-wrap gap-12px text-11.5px text-[var(--sct-muted)]">
                      <span>自动快照 {{ desktopBridge.dataDirInfo.value.autoSnapshotCount }}</span>
                      <span>手动快照 {{ desktopBridge.dataDirInfo.value.manualSnapshotCount }}</span>
                      <span>保护快照 {{ desktopBridge.dataDirInfo.value.protectedSnapshotCount }}</span>
                    </div>
                  </div>

                  <div class="flex flex-wrap items-center gap-8px">
                    <NButton size="small" secondary :loading="dirBusy" @click="handlePickDataDir">
                      <template #icon><SvgIcon icon="lucide:folder-input" /></template>
                      {{ bi('更改路径', 'Change Directory') }}
                    </NButton>
                    <NButton size="small" secondary @click="handleOpenDataDir">
                      <template #icon><SvgIcon icon="lucide:folder-open" /></template>
                      {{ bi('打开目录', 'Open Folder') }}
                    </NButton>
                    <NPopconfirm
                      v-if="desktopBridge.dataDirInfo.value.isCustom"
                      @positive-click="applyDataDirChange('reset_default')"
                    >
                      <template #trigger>
                        <NButton size="small" quaternary :disabled="dirBusy">
                          {{ bi('恢复默认', 'Reset Default') }}
                        </NButton>
                      </template>
                      确认将数据迁移回系统默认目录？
                    </NPopconfirm>
                  </div>
                </template>

                <div
                  v-else-if="isDesktopManaged"
                  class="flex flex-wrap items-center justify-between gap-10px rounded-8px bg-[var(--sct-soft)] px-12px py-9px text-12.5px text-[var(--sct-muted)]"
                >
                  <span>{{ bi('正在读取桌面端本地存储目录信息…', 'Loading local storage directory info...') }}</span>
                  <NButton size="tiny" secondary @click="desktopBridge.refreshDataDirInfo()">
                    <template #icon><SvgIcon icon="lucide:refresh-cw" /></template>
                    {{ bi('刷新', 'Retry') }}
                  </NButton>
                </div>

                <NAlert v-else type="info" :show-icon="false">
                  {{
                    bi(
                      '纯网页模式下数据保存在浏览器本地，需使用桌面版才能自定义存储目录。',
                      'Desktop app required for custom local directories.'
                    )
                  }}
                </NAlert>
              </div>
            </NCard>

            <!-- 换届交接 -->
            <NCard :bordered="false" class="settings-card">
              <div class="flex flex-col gap-12px">
                <div class="text-14px font-semibold text-[var(--sct-ink)]">{{ bi('换届交接', 'Branch Handover') }}</div>
                <div class="flex flex-wrap items-center gap-8px">
                  <NButton
                    size="small"
                    type="primary"
                    secondary
                    :loading="exportingPack"
                    @click="openExportPackModal('handover')"
                  >
                    <template #icon><SvgIcon icon="lucide:package" /></template>
                    {{ bi('导出交接包', 'Export Handover') }}
                  </NButton>
                  <NButton size="small" secondary :loading="restoring" @click="pickImportFile">
                    <template #icon><SvgIcon icon="lucide:package-open" /></template>
                    {{ bi('导入交接包…', 'Import Handover…') }}
                  </NButton>
                  <NButton size="small" secondary :loading="handoverBusy" @click="exportHandoverDoc">
                    <template #icon><SvgIcon icon="lucide:printer" /></template>
                    {{ bi('生成交接文档', 'Handover Report') }}
                  </NButton>
                </div>
              </div>
            </NCard>
          </template>

          <!-- 4. 隐私与安全 -->
          <template v-else-if="activeTab === 'security'">
            <header class="px-2px">
              <h2 class="m-0 text-17px font-semibold text-[var(--sct-ink)]">
                {{ bi('隐私与安全', 'Privacy & Security') }}
              </h2>
            </header>

            <NCard :bordered="false" class="settings-card">
              <div class="flex flex-col divide-y divide-[var(--sct-border)]">
                <div class="flex items-center justify-between gap-12px" :class="appLock.enabled ? 'pb-12px' : ''">
                  <div class="min-w-0 flex-1">
                    <div class="flex items-center gap-8px">
                      <span class="text-14px font-medium text-[var(--sct-ink)]">{{ bi('应用锁', 'App Lock') }}</span>
                      <NTag size="tiny" :type="appLock.enabled ? 'success' : 'default'" :bordered="false" round>
                        {{ appLock.enabled ? bi('已开启', 'On') : bi('未开启', 'Off') }}
                      </NTag>
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('启用密码锁屏，锁定时同步暂停 MCP 访问', 'Password lock; also pauses MCP while locked') }}
                    </div>
                  </div>
                  <NSwitch :value="appLock.enabled" size="small" @update:value="toggleLock" />
                </div>

                <template v-if="appLock.enabled">
                  <div class="flex flex-wrap items-center justify-between gap-12px py-12px">
                    <div class="min-w-0 flex-1">
                      <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                        {{ bi('闲置自动锁定', 'Idle Auto-Lock') }}
                      </div>
                      <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                        {{ bi('无操作超时后自动进入锁屏', 'Lock automatically after inactivity') }}
                      </div>
                    </div>
                    <div class="w-180px">
                      <NSelect
                        :value="appLock.idleMinutes"
                        :options="IDLE_OPTIONS"
                        size="small"
                        @update:value="v => appLock.setIdleMinutes(v)"
                      />
                    </div>
                  </div>

                  <div class="flex flex-wrap items-center justify-between gap-12px pt-12px">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('密码与锁屏', 'Password & Lock') }}
                    </div>
                    <div class="flex flex-wrap items-center gap-8px">
                      <NButton size="small" secondary @click="lockPwdShow = true">
                        <template #icon><SvgIcon icon="lucide:key-round" /></template>
                        {{ bi('修改密码', 'Change Password') }}
                      </NButton>
                      <NButton size="small" type="primary" @click="appLock.lock()">
                        <template #icon><SvgIcon icon="lucide:lock" /></template>
                        {{ bi('立即锁定', 'Lock Now') }}
                      </NButton>
                    </div>
                  </div>
                </template>
              </div>
            </NCard>
          </template>

          <!-- 5. MCP -->
          <template v-else-if="activeTab === 'ai'">
            <header class="px-2px">
              <h2 class="m-0 text-17px font-semibold text-[var(--sct-ink)]">MCP</h2>
            </header>

            <McpSettingsCard :show-details="showDetails" />
          </template>

          <!-- 6. 关于 -->
          <template v-else-if="activeTab === 'about'">
            <header class="px-2px">
              <h2 class="m-0 text-17px font-semibold text-[var(--sct-ink)]">{{ bi('关于', 'About') }}</h2>
            </header>

            <NCard :bordered="false" class="settings-card">
              <div class="flex flex-col divide-y divide-[var(--sct-border)]">
                <div class="flex flex-wrap items-center justify-between gap-10px pb-12px">
                  <div>
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">{{ bi('当前版本', 'Version') }}</div>
                    <div class="mt-2px flex flex-wrap items-center gap-8px">
                      <span class="font-mono text-13px font-semibold text-[var(--sct-ink)]">{{ APP_VERSION }}</span>
                      <template v-if="updaterStore.hasAvailableUpdate && updaterStore.release">
                        <NTag size="tiny" type="error" :bordered="false" round>
                          新版本 {{ updaterStore.release.latestVersion }}
                        </NTag>
                        <NButton size="tiny" type="primary" @click="updaterStore.popupVisible = true">查看更新</NButton>
                      </template>
                      <span v-else-if="updaterStore.lastCheckedAt" class="text-11.5px text-[var(--sct-muted)]">
                        已是最新 · {{ updaterStore.lastCheckedAt }}
                      </span>
                    </div>
                  </div>
                  <NButton
                    size="small"
                    secondary
                    :loading="updaterStore.checking"
                    @click="updaterStore.checkForUpdates({ silent: false })"
                  >
                    <template #icon><SvgIcon icon="lucide:refresh-cw" /></template>
                    {{ bi('检查更新', 'Check Update') }}
                  </NButton>
                </div>

                <!-- 更新内容（弹窗查看各版本日志） -->
                <div class="flex flex-wrap items-center justify-between gap-10px py-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">{{ bi('更新内容', "What's New") }}</div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('弹窗查看各版本功能更新记录', 'Browse release notes in a modal') }}
                    </div>
                  </div>
                  <NButton size="small" secondary @click="openChangelogModal">
                    <template #icon><SvgIcon icon="lucide:sparkles" /></template>
                    {{ bi('查看更新日志', 'View Changelog') }}
                  </NButton>
                </div>

                <div class="flex items-center justify-between gap-12px py-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('启动时自动检测更新', 'Auto-check on Launch') }}
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('仅查询版本号，不上传任何数据', 'Checks version only; zero data uploaded') }}
                    </div>
                  </div>
                  <NSwitch
                    :value="updaterStore.autoCheckEnabled"
                    size="small"
                    @update:value="v => updaterStore.setAutoCheckEnabled(v)"
                  />
                </div>

                <div class="flex items-center justify-between gap-12px py-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('国内镜像加速', 'CN Mirror') }}
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{ bi('通过国内镜像加速检查与下载更新', 'Accelerate update checks & downloads via mirror') }}
                    </div>
                  </div>
                  <NSwitch
                    :value="updaterStore.useMirror"
                    size="small"
                    @update:value="v => updaterStore.setUseMirror(v)"
                  />
                </div>

                <div class="flex flex-wrap items-center justify-between gap-10px py-12px">
                  <span class="text-13.5px font-medium text-[var(--sct-ink)]">
                    {{ bi('开源技术栈', 'Tech Stack') }}
                  </span>
                  <span class="font-mono text-12px text-[var(--sct-muted)]">
                    Vue 3 · Naive UI · FullCalendar · ECharts · Dexie · Tauri
                  </span>
                </div>

                <div class="flex flex-wrap items-center justify-between gap-10px pt-12px">
                  <div class="min-w-0 flex-1">
                    <div class="text-13.5px font-medium text-[var(--sct-ink)]">
                      {{ bi('演示数据维护', 'Demo Data') }}
                    </div>
                    <div v-if="showDetails" class="mt-2px text-11.5px text-[var(--sct-muted)]">
                      {{
                        bi(
                          '需输入确认文字，保留本地快照与内置模板',
                          'Requires confirmation; keeps snapshots & templates'
                        )
                      }}
                    </div>
                  </div>
                  <div class="flex flex-wrap gap-8px">
                    <NButton size="small" secondary :loading="resetting" @click="openDangerConfirm('reset')">
                      <template #icon><SvgIcon icon="lucide:rotate-ccw" /></template>
                      {{ bi('重置为演示种子', 'Reset Demo') }}
                    </NButton>
                    <NButton size="small" type="error" ghost @click="openDangerConfirm('clear')">
                      <template #icon><SvgIcon icon="lucide:trash-2" /></template>
                      {{ bi('清空业务数据', 'Clear All') }}
                    </NButton>
                  </div>
                </div>
              </div>
            </NCard>
          </template>
        </div>
      </section>

      <!-- 导出专属数据包 (.sctpack) 选择模块与口令弹窗 -->
      <NModal
        v-model:show="exportModalShow"
        preset="card"
        :title="exportMode === 'handover' ? '导出工作交接包 (.sctpack)' : '导出数据备份 (.sctpack)'"
        class="max-w-94vw w-540px"
        :mask-closable="false"
      >
        <div class="flex flex-col gap-12px">
          <div class="text-12px leading-relaxed text-[var(--sct-muted)]">
            请选择需要打包导出的模块分组；文件将自动采用 AES-256-GCM 封装为 `.sctpack`
            专属格式，防止被文本编辑器直接窥视。
          </div>

          <NCheckboxGroup v-model:value="exportCategories" class="flex flex-col gap-8px">
            <div
              v-for="cat in EXPORT_CATEGORY_OPTIONS"
              :key="cat.key"
              class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-9px"
            >
              <NCheckbox :value="cat.key">
                <span class="text-13px font-bold text-[var(--sct-ink)]">{{ cat.title }}</span>
              </NCheckbox>
              <div class="mt-4px pl-22px text-11px leading-relaxed text-[var(--sct-muted)]">{{ cat.desc }}</div>
            </div>
          </NCheckboxGroup>

          <div class="rounded-8px border border-[var(--sct-border)] p-10px">
            <div class="flex items-center justify-between">
              <div>
                <div class="text-13px font-semibold text-[var(--sct-ink)]">设置额外交接口令（可选）</div>
                <div class="text-11px text-[var(--sct-muted)]">
                  开启后，接任人导入时必须输入正确口令才能解包；不开启则仅使用内置加密封装，导入免输密码。
                </div>
              </div>
              <NSwitch v-model:value="exportUsePassphrase" size="small" />
            </div>
            <div v-if="exportUsePassphrase" class="mt-10px grid grid-cols-1 gap-8px sm:grid-cols-2">
              <NInput
                v-model:value="exportPassphrase"
                type="password"
                show-password-on="mousedown"
                size="small"
                placeholder="输入交接口令（至少 4 位）"
              />
              <NInput
                v-model:value="exportPassphraseConfirm"
                type="password"
                show-password-on="mousedown"
                size="small"
                placeholder="再次确认口令"
              />
            </div>
          </div>
        </div>

        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="exportModalShow = false">取消</NButton>
            <NButton
              size="small"
              type="primary"
              :loading="exportingPack"
              :disabled="!exportCategories.length"
              @click="confirmExportSctPack"
            >
              导出 .sctpack 文件
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 导入交接口令弹窗 -->
      <NModal
        v-model:show="passphraseModalShow"
        preset="card"
        title="输入数据包交接口令"
        class="max-w-94vw w-420px"
        :mask-closable="false"
      >
        <div class="flex flex-col gap-10px">
          <div class="text-12px text-[var(--sct-muted)]">
            文件
            <strong>{{ pendingImportFilename }}</strong>
            启用了交接口令加密，请输入口令以校验并预览内容：
          </div>
          <NInput
            v-model:value="importPassphrase"
            type="password"
            show-password-on="mousedown"
            placeholder="请输入交接口令"
            @keyup.enter="submitImportPassphrase"
          />
          <div v-if="passphraseError" class="text-12px text-[#dc2626]">{{ passphraseError }}</div>
        </div>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" :disabled="passphraseBusy" @click="passphraseModalShow = false">取消</NButton>
            <NButton size="small" type="primary" :loading="passphraseBusy" @click="submitImportPassphrase">
              解密并预览
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 导入前内容预览与按模块精准替换弹窗 -->
      <NModal
        v-model:show="importPreviewShow"
        preset="card"
        title="导入预览 · 确认替换模块"
        class="max-w-94vw w-540px"
        :mask-closable="false"
      >
        <div v-if="previewSummary" class="flex flex-col gap-12px">
          <NAlert v-if="previewSummary.isNewerSchema" type="warning" :show-icon="true">
            该数据包来自更高数据版本（Schema v{{
              previewSummary.schemaVersion
            }}），建议先升级三尺台后再导入，以免部分新字段丢失。
          </NAlert>
          <NDescriptions :column="2" size="small" label-placement="left" bordered>
            <NDescriptionsItem label="文件格式">{{ previewSummary.formatLabel }}</NDescriptionsItem>
            <NDescriptionsItem label="来源版本">{{ previewSummary.appVersion }}</NDescriptionsItem>
            <NDescriptionsItem label="支部名称">{{ previewSummary.branchName }}</NDescriptionsItem>
            <NDescriptionsItem label="导出时间">
              {{ previewSummary.exportedAt ? previewSummary.exportedAt.replace('T', ' ').slice(0, 19) : '—' }}
            </NDescriptionsItem>
          </NDescriptions>

          <div class="text-12px text-[var(--sct-muted)]">
            勾选需要导入的模块（仅替换所选模块，未勾选模块保持本机现状；导入前会自动创建一份自动快照）：
          </div>
          <NCheckboxGroup v-model:value="previewSelectedCats" class="flex flex-col gap-8px">
            <div
              v-if="previewSummary.categories.includes('core')"
              class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-8px"
            >
              <NCheckbox value="core">
                <span class="font-bold">核心党务台账</span>
              </NCheckbox>
              <div class="mt-4px pl-22px text-11px text-[var(--sct-muted)]">
                人员 {{ previewSummary.counts.members }} · 台历 {{ previewSummary.counts.calEvents }} · 党费
                {{ previewSummary.counts.feeRecords }} · 谈话 {{ previewSummary.counts.talks }} · 积分
                {{ previewSummary.counts.pointRecords }}
              </div>
            </div>
            <div
              v-if="previewSummary.categories.includes('library')"
              class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-8px"
            >
              <NCheckbox value="library">
                <span class="font-bold">材料库、资料库与流程图</span>
              </NCheckbox>
              <div class="mt-4px pl-22px text-11px text-[var(--sct-muted)]">
                材料模板 {{ previewSummary.counts.docTemplates }} 套 · 归档文档 {{ previewSummary.counts.docs }} 份
              </div>
            </div>
            <div
              v-if="previewSummary.categories.includes('preferences')"
              class="rounded-8px border border-[var(--sct-border)] bg-[var(--sct-soft)] px-12px py-8px"
            >
              <NCheckbox value="preferences">
                <span class="font-bold">个人界面与排版习惯</span>
              </NCheckbox>
              <div class="mt-4px pl-22px text-11px text-[var(--sct-muted)]">
                共 {{ previewSummary.counts.prefKeys }} 项主题/密度/缩放/看板与表格列宽配置
              </div>
            </div>
          </NCheckboxGroup>
        </div>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="importPreviewShow = false">取消</NButton>
            <NButton
              size="small"
              type="primary"
              :loading="applyingImport"
              :disabled="!previewSelectedCats.length"
              @click="confirmApplyImport"
            >
              确认导入所选模块
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 更改存储目录冲突处理弹窗 -->
      <NModal
        v-model:show="dirConflictModalShow"
        preset="card"
        title="目标目录已存在三尺台数据"
        class="max-w-94vw w-500px"
        :mask-closable="false"
      >
        <div v-if="pendingPickedDir" class="flex flex-col gap-12px text-13px">
          <div class="rounded-8px bg-[var(--sct-soft)] p-10px">
            <div class="break-all font-mono text-12px font-bold text-[var(--sct-ink)]">{{ pendingPickedDir.path }}</div>
            <div class="mt-4px text-12px text-[var(--sct-muted)]">
              支部：{{ pendingPickedDir.branchName || '未知' }} · 成员 {{ pendingPickedDir.memberCount }} 人 · 磁盘快照
              {{ pendingPickedDir.autoSnapshotCount + pendingPickedDir.manualSnapshotCount }} 份
            </div>
          </div>
          <div class="text-12px leading-relaxed text-[var(--sct-muted)]">
            请选择如何处理该目录中的已有数据：
            <ul class="my-4px pl-18px">
              <li>
                <strong>加载目标目录已有数据</strong>
                ：直接切换并载入该目录中的台账（适合换机或连接网盘同步目录）。
              </li>
              <li>
                <strong>用当前数据迁移覆盖</strong>
                ：将本机当前数据迁入该目录（原目录旧文件会自动留存一份保护备份）。
              </li>
            </ul>
          </div>
        </div>
        <template #footer>
          <div class="flex flex-wrap justify-end gap-8px">
            <NButton size="small" @click="dirConflictModalShow = false">取消</NButton>
            <NButton
              size="small"
              type="warning"
              secondary
              :loading="dirBusy"
              @click="applyDataDirChange('migrate', pendingPickedDir?.path)"
            >
              用当前数据迁移覆盖
            </NButton>
            <NButton
              size="small"
              type="primary"
              :loading="dirBusy"
              @click="applyDataDirChange('load_existing', pendingPickedDir?.path)"
            >
              加载目标目录已有数据
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 应用锁：启用设置 -->
      <NModal
        v-model:show="lockSetupShow"
        preset="card"
        title="启用应用锁"
        class="max-w-94vw w-460px"
        :mask-closable="false"
      >
        <NForm label-placement="left" label-width="96" size="small">
          <NFormItem label="锁屏密码" required>
            <NInput
              v-model:value="lockForm.pwd"
              type="password"
              show-password-on="mousedown"
              placeholder="至少 4 位"
              :maxlength="32"
            />
          </NFormItem>
          <NFormItem label="确认密码" required>
            <NInput v-model:value="lockForm.confirm" type="password" show-password-on="mousedown" :maxlength="32" />
          </NFormItem>
          <NFormItem label="找回问题" required>
            <NSelect v-model:value="lockForm.question" :options="questionOptions" />
          </NFormItem>
          <NFormItem v-if="lockForm.question === '__custom__'" label="自定义问题" required>
            <NInput v-model:value="lockForm.customQuestion" placeholder="输入自定义问题" />
          </NFormItem>
          <NFormItem label="密保答案" required>
            <NInput v-model:value="lockForm.answer" placeholder="答案（不区分首尾空格）" />
          </NFormItem>
          <NFormItem label="闲置锁定">
            <NSelect v-model:value="lockForm.idle" :options="IDLE_OPTIONS" size="small" class="w-full" />
          </NFormItem>
        </NForm>
        <div class="text-11.5px text-[var(--sct-muted)]">提示：请牢记密保答案，忘记密码时可用其重置解锁。</div>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="lockSetupShow = false">取消</NButton>
            <NButton size="small" type="primary" @click="handleLockSetup">启用</NButton>
          </div>
        </template>
      </NModal>

      <!-- 应用锁：关闭确认 -->
      <NModal
        v-model:show="lockDisableShow"
        preset="card"
        title="关闭应用锁"
        class="max-w-94vw w-420px"
        :mask-closable="false"
      >
        <NForm label-placement="left" label-width="84" size="small">
          <NFormItem label="当前密码" required>
            <NInput
              v-model:value="disablePwd"
              type="password"
              show-password-on="mousedown"
              @keyup.enter="handleLockDisable"
            />
          </NFormItem>
        </NForm>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="lockDisableShow = false">取消</NButton>
            <NButton size="small" type="primary" @click="handleLockDisable">确认关闭</NButton>
          </div>
        </template>
      </NModal>

      <!-- 应用锁：修改密码 -->
      <NModal
        v-model:show="lockPwdShow"
        preset="card"
        title="修改锁屏密码"
        class="max-w-94vw w-440px"
        :mask-closable="false"
      >
        <NForm label-placement="left" label-width="96" size="small">
          <NFormItem label="原密码" required>
            <NInput v-model:value="pwdForm.old" type="password" show-password-on="mousedown" />
          </NFormItem>
          <NFormItem label="新密码" required>
            <NInput
              v-model:value="pwdForm.new"
              type="password"
              show-password-on="mousedown"
              placeholder="至少 4 位"
              :maxlength="32"
            />
          </NFormItem>
          <NFormItem label="确认新密码" required>
            <NInput v-model:value="pwdForm.confirm" type="password" show-password-on="mousedown" :maxlength="32" />
          </NFormItem>
        </NForm>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="lockPwdShow = false">取消</NButton>
            <NButton size="small" type="primary" @click="handlePwdChange">保存</NButton>
          </div>
        </template>
      </NModal>

      <!-- 快照恢复：二次确认弹窗 -->
      <NModal
        v-model:show="restoreSnapModalShow"
        preset="card"
        :title="bi('确认恢复本地快照', 'Confirm Snapshot Restore')"
        class="max-w-94vw w-460px"
        :mask-closable="false"
      >
        <div class="flex flex-col gap-10px text-13px leading-relaxed">
          <NAlert type="warning" :show-icon="true">
            {{
              bi(
                '恢复快照将使用该历史版本的数据覆盖当前全部业务台账。恢复前系统会自动为当前数据生成一份自动快照，以防误操作。',
                'Restoring will overwrite all current workspace data with this snapshot. An automatic backup of your current state will be saved first.'
              )
            }}
          </NAlert>
          <div v-if="pendingRestoreSnap" class="rounded-8px bg-[var(--sct-soft)] px-12px py-10px">
            <div class="flex flex-wrap items-center gap-6px">
              <span class="font-mono font-bold">{{ pendingRestoreSnap.ts.replace('T', ' ').slice(0, 19) }}</span>
              <NTag size="tiny" :bordered="false" round>
                {{ pendingRestoreSnap.kind === 'manual' ? bi('手动快照', 'Manual') : bi('自动快照', 'Auto') }}
              </NTag>
              <span v-if="pendingRestoreSnap.label" class="snap-label-pill snap-label-pill--wrap">
                {{ pendingRestoreSnap.label }}
              </span>
            </div>
            <div class="mt-4px text-12px text-[var(--sct-muted)]">{{ pendingRestoreSnap.counts }}</div>
          </div>
        </div>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="restoreSnapModalShow = false">{{ bi('取消', 'Cancel') }}</NButton>
            <NButton size="small" type="warning" :loading="restoringSnap" @click="confirmRestoreSnapshot">
              {{ bi('确认恢复快照', 'Confirm Restore') }}
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 快照删除：二次确认弹窗 -->
      <NModal
        v-model:show="deleteSnapModalShow"
        preset="card"
        :title="bi('确认删除快照', 'Confirm Snapshot Deletion')"
        class="max-w-94vw w-440px"
        :mask-closable="false"
      >
        <div class="flex flex-col gap-10px text-13px leading-relaxed">
          <div>
            {{
              bi(
                '确定要永久删除以下本地快照吗？删除后将无法通过该快照恢复数据。',
                'Are you sure you want to permanently delete this local snapshot? This cannot be undone.'
              )
            }}
          </div>
          <div v-if="pendingDeleteSnap" class="rounded-8px bg-[var(--sct-soft)] px-12px py-10px">
            <div class="font-mono font-bold">{{ pendingDeleteSnap.ts.replace('T', ' ').slice(0, 19) }}</div>
            <div class="mt-2px text-12px text-[var(--sct-muted)]">{{ pendingDeleteSnap.counts }}</div>
          </div>
        </div>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="deleteSnapModalShow = false">{{ bi('取消', 'Cancel') }}</NButton>
            <NButton size="small" type="error" :loading="deletingSnap" @click="confirmDeleteSnapshot">
              {{ bi('确认删除', 'Confirm Delete') }}
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 重置演示种子 / 清空业务数据：严格二次确认弹窗 -->
      <NModal
        v-model:show="dangerModalShow"
        preset="card"
        :title="
          dangerAction === 'reset'
            ? bi('危险操作确认：重置为演示种子', 'Dangerous Action: Reset to Demo Seed')
            : bi('危险操作确认：清空全部业务数据', 'Dangerous Action: Clear All Business Data')
        "
        class="max-w-94vw w-520px"
        :mask-closable="false"
      >
        <div class="flex flex-col gap-12px text-13px leading-relaxed">
          <NAlert type="error" :show-icon="true">
            <template v-if="dangerAction === 'reset'">
              此操作将
              <strong>覆盖并清空当前全部业务数据</strong>
              ，还原为内置 22 人演示种子数据。若尚未导出 `.sctpack` 备份，当前录入的真实数据将无法找回。
            </template>
            <template v-else>
              此操作将
              <strong>永久清空当前全部成员、台历、三会一课、党员发展、党费、谈话与文档数据</strong>
              （保留本地备份快照与 14 套内置公文模板）。操作不可撤销！
            </template>
          </NAlert>
          <div class="text-12px text-[var(--sct-muted)]">为防止误操作，请在下方输入框中完整输入以下确认文字：</div>
          <div
            class="select-all rounded-6px border border-red-200 bg-red-50/70 px-12px py-8px text-13px font-semibold text-red-700 dark:border-red-900/60 dark:bg-red-950/30 dark:text-red-300"
          >
            {{ DANGER_CONFIRM_PHRASE }}
          </div>
          <NInput
            v-model:value="dangerInput"
            :placeholder="`请输入：${DANGER_CONFIRM_PHRASE}`"
            clearable
            @keyup.enter="confirmDangerAction"
          />
        </div>
        <template #footer>
          <div class="flex justify-end gap-8px">
            <NButton size="small" @click="dangerModalShow = false">{{ bi('取消', 'Cancel') }}</NButton>
            <NButton
              size="small"
              type="error"
              :disabled="!canConfirmDanger"
              :loading="dangerBusy"
              @click="confirmDangerAction"
            >
              {{ dangerAction === 'reset' ? bi('确认重置数据', 'Confirm Reset') : bi('确认清空数据', 'Confirm Clear') }}
            </NButton>
          </div>
        </template>
      </NModal>

      <!-- 更新内容弹窗（可左右翻阅全部历史版本） -->
      <NModal v-model:show="changelogModalShow" preset="card" :bordered="false" class="max-w-94vw w-540px">
        <ChangelogViewer in-modal :reset-trigger="changelogOpenSeq" @close="changelogModalShow = false" />
      </NModal>
    </div>
  </div>
</template>

<style scoped>
.settings-container {
  container-type: inline-size;
  width: 100%;
}

/* 整体居中布局：左侧轻量分类栏 + 右侧单列主内容居中留白，参考 macOS / Linear 设置页比例 */
.settings-shell {
  width: min(940px, 92%);
  margin: 0 auto;
  padding: 8px 0 32px;
  display: flex;
  flex-direction: row;
  align-items: flex-start;
  gap: 36px;
}

.settings-nav {
  width: 184px;
  flex-shrink: 0;
  position: sticky;
  top: 12px;
}

.settings-nav-list {
  display: flex;
  flex-direction: column;
  gap: 4px;
}

.settings-nav-footer {
  margin-top: 12px;
  padding: 10px 8px 0;
  border-top: 1px solid var(--sct-border);
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.settings-stage {
  flex: 1;
  min-width: 0;
  max-width: 720px;
}

.settings-nav-item {
  width: 100%;
}

.settings-nav-item--active {
  background: var(--sct-soft);
  color: var(--sct-ink);
}

.snap-label-pill {
  display: inline-block;
  min-width: 0;
  max-width: 100%;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  border-radius: 999px;
  padding: 1px 8px;
  font-size: 11px;
  line-height: 1.5;
  color: #15803d;
  background: rgba(22, 163, 74, 0.12);
}

.snap-label-pill--wrap {
  white-space: normal;
  word-break: break-all;
}

:global(.dark) .snap-label-pill {
  color: #86efac;
  background: rgba(34, 197, 94, 0.18);
}

/* 仅当内容区实际可用宽度 < 700px 时切换为顶部自动换行分类栏，避免侧栏展开时重叠遮挡 */
@container (max-width: 700px) {
  .settings-shell {
    width: 100%;
    flex-direction: column;
    gap: 16px;
  }

  .settings-nav {
    width: 100%;
    position: static;
  }

  .settings-nav-list {
    flex-direction: row;
    flex-wrap: wrap;
    gap: 6px;
  }

  .settings-nav-item {
    width: auto;
  }

  .settings-stage {
    width: 100%;
    max-width: 100%;
  }
}
</style>
