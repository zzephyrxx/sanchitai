<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import type { DropdownOption } from 'naive-ui';
import dayjs from 'dayjs';
import {
  createArchiveDir,
  emptyArchiveTrash,
  getArchiveInfo,
  getArchiveTree,
  importNativeFilesToArchive,
  isArchiveBackendAvailable,
  listArchiveDir,
  listArchiveTrash,
  listRecentArchive,
  moveArchiveItems,
  openArchiveInOs,
  renameArchiveItem,
  restoreArchiveTrash,
  searchArchive,
  trashArchiveItems,
  writeArchiveBlob
} from '@/utils/archive-bridge';
import type { ArchiveEntry, ArchiveInfo, ArchiveTreeNode, TrashEntry } from '@/utils/archive-bridge';
import {
  NEW_ARCHIVE_FILE_OPTIONS,
  createNewArchiveFileBlob,
  resolveNewArchiveFileName
} from '@/utils/archive-file-creator';
import type { NewArchiveFileKind } from '@/utils/archive-file-creator';
import {
  ARCHIVE_SOURCE_MODULE_META,
  baseNameOf,
  classifyArchiveEntry,
  formatFileSize,
  joinRelPath,
  parentRelPath,
  resolveCurrentPeriodMonthPaths,
  resolveMonthFolderName,
  resolvePeriodFolderName,
  resolveTaskFolderName,
  sanitizeArchiveSegment
} from '@/utils/archive-templates';
import { isMacPlatform } from '@/utils/desktop-bridge';
import { ELASTIC_SPRING_TRANSITION, applyElasticBounds, clampBounds, isOutOfBounds } from '@/utils/elastic-resize';
import { useWorkDataStore } from '@/store/modules/work-data';
import ArchiveMoveModal from './modules/archive-move-modal.vue';
import ArchivePreviewPane from './modules/archive-preview-pane.vue';
import ArchiveSettingsModal from './modules/archive-settings-modal.vue';
import ArchiveTreeNodeItem from './modules/archive-tree-node.vue';

defineOptions({ name: 'ArchivePage' });

type BrowseMode = 'folder' | 'recent' | 'search' | 'trash';
type ViewStyle = 'list' | 'grid';
type SortField = 'name' | 'modifiedAt' | 'size' | 'ext';

const PANE_WIDTHS_KEY = 'sct:archive-pane-widths:v1';
const SHOW_HIDDEN_KEY = 'sct:archive-show-hidden:v1';
const MIN_LEFT_WIDTH = 200;
const MAX_LEFT_WIDTH = 400;
const DEFAULT_LEFT_WIDTH = 236;
const MIN_RIGHT_WIDTH = 320;
const MAX_RIGHT_WIDTH = 560;
const DEFAULT_RIGHT_WIDTH = 352;
const MIN_CENTER_WIDTH = 360;
const ELASTIC_OVERDRAW_PX = 42;

const route = useRoute();
const router = useRouter();
const workStore = useWorkDataStore();

const osExplorerName = isMacPlatform ? '访达 (Finder)' : '资源管理器';

// ---------------- 左右分栏可拖拽宽度（支持橡皮筋阻尼 + 松手弹性回弹） ----------------
function loadSavedWidths(): { left: number; right: number } {
  try {
    const raw = localStorage.getItem(PANE_WIDTHS_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as { left?: number; right?: number };
      return {
        left:
          typeof parsed.left === 'number'
            ? clampBounds(parsed.left, MIN_LEFT_WIDTH, MAX_LEFT_WIDTH)
            : DEFAULT_LEFT_WIDTH,
        right:
          typeof parsed.right === 'number'
            ? clampBounds(parsed.right, MIN_RIGHT_WIDTH, MAX_RIGHT_WIDTH)
            : DEFAULT_RIGHT_WIDTH
      };
    }
  } catch {
    /* ignore */
  }
  return { left: DEFAULT_LEFT_WIDTH, right: DEFAULT_RIGHT_WIDTH };
}

function savePaneWidths(left: number, right: number) {
  try {
    localStorage.setItem(PANE_WIDTHS_KEY, JSON.stringify({ left, right }));
  } catch {
    /* ignore */
  }
}

const archiveShellRef = ref<HTMLElement | null>(null);
const initialWidths = loadSavedWidths();
const leftWidth = ref(initialWidths.left);
const rightWidth = ref(initialWidths.right);
const resizingSide = ref<'left' | 'right' | null>(null);
const bouncingSide = ref<'left' | 'right' | null>(null);
const overstretchedSide = ref<'left' | 'right' | null>(null);
let bounceTimer: ReturnType<typeof setTimeout> | null = null;
let shellResizeObserver: ResizeObserver | null = null;
let resizeStartX = 0;
let resizeOriginWidth = 0;
let activePointerId: number | null = null;

function getSafeMaxWidth(side: 'left' | 'right'): number {
  const shellW = archiveShellRef.value?.clientWidth ?? 0;
  if (side === 'left') {
    if (shellW <= 0) return MAX_LEFT_WIDTH;
    const rightSpace =
      showInspector.value && backendAvailable.value && browseMode.value !== 'trash' ? rightWidth.value : 0;
    return Math.max(MIN_LEFT_WIDTH, Math.min(MAX_LEFT_WIDTH, shellW - rightSpace - MIN_CENTER_WIDTH));
  }
  if (shellW <= 0) return MAX_RIGHT_WIDTH;
  return Math.max(MIN_RIGHT_WIDTH, Math.min(MAX_RIGHT_WIDTH, shellW - leftWidth.value - MIN_CENTER_WIDTH));
}

function triggerBounce(side: 'left' | 'right') {
  if (bounceTimer) clearTimeout(bounceTimer);
  bouncingSide.value = side;
  bounceTimer = setTimeout(() => {
    bouncingSide.value = null;
    bounceTimer = null;
  }, 310);
}

function clampWidthsToShell() {
  if (resizingSide.value) return;
  const shellW = archiveShellRef.value?.clientWidth ?? 0;
  if (shellW <= 0) return;
  const hasRight = showInspector.value && backendAvailable.value && browseMode.value !== 'trash';
  const maxRight = hasRight
    ? Math.max(MIN_RIGHT_WIDTH, Math.min(MAX_RIGHT_WIDTH, shellW - MIN_LEFT_WIDTH - MIN_CENTER_WIDTH))
    : MAX_RIGHT_WIDTH;
  if (hasRight && rightWidth.value > maxRight) {
    rightWidth.value = clampBounds(rightWidth.value, MIN_RIGHT_WIDTH, maxRight);
  }
  const rightSpace = hasRight ? rightWidth.value : 0;
  const maxLeft = Math.max(MIN_LEFT_WIDTH, Math.min(MAX_LEFT_WIDTH, shellW - rightSpace - MIN_CENTER_WIDTH));
  if (leftWidth.value > maxLeft) {
    leftWidth.value = clampBounds(leftWidth.value, MIN_LEFT_WIDTH, maxLeft);
  }
}

function onResizePointerMove(e: PointerEvent) {
  if (!resizingSide.value) return;
  if (activePointerId !== null && e.pointerId !== activePointerId) return;
  const dx = e.clientX - resizeStartX;
  if (resizingSide.value === 'left') {
    const raw = resizeOriginWidth + dx;
    const maxW = getSafeMaxWidth('left');
    leftWidth.value = applyElasticBounds(raw, MIN_LEFT_WIDTH, maxW, ELASTIC_OVERDRAW_PX);
    overstretchedSide.value = isOutOfBounds(raw, MIN_LEFT_WIDTH, maxW) ? 'left' : null;
  } else {
    const raw = resizeOriginWidth - dx;
    const maxW = getSafeMaxWidth('right');
    rightWidth.value = applyElasticBounds(raw, MIN_RIGHT_WIDTH, maxW, ELASTIC_OVERDRAW_PX);
    overstretchedSide.value = isOutOfBounds(raw, MIN_RIGHT_WIDTH, maxW) ? 'right' : null;
  }
}

function stopResize(e?: PointerEvent | Event) {
  if (!resizingSide.value) return;
  if (e && 'pointerId' in e && activePointerId !== null && (e as PointerEvent).pointerId !== activePointerId) return;
  const side = resizingSide.value;
  resizingSide.value = null;
  activePointerId = null;
  overstretchedSide.value = null;
  document.body.style.userSelect = '';
  document.body.style.cursor = '';
  window.removeEventListener('pointermove', onResizePointerMove);
  window.removeEventListener('pointerup', stopResize);
  window.removeEventListener('pointercancel', stopResize);
  window.removeEventListener('blur', stopResize);

  if (side === 'left') {
    const maxW = getSafeMaxWidth('left');
    if (isOutOfBounds(leftWidth.value, MIN_LEFT_WIDTH, maxW)) {
      triggerBounce('left');
      leftWidth.value = clampBounds(leftWidth.value, MIN_LEFT_WIDTH, maxW);
    }
  } else {
    const maxW = getSafeMaxWidth('right');
    if (isOutOfBounds(rightWidth.value, MIN_RIGHT_WIDTH, maxW)) {
      triggerBounce('right');
      rightWidth.value = clampBounds(rightWidth.value, MIN_RIGHT_WIDTH, maxW);
    }
  }
  savePaneWidths(leftWidth.value, rightWidth.value);
}

function startResize(side: 'left' | 'right', e: PointerEvent) {
  if (e.button !== 0) return;
  e.preventDefault();
  stopResize();
  if (bounceTimer) {
    clearTimeout(bounceTimer);
    bounceTimer = null;
  }
  bouncingSide.value = null;
  resizingSide.value = side;
  activePointerId = e.pointerId;
  resizeStartX = e.clientX;
  resizeOriginWidth = side === 'left' ? leftWidth.value : rightWidth.value;
  document.body.style.userSelect = 'none';
  document.body.style.cursor = 'col-resize';
  window.addEventListener('pointermove', onResizePointerMove);
  window.addEventListener('pointerup', stopResize);
  window.addEventListener('pointercancel', stopResize);
  window.addEventListener('blur', stopResize);
}

function readShowHiddenPref(): boolean {
  try {
    return localStorage.getItem(SHOW_HIDDEN_KEY) === '1';
  } catch {
    return false;
  }
}

function resetPaneWidth(side: 'left' | 'right') {
  triggerBounce(side);
  if (side === 'left') leftWidth.value = clampBounds(DEFAULT_LEFT_WIDTH, MIN_LEFT_WIDTH, getSafeMaxWidth('left'));
  else rightWidth.value = clampBounds(DEFAULT_RIGHT_WIDTH, MIN_RIGHT_WIDTH, getSafeMaxWidth('right'));
  savePaneWidths(leftWidth.value, rightWidth.value);
}

// ---------------- 核心状态 ----------------
const backendAvailable = ref(isArchiveBackendAvailable());
const archiveInfo = ref<ArchiveInfo | null>(null);
const folderTree = ref<ArchiveTreeNode[]>([]);
const expandedTreePaths = ref<Set<string>>(new Set());

const browseMode = ref<BrowseMode>('folder');
const currentPath = ref('');
const entries = ref<ArchiveEntry[]>([]);
const trashEntries = ref<TrashEntry[]>([]);
const loading = ref(false);
const searchInput = ref('');
const activeSearchQuery = ref('');

