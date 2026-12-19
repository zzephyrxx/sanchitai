/**
 * 统一文件保存工具（桌面端与浏览器端功能对齐）：
 * 1. 桌面端（Tauri）：调用系统原生「另存为」/「选择文件夹」弹窗，返回精确绝对路径，并支持一键在访达/资源管理器中显示；
 * 2. 桌面桥接浏览器（Safari/Firefox 等无 File System Access API 时）：自动复用本机桌面端原生路径选择器；
 * 3. Chrome / Edge 浏览器：优先使用原生 File System Access API（showSaveFilePicker / showDirectoryPicker）；
 * 4. 纯网页降级环境：弹出文件名确认弹窗后再保存至默认下载目录，并明确提示保存位置。
 */
import { h, ref } from 'vue';
import { NButton, NInput } from 'naive-ui';
import { saveAs } from 'file-saver';
import { getLocalBridgeHeaders, invokeTauriCommand, isMacPlatform, useDesktopBridge } from '@/utils/desktop-bridge';

const MAX_NATIVE_EXPORT_BYTES = 64 * 1024 * 1024;

export interface SaveFileTypeOption {
  description: string;
  mime: string;
  extensions: string[];
}

export interface SaveFileOptions {
  suggestedName: string;
  types?: SaveFileTypeOption[];
  prompt?: string;
}

export interface SaveFilesToDirOptions {
  prompt?: string;
  /** 仅用于无目录选择 API 时的降级确认提示 */
  expectedCount?: number;
}

export interface SaveFileResult {
  status: 'saved' | 'cancelled';
  fileName?: string;
  /** 原生保存返回的完整本地绝对路径（文件或目录） */
  filePath?: string;
  /** 批量保存至文件夹时的导出文件数量 */
  fileCount?: number;
  method?: 'native' | 'picker' | 'download';
}

interface FileSystemWritableStreamLike {
  write: (data: Blob) => Promise<void>;
  close: () => Promise<void>;
  abort?: () => Promise<void>;
}

interface FileSystemFileHandleLike {
  name: string;
  createWritable: () => Promise<FileSystemWritableStreamLike>;
}

interface FileSystemDirectoryHandleLike {
  name: string;
  getFileHandle: (name: string, options?: { create?: boolean }) => Promise<FileSystemFileHandleLike>;
}

type ShowSaveFilePickerFn = (options?: {
  suggestedName?: string;
  types?: Array<{
    description?: string;
    accept: Record<string, string[]>;
  }>;
}) => Promise<FileSystemFileHandleLike>;

type ShowDirectoryPickerFn = (options?: { mode?: 'read' | 'readwrite' }) => Promise<FileSystemDirectoryHandleLike>;

interface NativePickFileResponse {
  ok?: boolean;
  cancelled?: boolean;
  busy?: boolean;
  token?: string;
  path?: string;
  fileName?: string;
  error?: string;
}

interface NativeWriteFileResponse {
  ok?: boolean;
  path?: string;
  fileName?: string;
  error?: string;
}

interface NativePickDirResponse {
  ok?: boolean;
  cancelled?: boolean;
  busy?: boolean;
  token?: string;
  dirPath?: string;
  dirName?: string;
  error?: string;
}

function isWindowsPlatform(): boolean {
  return typeof navigator !== 'undefined' && /Win/i.test(navigator.userAgent || navigator.platform || '');
}

function hasTauriDesktopIpc(): boolean {
  const win = window as unknown as { __TAURI_INTERNALS__?: { invoke?: unknown } };
  return typeof win.__TAURI_INTERNALS__?.invoke === 'function';
}

function getBridgeBaseUrl(): string {
  const { runtimeMode, bridgeUrl } = useDesktopBridge();
  return runtimeMode.value === 'tauri-browser' && bridgeUrl.value ? bridgeUrl.value : '';
}

function cleanMimeType(mime: string): string {
  const base = mime.split(';')[0]?.trim().toLowerCase() ?? '';
  return /^[a-z0-9.+-]+\/[a-z0-9.+-]+$/.test(base) ? base : 'application/octet-stream';
}

function normalizeExtensions(extensions: string[]): string[] {
  return extensions
    .map(ext => ext.trim().toLowerCase())
    .filter(Boolean)
    .map(ext => (ext.startsWith('.') ? ext : `.${ext}`));
}

