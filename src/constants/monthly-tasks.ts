/**
 * 台历右侧栏「本月必办」可拖拽排期默认模板与纯函数统计工具
 *
 * 依据《中国共产党支部工作条例（试行）》常规组织生活频次预设，支持用户自由增删改。
 */
import dayjs from 'dayjs';

export const DEFAULT_MONTHLY_TASK_TEMPLATES: readonly Sct.MonthlyTaskTemplate[] = [
  {
    id: 'mt-committee',
    title: '支部委员会',
    category: '组织生活',
    kind: '支委会',
    cadence: 'monthly',
    targetCount: 1,
    defaultStart: '14:00',
    defaultEnd: '16:00',
    defaultAgenda: ['审议本月支部工作安排', '上月重点任务销号与分工'],
    note: '一般每月召开 1 次，须半数以上委员到会',
    builtin: true,
    enabled: true
  },
  {
    id: 'mt-party-day',
    title: '主题党日活动',
    category: '组织生活',
    kind: '主题党日',
    cadence: 'monthly',
    targetCount: 1,
    defaultStart: '14:00',
    defaultEnd: '15:30',
    defaultAgenda: ['专题政治理论学习', '主题研讨或志愿实践'],
    note: '每月相对固定 1 天开展',
    builtin: true,
    enabled: true
  },
  {
    id: 'mt-party-group',
    title: '党小组会',
    category: '组织生活',
    kind: '党小组会',
    cadence: 'monthly',
    targetCount: 1,
    defaultStart: '15:00',
    defaultEnd: '16:30',
    defaultAgenda: ['政治学习与思想汇报交流', '落实支部近期工作任务'],
    note: '一般每月 1 次，按党小组分别开展',
    builtin: true,
    enabled: true
  },
  {
    id: 'mt-fee-check',
    title: '月度党费收缴核对',
    category: '党务常规',
    kind: '日常事务',
    cadence: 'monthly',
    targetCount: 1,
    defaultStart: '09:00',
    defaultEnd: '10:30',
    defaultAgenda: ['核对本月党员党费收缴台账', '登记已缴并提醒未缴成员'],
    note: '按月收缴党费并及时上缴学院党委',
    builtin: true,
    enabled: true
  },
  {
    id: 'mt-assembly',
    title: '支部党员大会',
    category: '组织生活',
    kind: '党员大会',
    cadence: 'quarterly',
    targetCount: 1,
    defaultStart: '16:00',
    defaultEnd: '18:00',
    defaultAgenda: ['传达上级党组织重要精神', '讨论表决支部重大事项'],
    note: '一般每季度召开 1 次',
    builtin: true,
    enabled: true
  },
  {
    id: 'mt-lesson',
    title: '专题党课',
    category: '理论学习',
    kind: '党课',
    cadence: 'quarterly',
    targetCount: 1,
    defaultStart: '16:30',
    defaultEnd: '17:30',
    defaultAgenda: ['支部书记/支委讲授专题党课', '学习体会交流研讨'],
    note: '一般每季度至少 1 次（可并入党员大会）',
    builtin: true,
    enabled: true
  },
  {
    id: 'mt-talks',
    title: '谈心谈话推进',
    category: '党务常规',
    kind: '日常事务',
    cadence: 'monthly',
    targetCount: 1,
    defaultStart: '14:00',
    defaultEnd: '15:00',
    defaultAgenda: ['与入党申请人/积极分子或党员开展谈心谈话', '同步记录至谈心谈话台账'],
    note: '关注新递交入党申请书 1 个月内必谈要求',
    builtin: true,
    enabled: true
  }
];

export const CADENCE_LABELS: Record<Sct.MonthlyTaskCadence, { zh: string; en: string; shortZh: string }> = {
  monthly: { zh: '每月必办', en: 'Monthly', shortZh: '月度' },
  quarterly: { zh: '每季必办', en: 'Quarterly', shortZh: '季度' },
  yearly: { zh: '每年必办', en: 'Yearly', shortZh: '年度' },
  custom: { zh: '常用事项', en: 'Custom', shortZh: '常用' }
};

export function cloneDefaultMonthlyTemplates(): Sct.MonthlyTaskTemplate[] {
  return DEFAULT_MONTHLY_TASK_TEMPLATES.map(tpl => ({
    ...tpl,
    defaultAgenda: tpl.defaultAgenda ? [...tpl.defaultAgenda] : undefined
  }));
}

/** 将任意时间字符串规范化为严格 `HH:mm`（兼容全角冒号与单位数小时），非法则回退 */
export function normalizeStrictHHMM(raw: unknown, fallback: string): string {
  if (typeof raw !== 'string') return fallback;
  const cleaned = raw.trim().replace(/：/g, ':');
  const m = cleaned.match(/^(\d{1,2}):(\d{1,2})$/);
  if (!m) return fallback;
  const h = Number.parseInt(m[1], 10);
  const min = Number.parseInt(m[2], 10);
  if (Number.isNaN(h) || Number.isNaN(min) || h < 0 || h > 23 || min < 0 || min > 59) {
    return fallback;
  }
  return `${String(h).padStart(2, '0')}:${String(min).padStart(2, '0')}`;
}

export function hhmmToMinutes(hhmm: string): number | null {
  const m = hhmm.match(/^([01]\d|2[0-3]):([0-5]\d)$/);
  if (!m) return null;
  return Number.parseInt(m[1], 10) * 60 + Number.parseInt(m[2], 10);
}