const viewStyle = ref<ViewStyle>('list');
const sortField = ref<SortField>('name');
const sortOrder = ref<'asc' | 'desc'>('asc');
const showInspector = ref(true);
const showHidden = ref(readShowHiddenPref());

// 选中状态（单选预览 + 多选批量操作）
const activeEntry = ref<ArchiveEntry | null>(null);
const selectedPaths = ref<Set<string>>(new Set());

// 导航历史栈（后退 / 前进）
const navHistory = ref<string[]>(['']);
const navIndex = ref(0);
const canGoBack = computed(() => browseMode.value === 'folder' && navIndex.value > 0);
const canGoForward = computed(() => browseMode.value === 'folder' && navIndex.value < navHistory.value.length - 1);
const canGoUp = computed(() => browseMode.value === 'folder' && Boolean(currentPath.value));

// 拖拽状态
const externalDragOver = ref(false);
const dragOverFolderPath = ref<string | null>(null);
const fileInputRef = ref<HTMLInputElement | null>(null);

// 弹窗状态
const settingsShow = ref(false);
const moveModalShow = ref(false);
const moveTargetPaths = ref<string[]>([]);

const mkdirModal = reactive({
  show: false,
  mode: 'normal' as 'normal' | 'task',
  name: '',
  taskDate: dayjs().format('YYYY-MM-DD'),
  taskKind: ''
});

const newFileModal = reactive({
  show: false,
  kind: 'docx-blank' as NewArchiveFileKind,
  name: '',
  creating: false
});

const renameModal = reactive({
  show: false,
  target: null as ArchiveEntry | null,
  newName: ''
});

// 右键菜单状态
const ctxMenu = reactive({
  show: false,
  x: 0,
  y: 0,
  entry: null as ArchiveEntry | null
});

// ---------------- 模板路径 & 用户置顶文件夹 ----------------
const currentPeriodName = computed(() => resolvePeriodFolderName(dayjs(), workStore.archiveTemplateConfig));
const currentMonthName = computed(() => resolveMonthFolderName(dayjs(), workStore.archiveTemplateConfig));
const currentMonthRelPath = computed(() => joinRelPath(currentPeriodName.value, currentMonthName.value));

const pinnedFolders = computed(() => workStore.archiveTemplateConfig.pinnedFolders ?? []);
const pinnedPathSet = computed(() => new Set(pinnedFolders.value));

const activeNewFileOption = computed(
  () => NEW_ARCHIVE_FILE_OPTIONS.find(o => o.kind === newFileModal.kind) ?? NEW_ARCHIVE_FILE_OPTIONS[0]
);

const newFilePreviewName = computed(() => resolveNewArchiveFileName(newFileModal.name, newFileModal.kind).fileName);

const breadcrumbs = computed(() => {
  const parts = currentPath.value ? currentPath.value.split('/').filter(Boolean) : [];
  const list: Array<{ label: string; relPath: string }> = [{ label: '档案柜', relPath: '' }];
  let acc = '';
  for (const part of parts) {
    acc = acc ? `${acc}/${part}` : part;
    list.push({ label: part, relPath: acc });
  }
  return list;
});

// ---------------- 排序后的展示列表（置顶文件夹在当前目录顶部优先） ----------------
const sortedEntries = computed(() => {
  const list = [...entries.value];
  const dir = sortOrder.value === 'asc' ? 1 : -1;
  const pinned = pinnedPathSet.value;
  list.sort((a, b) => {
    if (a.isDir !== b.isDir) return a.isDir ? -1 : 1;
    if (a.isDir && b.isDir && browseMode.value === 'folder') {
      const aPinned = pinned.has(a.relPath);
      const bPinned = pinned.has(b.relPath);
      if (aPinned !== bPinned) return aPinned ? -1 : 1;
    }
    switch (sortField.value) {
      case 'modifiedAt':
        return (a.modifiedAt - b.modifiedAt) * dir;
      case 'size':
        return (a.size - b.size) * dir;
      case 'ext':
        return a.ext.localeCompare(b.ext) * dir || a.name.localeCompare(b.name, 'zh-Hans-CN');
      default:
        return a.name.localeCompare(b.name, 'zh-Hans-CN') * dir;
    }
  });
  return list;
});

const sortOptions = [
  { label: '按名称', value: 'name' },
  { label: '按修改时间', value: 'modifiedAt' },
  { label: '按大小', value: 'size' },
  { label: '按类型', value: 'ext' }
];

const effectiveTargetDir = computed(() =>
  browseMode.value === 'folder' ? currentPath.value : currentMonthRelPath.value
);

// ---------------- 数据加载 ----------------
let treeReqSeq = 0;
let viewReqSeq = 0;
let searchTimer: ReturnType<typeof setTimeout> | null = null;

function clearPendingSearchTimer() {
  if (searchTimer) {
    clearTimeout(searchTimer);
    searchTimer = null;
  }
}

function findTreeNodeByPath(nodes: ArchiveTreeNode[], target: string): ArchiveTreeNode | null {
  for (const node of nodes) {
    if (node.relPath === target) return node;
    if (node.children?.length) {
      const hit = findTreeNodeByPath(node.children, target);
      if (hit) return hit;
    }
  }
  return null;
}

function replaceTreeNodeChildren(
  nodes: ArchiveTreeNode[],
  target: string,
  children: ArchiveTreeNode[]
): ArchiveTreeNode[] {
  return nodes.map(node => {
    if (node.relPath === target) {
      return { ...node, children, hasChildren: children.length > 0 };
    }
    if (node.children?.length) {
      return { ...node, children: replaceTreeNodeChildren(node.children, target, children) };
    }
    return node;
  });
}

async function refreshMetaAndTree() {
  if (!backendAvailable.value) return;
  treeReqSeq += 1;
  const seq = treeReqSeq;
  try {
    const [info, tree] = await Promise.all([getArchiveInfo(), getArchiveTree('', 4, showHidden.value)]);
    if (seq !== treeReqSeq) return;
    archiveInfo.value = info;
    folderTree.value = tree;
    if (tree.some(n => n.relPath === currentPeriodName.value)) {
      expandedTreePaths.value = new Set([...expandedTreePaths.value, currentPeriodName.value]);
    }
  } catch (err) {
    if (seq === treeReqSeq) {
      window.$message?.error(`加载档案柜信息失败：${(err as Error).message}`);
    }
  }
}

function expandAncestors(relPath: string) {
  if (!relPath) return;
  const parts = relPath.split('/').filter(Boolean);
  const next = new Set(expandedTreePaths.value);
  let acc = '';
  for (const p of parts) {
    acc = acc ? `${acc}/${p}` : p;
    next.add(acc);
  }
  expandedTreePaths.value = next;
}

async function loadFolder(relPath: string, pushHistory = true) {
  backendAvailable.value = isArchiveBackendAvailable();
  if (!backendAvailable.value) return;

  clearPendingSearchTimer();
  viewReqSeq += 1;
  const seq = viewReqSeq;

  const clean = joinRelPath(relPath);
  browseMode.value = 'folder';
  activeSearchQuery.value = '';
  searchInput.value = '';
  currentPath.value = clean;
  selectedPaths.value = new Set();
  expandAncestors(clean);

  if (pushHistory && navHistory.value[navIndex.value] !== clean) {
    const nextHist = navHistory.value.slice(0, navIndex.value + 1);
    nextHist.push(clean);
    navHistory.value = nextHist;
    navIndex.value = nextHist.length - 1;
  }

  loading.value = true;
  try {
    const list = await listArchiveDir(clean, showHidden.value);
    if (seq !== viewReqSeq) return;
    entries.value = list;
    if (activeEntry.value) {
      activeEntry.value = entries.value.find(e => e.relPath === activeEntry.value?.relPath) ?? null;
    }
  } catch (err) {
    if (seq !== viewReqSeq) return;
    const msg = (err as Error).message || '';
    if (clean && /路径不存在|not found/i.test(msg)) {
      window.$message?.warning(`目录「${clean}」不存在，已返回根目录`);
      await loadFolder('', false);
    } else {
      window.$message?.error(`读取目录失败：${msg || '请稍后重试'}`);
    }
  } finally {
    if (seq === viewReqSeq) {
      loading.value = false;
    }
  }
}

async function openRecentView() {
  if (!backendAvailable.value) return;
  clearPendingSearchTimer();
  viewReqSeq += 1;
  const seq = viewReqSeq;
  browseMode.value = 'recent';
  selectedPaths.value = new Set();
  activeEntry.value = null;
  loading.value = true;
  try {
    const list = await listRecentArchive(40, showHidden.value);
    if (seq !== viewReqSeq) return;
    entries.value = list;
  } catch (err) {
    if (seq === viewReqSeq) {
      window.$message?.error(`加载最近归档失败：${(err as Error).message}`);
    }
  } finally {
    if (seq === viewReqSeq) {
      loading.value = false;
    }
  }
}

async function openTrashView() {
  if (!backendAvailable.value) return;
  clearPendingSearchTimer();
  viewReqSeq += 1;
  const seq = viewReqSeq;
  browseMode.value = 'trash';
  selectedPaths.value = new Set();
  activeEntry.value = null;
  loading.value = true;
  try {
    const list = await listArchiveTrash();
    if (seq !== viewReqSeq) return;
    trashEntries.value = list;
  } catch (err) {
    if (seq === viewReqSeq) {
      window.$message?.error(`加载回收站失败：${(err as Error).message}`);
    }
  } finally {
    if (seq === viewReqSeq) {
      loading.value = false;
    }
  }
}

function handleSearchInput(val: string) {
  searchInput.value = val;
  clearPendingSearchTimer();
  const q = val.trim();
  if (!q) {
    if (browseMode.value === 'search') {
      void loadFolder(currentPath.value, false);
    }
    return;
  }
  searchTimer = setTimeout(() => {
    void runSearch(q);
  }, 260);
}

async function runSearch(query: string) {
  if (!backendAvailable.value || !query.trim()) return;
  clearPendingSearchTimer();
  viewReqSeq += 1;
  const seq = viewReqSeq;
  browseMode.value = 'search';
  activeSearchQuery.value = query.trim();
  selectedPaths.value = new Set();
  activeEntry.value = null;
  loading.value = true;
  try {
    const list = await searchArchive(activeSearchQuery.value, '', 120, showHidden.value);
    if (seq !== viewReqSeq) return;
    entries.value = list;
  } catch (err) {
    if (seq === viewReqSeq) {
      window.$message?.error(`搜索失败：${(err as Error).message}`);
    }
  } finally {
    if (seq === viewReqSeq) {
      loading.value = false;
    }
  }
}

async function refreshCurrentView() {
  await refreshMetaAndTree();
  if (browseMode.value === 'trash') {
    await openTrashView();
  } else if (browseMode.value === 'recent') {
    await openRecentView();
  } else if (browseMode.value === 'search' && activeSearchQuery.value) {
    await runSearch(activeSearchQuery.value);
  } else {
    await loadFolder(currentPath.value, false);
  }
}

function toggleShowHidden() {
  showHidden.value = !showHidden.value;
  try {
    localStorage.setItem(SHOW_HIDDEN_KEY, showHidden.value ? '1' : '0');
  } catch {
    /* ignore */
  }
  window.$message?.info(showHidden.value ? '已显示隐藏文件与文件夹' : '已隐藏系统与点号开头的隐藏文件');
  void refreshCurrentView();
}

