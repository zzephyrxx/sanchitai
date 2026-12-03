/**
 * 档案柜本地文件系统桥接客户端
 *
 * 自动路由至 Tauri 原生 IPC（桌面窗口）或本机 127.0.0.1 微服务（浏览器打开模式），
 * 纯静态网页模式下返回明确的不可用降级信号。
 */
import { getLocalBridgeHeaders, invokeTauriCommand, useDesktopBridge } from '@/utils/desktop-bridge';
import { bytesToBase64 } from '@/utils/sctpack';

export interface ArchiveEntry {
  name: string;
  relPath: string;
  isDir: boolean;
  size: number;
  ext: string;
  mime: string;
  modifiedAt: number;
  createdAt: number;
  childCount?: number;
  isHidden?: boolean;
}

export interface ArchiveTreeNode {
  name: string;
  relPath: string;
  hasChildren: boolean;
  children: ArchiveTreeNode[];
  isHidden?: boolean;
}

export interface TrashEntry {
  id: string;
  name: string;
  originalRelPath: string;
  isDir: boolean;
  size: number;
  deletedAt: number;
  trashEntryName: string;
}

export interface ArchiveInfo {
  rootDir: string;
  defaultDir: string;
  isCustom: boolean;
  exists: boolean;
  trashCount: number;
  totalFiles: number;
  totalDirs: number;
}

export interface MoveOutcome {
  from: string;
  to: string;
}

export interface ArchiveReadPreviewResult {
  tooLarge: boolean;
  entry: ArchiveEntry;
  maxBytes?: number;
  text?: string | null;
  base64?: string | null;
}

const MAX_BROWSER_UPLOAD_BYTES = 45 * 1024 * 1024;

export function isArchiveBackendAvailable(): boolean {
  const { runtimeMode } = useDesktopBridge();
  return runtimeMode.value === 'tauri-desktop' || runtimeMode.value === 'tauri-browser';
}

function normalizeBridgeError(err: unknown, fallback: string): Error {
  if (err instanceof DOMException && err.name === 'AbortError') {
    return new Error('档案服务响应超时，请稍后重试');
  }
  if (err instanceof Error) {
    if (err.name === 'AbortError') {
      return new Error('档案服务响应超时，请稍后重试');
    }
    return err.message ? err : new Error(fallback);
  }
  if (typeof err === 'string' && err.trim()) {
    return new Error(err.trim());
  }
  return new Error(fallback);
}

async function callArchiveApi<T extends { ok?: boolean; error?: string }>(
  tauriCmd: string,
  httpPath: string,
  method: 'GET' | 'POST',
  tauriArgs?: Record<string, unknown>,
  httpBody?: Record<string, unknown>,
  timeoutMs = 15_000
): Promise<T> {
  const { runtimeMode, bridgeUrl } = useDesktopBridge();

  if (runtimeMode.value === 'tauri-desktop') {
    let res: T | null;
    try {
      res = await invokeTauriCommand<T>(tauriCmd, tauriArgs);
    } catch (err) {
      throw normalizeBridgeError(err, '档案操作失败');
    }
    if (!res) {
      throw new Error('桌面端档案服务未就绪');
    }
    if (res.ok === false) {
      throw new Error(res.error || '档案操作失败');
    }
    return res;
  }

  if (runtimeMode.value === 'tauri-browser' && bridgeUrl.value) {
    const controller = new AbortController();
    const timer = setTimeout(() => controller.abort(), timeoutMs);
    try {
      const init: RequestInit =
        method === 'POST'
          ? {
              method: 'POST',
              headers: getLocalBridgeHeaders(true),
              body: JSON.stringify(httpBody ?? {}),
              signal: controller.signal
            }
          : {
              method: 'GET',
              headers: getLocalBridgeHeaders(false),
              signal: controller.signal
            };
      const resp = await fetch(`${bridgeUrl.value}${httpPath}`, init);
      let json: T | null = null;
      try {
        json = (await resp.json()) as T;
      } catch {
        json = null;
      }
      if (!resp.ok || !json || json.ok === false) {
        const msg =
          json?.error ||
          (resp.status === 503
            ? '档案服务繁忙，请稍后重试'
            : resp.status === 413
              ? '文件体积超出单次传输上限（45 MB），请使用「导入文件」按钮导入大文件'
              : `档案服务请求失败（HTTP ${resp.status}）`);
        throw new Error(msg);
      }
      return json;
    } catch (err) {
      throw normalizeBridgeError(err, '档案服务通信异常');
    } finally {
      clearTimeout(timer);
    }
  }

  throw new Error('当前为纯网页预览模式，档案柜本地读写需通过三尺台桌面版或桌面版唤起的浏览器使用');
}

