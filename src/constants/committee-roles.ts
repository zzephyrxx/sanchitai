/**
 * 支委会岗位预设与默认岗位职责（供组织架构图动态增删、默认职责重置与旧数据平滑迁移复用）
 */

export interface CommitteeRolePreset {
  level: Sct.CommitteeRoleLevel;
  title: string;
  duty: string;
}

export const DEFAULT_SECRETARY_DUTY = '主持支部全面工作 · 召集支委会和党员大会';

export const COMMITTEE_ROLE_PRESETS: readonly CommitteeRolePreset[] = [
  { level: 'deputy', title: '副书记', duty: '协助书记日常工作 · 联系服务群众与制度建设' },
  { level: 'committee', title: '组织委员', duty: '发展党员工作 · 党费收缴与组织关系转接' },
  { level: 'committee', title: '宣传委员', duty: '政治理论学习 · 宣传教育与思想文化工作' },
  { level: 'committee', title: '纪检委员', duty: '党风党纪教育 · 党内监督与党员民主权利保障' },
  { level: 'committee', title: '青年委员', duty: '联系青年团员 · 组织文体实践与推优入党' },
  { level: 'committee', title: '统战委员', duty: '做好统战联系 · 团结党外师生与民主人士' },
  { level: 'committee', title: '保密委员', duty: '开展保密教育 · 落实涉密文件与信息安全管理' },
  { level: 'committee', title: '学习委员', duty: '统筹理论学习 · 组织专题研讨与学习心得交流' }
];

export const DEFAULT_ROLE_DUTY_MAP: Record<string, string> = {
  书记: DEFAULT_SECRETARY_DUTY,
  党支部书记: DEFAULT_SECRETARY_DUTY,
  ...Object.fromEntries(COMMITTEE_ROLE_PRESETS.map(p => [p.title, p.duty]))
};

export function getDefaultDutyForRole(title: string): string {
  const clean = title.trim();
  if (DEFAULT_ROLE_DUTY_MAP[clean]) return DEFAULT_ROLE_DUTY_MAP[clean];
  for (const [k, v] of Object.entries(DEFAULT_ROLE_DUTY_MAP)) {
    if (clean.includes(k)) return v;
  }
  return '协助支部开展专项党务工作';
}