async function handleTogglePin(relPath: string) {
  try {
    const nowPinned = await workStore.toggleArchivePinnedFolder(relPath);
    const label = baseNameOf(relPath) || relPath;
    window.$message?.success(nowPinned ? `已置顶「${label}」` : `已取消置顶「${label}」`);
  } catch (err) {
    window.$message?.error(`更新置顶状态失败：${(err as Error).message}`);
  }
}

function goBack() {
  if (!canGoBack.value) return;
  navIndex.value -= 1;
  void loadFolder(navHistory.value[navIndex.value], false);
}

function goForward() {
  if (!canGoForward.value) return;
  navIndex.value += 1;
  void loadFolder(navHistory.value[navIndex.value], false);
}

function goUp() {
  if (!canGoUp.value) return;
  void loadFolder(parentRelPath(currentPath.value), true);
}

async function toggleTreeExpand(relPath: string) {
  const next = new Set(expandedTreePaths.value);
  const willExpand = !next.has(relPath);
  if (willExpand) next.add(relPath);
  else next.delete(relPath);
  expandedTreePaths.value = next;

  if (willExpand && backendAvailable.value) {
    const node = findTreeNodeByPath(folderTree.value, relPath);
    if (node && node.hasChildren && node.children.length === 0) {
      try {
        const sub = await getArchiveTree(relPath, 3, showHidden.value);
        folderTree.value = replaceTreeNodeChildren(folderTree.value, relPath, sub);
      } catch {
        /* ignore */
      }
    }
  }
}

// ---------------- 选择与条目交互 ----------------
function toggleSelectPath(relPath: string, checked: boolean) {
  const next = new Set(selectedPaths.value);
  if (checked) next.add(relPath);
  else next.delete(relPath);
  selectedPaths.value = next;
}

const isAllSelected = computed(
  () => sortedEntries.value.length > 0 && selectedPaths.value.size === sortedEntries.value.length
);

function toggleSelectAll() {
  if (isAllSelected.value) {
    selectedPaths.value = new Set();
  } else {
    selectedPaths.value = new Set(sortedEntries.value.map(e => e.relPath));
  }
}

function handleSelectEntry(entry: ArchiveEntry) {
  activeEntry.value = entry;
}

async function handleDoubleClickEntry(entry: ArchiveEntry) {
  if (entry.isDir) {
    await loadFolder(entry.relPath, true);
    return;
  }
  try {
    await openArchiveInOs(entry.relPath, false);
  } catch (err) {
    window.$message?.error(`打开文件失败：${(err as Error).message}`);
  }
}

// ---------------- 新建常见文件 ----------------
function openNewFileModal(kind: NewArchiveFileKind = 'docx-blank') {
  newFileModal.kind = kind;
  newFileModal.name = '';
  newFileModal.creating = false;
  newFileModal.show = true;
}

async function confirmCreateFile() {
  if (newFileModal.creating || !backendAvailable.value) return;
  newFileModal.creating = true;
  try {
    const { fileName, stem } = resolveNewArchiveFileName(newFileModal.name, newFileModal.kind);
    const blob = await createNewArchiveFileBlob(newFileModal.kind, stem, workStore.branchName);
    const baseDir = browseMode.value === 'folder' ? currentPath.value : currentMonthRelPath.value;
    const created = await writeArchiveBlob(joinRelPath(baseDir, fileName), blob, 'rename');
    await workStore.upsertArchiveLink({
      relPath: created.relPath,
      sourceModule: 'manual',
      eventDate: dayjs().format('YYYY-MM-DD')
    });
    newFileModal.show = false;
    window.$message?.success(`已新建文件「${created.name}」`);
    await refreshMetaAndTree();
    await loadFolder(baseDir, false);
    activeEntry.value = entries.value.find(e => e.relPath === created.relPath) ?? created;
    showInspector.value = true;
  } catch (err) {
    window.$message?.error(`新建文件失败：${(err as Error).message}`);
  } finally {
    newFileModal.creating = false;
  }
}

// ---------------- 新建文件夹 / 初始化本学期 ----------------
function openMkdirModal(mode: 'normal' | 'task') {
  mkdirModal.mode = mode;
  mkdirModal.name = '';
  mkdirModal.taskDate = dayjs().format('YYYY-MM-DD');
  mkdirModal.taskKind = '';
  mkdirModal.show = true;
}

async function confirmCreateFolder() {
  const raw = mkdirModal.name.trim();
  if (!raw) {
    window.$message?.warning('请输入文件夹名称');
    return;
  }
  const folderName =
    mkdirModal.mode === 'task'
      ? resolveTaskFolderName(
          { date: mkdirModal.taskDate, kind: mkdirModal.taskKind, title: raw },
          workStore.archiveTemplateConfig
        )
      : sanitizeArchiveSegment(raw);
  if (!folderName) {
    window.$message?.warning('文件夹名称包含非法字符');
    return;
  }
  const baseDir = browseMode.value === 'folder' ? currentPath.value : currentMonthRelPath.value;
  try {
    const created = await createArchiveDir(joinRelPath(baseDir, folderName));
    mkdirModal.show = false;
    window.$message?.success(`已新建文件夹「${created.name}」`);
    await refreshMetaAndTree();
    await loadFolder(baseDir, false);
  } catch (err) {
    window.$message?.error(`新建文件夹失败：${(err as Error).message}`);
  }
}

async function quickInitCurrentSemester() {
  if (!backendAvailable.value) return;
  try {
    const { periodDir, monthDirs } = resolveCurrentPeriodMonthPaths(dayjs(), workStore.archiveTemplateConfig);
    for (const dir of monthDirs) {
      await createArchiveDir(dir);
    }
    window.$message?.success(`已生成「${periodDir}」的 ${monthDirs.length} 个月度工作目录`);
    await refreshMetaAndTree();
    await loadFolder(periodDir, true);
  } catch (err) {
    window.$message?.error(`初始化失败：${(err as Error).message}`);
  }
}

function confirmInitCurrentSemester() {
  if (!backendAvailable.value) return;
  const { periodDir, monthDirs } = resolveCurrentPeriodMonthPaths(dayjs(), workStore.archiveTemplateConfig);
  const content = `确定按当前目录模板初始化「${periodDir}」吗？将在档案柜根目录补齐 ${monthDirs.length} 个月度工作文件夹，已存在的文件夹与文件不受影响。`;
  if (window.$dialog) {
    window.$dialog.info({
      title: '确认初始化本学期目录',
      content,
      positiveText: '确认初始化',
      negativeText: '取消',
      onPositiveClick: () => quickInitCurrentSemester()
    });
  } else {
    void quickInitCurrentSemester();
  }
}

// ---------------- 导入本地文件 ----------------
async function handleImportNative() {
  if (!backendAvailable.value) return;
  const destDir = browseMode.value === 'folder' ? currentPath.value : currentMonthRelPath.value;
  try {
    const imported = await importNativeFilesToArchive(destDir);
    if (!imported.length) return;
    for (const item of imported) {
      await workStore.upsertArchiveLink({
        relPath: item.relPath,
        sourceModule: 'manual',
        eventDate: dayjs().format('YYYY-MM-DD')
      });
    }
    window.$message?.success(`已导入 ${imported.length} 个文件到档案柜`);
    await refreshMetaAndTree();
    await loadFolder(destDir, false);
  } catch (err) {
    window.$message?.error(`导入文件失败：${(err as Error).message}`);
  }
}

async function handleImportBrowserFiles(files: FileList | File[]) {
  if (!backendAvailable.value) return;
  const list = Array.from(files);
  if (!list.length) return;
  const destDir = browseMode.value === 'folder' ? currentPath.value : currentMonthRelPath.value;
  let okCount = 0;
  for (const file of list) {
    const safeName = sanitizeArchiveSegment(file.name);
    if (!safeName) continue;
    try {
      const saved = await writeArchiveBlob(joinRelPath(destDir, safeName), file, 'rename');
      await workStore.upsertArchiveLink({
        relPath: saved.relPath,
        sourceModule: 'manual',
        eventDate: dayjs().format('YYYY-MM-DD')
      });
      okCount += 1;
    } catch (err) {
      window.$message?.error(`导入「${file.name}」失败：${(err as Error).message}`);
    }
  }
  if (okCount > 0) {
    window.$message?.success(`已导入 ${okCount} 个文件`);
    await refreshMetaAndTree();
    await loadFolder(destDir, false);
  }
}

function onBrowserFileInputChange(e: Event) {
  const input = e.target as HTMLInputElement;
  if (input.files?.length) {
    void handleImportBrowserFiles(input.files);
  }
  input.value = '';
}

// ---------------- 重命名 / 移动 / 回收站（删除二次确认） ----------------
function openRenameModal(entry: ArchiveEntry) {
  renameModal.target = entry;
  renameModal.newName = entry.name;
  renameModal.show = true;
}

async function confirmRename() {
  const target = renameModal.target;
  const nextName = renameModal.newName.trim();
  if (!target || !nextName) return;
  try {
    const res = await renameArchiveItem(target.relPath, nextName);
    await workStore.remapArchiveLinkPaths([{ from: res.oldRelPath, to: res.newRelPath }]);
    renameModal.show = false;
    window.$message?.success(`已重命名为「${res.entry.name}」`);
    activeEntry.value = res.entry;
    await refreshCurrentView();
  } catch (err) {
    window.$message?.error(`重命名失败：${(err as Error).message}`);
  }
}

const TRASH_META_STASH_KEY = 'sct:archive:trash-meta-stash:v1';

interface TrashedMetaStashItem {
  originalRelPath: string;
  links: Sct.ArchiveFileLink[];
  pinned: string[];
}

function readTrashMetaStash(): Record<string, TrashedMetaStashItem> {
  try {
    const raw = localStorage.getItem(TRASH_META_STASH_KEY);
    if (!raw) return {};
    const parsed = JSON.parse(raw) as Record<string, TrashedMetaStashItem>;
    return parsed && typeof parsed === 'object' ? parsed : {};
  } catch {
    return {};
  }
}

function writeTrashMetaStash(map: Record<string, TrashedMetaStashItem>) {
  try {
    localStorage.setItem(TRASH_META_STASH_KEY, JSON.stringify(map));
  } catch {
    /* ignore */
  }
}

function pruneNestedPaths(paths: string[]): string[] {
  const cleaned = Array.from(new Set(paths.map(p => joinRelPath(p)).filter(Boolean)));
  cleaned.sort((a, b) => a.split('/').length - b.split('/').length || a.length - b.length);
  const kept: string[] = [];
  for (const p of cleaned) {
    if (!kept.some(anc => p === anc || p.startsWith(`${anc}/`))) {
      kept.push(p);
    }
  }
  return kept;
}

const trashBusy = ref(false);

function openMoveModalFor(paths: string[]) {
  const pruned = pruneNestedPaths(paths);
  if (!pruned.length) return;
  moveTargetPaths.value = pruned;
  moveModalShow.value = true;
}