export async function getArchiveInfo(): Promise<ArchiveInfo> {
  const res = await callArchiveApi<ArchiveInfo & { ok?: boolean; error?: string }>(
    'archive_get_info',
    '/__sct_api/archive/info',
    'GET'
  );
  return {
    rootDir: res.rootDir,
    defaultDir: res.defaultDir,
    isCustom: res.isCustom,
    exists: res.exists,
    trashCount: res.trashCount,
    totalFiles: res.totalFiles,
    totalDirs: res.totalDirs
  };
}

export async function pickArchiveRoot(): Promise<{ cancelled: boolean; path?: string }> {
  const res = await callArchiveApi<{ ok?: boolean; cancelled?: boolean; path?: string; error?: string }>(
    'archive_pick_root',
    '/__sct_api/archive/pick-root',
    'POST',
    undefined,
    {},
    120_000
  );
  return { cancelled: Boolean(res.cancelled), path: res.path };
}

export async function setArchiveRoot(
  mode: 'set' | 'reset_default',
  targetDir?: string,
  migrate = false
): Promise<ArchiveInfo> {
  const res = await callArchiveApi<ArchiveInfo & { ok?: boolean; error?: string }>(
    'archive_set_root',
    '/__sct_api/archive/set-root',
    'POST',
    { targetDir: targetDir ?? null, mode, migrate },
    { targetDir, mode, migrate },
    60_000
  );
  return {
    rootDir: res.rootDir,
    defaultDir: res.defaultDir,
    isCustom: res.isCustom,
    exists: res.exists,
    trashCount: res.trashCount,
    totalFiles: res.totalFiles,
    totalDirs: res.totalDirs
  };
}

export async function listArchiveDir(relPath = '', showHidden = false): Promise<ArchiveEntry[]> {
  const res = await callArchiveApi<{ ok?: boolean; entries?: ArchiveEntry[]; error?: string }>(
    'archive_list_dir',
    '/__sct_api/archive/list',
    'POST',
    { relPath, showHidden },
    { relPath, showHidden }
  );
  return Array.isArray(res.entries) ? res.entries : [];
}

export async function getArchiveTree(relPath = '', maxDepth = 4, showHidden = false): Promise<ArchiveTreeNode[]> {
  const res = await callArchiveApi<{ ok?: boolean; nodes?: ArchiveTreeNode[]; error?: string }>(
    'archive_tree',
    '/__sct_api/archive/tree',
    'POST',
    { relPath, maxDepth, showHidden },
    { relPath, maxDepth, showHidden }
  );
  return Array.isArray(res.nodes) ? res.nodes : [];
}

export async function searchArchive(
  query: string,
  scopeRelPath = '',
  limit = 100,
  showHidden = false
): Promise<ArchiveEntry[]> {
  const res = await callArchiveApi<{ ok?: boolean; entries?: ArchiveEntry[]; error?: string }>(
    'archive_search',
    '/__sct_api/archive/search',
    'POST',
    { query, scopeRelPath, limit, showHidden },
    { query, scopeRelPath, limit, showHidden }
  );
  return Array.isArray(res.entries) ? res.entries : [];
}

export async function listRecentArchive(limit = 30, showHidden = false): Promise<ArchiveEntry[]> {
  const res = await callArchiveApi<{ ok?: boolean; entries?: ArchiveEntry[]; error?: string }>(
    'archive_recent',
    '/__sct_api/archive/recent',
    'POST',
    { limit, showHidden },
    { limit, showHidden }
  );
  return Array.isArray(res.entries) ? res.entries : [];
}

export async function createArchiveDir(relPath: string): Promise<ArchiveEntry> {
  const res = await callArchiveApi<{ ok?: boolean; entry: ArchiveEntry; error?: string }>(
    'archive_mkdir',
    '/__sct_api/archive/mkdir',
    'POST',
    { relPath },
    { relPath }
  );
  return res.entry;
}

export async function writeArchiveBlob(
  relPath: string,
  blob: Blob,
  conflictMode: 'rename' | 'overwrite' | 'error' = 'rename'
): Promise<ArchiveEntry> {
  if (blob.size > MAX_BROWSER_UPLOAD_BYTES) {
    throw new Error('文件超过 45 MB，请改用「导入文件」按钮通过系统文件选择器直接导入');
  }
  const buf = new Uint8Array(await blob.arrayBuffer());
  const base64 = bytesToBase64(buf);
  const res = await callArchiveApi<{ ok?: boolean; entry: ArchiveEntry; error?: string }>(
    'archive_write_file',
    '/__sct_api/archive/write',
    'POST',
    { relPath, base64, conflictMode },
    { relPath, base64, conflictMode },
    30_000
  );
  return res.entry;
}