export function normalizeMonthlyTaskTemplates(raw: unknown): Sct.MonthlyTaskTemplate[] {
  if (!Array.isArray(raw) || raw.length === 0) {
    return cloneDefaultMonthlyTemplates();
  }
  const parsed = raw
    .filter((item): item is Partial<Sct.MonthlyTaskTemplate> => Boolean(item && typeof item === 'object'))
    .map((item, idx): Sct.MonthlyTaskTemplate | null => {
      const title = typeof item.title === 'string' ? item.title.trim() : '';
      if (!title) return null;
      const cadence: Sct.MonthlyTaskCadence =
        item.cadence === 'monthly' ||
        item.cadence === 'quarterly' ||
        item.cadence === 'yearly' ||
        item.cadence === 'custom'
          ? item.cadence
          : 'monthly';
      const defaultStart = normalizeStrictHHMM(item.defaultStart, '14:00');
      let defaultEnd = normalizeStrictHHMM(item.defaultEnd, '16:00');
      const sMin = hhmmToMinutes(defaultStart) ?? 14 * 60;
      const eMin = hhmmToMinutes(defaultEnd) ?? 16 * 60;
      if (eMin <= sMin) {
        const nextEnd = Math.min(sMin + 90, 23 * 60 + 45);
        defaultEnd = `${String(Math.floor(nextEnd / 60)).padStart(2, '0')}:${String(nextEnd % 60).padStart(2, '0')}`;
      }
      return {
        id: typeof item.id === 'string' && item.id.trim() ? item.id.trim() : `mt-custom-${idx}`,
        title,
        category: (item.category as Sct.EventCategory) || '组织生活',
        kind: typeof item.kind === 'string' && item.kind.trim() ? item.kind.trim() : '其他',
        cadence,
        targetCount: typeof item.targetCount === 'number' && item.targetCount > 0 ? Math.round(item.targetCount) : 1,
        defaultStart,
        defaultEnd,
        defaultLocation:
          typeof item.defaultLocation === 'string' ? item.defaultLocation.trim() || undefined : undefined,
        defaultAgenda: Array.isArray(item.defaultAgenda)
          ? item.defaultAgenda.map(s => String(s).trim()).filter(Boolean)
          : undefined,
        note: typeof item.note === 'string' ? item.note.trim() || undefined : undefined,
        builtin: Boolean(item.builtin),
        enabled: item.enabled !== false
      };
    })
    .filter((item): item is Sct.MonthlyTaskTemplate => item !== null);

  return parsed.length > 0 ? parsed : cloneDefaultMonthlyTemplates();
}

/** 计算时间跨度（分钟），用于拖拽到具体时段时保留模板默认时长 */
export function computeTemplateDurationMinutes(
  tpl: Pick<Sct.MonthlyTaskTemplate, 'defaultStart' | 'defaultEnd'>
): number {
  const parse = (hhmm: string): number | null => {
    const [h, m] = hhmm.split(':').map(Number);
    if (Number.isNaN(h) || Number.isNaN(m)) return null;
    return h * 60 + m;
  };
  const s = parse(tpl.defaultStart);
  const e = parse(tpl.defaultEnd);
  if (s === null || e === null || e <= s) return 90;
  return Math.min(Math.max(e - s, 30), 8 * 60);
}

/** 根据周期计算统计区间（YYYY-MM-DD 起止） */
export function getCadenceRangeForMonth(
  year: number,
  monthZeroBased: number,
  cadence: Sct.MonthlyTaskCadence
): { start: string; end: string; periodLabelZh: string; periodLabelEn: string } {
  const base = dayjs(new Date(year, monthZeroBased, 1));
  if (cadence === 'quarterly') {
    const qStartMonth = Math.floor(monthZeroBased / 3) * 3;
    const qIndex = Math.floor(monthZeroBased / 3) + 1;
    const start = dayjs(new Date(year, qStartMonth, 1));
    const end = start.add(2, 'month').endOf('month');
    return {
      start: start.format('YYYY-MM-DD'),
      end: end.format('YYYY-MM-DD'),
      periodLabelZh: `Q${qIndex}`,
      periodLabelEn: `Q${qIndex}`
    };
  }
  if (cadence === 'yearly') {
    return {
      start: `${year}-01-01`,
      end: `${year}-12-31`,
      periodLabelZh: `${year}年`,
      periodLabelEn: `${year}`
    };
  }
  return {
    start: base.startOf('month').format('YYYY-MM-DD'),
    end: base.endOf('month').format('YYYY-MM-DD'),
    periodLabelZh: `${monthZeroBased + 1}月`,
    periodLabelEn: base.format('MMM')
  };
}

/** 判定某日程是否匹配对应必办模板（优先按模板 ID 精确匹配，否则按细分类型或标题关键词） */
export function doesEventMatchMonthlyTemplate(ev: Sct.CalEvent, tpl: Sct.MonthlyTaskTemplate): boolean {
  if (ev.status === '已取消') return false;
  if (ev.monthly_task_id) {
    return ev.monthly_task_id === tpl.id;
  }
  const specificKinds = new Set(['支委会', '主题党日', '党小组会', '党员大会', '党课', '组织生活会', '民主评议']);
  if (tpl.kind && specificKinds.has(tpl.kind)) {
    return ev.kind === tpl.kind;
  }
  const evTitle = (ev.title || '').toLowerCase();
  const tplTitle = tpl.title.toLowerCase();
  if (evTitle.includes(tplTitle) || (tplTitle.length >= 4 && evTitle.includes(tplTitle.slice(0, 4)))) {
    return true;
  }
  if (tpl.id === 'mt-fee-check' && evTitle.includes('党费')) return true;
  if (tpl.id === 'mt-talks' && (evTitle.includes('谈心') || evTitle.includes('谈话'))) return true;
  return false;
}