async function executeMove(srcPaths: string[], destDir: string) {
  const cleanDest = joinRelPath(destDir);
  const pruned = pruneNestedPaths(srcPaths);
  if (!pruned.length) return;
  if (pruned.some(src => cleanDest === src || cleanDest.startsWith(`${src}/`))) {
    window.$message?.warning('不能移动到自身或其子文件夹中');
    return;
  }
  const effective = pruned.filter(src => parentRelPath(src) !== cleanDest);
  if (!effective.length) return;
  try {
    const moved = await moveArchiveItems(effective, cleanDest);
    if (moved.length > 0) {
      await workStore.remapArchiveLinkPaths(moved);
      window.$message?.success(`已移动 ${moved.length} 项到「${cleanDest || '根目录'}」`);
      selectedPaths.value = new Set();
      await refreshCurrentView();
    }
  } catch (err) {
    window.$message?.error(`移动失败：${(err as Error).message}`);
  }
}

async function executeTrash(relPaths: string[]) {
  const pruned = pruneNestedPaths(relPaths);
  if (!pruned.length || trashBusy.value) return;
  trashBusy.value = true;
  try {
    const existingLinks = workStore.archiveLinks;
    const existingPinned = workStore.archiveTemplateConfig.pinnedFolders ?? [];
    const trashed = await trashArchiveItems(pruned);
    if (trashed.length > 0) {
      const stash = readTrashMetaStash();
      for (const item of trashed) {
        const orig = joinRelPath(item.originalRelPath);
        const matchedLinks = existingLinks.filter(l => l.relPath === orig || l.relPath.startsWith(`${orig}/`));
        const matchedPinned = existingPinned.filter(p => p === orig || p.startsWith(`${orig}/`));
        if (matchedLinks.length > 0 || matchedPinned.length > 0) {
          stash[item.id] = { originalRelPath: orig, links: matchedLinks, pinned: matchedPinned };
        }
      }
      writeTrashMetaStash(stash);
      await workStore.removeArchiveLinksByPaths(trashed.map(t => t.originalRelPath));
    }
    window.$message?.success(`已移入回收站（${trashed.length} 项），可随时前往回收站还原`);
    selectedPaths.value = new Set();
    if (
      activeEntry.value &&
      pruned.some(p => activeEntry.value!.relPath === p || activeEntry.value!.relPath.startsWith(`${p}/`))
    ) {
      activeEntry.value = null;
    }
    await refreshCurrentView();
  } catch (err) {
    window.$message?.error(`移入回收站失败：${(err as Error).message}`);
  } finally {
    trashBusy.value = false;
  }
}

function confirmTrash(relPaths: string[]) {
  const pruned = pruneNestedPaths(relPaths);
  if (!pruned.length) return;
  const names = pruned.map(p => baseNameOf(p) || p);
  const content =
    names.length === 1
      ? `确定将「${names[0]}」移入档案回收站吗？移入后仍可在左侧回收站随时还原。`
      : `确定将选中的 ${names.length} 项（${names.slice(0, 3).join('、')}${names.length > 3 ? ' 等' : ''}）移入档案回收站吗？移入后仍可在回收站还原。`;

  if (window.$dialog) {
    window.$dialog.warning({
      title: '确认移入回收站',
      content,
      positiveText: '确认移入回收站',
      negativeText: '取消',
      onPositiveClick: () => executeTrash(pruned)
    });
  } else {
    void executeTrash(pruned);
  }
}

async function handleRestoreTrash(ids: string[]) {
  if (!ids.length || trashBusy.value) return;
  trashBusy.value = true;
  try {
    const restored = await restoreArchiveTrash(ids);
    if (restored.length === 0) {
      window.$message?.warning('未找到可还原的回收站条目');
    } else {
      const stash = readTrashMetaStash();
      const restoredByFrom = new Map(restored.map(r => [joinRelPath(r.from), joinRelPath(r.to)]));
      const linksToRestore: Omit<Sct.ArchiveFileLink, 'updatedAt'>[] = [];
      const pinsToRestore: string[] = [];
      for (const id of ids) {
        const entry = stash[id];
        if (!entry) continue;
        const orig = joinRelPath(entry.originalRelPath);
        const finalDest = restoredByFrom.get(orig) ?? orig;
        for (const l of entry.links) {
          const nextPath =
            l.relPath === orig
              ? finalDest
              : l.relPath.startsWith(`${orig}/`)
                ? `${finalDest}${l.relPath.slice(orig.length)}`
                : l.relPath;
          linksToRestore.push({ ...l, relPath: nextPath });
        }
        for (const p of entry.pinned) {
          const nextPin = p === orig ? finalDest : p.startsWith(`${orig}/`) ? `${finalDest}${p.slice(orig.length)}` : p;
          pinsToRestore.push(nextPin);
        }
        delete stash[id];
      }
      writeTrashMetaStash(stash);
      for (const link of linksToRestore) {
        await workStore.upsertArchiveLink(link).catch(() => {});
      }
      if (pinsToRestore.length > 0) {
        const currentPinned = new Set(workStore.archiveTemplateConfig.pinnedFolders ?? []);
        let changed = false;
        for (const p of pinsToRestore) {
          if (!currentPinned.has(p)) {
            currentPinned.add(p);
            changed = true;
          }
        }
        if (changed) {
          await workStore
            .saveArchiveTemplateConfig({
              ...workStore.archiveTemplateConfig,
              pinnedFolders: Array.from(currentPinned)
            })
            .catch(() => {});
        }
      }
      window.$message?.success(`已还原 ${restored.length} 项到原目录`);
    }
    await refreshCurrentView();
  } catch (err) {
    window.$message?.error(`还原失败：${(err as Error).message}`);
  } finally {
    trashBusy.value = false;
  }
}

async function handleEmptyTrash(ids?: string[]) {
  if (trashBusy.value) return;
  if (Array.isArray(ids) && ids.length === 0) return;
  trashBusy.value = true;
  try {
    const count = await emptyArchiveTrash(ids);
    const stash = readTrashMetaStash();
    if (!ids) {
      writeTrashMetaStash({});
    } else {
      for (const id of ids) {
        delete stash[id];
      }
      writeTrashMetaStash(stash);
    }
    window.$message?.success(`已彻底清理 ${count} 项`);
    await refreshCurrentView();
  } catch (err) {
    window.$message?.error(`清理回收站失败：${(err as Error).message}`);
  } finally {
    trashBusy.value = false;
  }
}

async function handleOpenCurrentInOs() {
  try {
    const target = browseMode.value === 'folder' ? currentPath.value : '';
    await openArchiveInOs(target, false);
  } catch (err) {
    window.$message?.error(`打开系统文件管理器失败：${(err as Error).message}`);
  }
}

async function handlePreviewFileSaved(saved: ArchiveEntry) {
  await refreshCurrentView();
  activeEntry.value = entries.value.find(e => e.relPath === saved.relPath) ?? saved;
}

// ---------------- 内部条目拖拽 & 外部文件拖入 ----------------
function onEntryDragStart(e: DragEvent, entry: ArchiveEntry) {
  const paths = selectedPaths.value.has(entry.relPath) ? Array.from(selectedPaths.value) : [entry.relPath];
  e.dataTransfer?.setData('application/x-sct-archive-paths', JSON.stringify(paths));
  if (e.dataTransfer) {
    e.dataTransfer.effectAllowed = 'move';
  }
}

function onFolderDragOver(e: DragEvent, folderRelPath: string) {
  if (!e.dataTransfer?.types.includes('application/x-sct-archive-paths')) return;
  e.preventDefault();
  if (e.dataTransfer) e.dataTransfer.dropEffect = 'move';
  dragOverFolderPath.value = folderRelPath;
}

function onFolderDragLeave(folderRelPath: string) {
  if (dragOverFolderPath.value === folderRelPath) {
    dragOverFolderPath.value = null;
  }
}

function onFolderDrop(e: DragEvent, folderRelPath: string) {
  dragOverFolderPath.value = null;
  const raw = e.dataTransfer?.getData('application/x-sct-archive-paths');
  if (!raw) return;
  e.preventDefault();
  e.stopPropagation();
  try {
    const paths = JSON.parse(raw) as string[];
    const cleanTarget = joinRelPath(folderRelPath);
    if (Array.isArray(paths) && paths.length > 0) {
      if (paths.some(p => cleanTarget === joinRelPath(p) || cleanTarget.startsWith(`${joinRelPath(p)}/`))) {
        window.$message?.warning('不能移动到自身或其子文件夹中');
        return;
      }
      void executeMove(paths, cleanTarget);
    }
  } catch {
    /* ignore */
  }
}

function onCanvasDragOver(e: DragEvent) {
  if (browseMode.value === 'trash') return;
  if (e.dataTransfer?.types.includes('Files')) {
    e.preventDefault();
    externalDragOver.value = true;
  }
}

function onCanvasDragLeave(e: DragEvent) {
  const cur = e.currentTarget as HTMLElement | null;
  const related = e.relatedTarget as Node | null;
  if (cur && related && cur.contains(related)) return;
  externalDragOver.value = false;
}

function onCanvasDrop(e: DragEvent) {
  externalDragOver.value = false;
  if (browseMode.value === 'trash') return;
  if (e.dataTransfer?.files?.length) {
    e.preventDefault();
    void handleImportBrowserFiles(e.dataTransfer.files);
  }
}

// ---------------- 右键菜单 ----------------
const contextMenuOptions = computed<DropdownOption[]>(() => {
  const target = ctxMenu.entry;
  if (!target) return [];
  const isPinned = target.isDir && pinnedPathSet.value.has(target.relPath);
  return [
    { label: target.isDir ? '打开文件夹' : '用系统默认应用打开', key: 'open' },
    ...(target.isDir
      ? [{ label: isPinned ? '取消置顶' : '置顶文件夹', key: 'pin' }]
      : [{ label: '在右侧快速预览', key: 'preview' }]),
    { label: `在${osExplorerName}中显示`, key: 'reveal' },
    { type: 'divider', key: 'd1' },
    { label: '重命名 (F2)', key: 'rename' },
    { label: '移动到…', key: 'move' },
    { type: 'divider', key: 'd2' },
    { label: '移入回收站', key: 'trash' }
  ];
});

function openContextMenu(e: MouseEvent, entry: ArchiveEntry) {
  e.preventDefault();
  activeEntry.value = entry;
  ctxMenu.entry = entry;
  ctxMenu.x = e.clientX;
  ctxMenu.y = e.clientY;
  ctxMenu.show = true;
}

function handleContextMenuSelect(key: string) {
  const target = ctxMenu.entry;
  ctxMenu.show = false;
  if (!target) return;
  switch (key) {
    case 'open':
      void handleDoubleClickEntry(target);
      break;
    case 'pin':
      void handleTogglePin(target.relPath);
      break;
    case 'preview':
      activeEntry.value = target;
      showInspector.value = true;
      break;
    case 'reveal':
      void openArchiveInOs(target.relPath, true).catch(err => window.$message?.error(String(err)));
      break;
    case 'rename':
      openRenameModal(target);
      break;
    case 'move':
      openMoveModalFor([target.relPath]);
      break;
    case 'trash':
      confirmTrash([target.relPath]);
      break;
    default:
      break;
  }
}