export async function readArchiveFile(relPath: string, maxBytes?: number): Promise<ArchiveReadPreviewResult> {
  const res = await callArchiveApi<ArchiveReadPreviewResult & { ok?: boolean; error?: string }>(
    'archive_read_file',
    '/__sct_api/archive/read',
    'POST',
    { relPath, maxBytes: maxBytes ?? null },
    { relPath, maxBytes },
    30_000
  );
  return {
    tooLarge: Boolean(res.tooLarge),
    entry: res.entry,
    maxBytes: res.maxBytes,
    text: res.text ?? null,
    base64: res.base64 ?? null
  };
}

export async function renameArchiveItem(
  relPath: string,
  newName: string
): Promise<{ oldRelPath: string; newRelPath: string; entry: ArchiveEntry }> {
  const res = await callArchiveApi<{
    ok?: boolean;
    oldRelPath: string;
    newRelPath: string;
    entry: ArchiveEntry;
    error?: string;
  }>('archive_rename', '/__sct_api/archive/rename', 'POST', { relPath, newName }, { relPath, newName });
  return {
    oldRelPath: res.oldRelPath,
    newRelPath: res.newRelPath,
    entry: res.entry
  };
}

export async function moveArchiveItems(srcRelPaths: string[], destDirRelPath: string): Promise<MoveOutcome[]> {
  const res = await callArchiveApi<{ ok?: boolean; moved?: MoveOutcome[]; error?: string }>(
    'archive_move',
    '/__sct_api/archive/move',
    'POST',
    { srcRelPaths, destDirRelPath },
    { srcRelPaths, destDirRelPath }
  );
  return Array.isArray(res.moved) ? res.moved : [];
}

export async function trashArchiveItems(relPaths: string[]): Promise<TrashEntry[]> {
  const res = await callArchiveApi<{ ok?: boolean; items?: TrashEntry[]; error?: string }>(
    'archive_trash',
    '/__sct_api/archive/trash',
    'POST',
    { relPaths },
    { relPaths }
  );
  return Array.isArray(res.items) ? res.items : [];
}

export async function listArchiveTrash(): Promise<TrashEntry[]> {
  const res = await callArchiveApi<{ ok?: boolean; items?: TrashEntry[]; error?: string }>(
    'archive_list_trash',
    '/__sct_api/archive/trash',
    'GET'
  );
  return Array.isArray(res.items) ? res.items : [];
}

export async function restoreArchiveTrash(ids: string[]): Promise<MoveOutcome[]> {
  const res = await callArchiveApi<{ ok?: boolean; restored?: MoveOutcome[]; error?: string }>(
    'archive_restore_trash',
    '/__sct_api/archive/trash/restore',
    'POST',
    { ids },
    { ids }
  );
  return Array.isArray(res.restored) ? res.restored : [];
}

export async function emptyArchiveTrash(ids?: string[]): Promise<number> {
  if (Array.isArray(ids) && ids.length === 0) {
    return 0;
  }
  const res = await callArchiveApi<{ ok?: boolean; removed?: number; error?: string }>(
    'archive_empty_trash',
    '/__sct_api/archive/trash/empty',
    'POST',
    { ids: ids ?? null },
    { ids }
  );
  return res.removed ?? 0;
}

export async function openArchiveInOs(relPath = '', reveal = false): Promise<void> {
  await callArchiveApi<{ ok?: boolean; error?: string }>(
    'archive_open_in_os',
    '/__sct_api/archive/open',
    'POST',
    { relPath, reveal },
    { relPath, reveal }
  );
}

export async function importNativeFilesToArchive(destDirRelPath = ''): Promise<ArchiveEntry[]> {
  const res = await callArchiveApi<{ ok?: boolean; entries?: ArchiveEntry[]; error?: string }>(
    'archive_import_native',
    '/__sct_api/archive/import-native',
    'POST',
    { destDirRelPath },
    { destDirRelPath },
    180_000
  );
  return Array.isArray(res.entries) ? res.entries : [];
}

/** 将 Base64 字符串解码为浏览器可用于 img/iframe/download 的 Blob */
export function base64ToBlob(base64: string, mime: string): Blob {
  const binary = atob(base64);
  const len = binary.length;
  const bytes = new Uint8Array(len);
  for (let i = 0; i < len; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return new Blob([bytes], { type: mime || 'application/octet-stream' });
}
