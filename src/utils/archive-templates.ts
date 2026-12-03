/**
 * 档案柜目录结构模板引擎 & 文件分类纯函数
 *
 * 支持高校学期制（春季/秋季学期 → 月度工作 → 单文件或事项子文件夹）、自然年度制与自定义命名规则。
 */
import dayjs from 'dayjs';

export const DEFAULT_ARCHIVE_TEMPLATE_CONFIG: Sct.ArchiveTemplateConfig = {
  scheme: 'semester',
  springStartMonth: 2,
  springEndMonth: 7,
  periodPattern: '{year}年{term}学期',
  monthPattern: '{year}年{monthPad}月工作',
  taskFolderPattern: '{date}_{title}',
  presetSubfolders: ['三会一课', '发展党员', '党费与台账', '公文与材料', '活动影像'],
  pinnedFolders: []
};

export interface ArchiveSourceMeta {
  labelZh: string;
  labelEn: string;
  icon: string;
  color: string;
  soft: string;
}

export const ARCHIVE_SOURCE_MODULE_META: Record<Sct.ArchiveSourceModule, ArchiveSourceMeta> = {
  docs: {
    labelZh: '材料库',
    labelEn: 'Docs',
    icon: 'lucide:file-text',
    color: '#2563eb',
    soft: 'rgba(37,99,235,0.12)'
  },
  meetings: {
    labelZh: '三会一课',
    labelEn: 'Meetings',
    icon: 'lucide:presentation',
    color: '#A81C24',
    soft: 'rgba(168,28,36,0.12)'
  },
  calendar: {
    labelZh: '台历',
    labelEn: 'Calendar',
    icon: 'lucide:calendar-days',
    color: '#A81C24',
    soft: 'rgba(168,28,36,0.12)'
  },
  fees: { labelZh: '党费收缴', labelEn: 'Dues', icon: 'lucide:coins', color: '#15803d', soft: 'rgba(21,128,61,0.12)' },
  members: {
    labelZh: '人员',
    labelEn: 'Members',
    icon: 'lucide:users-round',
    color: '#0f766e',
    soft: 'rgba(15,118,110,0.12)'
  },
  transfer: {
    labelZh: '组织关系转接',
    labelEn: 'Transfer',
    icon: 'lucide:arrow-left-right',
    color: '#7c5cd6',
    soft: 'rgba(124,92,214,0.12)'
  },
  development: {
    labelZh: '党员发展',
    labelEn: 'Development',
    icon: 'lucide:route',
    color: '#b45309',
    soft: 'rgba(180,83,9,0.12)'
  },
  talks: {
    labelZh: '谈心谈话',
    labelEn: 'Talks',
    icon: 'lucide:messages-square',
    color: '#0f766e',
    soft: 'rgba(15,118,110,0.12)'
  },
  points: {
    labelZh: '党员积分',
    labelEn: 'Points',
    icon: 'lucide:award',
    color: '#d97706',
    soft: 'rgba(217,119,6,0.12)'
  },
  volunteer: {
    labelZh: '志愿时长',
    labelEn: 'Volunteer',
    icon: 'lucide:heart-handshake',
    color: '#16a34a',
    soft: 'rgba(22,163,74,0.12)'
  },
  birthday: {
    labelZh: '政治生日',
    labelEn: 'Birthday',
    icon: 'lucide:gift',
    color: '#A81C24',
    soft: 'rgba(168,28,36,0.12)'
  },
  policy: {
    labelZh: '政策文件',
    labelEn: 'Policy',
    icon: 'lucide:landmark',
    color: '#A81C24',
    soft: 'rgba(168,28,36,0.12)'
  },
  manual: {
    labelZh: '手动导入',
    labelEn: 'Imported',
    icon: 'lucide:folder-input',
    color: '#64748b',
    soft: 'rgba(100,116,139,0.12)'
  }
};

