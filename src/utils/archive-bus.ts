/**
 * 全局「存入档案柜」统一调用总线
 *
 * 任意业务模块均可调用 promptSaveToArchive() 唤起全局 ArchiveSaveModal，
 * 自动按日期与模板推荐目标学期/月度目录，支持建事项子文件夹或降级为外部另存为。
 */
import type { SaveFileTypeOption } from '@/utils/save-file';

export interface ArchiveSaveRequest {
  blobOrFactory: Blob | (() => Blob | Promise<Blob>);
  suggestedName: string;
  types?: SaveFileTypeOption[];
  /** 业务发生日期 YYYY-MM-DD（默认今日，用于自动推荐学期/月份目录） */
  date?: string;
  sourceModule: Sct.ArchiveSourceModule;
  sourceId?: string;
  sourceLabel?: string;
  /** 若该事项通常产生多份材料，可推荐子文件夹名（如 2026-12-15_支委会） */
  suggestedTaskFolder?: string;
  /** 默认是否勾选归入事项子文件夹 */
  defaultUseTaskFolder?: boolean;
  defaultTags?: string[];
  defaultNote?: string;
}

export interface ArchiveSaveResult {
  status: 'archived' | 'exported' | 'cancelled';
  relPath?: string;
  fileName?: string;
}

type ArchiveModalHandler = (req: ArchiveSaveRequest) => Promise<ArchiveSaveResult>;

let activeHandler: ArchiveModalHandler | null = null;

export function registerArchiveSaveModal(handler: ArchiveModalHandler): () => void {
  activeHandler = handler;
  return () => {
    if (activeHandler === handler) {
      activeHandler = null;
    }
  };
}

export function promptSaveToArchive(req: ArchiveSaveRequest): Promise<ArchiveSaveResult> {
  if (!activeHandler) {
    window.$message?.warning('档案柜弹窗尚未初始化，请稍后重试');
    return Promise.resolve({ status: 'cancelled' });
  }
  return activeHandler(req);
}