function inferTypeFromFilename(filename: string, blobMime: string): SaveFileTypeOption | null {
  const match = filename.match(/(\.[a-zA-Z0-9]+)$/);
  const ext = match ? match[1].toLowerCase() : '';
  const presetMap: Record<string, SaveFileTypeOption> = {
    '.sctpack': {
      description: '三尺台专属数据包 (.sctpack)',
      mime: 'application/octet-stream',
      extensions: ['.sctpack']
    },
    '.json': { description: 'JSON 数据文件', mime: 'application/json', extensions: ['.json'] },
    '.html': { description: 'HTML 网页文档', mime: 'text/html', extensions: ['.html'] },
    '.csv': { description: 'CSV 表格文件', mime: 'text/csv', extensions: ['.csv'] },
    '.xlsx': {
      description: 'Excel 工作簿 (.xlsx)',
      mime: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
      extensions: ['.xlsx']
    },
    '.md': { description: 'Markdown 文档', mime: 'text/markdown', extensions: ['.md'] },
    '.doc': { description: 'Word 文档', mime: 'application/msword', extensions: ['.doc'] },
    '.docx': {
      description: 'Word 公文文档 (.docx)',
      mime: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
      extensions: ['.docx']
    },
    '.png': { description: 'PNG 图片', mime: 'image/png', extensions: ['.png'] },
    '.jpg': { description: 'JPEG 图片', mime: 'image/jpeg', extensions: ['.jpg', '.jpeg'] },
    '.zip': { description: 'ZIP 压缩包', mime: 'application/zip', extensions: ['.zip'] },
    '.pdf': { description: 'PDF 文档', mime: 'application/pdf', extensions: ['.pdf'] }
  };
  if (ext && presetMap[ext]) return presetMap[ext];
  if (!ext) return null;
  return {
    description: `${ext.slice(1).toUpperCase()} 文件`,
    mime: cleanMimeType(blobMime || 'application/octet-stream'),
    extensions: [ext]
  };
}

function resolveTypeOptions(fallbackMime: string, options: SaveFileOptions): SaveFileTypeOption[] {
  if (options.types?.length) {
    return options.types;
  }
  const inferred = inferTypeFromFilename(options.suggestedName, fallbackMime);
  return inferred ? [inferred] : [];
}

function buildPickerTypes(fallbackMime: string, options: SaveFileOptions) {
  return resolveTypeOptions(fallbackMime, options)
    .map(t => {
      const exts = normalizeExtensions(t.extensions);
      if (!exts.length) return null;
      return {
        description: t.description,
        accept: {
          [cleanMimeType(t.mime)]: exts
        }
      };
    })
    .filter((item): item is { description: string; accept: Record<string, string[]> } => item !== null);
}

function buildNativeFilters(fallbackMime: string, options: SaveFileOptions) {
  return resolveTypeOptions(fallbackMime, options)
    .map(t => ({
      description: t.description,
      extensions: normalizeExtensions(t.extensions)
    }))
    .filter(item => item.extensions.length > 0);
}