export function normalizeArchiveTemplateConfig(raw: unknown): Sct.ArchiveTemplateConfig {
  if (!raw || typeof raw !== 'object') {
    return {
      ...DEFAULT_ARCHIVE_TEMPLATE_CONFIG,
      presetSubfolders: [...DEFAULT_ARCHIVE_TEMPLATE_CONFIG.presetSubfolders],
      pinnedFolders: []
    };
  }
  const src = raw as Partial<Sct.ArchiveTemplateConfig>;
  const scheme: Sct.ArchivePeriodScheme = src.scheme === 'year' || src.scheme === 'custom' ? src.scheme : 'semester';
  const springStart =
    typeof src.springStartMonth === 'number' && src.springStartMonth >= 1 && src.springStartMonth <= 6
      ? Math.round(src.springStartMonth)
      : DEFAULT_ARCHIVE_TEMPLATE_CONFIG.springStartMonth;
  const springEnd =
    typeof src.springEndMonth === 'number' && src.springEndMonth >= springStart && src.springEndMonth <= 11
      ? Math.round(src.springEndMonth)
      : DEFAULT_ARCHIVE_TEMPLATE_CONFIG.springEndMonth;

  const defaultPeriodPattern = scheme === 'year' ? '{year}年度' : DEFAULT_ARCHIVE_TEMPLATE_CONFIG.periodPattern;
  const periodPattern =
    typeof src.periodPattern === 'string' && src.periodPattern.trim() ? src.periodPattern.trim() : defaultPeriodPattern;
  const monthPattern =
    typeof src.monthPattern === 'string' && src.monthPattern.trim()
      ? src.monthPattern.trim()
      : DEFAULT_ARCHIVE_TEMPLATE_CONFIG.monthPattern;
  const taskFolderPattern =
    typeof src.taskFolderPattern === 'string' && src.taskFolderPattern.trim()
      ? src.taskFolderPattern.trim()
      : DEFAULT_ARCHIVE_TEMPLATE_CONFIG.taskFolderPattern;
  const presetSubfolders = Array.isArray(src.presetSubfolders)
    ? src.presetSubfolders.map(s => sanitizeArchiveSegment(String(s))).filter(Boolean)
    : [...DEFAULT_ARCHIVE_TEMPLATE_CONFIG.presetSubfolders];
  const pinnedFolders = Array.isArray(src.pinnedFolders)
    ? Array.from(new Set(src.pinnedFolders.map(p => joinRelPath(String(p))).filter(Boolean)))
    : [];

  return {
    scheme,
    springStartMonth: springStart,
    springEndMonth: springEnd,
    periodPattern,
    monthPattern,
    taskFolderPattern,
    presetSubfolders,
    pinnedFolders
  };
}

const WINDOWS_RESERVED_NAME_RE = /^(con|prn|aux|nul|com[1-9]|lpt[1-9])(\..*)?$/i;