// ---------------- 快捷键（空格预览 / F2 重命名 / Backspace 返回上级 / Delete 删除确认） ----------------
function handleKeyDown(e: KeyboardEvent) {
  if (e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
  const targetEl = e.target instanceof Element ? e.target : null;
  const tag = targetEl?.tagName;
  if (tag === 'INPUT' || tag === 'TEXTAREA' || (targetEl instanceof HTMLElement && targetEl.isContentEditable)) {
    return;
  }
  if (mkdirModal.show || newFileModal.show || renameModal.show || settingsShow.value || moveModalShow.value) return;
  if (document.querySelector('.n-modal-mask, .n-dialog')) return;

  if (e.code === 'Space' && activeEntry.value) {
    if (tag === 'BUTTON' || tag === 'A' || tag === 'SELECT') return;
    e.preventDefault();
    showInspector.value = !showInspector.value;
  } else if (e.key === 'F2' && activeEntry.value && browseMode.value !== 'trash') {
    e.preventDefault();
    openRenameModal(activeEntry.value);
  } else if (e.key === 'Delete' && browseMode.value !== 'trash') {
    const targets =
      selectedPaths.value.size > 0
        ? Array.from(selectedPaths.value)
        : activeEntry.value
          ? [activeEntry.value.relPath]
          : [];
    if (targets.length) {
      e.preventDefault();
      confirmTrash(targets);
    }
  } else if (e.key === 'Backspace' && canGoUp.value) {
    e.preventDefault();
    goUp();
  }
}

onMounted(async () => {
  window.addEventListener('keydown', handleKeyDown);
  if (typeof ResizeObserver !== 'undefined' && archiveShellRef.value) {
    shellResizeObserver = new ResizeObserver(() => {
      clampWidthsToShell();
    });
    shellResizeObserver.observe(archiveShellRef.value);
  }
  backendAvailable.value = isArchiveBackendAvailable();
  if (!backendAvailable.value) return;
  await refreshMetaAndTree();
  const initialDir = typeof route.query.dir === 'string' ? route.query.dir : '';
  await loadFolder(initialDir, false);
});

watch(
  () => showInspector.value && backendAvailable.value && browseMode.value !== 'trash',
  () => {
    clampWidthsToShell();
  }
);

watch(
  () => route.query.dir,
  dir => {
    if (typeof dir === 'string' && backendAvailable.value) {
      void loadFolder(dir, true);
      void router.replace({ query: {} });
    }
  }
);

onBeforeUnmount(() => {
  window.removeEventListener('keydown', handleKeyDown);
  stopResize();
  shellResizeObserver?.disconnect();
  shellResizeObserver = null;
  if (bounceTimer) {
    clearTimeout(bounceTimer);
    bounceTimer = null;
  }
  if (searchTimer) clearTimeout(searchTimer);
});

function sourceBadgeOf(relPath: string) {
  const link = workStore.archiveLinkByPath(relPath);
  if (!link) return null;
  const meta = ARCHIVE_SOURCE_MODULE_META[link.sourceModule];
  return meta ? { ...meta, link } : null;
}

const mkdirMenuOptions: DropdownOption[] = [
  { label: '新建普通文件夹', key: 'normal' },
  { label: '新建事项子文件夹（自动带日期前缀）', key: 'task' }
];
</script>

<template>
  <div class="h-full min-h-560px flex flex-col">
    <div ref="archiveShellRef" data-tour="archive-workspace" class="archive-shell min-h-0 flex flex-1 overflow-hidden">
      <!-- 1. 左侧导航栏（可拖拽宽度，带弹性回弹） -->
      <aside
        class="archive-sidebar flex flex-shrink-0 flex-col bg-[var(--sct-page)]/60"
        :style="{
          width: `${leftWidth}px`,
          transition: bouncingSide === 'left' && resizingSide !== 'left' ? ELASTIC_SPRING_TRANSITION : undefined
        }"
      >
        <div class="archive-sidebar-scroll min-h-0 flex-1 overflow-y-auto">
          <!-- Finder 快捷位置 -->
          <div class="mb-6px flex items-center justify-between px-8px">
            <span class="text-12px font-semibold text-[var(--sct-muted)]">快捷位置</span>
            <NButton size="tiny" quaternary title="刷新目录" @click="refreshCurrentView">
              <template #icon><SvgIcon icon="lucide:refresh-cw" class="text-13px" /></template>
            </NButton>
          </div>
          <div class="flex flex-col gap-3px">
            <button
              type="button"
              class="archive-fav-btn"
              style="--fav-color: #0f766e"
              :class="{
                'is-active': browseMode === 'folder' && currentPath === '',
                'is-drag-over': dragOverFolderPath === ''
              }"
              @click="loadFolder('', true)"
              @dragover="onFolderDragOver($event, '')"
              @dragleave="onFolderDragLeave('')"
              @drop="onFolderDrop($event, '')"
            >
              <SvgIcon icon="lucide:hard-drive" class="flex-shrink-0 text-16px text-[#0f766e]" />
              <span class="flex-1 truncate text-left">全部</span>
              <span v-if="archiveInfo" class="font-mono text-12px text-[var(--sct-muted)]">
                {{ archiveInfo.totalFiles }}
              </span>
            </button>

            <!-- 用户手动置顶的文件夹 -->
            <div
              v-for="pinPath in pinnedFolders"
              :key="pinPath"
              class="archive-fav-btn group cursor-pointer"
              style="--fav-color: var(--sct-accent)"
              :class="{
                'is-active': browseMode === 'folder' && currentPath === pinPath,
                'is-drag-over': dragOverFolderPath === pinPath
              }"
              :title="pinPath"
              @click="loadFolder(pinPath, true)"
              @dragover="onFolderDragOver($event, pinPath)"
              @dragleave="onFolderDragLeave(pinPath)"
              @drop="onFolderDrop($event, pinPath)"
            >
              <SvgIcon icon="lucide:pin" class="flex-shrink-0 text-14px text-[var(--sct-accent)]" />
              <span class="flex-1 truncate text-left">{{ baseNameOf(pinPath) || pinPath }}</span>
              <button
                type="button"
                class="inline-flex size-18px flex-shrink-0 items-center justify-center rounded-4px text-[var(--sct-muted)] opacity-0 transition hover:bg-black/8 hover:text-[var(--sct-ink)] group-hover:opacity-100"
                title="取消置顶"
                @click.stop="handleTogglePin(pinPath)"
              >
                <SvgIcon icon="lucide:x" class="text-12px" />
              </button>
            </div>

            <button
              type="button"
              class="archive-fav-btn"
              style="--fav-color: #7c3aed"
              :class="{ 'is-active': browseMode === 'recent' }"
              @click="openRecentView"
            >
              <SvgIcon icon="lucide:clock-3" class="flex-shrink-0 text-16px text-[#7c3aed]" />
              <span class="flex-1 truncate text-left">最近归档</span>
            </button>

            <button
              type="button"
              class="archive-fav-btn"
              style="--fav-color: #dc2626"
              :class="{ 'is-active': browseMode === 'trash' }"
              @click="openTrashView"
            >
              <SvgIcon icon="lucide:trash-2" class="flex-shrink-0 text-16px text-[#dc2626]" />
              <span class="flex-1 truncate text-left">回收站</span>
              <NTag v-if="archiveInfo && archiveInfo.trashCount > 0" size="small" :bordered="false" round>
                {{ archiveInfo.trashCount }}
              </NTag>
            </button>
          </div>

          <!-- Windows 资源管理器风格目录树 -->
          <div class="mb-6px mt-16px flex items-center justify-between px-8px">
            <span class="text-12px font-semibold text-[var(--sct-muted)]">目录结构</span>
            <NButton size="tiny" quaternary title="新建文件夹" @click="openMkdirModal('normal')">
              <template #icon><SvgIcon icon="lucide:folder-plus" class="text-14px" /></template>
            </NButton>
          </div>

          <div v-if="!folderTree.length" class="px-10px py-10px text-12px leading-relaxed text-[var(--sct-muted)]">
            暂无文件夹，可点击上方「新建文件夹」或「初始化本学期」建立目录。
          </div>
          <div v-else class="flex flex-col gap-2px">
            <ArchiveTreeNodeItem
              v-for="node in folderTree"
              :key="node.relPath"
              :node="node"
              :active-path="browseMode === 'folder' ? currentPath : '__none__'"
              :expanded-paths="expandedTreePaths"
              :pinned-paths="pinnedPathSet"
              @select="p => loadFolder(p, true)"
              @toggle="toggleTreeExpand"
              @toggle-pin="handleTogglePin"
              @drop-items="(srcs, dest) => executeMove(srcs, dest)"
            />
          </div>
        </div>

        <!-- 底部存储路径状态条 -->
        <div class="border-t border-[var(--sct-border)] px-12px py-10px">
          <div class="flex items-center justify-between gap-6px text-12px">
            <span class="font-semibold text-[var(--sct-muted)]">
              {{ archiveInfo?.isCustom ? '自定义目录' : '数据目录托管' }}
            </span>
            <button
              type="button"
              class="inline-flex items-center gap-4px text-12px font-medium text-[var(--sct-ink)] hover:underline"
              @click="settingsShow = true"
            >
              <SvgIcon icon="lucide:sliders-horizontal" class="text-13px" />
              设置
            </button>
          </div>
          <div class="mt-4px truncate font-mono text-12px text-[var(--sct-muted)]" :title="archiveInfo?.rootDir || ''">
            {{ archiveInfo?.rootDir || '未连接桌面端' }}
          </div>
        </div>
      </aside>

      <!-- 左侧拖拽分隔条（双击恢复默认宽度） -->
      <div
        class="archive-splitter"
        :class="{ 'is-dragging': resizingSide === 'left', 'is-overstretched': overstretchedSide === 'left' }"
        title="拖动调整左侧目录栏宽度（双击恢复默认）"
        @pointerdown="startResize('left', $event)"
        @dblclick="resetPaneWidth('left')"
      />

      <!-- 2. 中间主浏览区 -->
      <main
        class="relative min-w-0 flex flex-1 flex-col overflow-hidden"
        @dragover="onCanvasDragOver"
        @dragleave="onCanvasDragLeave"
        @drop="onCanvasDrop"
      >
        <!-- 顶部路径栏 + 搜索 -->
        <div
          class="archive-topbar flex flex-wrap items-center justify-between gap-10px border-b border-[var(--sct-border)]"
        >
          <div class="min-w-0 flex flex-1 items-center gap-8px">
            <div
              class="inline-flex items-center overflow-hidden rounded-6px border border-[var(--sct-border)] bg-[var(--sct-soft)]"
            >
              <button type="button" class="archive-nav-btn" :disabled="!canGoBack" title="后退" @click="goBack">
                <SvgIcon icon="lucide:arrow-left" class="text-15px" />
              </button>
              <button
                type="button"
                class="archive-nav-btn border-x border-[var(--sct-border)]"
                :disabled="!canGoForward"
                title="前进"
                @click="goForward"
              >
                <SvgIcon icon="lucide:arrow-right" class="text-15px" />
              </button>
              <button
                type="button"
                class="archive-nav-btn"
                :disabled="!canGoUp"
                title="返回上一级 (Backspace)"
                @click="goUp"
              >
                <SvgIcon icon="lucide:arrow-up" class="text-15px" />
              </button>
            </div>

            <!-- 可点击面包屑地址栏 -->
            <div
              v-if="browseMode === 'folder'"
              class="h-30px min-w-0 flex flex-1 items-center gap-2px overflow-x-auto rounded-6px border border-[var(--sct-border)] bg-[var(--sct-soft)]/70 px-10px text-13px"
            >
              <template v-for="(bc, idx) in breadcrumbs" :key="bc.relPath || '__root__'">
                <SvgIcon
                  v-if="idx > 0"
                  icon="lucide:chevron-right"
                  class="flex-shrink-0 text-13px text-[var(--sct-muted)]"
                />
                <button
                  type="button"
                  class="flex-shrink-0 rounded-4px px-6px py-2px font-medium transition hover:bg-[var(--sct-container)]"
                  :class="
                    idx === breadcrumbs.length - 1 ? 'font-bold text-[var(--sct-ink)]' : 'text-[var(--sct-muted)]'
                  "
                  @click="loadFolder(bc.relPath, true)"
                >
                  {{ bc.label }}
                </button>
              </template>
            </div>
            <div
              v-else-if="browseMode === 'recent'"
              class="flex items-center gap-6px text-14px font-bold text-[#7c3aed]"
            >
              <SvgIcon icon="lucide:clock-3" class="text-16px text-[#7c3aed]" />
              <span>最近归档（最新 40 个文件）</span>
            </div>
            <div
              v-else-if="browseMode === 'trash'"
              class="flex items-center gap-6px text-14px font-bold text-[#dc2626]"
            >
              <SvgIcon icon="lucide:trash-2" class="text-16px text-[#dc2626]" />
              <span>档案回收站（{{ trashEntries.length }} 项）</span>
            </div>
            <div v-else class="flex items-center gap-6px text-14px font-bold text-[var(--sct-ink)]">
              <SvgIcon icon="lucide:search" class="text-15px text-[var(--sct-ink)]" />
              <span>搜索“{{ activeSearchQuery }}”（找到 {{ entries.length }} 项）</span>
              <NButton size="small" quaternary @click="loadFolder(currentPath, false)">返回目录</NButton>
            </div>
          </div>

          <div class="w-220px flex-shrink-0">
            <NInput
              :value="searchInput"
              size="small"
              clearable
              placeholder="搜索档案名称..."
              @update:value="handleSearchInput"
            >
              <template #prefix>
                <SvgIcon icon="lucide:search" class="text-14px text-[var(--sct-muted)]" />
              </template>
            </NInput>
          </div>
        </div>

        <!-- 工具操作栏 -->
        <div
          class="archive-toolbar flex flex-wrap items-center justify-between gap-10px border-b border-[var(--sct-border)] bg-[var(--sct-page)]/40"
        >
          <div class="flex flex-wrap items-center gap-8px">
            <template v-if="browseMode !== 'trash'">
              <NButton
                size="small"
                type="primary"
                :disabled="!backendAvailable"
                @click="openNewFileModal('docx-blank')"
              >
                <template #icon><SvgIcon icon="lucide:file-plus-2" /></template>
                新建文件
              </NButton>

              <NDropdown
                trigger="click"
                :options="mkdirMenuOptions"
                @select="key => openMkdirModal(key as 'normal' | 'task')"
              >
                <NButton size="small" secondary :disabled="!backendAvailable">
                  <template #icon><SvgIcon icon="lucide:folder-plus" /></template>
                  新建文件夹
                </NButton>
              </NDropdown>

              <NButton size="small" secondary :disabled="!backendAvailable" @click="handleImportNative">
                <template #icon><SvgIcon icon="lucide:upload" /></template>
                导入文件
              </NButton>

              <NButton
                size="small"
                quaternary
                :disabled="!backendAvailable"
                title="按当前模板一键创建本学期所有月度工作文件夹"
                @click="confirmInitCurrentSemester"
              >
                <template #icon><SvgIcon icon="lucide:sparkles" /></template>
                初始化本学期
              </NButton>

              <NButton size="small" quaternary :disabled="!backendAvailable" @click="handleOpenCurrentInOs">
                <template #icon><SvgIcon icon="lucide:external-link" /></template>
                在{{ isMacPlatform ? '访达' : '资源管理器' }}打开
              </NButton>
            </template>

            <template v-else>
              <NPopconfirm v-if="trashEntries.length" @positive-click="handleEmptyTrash()">
                <template #trigger>
                  <NButton size="small" type="error" secondary>
                    <template #icon><SvgIcon icon="lucide:flame" /></template>
                    清空回收站
                  </NButton>
                </template>
                确定彻底删除回收站内的全部 {{ trashEntries.length }} 项吗？此操作不可恢复。
              </NPopconfirm>
              <span class="text-13px text-[var(--sct-muted)]">删除的文件都会暂存此处，随时可还原至原路径</span>
            </template>
          </div>

          <div class="flex items-center gap-6px">
            <template v-if="browseMode !== 'trash'">
              <NSelect v-model:value="sortField" :options="sortOptions" size="small" class="w-112px" />
              <NButton
                size="small"
                quaternary
                :title="sortOrder === 'asc' ? '当前升序，点击切换降序' : '当前降序，点击切换升序'"
                @click="sortOrder = sortOrder === 'asc' ? 'desc' : 'asc'"
              >
                <template #icon>
                  <SvgIcon
                    :icon="sortOrder === 'asc' ? 'lucide:arrow-up-narrow-wide' : 'lucide:arrow-down-wide-narrow'"
                  />
                </template>
              </NButton>

              <NButton
                size="small"
                :type="showHidden ? 'primary' : 'default'"
                :secondary="showHidden"
                :quaternary="!showHidden"
                :title="showHidden ? '当前显示隐藏文件，点击隐藏' : '当前隐藏隐藏文件，点击显示'"
                @click="toggleShowHidden"
              >
                <template #icon>
                  <SvgIcon :icon="showHidden ? 'lucide:eye' : 'lucide:eye-off'" class="text-15px" />
                </template>
              </NButton>

              <div
                class="inline-flex h-28px items-center rounded-6px border border-[var(--sct-border)] bg-[var(--sct-soft)] p-2px"
              >
                <button
                  type="button"
                  class="archive-view-btn"
                  :class="{ 'is-active': viewStyle === 'list' }"
                  title="详情列表视图"
                  @click="viewStyle = 'list'"
                >
                  <SvgIcon icon="lucide:list" class="text-15px" />
                </button>
                <button
                  type="button"
                  class="archive-view-btn"
                  :class="{ 'is-active': viewStyle === 'grid' }"
                  title="图标网格视图"
                  @click="viewStyle = 'grid'"
                >
                  <SvgIcon icon="lucide:layout-grid" class="text-15px" />
                </button>
              </div>

              <NButton
                size="small"
                :type="showInspector ? 'primary' : 'default'"
                secondary
                title="开关右侧快速预览栏 (空格键)"
                @click="showInspector = !showInspector"
              >
                <template #icon><SvgIcon icon="lucide:panel-right" /></template>
              </NButton>
            </template>

            <NButton size="small" secondary title="目录模板与根目录设置" @click="settingsShow = true">
              <template #icon><SvgIcon icon="lucide:settings-2" /></template>
              模板设置
            </NButton>
          </div>
        </div>

        <!-- 多选批量操作条 -->
        <div
          v-if="selectedPaths.size > 0 && browseMode !== 'trash'"
          class="flex items-center justify-between gap-10px border-b border-[var(--sct-border)] bg-[var(--sct-soft)] px-16px py-8px text-13px"
        >
          <div class="flex items-center gap-8px">
            <NCheckbox :checked="isAllSelected" @update:checked="toggleSelectAll" />
            <span class="font-semibold text-[var(--sct-ink)]">已选择 {{ selectedPaths.size }} 项</span>
          </div>
          <div class="flex items-center gap-8px">
            <NButton size="small" secondary @click="openMoveModalFor(Array.from(selectedPaths))">
              <template #icon><SvgIcon icon="lucide:folder-input" /></template>
              移动到…
            </NButton>
            <NButton size="small" type="error" secondary @click="confirmTrash(Array.from(selectedPaths))">
              <template #icon><SvgIcon icon="lucide:trash-2" /></template>
              移入回收站
            </NButton>
            <NButton size="small" quaternary @click="selectedPaths = new Set()">取消</NButton>
          </div>
        </div>

        <!-- 纯网页模式提示 -->
        <div
          v-if="!backendAvailable"
          class="flex flex-1 flex-col items-center justify-center gap-12px p-28px text-center"
        >
          <SvgIcon icon="lucide:hard-drive" class="text-34px text-[var(--sct-ink)]" />
          <div class="text-16px font-bold text-[var(--sct-ink)]">档案柜需要桌面端本地文件系统支持</div>
          <div class="max-w-460px text-13px leading-relaxed text-[var(--sct-muted)]">
            为避免文档、表格与图片撑爆浏览器缓存，三尺台「档案柜」直接读写你电脑上的真实文件夹。请通过三尺台桌面应用（或在桌面应用中点击「浏览器打开」）来使用完整的本地档案管理与一键归档功能。
          </div>
        </div>

        <!-- 主文件列表 / 网格 / 回收站 -->
        <div v-else class="min-h-0 flex-1 overflow-y-auto">
          <div v-if="loading" class="flex items-center justify-center py-60px">
            <NSpin size="medium" />
          </div>

          <!-- 回收站视图 -->
          <template v-else-if="browseMode === 'trash'">
            <div
              v-if="!trashEntries.length"
              class="flex flex-col items-center justify-center gap-10px py-64px text-center"
            >
              <SvgIcon icon="lucide:trash-2" class="text-36px text-[var(--sct-muted)] opacity-50" />
              <div class="text-14px font-semibold text-[var(--sct-ink)]">回收站为空</div>
              <div class="text-13px text-[var(--sct-muted)]">在档案柜中删除的文件会先暂存这里，防止误删</div>
            </div>
            <div v-else class="flex flex-col gap-8px p-16px">
              <div
                v-for="item in trashEntries"
                :key="item.id"
                class="flex items-center justify-between gap-12px rounded-8px border border-[var(--sct-border)] bg-[var(--sct-container)] px-14px py-11px"
              >
                <div class="min-w-0 flex flex-1 items-center gap-12px">
                  <SvgIcon
                    :icon="item.isDir ? 'lucide:folder' : 'lucide:file'"
                    class="flex-shrink-0 text-20px"
                    :style="{ color: item.isDir ? '#D97706' : '#64748b' }"
                  />
                  <div class="min-w-0 flex-1">
                    <div class="truncate text-14px font-semibold text-[var(--sct-ink)]">{{ item.name }}</div>
                    <div class="mt-3px flex flex-wrap items-center gap-12px text-12px text-[var(--sct-muted)]">
                      <span class="truncate font-mono">原路径：{{ item.originalRelPath }}</span>
                      <span>{{ formatFileSize(item.size) }}</span>
                      <span>删除于 {{ dayjs(item.deletedAt).format('YYYY-MM-DD HH:mm') }}</span>
                    </div>
                  </div>
                </div>
                <div class="flex flex-shrink-0 items-center gap-8px">
                  <NButton size="small" type="primary" secondary @click="handleRestoreTrash([item.id])">
                    <template #icon><SvgIcon icon="lucide:rotate-ccw" /></template>
                    还原
                  </NButton>
                  <NPopconfirm @positive-click="handleEmptyTrash([item.id])">
                    <template #trigger>
                      <NButton size="small" type="error" quaternary>彻底删除</NButton>
                    </template>
                    确定彻底删除「{{ item.name }}」吗？不可恢复。
                  </NPopconfirm>
                </div>
              </div>
            </div>
          </template>

          <!-- 空目录引导（去掉重复的初始化本学期按钮，提供新建文件/文件夹/导入） -->
          <div
            v-else-if="!sortedEntries.length"
            class="flex flex-col items-center justify-center gap-12px p-24px py-64px text-center"
          >
            <SvgIcon icon="lucide:folder-open" class="text-34px text-[var(--sct-muted)] opacity-60" />
            <div class="text-15px font-bold text-[var(--sct-ink)]">
              {{ browseMode === 'search' ? '未找到匹配的档案文件' : '当前目录暂无文件' }}
            </div>
            <div class="max-w-420px text-13px leading-relaxed text-[var(--sct-muted)]">
              可以直接将电脑上的文件拖拽到此区域导入，或在此新建常见文档与子文件夹；在材料库、三会一课、党费等页面导出时也可一键留存到此处。
            </div>
            <div v-if="browseMode === 'folder'" class="mt-4px flex flex-wrap justify-center gap-8px">
              <NButton size="small" type="primary" @click="openNewFileModal('docx-blank')">
                <template #icon><SvgIcon icon="lucide:file-plus-2" /></template>
                新建文件
              </NButton>
              <NButton size="small" secondary @click="openMkdirModal('normal')">
                <template #icon><SvgIcon icon="lucide:folder-plus" /></template>
                新建文件夹
              </NButton>
              <NButton size="small" secondary @click="handleImportNative">
                <template #icon><SvgIcon icon="lucide:upload" /></template>
                导入本机文件
              </NButton>
            </div>
          </div>

          <!-- 详情列表视图 -->
          <div v-else-if="viewStyle === 'list'" class="w-full">
            <div
              class="archive-list-head sticky top-0 z-1 grid grid-cols-[30px_minmax(200px,1fr)_120px_92px_138px_112px] items-center gap-10px border-b border-[var(--sct-border)] bg-[var(--sct-soft)]/85 text-13px font-semibold text-[var(--sct-muted)] backdrop-blur-sm"
            >
              <NCheckbox :checked="isAllSelected" @update:checked="toggleSelectAll" />
              <span>名称</span>
              <span>类型 / 来源</span>
              <span class="text-right">大小</span>
              <span class="text-center">修改时间</span>
              <span class="text-center">操作</span>
            </div>

            <div class="divide-y divide-[var(--sct-border)]/70">
              <div
                v-for="entry in sortedEntries"
                :key="entry.relPath"
                draggable="true"
                class="archive-list-row group grid grid-cols-[30px_minmax(200px,1fr)_120px_92px_138px_112px] cursor-pointer select-none items-center gap-10px text-14px transition"
                :class="{
                  'is-selected': activeEntry?.relPath === entry.relPath || selectedPaths.has(entry.relPath),
                  'is-drag-over': entry.isDir && dragOverFolderPath === entry.relPath,
                  'opacity-60': entry.isHidden
                }"
                @click="handleSelectEntry(entry)"
                @dblclick="handleDoubleClickEntry(entry)"
                @contextmenu="openContextMenu($event, entry)"
                @dragstart="onEntryDragStart($event, entry)"
                @dragover="entry.isDir && onFolderDragOver($event, entry.relPath)"
                @dragleave="entry.isDir && onFolderDragLeave(entry.relPath)"
                @drop="entry.isDir && onFolderDrop($event, entry.relPath)"
              >
                <div @click.stop>
                  <NCheckbox
                    :checked="selectedPaths.has(entry.relPath)"
                    @update:checked="v => toggleSelectPath(entry.relPath, v)"
                  />
                </div>

                <div class="min-w-0 flex items-center gap-10px">
                  <SvgIcon
                    :icon="
                      entry.isDir
                        ? activeEntry?.relPath === entry.relPath
                          ? 'lucide:folder-open'
                          : 'lucide:folder'
                        : classifyArchiveEntry(entry).icon
                    "
                    class="flex-shrink-0 text-19px transition-colors"
                    :style="{
                      color: entry.isDir
                        ? activeEntry?.relPath === entry.relPath
                          ? 'var(--sct-accent, #bc0000)'
                          : '#D97706'
                        : classifyArchiveEntry(entry).color
                    }"
                  />
                  <div class="min-w-0 flex-1">
                    <div class="flex items-center gap-6px">
                      <span class="truncate font-medium text-[var(--sct-ink)]">{{ entry.name }}</span>
                      <SvgIcon
                        v-if="entry.isDir && pinnedPathSet.has(entry.relPath)"
                        icon="lucide:pin"
                        class="flex-shrink-0 text-12px text-[var(--sct-accent)]"
                        title="已置顶"
                      />
                      <span
                        v-if="entry.isHidden"
                        class="flex-shrink-0 rounded-4px border border-[var(--sct-border)] px-4px py-0 text-10px text-[var(--sct-muted)]"
                      >
                        隐藏
                      </span>
                    </div>
                    <div
                      v-if="browseMode === 'recent' || browseMode === 'search'"
                      class="truncate font-mono text-12px text-[var(--sct-muted)]"
                    >
                      {{ parentRelPath(entry.relPath) || '根目录' }}
                    </div>
                  </div>
                </div>

                <div class="min-w-0 flex items-center gap-4px">
                  <span
                    v-if="sourceBadgeOf(entry.relPath)"
                    class="truncate rounded-full px-8px py-2px text-12px font-semibold"
                    :style="{
                      background: sourceBadgeOf(entry.relPath)?.soft,
                      color: sourceBadgeOf(entry.relPath)?.color
                    }"
                  >
                    {{ sourceBadgeOf(entry.relPath)?.labelZh }}
                  </span>
                  <span v-else class="truncate text-13px text-[var(--sct-muted)]">
                    {{ classifyArchiveEntry(entry).labelZh }}
                  </span>
                </div>

                <div class="text-right font-mono text-13px text-[var(--sct-muted)]">
                  {{ entry.isDir ? `${entry.childCount ?? 0} 项` : formatFileSize(entry.size) }}
                </div>

                <div class="text-center font-mono text-13px text-[var(--sct-muted)]">
                  {{ entry.modifiedAt ? dayjs(entry.modifiedAt).format('MM-DD HH:mm') : '—' }}
                </div>

                <div class="flex items-center justify-center gap-4px opacity-80 group-hover:opacity-100" @click.stop>
                  <NButton
                    size="small"
                    quaternary
                    :title="entry.isDir ? '进入文件夹' : '用系统默认程序打开'"
                    @click="handleDoubleClickEntry(entry)"
                  >
                    <template #icon>
                      <SvgIcon :icon="entry.isDir ? 'lucide:folder-open' : 'lucide:external-link'" class="text-15px" />
                    </template>
                  </NButton>
                  <NButton size="small" quaternary title="重命名" @click="openRenameModal(entry)">
                    <template #icon><SvgIcon icon="lucide:pencil" class="text-15px" /></template>
                  </NButton>
                  <NButton
                    size="small"
                    quaternary
                    type="error"
                    title="移入回收站"
                    @click="confirmTrash([entry.relPath])"
                  >
                    <template #icon><SvgIcon icon="lucide:trash-2" class="text-15px" /></template>
                  </NButton>
                </div>
              </div>
            </div>
          </div>

          <!-- 图标网格视图（文件夹黑白极简，文件按类型无底色着色） -->
          <div v-else class="archive-grid">
            <div
              v-for="entry in sortedEntries"
              :key="entry.relPath"
              draggable="true"
              class="archive-grid-card group relative flex cursor-pointer select-none flex-col items-center rounded-8px border border-[var(--sct-border)] bg-[var(--sct-container)] text-center transition"
              :class="{
                'is-selected': activeEntry?.relPath === entry.relPath || selectedPaths.has(entry.relPath),
                'is-drag-over': entry.isDir && dragOverFolderPath === entry.relPath,
                'opacity-60': entry.isHidden
              }"
              @click="handleSelectEntry(entry)"
              @dblclick="handleDoubleClickEntry(entry)"
              @contextmenu="openContextMenu($event, entry)"
              @dragstart="onEntryDragStart($event, entry)"
              @dragover="entry.isDir && onFolderDragOver($event, entry.relPath)"
              @dragleave="entry.isDir && onFolderDragLeave(entry.relPath)"
              @drop="entry.isDir && onFolderDrop($event, entry.relPath)"
            >
              <div
                class="absolute left-8px top-8px transition-opacity"
                :class="selectedPaths.has(entry.relPath) ? 'opacity-100' : 'opacity-0 group-hover:opacity-100'"
                @click.stop
              >
                <NCheckbox
                  :checked="selectedPaths.has(entry.relPath)"
                  @update:checked="v => toggleSelectPath(entry.relPath, v)"
                />
              </div>

              <button
                v-if="entry.isDir"
                type="button"
                class="absolute right-8px top-8px inline-flex size-22px items-center justify-center rounded-4px transition hover:bg-black/6"
                :class="
                  pinnedPathSet.has(entry.relPath)
                    ? 'text-[var(--sct-accent)] opacity-100'
                    : 'text-[var(--sct-muted)] opacity-0 group-hover:opacity-100'
                "
                :title="pinnedPathSet.has(entry.relPath) ? '取消置顶' : '置顶文件夹'"
                @click.stop="handleTogglePin(entry.relPath)"
              >
                <SvgIcon :icon="pinnedPathSet.has(entry.relPath) ? 'lucide:pin-off' : 'lucide:pin'" class="text-13px" />
              </button>

              <div
                class="flex size-48px items-center justify-center transition-colors"
                :style="{
                  color: entry.isDir
                    ? activeEntry?.relPath === entry.relPath
                      ? 'var(--sct-accent, #bc0000)'
                      : '#D97706'
                    : classifyArchiveEntry(entry).color
                }"
              >
                <SvgIcon
                  :icon="
                    entry.isDir
                      ? activeEntry?.relPath === entry.relPath
                        ? 'lucide:folder-open'
                        : 'lucide:folder'
                      : classifyArchiveEntry(entry).icon
                  "
                  class="text-32px"
                />
              </div>

              <div
                class="mt-8px line-clamp-2 w-full break-all text-14px font-semibold leading-snug text-[var(--sct-ink)]"
              >
                {{ entry.name }}
              </div>

              <div class="mt-5px flex items-center gap-5px font-mono text-12px text-[var(--sct-muted)]">
                <span>{{ entry.isDir ? `${entry.childCount ?? 0} 项` : formatFileSize(entry.size) }}</span>
                <span v-if="sourceBadgeOf(entry.relPath)" class="text-[var(--sct-accent)]">
                  · {{ sourceBadgeOf(entry.relPath)?.labelZh }}
                </span>
              </div>
            </div>
          </div>
        </div>

        <!-- 外部文件拖入浮层 -->
        <div
          v-if="externalDragOver && backendAvailable && browseMode !== 'trash'"
          class="pointer-events-none absolute inset-12px z-20 flex flex-col items-center justify-center gap-8px rounded-10px border-2 border-dashed border-[var(--sct-ink)] bg-[var(--sct-container)]/92 backdrop-blur-sm"
        >
          <SvgIcon icon="lucide:upload-cloud" class="text-38px text-[var(--sct-ink)]" />
          <div class="text-15px font-bold text-[var(--sct-ink)]">
            松手即可导入到「{{ effectiveTargetDir || '档案柜根目录' }}」
          </div>
        </div>

        <input ref="fileInputRef" type="file" multiple class="hidden" @change="onBrowserFileInputChange" />
      </main>

      <!-- 右侧拖拽分隔条（双击恢复默认宽度） -->
      <div
        v-if="showInspector && backendAvailable && browseMode !== 'trash'"
        class="archive-splitter"
        :class="{ 'is-dragging': resizingSide === 'right', 'is-overstretched': overstretchedSide === 'right' }"
        title="拖动调整右侧预览栏宽度（双击恢复默认）"
        @pointerdown="startResize('right', $event)"
        @dblclick="resetPaneWidth('right')"
      />

      <!-- 3. 右侧快速预览与属性检查器（可拖拽宽度，带弹性回弹） -->
      <ArchivePreviewPane
        v-if="showInspector && backendAvailable && browseMode !== 'trash'"
        :entry="activeEntry"
        :width="rightWidth"
        :is-pinned="Boolean(activeEntry?.isDir && pinnedPathSet.has(activeEntry.relPath))"
        :is-resizing="resizingSide !== null"
        :is-bouncing="bouncingSide === 'right'"
        @close="showInspector = false"
        @rename="openRenameModal"
        @move="e => openMoveModalFor([e.relPath])"
        @trash="e => confirmTrash([e.relPath])"
        @enter-dir="p => loadFolder(p, true)"
        @toggle-pin="handleTogglePin"
        @file-saved="handlePreviewFileSaved"
      />
    </div>

    <!-- 右键菜单 -->
    <NDropdown
      placement="bottom-start"
      trigger="manual"
      :x="ctxMenu.x"
      :y="ctxMenu.y"
      :options="contextMenuOptions"
      :show="ctxMenu.show"
      :on-clickoutside="() => (ctxMenu.show = false)"
      @select="handleContextMenuSelect"
    />

    <!-- 新建常见文件弹窗 -->
    <NModal v-model:show="newFileModal.show" preset="card" title="新建文件" class="max-w-94vw w-540px">
      <div class="flex flex-col gap-12px">
        <div class="text-12px text-[var(--sct-muted)]">
          保存位置：
          <span class="font-mono font-semibold text-[var(--sct-ink)]">{{ effectiveTargetDir || '档案柜根目录' }}</span>
        </div>

        <div class="grid grid-cols-1 gap-8px sm:grid-cols-2">
          <button
            v-for="opt in NEW_ARCHIVE_FILE_OPTIONS"
            :key="opt.kind"
            type="button"
            class="new-file-kind-card flex items-start gap-10px rounded-8px border p-10px text-left transition"
            :class="
              newFileModal.kind === opt.kind
                ? 'border-[var(--sct-accent)] bg-[var(--sct-soft)]'
                : 'border-[var(--sct-border)] bg-[var(--sct-container)] hover:bg-[var(--sct-soft)]/70'
            "
            @click="newFileModal.kind = opt.kind"
          >
            <SvgIcon :icon="opt.icon" class="mt-2px flex-shrink-0 text-18px text-[var(--sct-ink)]" />
            <div class="min-w-0 flex-1">
              <div class="text-13px font-bold text-[var(--sct-ink)]">{{ opt.label }}</div>
              <div class="mt-2px text-11px leading-snug text-[var(--sct-muted)]">{{ opt.desc }}</div>
            </div>
          </button>
        </div>

        <NForm label-placement="left" label-width="76" size="small">
          <NFormItem label="文件名称">
            <div class="w-full flex flex-col gap-4px">
              <NInput
                v-model:value="newFileModal.name"
                :placeholder="`留空则默认为「${activeNewFileOption.defaultStem}」`"
                @keyup.enter="confirmCreateFile"
              />
              <span class="text-12px text-[var(--sct-muted)]">
                将创建：
                <code class="font-mono text-[var(--sct-ink)]">{{ newFilePreviewName }}</code>
              </span>
            </div>
          </NFormItem>
        </NForm>
      </div>
      <template #footer>
        <div class="flex justify-end gap-8px">
          <NButton size="small" @click="newFileModal.show = false">取消</NButton>
          <NButton size="small" type="primary" :loading="newFileModal.creating" @click="confirmCreateFile">
            确认新建
          </NButton>
        </div>
      </template>
    </NModal>

    <!-- 新建文件夹 / 事项子文件夹弹窗 -->
    <NModal
      v-model:show="mkdirModal.show"
      preset="card"
      :title="mkdirModal.mode === 'task' ? '新建事项子文件夹' : '新建文件夹'"
      class="max-w-92vw w-440px"
    >
      <NForm label-placement="left" label-width="86" size="small">
        <NFormItem v-if="mkdirModal.mode === 'task'" label="事项日期">
          <NInput v-model:value="mkdirModal.taskDate" placeholder="YYYY-MM-DD" />
        </NFormItem>
        <NFormItem :label="mkdirModal.mode === 'task' ? '事项名称' : '文件夹名称'" required>
          <NInput
            v-model:value="mkdirModal.name"
            :placeholder="mkdirModal.mode === 'task' ? '如：12月主题党日活动' : '如：发展党员材料 / 2026年春季学期'"
            @keyup.enter="confirmCreateFolder"
          />
        </NFormItem>
        <div
          v-if="workStore.archiveTemplateConfig.presetSubfolders.length"
          class="flex flex-wrap items-center gap-5px pl-86px"
        >
          <span class="text-11px text-[var(--sct-muted)]">快捷填充：</span>
          <button
            v-for="sub in workStore.archiveTemplateConfig.presetSubfolders"
            :key="sub"
            type="button"
            class="rounded-full border border-[var(--sct-border)] bg-[var(--sct-soft)] px-8px py-1px text-11px text-[var(--sct-ink)] hover:border-[var(--sct-accent)]"
            @click="mkdirModal.name = sub"
          >
            {{ sub }}
          </button>
        </div>
      </NForm>
      <template #footer>
        <div class="flex justify-end gap-8px">
          <NButton size="small" @click="mkdirModal.show = false">取消</NButton>
          <NButton size="small" type="primary" @click="confirmCreateFolder">确认创建</NButton>
        </div>
      </template>
    </NModal>

    <!-- 重命名弹窗 -->
    <NModal v-model:show="renameModal.show" preset="card" title="重命名" class="max-w-92vw w-420px">
      <NInput v-model:value="renameModal.newName" placeholder="输入新的名称" @keyup.enter="confirmRename" />
      <template #footer>
        <div class="flex justify-end gap-8px">
          <NButton size="small" @click="renameModal.show = false">取消</NButton>
          <NButton size="small" type="primary" @click="confirmRename">保存</NButton>
        </div>
      </template>
    </NModal>

    <!-- 移动到目标文件夹弹窗 -->
    <ArchiveMoveModal
      v-model:show="moveModalShow"
      :tree="folderTree"
      :moving-paths="moveTargetPaths"
      @confirm="dest => executeMove(moveTargetPaths, dest)"
    />

    <!-- 目录模板与存储根目录设置弹窗 -->
    <ArchiveSettingsModal
      v-model:show="settingsShow"
      :archive-info="archiveInfo"
      :backend-available="backendAvailable"
      @updated="refreshCurrentView"
    />
  </div>