function sanitizeSuggestedName(name: string): string {
  const withoutCtrl = Array.from(name || 'export')
    .filter(ch => ch.charCodeAt(0) >= 32)
    .join('');
  const cleaned = withoutCtrl
    .replace(/[/\\:*?"<>|]/g, '·')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/[. ]+$/, '');
  return cleaned || 'export';
}

async function blobToBase64(blob: Blob): Promise<string> {
  if (blob.size > MAX_NATIVE_EXPORT_BYTES) {
    throw new Error('导出文件体积超过 64MB 限制');
  }
  const bytes = new Uint8Array(await blob.arrayBuffer());
  const chunkSize = 0x8000;
  const parts: string[] = [];
  for (let i = 0; i < bytes.length; i += chunkSize) {
    parts.push(String.fromCharCode(...bytes.subarray(i, i + chunkSize)));
  }
  return btoa(parts.join(''));
}

async function postBridgeExport<T>(path: string, body: Record<string, unknown>, timeoutMs = 120_000): Promise<T> {
  const baseUrl = getBridgeBaseUrl();
  if (!baseUrl) {
    throw new Error('未检测到桌面端本地桥接服务');
  }
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const resp = await fetch(`${baseUrl}${path}`, {
      method: 'POST',
      headers: getLocalBridgeHeaders(true),
      body: JSON.stringify(body),
      signal: controller.signal
    });
    if (!resp.ok) {
      throw new Error(`本地导出服务返回 ${resp.status}`);
    }
    return (await resp.json()) as T;
  } finally {
    clearTimeout(timer);
  }
}

async function trySaveFileNative(
  resolveBlob: () => Promise<Blob>,
  safeSuggestedName: string,
  fallbackMime: string,
  options: SaveFileOptions
): Promise<{ handled: boolean; result?: SaveFileResult }> {
  const useTauri = hasTauriDesktopIpc();
  const bridgeUrl = !useTauri ? getBridgeBaseUrl() : '';
  if (!useTauri && !bridgeUrl) {
    return { handled: false };
  }

  const filters = buildNativeFilters(fallbackMime, { ...options, suggestedName: safeSuggestedName });
  let pickRes: NativePickFileResponse | null = null;
  try {
    if (useTauri) {
      pickRes = await invokeTauriCommand<NativePickFileResponse>('pick_export_save_path', {
        suggestedName: safeSuggestedName,
        filters,
        prompt: options.prompt ?? null
      });
    } else {
      pickRes = await postBridgeExport<NativePickFileResponse>('/__sct_api/export/pick-file', {
        suggestedName: safeSuggestedName,
        filters,
        prompt: options.prompt
      });
    }
  } catch {
    return { handled: false };
  }

  if (!pickRes) {
    return { handled: false };
  }
  if (pickRes.busy) {
    window.$message?.warning(pickRes.error || '系统文件保存窗口已打开，请先完成或取消当前选择');
    return { handled: true, result: { status: 'cancelled' } };
  }
  if (!pickRes.ok) {
    return { handled: false };
  }
  if (pickRes.cancelled || !pickRes.token) {
    return { handled: true, result: { status: 'cancelled' } };
  }

  const blob = await resolveBlob();
  const base64 = await blobToBase64(blob);
  let writeRes: NativeWriteFileResponse | null = null;
  if (useTauri) {
    writeRes = await invokeTauriCommand<NativeWriteFileResponse>('write_exported_file', {
      token: pickRes.token,
      base64
    });
  } else {
    writeRes = await postBridgeExport<NativeWriteFileResponse>(
      '/__sct_api/export/write-file',
      { token: pickRes.token, base64 },
      30_000
    );
  }

  if (!writeRes?.ok) {
    throw new Error(writeRes?.error || '写入导出文件失败');
  }

  return {
    handled: true,
    result: {
      status: 'saved',
      fileName: writeRes.fileName || pickRes.fileName || safeSuggestedName,
      filePath: writeRes.path || pickRes.path,
      method: 'native'
    }
  };
}

/** 降级确认弹窗：不支持系统路径选择的纯浏览器环境（如 Safari/Firefox 独立网页）先确认文件名再下载 */
function promptFallbackFilename(suggestedName: string): Promise<string | null> {
  const dialog = window.$dialog;
  if (!dialog) {
    return Promise.resolve(suggestedName);
  }
  return new Promise(resolve => {
    const nameRef = ref(suggestedName);
    let settled = false;
    const finish = (val: string | null) => {
      if (settled) return;
      settled = true;
      resolve(val);
    };

    dialog.create({
      title: '导出文件',
      type: 'info',
      closable: true,
      maskClosable: false,
      positiveText: '确认导出',
      negativeText: '取消',
      content: () =>
        h('div', { class: 'flex flex-col gap-10px pt-4px' }, [
          h(
            'div',
            { class: 'text-12px text-gray-500 leading-relaxed' },
            '当前浏览器不支持直接选择保存目录，确认后将保存至浏览器默认下载目录（使用三尺台桌面版或 Chrome / Edge 浏览器可直接唤起系统「另存为」选择保存位置）。'
          ),
          h(NInput, {
            value: nameRef.value,
            placeholder: '请输入保存文件名',
            'onUpdate:value': (v: string) => {
              nameRef.value = v;
            }
          })
        ]),
      onPositiveClick: () => {
        const clean = nameRef.value.trim();
        finish(clean || suggestedName);
      },
      onNegativeClick: () => {
        finish(null);
      },
      onClose: () => {
        finish(null);
      }
    });
  });
}

function promptFallbackMultiDownload(expectedCount: number): Promise<boolean> {
  const dialog = window.$dialog;
  if (!dialog) {
    return Promise.resolve(true);
  }
  return new Promise(resolve => {
    let settled = false;
    const finish = (val: boolean) => {
      if (settled) return;
      settled = true;
      resolve(val);
    };
    dialog.create({
      title: '批量导出到默认下载目录',
      type: 'info',
      closable: true,
      maskClosable: false,
      positiveText: '开始下载',
      negativeText: '取消',
      content: () =>
        h(
          'div',
          { class: 'text-12.5px text-gray-500 leading-relaxed pt-4px' },
          `当前浏览器不支持选择本地文件夹，将依次下载共 ${expectedCount} 个文件至浏览器默认下载目录（使用三尺台桌面版或 Chrome / Edge 可直接选择保存文件夹）。`
        ),
      onPositiveClick: () => finish(true),
      onNegativeClick: () => finish(false),
      onClose: () => finish(false)
    });
  });
}

/**
 * 弹出路径选择弹窗并写入单个文件（支持取消中止）。
 * 建议优先传入延迟工厂函数 `() => Blob | Promise<Blob>`：
 * 1) 取消选择时不浪费算力生成文件；
 * 2) 浏览器端在点击事件的首个微任务内立刻唤起系统「另存为」弹窗，避免丢失 user gesture 授权。
 */
export async function saveFileWithPicker(
  blobOrFactory: Blob | (() => Blob | Promise<Blob>),
  options: SaveFileOptions
): Promise<SaveFileResult> {
  const safeSuggestedName = sanitizeSuggestedName(options.suggestedName);
  const initialMime = typeof blobOrFactory === 'function' ? '' : blobOrFactory.type;
  const resolveBlob = async () => (typeof blobOrFactory === 'function' ? await blobOrFactory() : blobOrFactory);

  // 1. 桌面端（macOS / Windows / Linux Tauri）：优先使用系统原生「另存为」弹窗
  if (hasTauriDesktopIpc()) {
    const nativeAttempt = await trySaveFileNative(resolveBlob, safeSuggestedName, initialMime, options);
    if (nativeAttempt.handled && nativeAttempt.result) {
      return nativeAttempt.result;
    }
  }

  // 2. 浏览器端（Chrome / Edge）：优先使用 File System Access API
  const picker = (window as unknown as { showSaveFilePicker?: ShowSaveFilePickerFn }).showSaveFilePicker;
  if (typeof picker === 'function') {
    let handle: FileSystemFileHandleLike | null = null;
    try {
      const types = buildPickerTypes(initialMime, { ...options, suggestedName: safeSuggestedName });
      handle = await picker({
        suggestedName: safeSuggestedName,
        ...(types.length ? { types } : {})
      });
    } catch (err) {
      if ((err as DOMException)?.name === 'AbortError') {
        return { status: 'cancelled' };
      }
      // 某些受限上下文可能抛 SecurityError，继续向下尝试桌面桥接或降级弹窗
    }

    if (handle) {
      const blob = await resolveBlob();
      const writable = await handle.createWritable();
      try {
        await writable.write(blob);
        await writable.close();
      } catch (writeErr) {
        await writable.abort?.().catch(() => {});
        throw writeErr;
      }
      return { status: 'saved', fileName: handle.name, method: 'picker' };
    }
  }

  // 3. 桌面桥接模式下的无 File System Access API 浏览器（如 Safari / Firefox）：复用本机原生「另存为」
  if (!hasTauriDesktopIpc() && getBridgeBaseUrl()) {
    const bridgeAttempt = await trySaveFileNative(resolveBlob, safeSuggestedName, initialMime, options);
    if (bridgeAttempt.handled && bridgeAttempt.result) {
      return bridgeAttempt.result;
    }
  }

  // 4. 纯网页降级：确认文件名后保存至默认下载目录
  const chosenName = await promptFallbackFilename(safeSuggestedName);
  if (!chosenName) {
    return { status: 'cancelled' };
  }
  const finalName = sanitizeSuggestedName(chosenName);
  const blob = await resolveBlob();
  saveAs(blob, finalName);
  return { status: 'saved', fileName: finalName, method: 'download' };
}

/**
 * 批量导出多个文件到用户选定的同一个文件夹（桌面端原生目录选择 / Chrome & Edge showDirectoryPicker / 浏览器降级顺序下载）
 */
export async function saveFilesToDirectory(
  producer: (writeFile: (fileName: string, blob: Blob) => Promise<void>) => Promise<number | void>,
  options: SaveFilesToDirOptions = {}
): Promise<SaveFileResult> {
  const promptText = options.prompt || '选择导出保存文件夹';

  const runNativeDir = async (): Promise<{ handled: boolean; result?: SaveFileResult }> => {
    const useTauri = hasTauriDesktopIpc();
    const bridgeUrl = !useTauri ? getBridgeBaseUrl() : '';
    if (!useTauri && !bridgeUrl) return { handled: false };

    let pickRes: NativePickDirResponse | null = null;
    try {
      if (useTauri) {
        pickRes = await invokeTauriCommand<NativePickDirResponse>('pick_export_dir', { prompt: promptText });
      } else {
        pickRes = await postBridgeExport<NativePickDirResponse>('/__sct_api/export/pick-dir', { prompt: promptText });
      }
    } catch {
      return { handled: false };
    }

    if (!pickRes) return { handled: false };
    if (pickRes.busy) {
      window.$message?.warning(pickRes.error || '系统文件夹选择窗口已打开，请先完成或取消当前选择');
      return { handled: true, result: { status: 'cancelled' } };
    }
    if (!pickRes.ok) return { handled: false };
    if (pickRes.cancelled || !pickRes.token) {
      return { handled: true, result: { status: 'cancelled' } };
    }

    const token = pickRes.token;
    let writtenCount = 0;
    try {
      const produced = await producer(async (fileName, blob) => {
        const safeName = sanitizeSuggestedName(fileName);
        const base64 = await blobToBase64(blob);
        let writeRes: NativeWriteFileResponse | null = null;
        if (useTauri) {
          writeRes = await invokeTauriCommand<NativeWriteFileResponse>('write_exported_file_in_dir', {
            token,
            fileName: safeName,
            base64
          });
        } else {
          writeRes = await postBridgeExport<NativeWriteFileResponse>(
            '/__sct_api/export/write-dir-file',
            { token, fileName: safeName, base64 },
            30_000
          );
        }
        if (!writeRes?.ok) {
          throw new Error(writeRes?.error || `写入文件 ${safeName} 失败`);
        }
        writtenCount += 1;
      });
      const count = typeof produced === 'number' ? produced : writtenCount;
      return {
        handled: true,
        result: {
          status: 'saved',
          fileName: pickRes.dirName || pickRes.dirPath,
          filePath: pickRes.dirPath,
          fileCount: count,
          method: 'native'
        }
      };
    } finally {
      if (useTauri) {
        void invokeTauriCommand('release_export_dir', { token }).catch(() => {});
      } else {
        void postBridgeExport('/__sct_api/export/release-dir', { token }, 3000).catch(() => {});
      }
    }
  };

  // 1. 桌面端优先原生目录选择
  if (hasTauriDesktopIpc()) {
    const attempt = await runNativeDir();
    if (attempt.handled && attempt.result) {
      return attempt.result;
    }
  }

  // 2. 浏览器端优先使用 showDirectoryPicker
  const dirPicker = (window as unknown as { showDirectoryPicker?: ShowDirectoryPickerFn }).showDirectoryPicker;
  if (typeof dirPicker === 'function') {
    let dirHandle: FileSystemDirectoryHandleLike | null = null;
    try {
      dirHandle = await dirPicker({ mode: 'readwrite' });
    } catch (err) {
      if ((err as DOMException)?.name === 'AbortError') {
        return { status: 'cancelled' };
      }
    }
    if (dirHandle) {
      let writtenCount = 0;
      const produced = await producer(async (fileName, blob) => {
        const safeName = sanitizeSuggestedName(fileName);
        const fh = await dirHandle!.getFileHandle(safeName, { create: true });
        const writable = await fh.createWritable();
        try {
          await writable.write(blob);
          await writable.close();
        } catch (writeErr) {
          await writable.abort?.().catch(() => {});
          throw writeErr;
        }
        writtenCount += 1;
      });
      return {
        status: 'saved',
        fileName: dirHandle.name,
        fileCount: typeof produced === 'number' ? produced : writtenCount,
        method: 'picker'
      };
    }
  }

  // 3. 桌面桥接模式下的其它浏览器复用原生目录选择
  if (!hasTauriDesktopIpc() && getBridgeBaseUrl()) {
    const attempt = await runNativeDir();
    if (attempt.handled && attempt.result) {
      return attempt.result;
    }
  }

  // 4. 纯网页降级：确认后逐个保存至浏览器默认下载目录
  const confirmed = await promptFallbackMultiDownload(options.expectedCount ?? 2);
  if (!confirmed) {
    return { status: 'cancelled' };
  }
  let writtenCount = 0;
  const produced = await producer(async (fileName, blob) => {
    saveAs(blob, sanitizeSuggestedName(fileName));
    writtenCount += 1;
    await new Promise(resolve => {
      window.setTimeout(resolve, 80);
    });
  });
  return {
    status: 'saved',
    fileName: '默认下载目录',
    fileCount: typeof produced === 'number' ? produced : writtenCount,
    method: 'download'
  };
}

/** 在系统文件管理器中定位并高亮显示本次导出的文件或打开文件夹 */
export async function revealExportedPath(path: string): Promise<boolean> {
  if (!path) return false;
  try {
    if (hasTauriDesktopIpc()) {
      const res = await invokeTauriCommand<{ ok?: boolean }>('reveal_exported_path', { path });
      return Boolean(res?.ok);
    }
    if (getBridgeBaseUrl()) {
      const res = await postBridgeExport<{ ok?: boolean }>('/__sct_api/export/reveal', { path }, 5000);
      return Boolean(res?.ok);
    }
  } catch {
    /* ignore */
  }
  return false;
}

async function copyExportPathText(path: string): Promise<void> {
  try {
    if (navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(path);
      window.$message?.success('已复制保存路径');
      return;
    }
  } catch {
    /* ignore */
  }
  window.$message?.info(path);
}

/**
 * 统一展示导出成功与保存位置提示：
 * - 桌面端 / 桥接原生保存：弹出带精确绝对路径的通知，附带「在访达/资源管理器中显示」与「复制路径」快捷按钮；
 * - 浏览器路径选择器：提示已保存至所选位置及文件名；
 * - 降级下载：提示已保存至浏览器默认下载目录及文件名。
 */
export function notifyExportSaved(res: SaveFileResult, title: string, detailNote?: string): void {
  if (res.status !== 'saved') return;

  const isMultiDir = typeof res.fileCount === 'number' && res.fileCount > 0;

  if (res.method === 'native' && res.filePath && window.$notification) {
    const savedPath = res.filePath;
    const revealLabel = isMultiDir
      ? '打开保存文件夹'
      : isMacPlatform
        ? '在访达中显示'
        : isWindowsPlatform()
          ? '在资源管理器中显示'
          : '打开所在目录';
    const note = window.$notification.success({
      title,
      duration: 6500,
      keepAliveOnHover: true,
      content: () =>
        h('div', { class: 'flex flex-col gap-4px text-12px leading-relaxed' }, [
          detailNote ? h('div', { class: 'text-[var(--sct-muted)]' }, detailNote) : null,
          h(
            'div',
            { class: 'text-[var(--sct-muted)]' },
            isMultiDir ? `共保存 ${res.fileCount} 个文件，保存位置：` : '保存位置：'
          ),
          h(
            'div',
            {
              class:
                'select-all break-all rounded-6px bg-[var(--sct-soft)] px-8px py-5px font-mono text-11.5px text-[var(--sct-ink)]'
            },
            savedPath
          )
        ]),
      action: () =>
        h('div', { class: 'flex items-center gap-6px' }, [
          h(
            NButton,
            {
              size: 'tiny',
              type: 'primary',
              secondary: true,
              onClick: async () => {
                const ok = await revealExportedPath(savedPath);
                if (ok) {
                  note.destroy();
                } else {
                  window.$message?.warning('无法打开所在目录，请检查文件是否已移动');
                }
              }
            },
            () => revealLabel
          ),
          h(
            NButton,
            {
              size: 'tiny',
              quaternary: true,
              onClick: () => {
                void copyExportPathText(savedPath);
              }
            },
            () => '复制路径'
          )
        ])
    });
    return;
  }

  if (res.method === 'picker') {
    const loc = isMultiDir
      ? `共 ${res.fileCount} 个文件已保存至所选文件夹「${res.fileName || ''}」`
      : `已保存至所选位置（${res.fileName || ''}）`;
    window.$message?.success(detailNote ? `${title}：${loc} · ${detailNote}` : `${title}：${loc}`, {
      duration: 4500
    });
    return;
  }

  const fallbackLoc = isMultiDir
    ? `共 ${res.fileCount} 个文件已保存至浏览器默认下载目录`
    : `已保存至浏览器默认下载目录（${res.fileName || ''}）`;
  window.$message?.success(detailNote ? `${title}：${fallbackLoc} · ${detailNote}` : `${title}：${fallbackLoc}`, {
    duration: 4500
  });
}