/** 清洗跨平台合法路径片段（兼容 macOS 与 Windows 文件系统） */
export function sanitizeArchiveSegment(raw: string): string {
  const withoutCtrl = Array.from(raw || '')
    .filter(ch => ch.charCodeAt(0) >= 32)
    .join('');
  const cleaned = withoutCtrl
    .replace(/[/\\:*?"<>|]/g, '·')
    .replace(/\s+/g, ' ')
    .trim()
    .replace(/[. ]+$/, '');
  if (!cleaned || cleaned === '.' || cleaned === '..' || cleaned.startsWith('.sct-')) {
    return '';
  }
  if (WINDOWS_RESERVED_NAME_RE.test(cleaned)) {
    return `_${cleaned}`;
  }
  return cleaned;
}

/** 拼接 POSIX 风格的相对路径 */
export function joinRelPath(...parts: Array<string | undefined | null>): string {
  return parts
    .flatMap(p => (p ? p.replace(/\\/g, '/').split('/') : []))
    .map(seg => seg.trim())
    .filter(Boolean)
    .join('/');
}

export function parentRelPath(relPath: string): string {
  const parts = joinRelPath(relPath).split('/').filter(Boolean);
  parts.pop();
  return parts.join('/');
}

export function baseNameOf(relPath: string): string {
  const parts = joinRelPath(relPath).split('/').filter(Boolean);
  return parts[parts.length - 1] ?? '';
}

/** 计算给定日期所属的「周期/年度/学期」一级目录名 */
export function resolvePeriodFolderName(
  dateInput: string | Date | dayjs.Dayjs | undefined,
  config: Sct.ArchiveTemplateConfig
): string {
  const d = dateInput ? dayjs(dateInput) : dayjs();
  const valid = d.isValid() ? d : dayjs();
  const y = valid.year();
  const m = valid.month() + 1;

  if (config.scheme === 'year') {
    return (
      sanitizeArchiveSegment(
        config.periodPattern
          .replaceAll('{year}', String(y))
          .replaceAll('{nextYear}', String(y + 1))
          .replaceAll('{term}', '全')
      ) || `${y}年度`
    );
  }

  // 高校学期制：springStartMonth..springEndMonth 为春季学期；其余为秋季学期。
  // 跨年月份（如 1 月 < springStartMonth）归属上一年的秋季学期（例如 2027-01 → 2026年秋季学期）。
  const isSpring = m >= config.springStartMonth && m <= config.springEndMonth;
  const termYear = !isSpring && m < config.springStartMonth ? y - 1 : y;
  const term = isSpring ? '春季' : '秋季';

  return (
    sanitizeArchiveSegment(
      config.periodPattern
        .replaceAll('{year}', String(termYear))
        .replaceAll('{nextYear}', String(termYear + 1))
        .replaceAll('{term}', term)
    ) || `${termYear}年${term}学期`
  );
}

/** 计算给定日期所属的「月份」二级目录名 */
export function resolveMonthFolderName(
  dateInput: string | Date | dayjs.Dayjs | undefined,
  config: Sct.ArchiveTemplateConfig
): string {
  const d = dateInput ? dayjs(dateInput) : dayjs();
  const valid = d.isValid() ? d : dayjs();
  const y = valid.year();
  const m = valid.month() + 1;
  const mPad = String(m).padStart(2, '0');
  return (
    sanitizeArchiveSegment(
      config.monthPattern
        .replaceAll('{year}', String(y))
        .replaceAll('{month}', String(m))
        .replaceAll('{monthPad}', mPad)
    ) || `${y}年${mPad}月工作`
  );
}

/** 计算推荐的事项子文件夹名 */
export function resolveTaskFolderName(
  opts: { date?: string; title: string; kind?: string },
  config: Sct.ArchiveTemplateConfig
): string {
  const d = opts.date ? dayjs(opts.date) : dayjs();
  const dateText = (d.isValid() ? d : dayjs()).format('YYYY-MM-DD');
  const cleanTitle = sanitizeArchiveSegment(opts.title) || '专项工作';
  const cleanKind = sanitizeArchiveSegment(opts.kind || '');
  const raw = config.taskFolderPattern
    .replaceAll('{date}', dateText)
    .replaceAll('{kind}', cleanKind)
    .replaceAll('{title}', cleanTitle)
    .replace(/__+/g, '_')
    .replace(/^_|_$/g, '');
  return sanitizeArchiveSegment(raw) || `${dateText}_${cleanTitle}`;
}

/** 推荐归档目录路径（一级周期 / 二级月份 / 可选事项子目录） */
export function resolveRecommendedDirPath(
  dateInput: string | Date | dayjs.Dayjs | undefined,
  config: Sct.ArchiveTemplateConfig,
  taskSubfolder?: string
): string {
  const period = resolvePeriodFolderName(dateInput, config);
  const month = resolveMonthFolderName(dateInput, config);
  const sub = taskSubfolder ? sanitizeArchiveSegment(taskSubfolder) : '';
  return joinRelPath(period, month, sub);
}

/** 列出当前日期所在整个学期（或全年）的全部月度目录路径，供「一键初始化本学期目录」使用 */
export function resolveCurrentPeriodMonthPaths(
  dateInput: string | Date | dayjs.Dayjs | undefined,
  config: Sct.ArchiveTemplateConfig
): { periodDir: string; monthDirs: string[] } {
  const d = dateInput ? dayjs(dateInput) : dayjs();
  const valid = d.isValid() ? d : dayjs();
  const y = valid.year();
  const m = valid.month() + 1;
  const periodDir = resolvePeriodFolderName(valid, config);

  if (config.scheme === 'year') {
    const monthDirs = Array.from({ length: 12 }, (_, idx) => {
      const sample = dayjs(new Date(y, idx, 1));
      return joinRelPath(periodDir, resolveMonthFolderName(sample, config));
    });
    return { periodDir, monthDirs };
  }

  const isSpring = m >= config.springStartMonth && m <= config.springEndMonth;
  if (isSpring) {
    const monthDirs: string[] = [];
    for (let cur = config.springStartMonth; cur <= config.springEndMonth; cur += 1) {
      monthDirs.push(joinRelPath(periodDir, resolveMonthFolderName(dayjs(new Date(y, cur - 1, 1)), config)));
    }
    return { periodDir, monthDirs };
  }

  const baseYear = m < config.springStartMonth ? y - 1 : y;
  const monthDirs: string[] = [];
  for (let cur = config.springEndMonth + 1; cur <= 12; cur += 1) {
    monthDirs.push(joinRelPath(periodDir, resolveMonthFolderName(dayjs(new Date(baseYear, cur - 1, 1)), config)));
  }
  for (let cur = 1; cur < config.springStartMonth; cur += 1) {
    monthDirs.push(joinRelPath(periodDir, resolveMonthFolderName(dayjs(new Date(baseYear + 1, cur - 1, 1)), config)));
  }
  return { periodDir, monthDirs };
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes < 1024) return `${bytes} B`;
  const kb = bytes / 1024;
  if (kb < 1024) return `${kb.toFixed(kb < 10 ? 1 : 0)} KB`;
  const mb = kb / 1024;
  if (mb < 1024) return `${mb.toFixed(mb < 10 ? 2 : 1)} MB`;
  return `${(mb / 1024).toFixed(2)} GB`;
}

export type ArchiveFileVisualKind =
  | 'folder'
  | 'word'
  | 'excel'
  | 'ppt'
  | 'pdf'
  | 'image'
  | 'markdown'
  | 'text'
  | 'archive'
  | 'media'
  | 'other';

export interface FileVisualMeta {
  kind: ArchiveFileVisualKind;
  labelZh: string;
  labelEn: string;
  icon: string;
  color: string;
  soft: string;
  previewable: boolean;
}

export function classifyArchiveEntry(entry: { isDir: boolean; ext: string }): FileVisualMeta {
  if (entry.isDir) {
    return {
      kind: 'folder',
      labelZh: '文件夹',
      labelEn: 'Folder',
      icon: 'lucide:folder',
      color: '#d97706',
      soft: 'rgba(217, 119, 6, 0.14)',
      previewable: false
    };
  }
  const ext = (entry.ext || '').toLowerCase();
  if (ext === 'doc' || ext === 'docx' || ext === 'wps') {
    return {
      kind: 'word',
      labelZh: 'Word 文档',
      labelEn: 'Word Doc',
      icon: 'lucide:file-text',
      color: '#2563eb',
      soft: 'rgba(37, 99, 235, 0.12)',
      previewable: false
    };
  }
  if (ext === 'xls' || ext === 'xlsx' || ext === 'csv') {
    return {
      kind: 'excel',
      labelZh: ext === 'csv' ? 'CSV 表格' : 'Excel 表格',
      labelEn: ext === 'csv' ? 'CSV Table' : 'Spreadsheet',
      icon: 'lucide:file-spreadsheet',
      color: '#16a34a',
      soft: 'rgba(22, 163, 74, 0.12)',
      previewable: ext === 'csv'
    };
  }
  if (ext === 'ppt' || ext === 'pptx') {
    return {
      kind: 'ppt',
      labelZh: '演示文稿',
      labelEn: 'Slides',
      icon: 'lucide:presentation',
      color: '#ea580c',
      soft: 'rgba(234, 88, 12, 0.12)',
      previewable: false
    };
  }
  if (ext === 'pdf') {
    return {
      kind: 'pdf',
      labelZh: 'PDF 文档',
      labelEn: 'PDF',
      icon: 'lucide:file-badge',
      color: '#dc2626',
      soft: 'rgba(220, 38, 38, 0.12)',
      previewable: true
    };
  }
  if (['png', 'jpg', 'jpeg', 'gif', 'webp', 'svg', 'bmp'].includes(ext)) {
    return {
      kind: 'image',
      labelZh: '图片',
      labelEn: 'Image',
      icon: 'lucide:image',
      color: '#0d9488',
      soft: 'rgba(13, 148, 136, 0.12)',
      previewable: true
    };
  }
  if (ext === 'md' || ext === 'markdown') {
    return {
      kind: 'markdown',
      labelZh: 'Markdown',
      labelEn: 'Markdown',
      icon: 'lucide:file-code-2',
      color: '#7c3aed',
      soft: 'rgba(124, 58, 237, 0.12)',
      previewable: true
    };
  }
  if (['txt', 'json', 'log', 'xml', 'html', 'htm', 'yaml', 'yml'].includes(ext)) {
    return {
      kind: 'text',
      labelZh: '文本文件',
      labelEn: 'Text',
      icon: 'lucide:file-code',
      color: '#475569',
      soft: 'rgba(71, 85, 105, 0.12)',
      previewable: true
    };
  }
  if (['zip', 'rar', '7z', 'tar', 'gz', 'sctpack'].includes(ext)) {
    return {
      kind: 'archive',
      labelZh: '压缩/数据包',
      labelEn: 'Archive',
      icon: 'lucide:file-archive',
      color: '#9333ea',
      soft: 'rgba(147, 51, 234, 0.12)',
      previewable: false
    };
  }
  if (['mp4', 'mov', 'avi', 'mkv', 'mp3', 'wav', 'm4a'].includes(ext)) {
    return {
      kind: 'media',
      labelZh: '音视频',
      labelEn: 'Media',
      icon: 'lucide:film',
      color: '#db2777',
      soft: 'rgba(219, 39, 119, 0.12)',
      previewable: false
    };
  }
  return {
    kind: 'other',
    labelZh: ext ? `${ext.toUpperCase()} 文件` : '文件',
    labelEn: ext ? `${ext.toUpperCase()} File` : 'File',
    icon: 'lucide:file',
    color: '#64748b',
    soft: 'rgba(100, 116, 139, 0.12)',
    previewable: false
  };
}