</template>

<style scoped>
.archive-shell {
  border: 1px solid var(--sct-border);
  border-radius: var(--sct-radius, 10px);
  background-color: var(--sct-container);
}

.archive-splitter {
  position: relative;
  flex-shrink: 0;
  width: 5px;
  cursor: col-resize;
  background: transparent;
  transition: background-color 0.14s ease;
}

.archive-splitter::after {
  content: '';
  position: absolute;
  top: 0;
  bottom: 0;
  left: 2px;
  width: 1px;
  background-color: var(--sct-border);
  transition:
    background-color 0.14s ease,
    width 0.14s ease,
    left 0.14s ease;
}

.archive-splitter:hover::after,
.archive-splitter.is-dragging::after {
  left: 1px;
  width: 3px;
  background-color: var(--sct-accent, #a81c24);
}

.archive-splitter.is-overstretched::after {
  left: 1px;
  width: 3px;
  background-color: #d97706;
}

.archive-sidebar-scroll {
  padding: calc(12px * var(--sct-density-scale, 1)) calc(10px * var(--sct-density-scale, 1));
}

.archive-topbar {
  padding: calc(10px * var(--sct-density-scale, 1)) calc(16px * var(--sct-density-scale, 1));
}

.archive-toolbar {
  padding: calc(9px * var(--sct-density-scale, 1)) calc(16px * var(--sct-density-scale, 1));
}

.archive-fav-btn {
  display: flex;
  align-items: center;
  gap: 8px;
  width: 100%;
  padding: calc(7px * var(--sct-density-scale, 1)) calc(10px * var(--sct-density-scale, 1));
  border-radius: 6px;
  font-size: calc(13px * var(--sct-font-scale, 1));
  font-weight: 500;
  color: var(--sct-ink);
  transition:
    background-color 0.14s ease,
    color 0.14s ease;
}

.archive-fav-btn:hover {
  background-color: var(--sct-soft);
}

.archive-fav-btn.is-active {
  background-color: color-mix(in srgb, var(--fav-color, var(--sct-accent, #bc0000)) 12%, transparent);
  color: var(--fav-color, var(--sct-accent, #bc0000));
  font-weight: 700;
}

.archive-fav-btn.is-drag-over {
  outline: 1.5px dashed var(--sct-accent, #a81c24);
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 16%, transparent);
}

.archive-nav-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 30px;
  height: 28px;
  color: var(--sct-ink);
  transition: background-color 0.14s ease;
}

.archive-nav-btn:hover:not(:disabled) {
  background-color: var(--sct-container);
}

.archive-nav-btn:disabled {
  opacity: 0.35;
  cursor: not-allowed;
}

.archive-view-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 26px;
  height: 22px;
  border-radius: 4px;
  color: var(--sct-muted);
  transition: all 0.14s ease;
}

.archive-view-btn.is-active {
  background-color: var(--sct-container);
  color: var(--sct-ink);
  box-shadow: 0 1px 2px rgba(0, 0, 0, 0.08);
}

.archive-list-head {
  padding: calc(10px * var(--sct-density-scale, 1)) calc(16px * var(--sct-density-scale, 1));
}

.archive-list-row {
  padding: calc(10px * var(--sct-density-scale, 1)) calc(16px * var(--sct-density-scale, 1));
}

.archive-list-row:hover {
  background-color: var(--sct-soft);
}

.archive-list-row.is-selected {
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 9%, transparent);
}

.archive-list-row.is-drag-over {
  outline: 1.5px dashed var(--sct-accent, #a81c24);
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 14%, transparent);
}

.archive-grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
  gap: calc(12px * var(--sct-density-scale, 1));
  padding: calc(16px * var(--sct-density-scale, 1));
}

.archive-grid-card {
  padding: calc(14px * var(--sct-density-scale, 1));
}

.archive-grid-card:hover {
  border-color: color-mix(in srgb, var(--sct-accent, #a81c24) 45%, var(--sct-border));
  background-color: var(--sct-soft);
}

.archive-grid-card.is-selected {
  border-color: var(--sct-accent, #a81c24);
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 8%, var(--sct-container));
}

.archive-grid-card.is-drag-over {
  outline: 2px dashed var(--sct-accent, #a81c24);
  background-color: color-mix(in srgb, var(--sct-accent, #a81c24) 14%, transparent);
}

.line-clamp-2 {
  display: -webkit-box;
  -webkit-line-clamp: 2;
  -webkit-box-orient: vertical;
  overflow: hidden;
}
</style>
