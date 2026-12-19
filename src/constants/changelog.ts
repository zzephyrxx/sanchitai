import { ref } from 'vue';

/**
 * 应用版本与面向用户的精简更新日志（供右上角「更新内容」小弹窗支持左右翻阅历史版本）
 */
export interface ChangelogItem {
  /** 总结性小标题（用于新增功能行首加粗展示） */
  titleZh?: string;
  titleEn?: string;
  zh: string;
  en: string;
  /** 每条小功能专属匹配的小图标（如 lucide:git-branch） */
  icon?: string;
  /** 鼠标悬浮在「更多」上时展示的补充说明（面向用户的功能细节，不暴露底层术语） */
  detailZh?: string;
  detailEn?: string;
  badge?: string;
}

export interface ChangelogSection {
  icon?: string;
  titleZh?: string;
  titleEn?: string;
  items: ChangelogItem[];
}

export interface ChangelogRelease {
  version: string;
  date: string;
  sections: ChangelogSection[];
}

export const CHANGELOG_HISTORY: ChangelogRelease[] = [
  {
    version: 'v0.2.10',
    date: '2026-12-19',
    sections: [
      {
        icon: 'lucide:sparkles',
        titleZh: '新增功能',
        titleEn: 'New Features',
        items: [
          {
            icon: 'lucide:cpu',
            titleZh: '内置 MCP · 全 6 大菜单 42 项能力',
            titleEn: 'Built-in MCP Server Covering All 6 Modules',
            zh: '桌面端新增标准 MCP 服务，全面覆盖台历、统计总览、党务台账（8 项子菜单）、党务资源（4 项子菜单）、档案柜与组织流程，支持一键复制提示词让 AI 自动配置接入',
            en: 'Added a built-in MCP server with 42 tools across Calendar, Analytics, Party Ledgers (8 submenus), Resources (4 submenus), Archive, and Organization, with a one-click AI auto-setup prompt',
            detailZh:
              '同时提供 Streamable HTTP（实时联动桌面界面）与 Stdio 本地命令（桌面端未启动也能离线直连），适配腾讯 WorkBuddy、Cherry Studio、Trae、Qoder、Cursor、Antigravity、Claude Code、Claude Desktop 等工具；全部 42 项接口均附带 MCP 标准风险标注，支持客户端在非全自动模式下弹窗确认。',
            detailEn:
              'Supports both Streamable HTTP (live UI sync) and dual-mode Stdio (offline capable), with standard MCP tool annotations for client-side confirmation prompts.'
          },
          {
            icon: 'lucide:shield-check',
            titleZh: '隐私保护、读写删除分级权限与模块开关 + 一键回滚',
            titleEn: 'Privacy Guard, Read/Write/Delete Controls, Module Toggles & Rollback',
            zh: '可自由控制「隐私保护」「允许修改数据」「允许删除数据（默认关闭）」及各菜单/子菜单开放范围；开启隐私保护时仍支持党员发展五阶段统计、考勤/党费汇总率等零隐私查询，每次写入自动留底快照一键回滚',
            en: 'Fine-grained toggles for Privacy Protection, Read-Only mode, and every menu/submenu, plus live activity drawer with one-click snapshot rollback',
            detailZh:
              '隐私保护默认开启（自动隐藏人名、证件、电话、谈话正文与档案文件内容）；关闭隐私保护后身份证与手机号默认仍打码；永久禁止清空数据、清空回收站与硬删有历史台账成员，并与应用锁实时联动。',
            detailEn:
              'Privacy protection is on by default; ID cards and phones remain masked even when disabled unless explicitly opted in. Destructive wipes and hard-deletes remain permanently blocked.'
          }
        ]
      },
      {
        icon: 'lucide:sliders-horizontal',
        titleZh: '体验优化',
        titleEn: 'Improvements',
        items: [
          {
            icon: 'lucide:layout-panel-left',
            titleZh: '设置页重构 · 外观迁移与顶栏右侧自定义',
            titleEn: 'Redesigned Settings, Appearance Tab & Custom Topbar',
            zh: '设置页改为整体居中单列布局（含 6 大分类与「详细说明」开关），迁移主题配置至「外观与界面」、在「常规」支持自定义顶部右侧菜单显隐，并在「关于」新增更新内容弹窗',
            en: 'Redesigned Settings with centered layout, migrated theme settings into Appearance, added top-right toolbar customization under General, and added a Release Notes modal under About',
            detailZh:
              '同时优化默认体验：国内镜像加速默认开启、底部信息栏默认关闭、顶栏采用精简默认；原右上角侧边主题抽屉可在开启顶栏「主题配置」按钮时随时唤出，并彻底修复 Windows 离线环境下语言切换等图标偶发消失的问题。',
            detailEn:
              'CN mirror enabled and footer hidden by default; slide-out theme drawer stays available when its topbar button is toggled on; fixed offline missing icons on Windows.'
          },
          {
            icon: 'lucide:move-horizontal',
            titleZh: '分栏与表头弹性阻尼回弹 + 档案柜预览栏修复',
            titleEn: 'Elastic Rubber-Band Resizing & Archive Preview Fix',
            zh: '为档案柜左右分栏及全部表格列宽拖拽新增弹性阻尼与松手回弹手感，同时修复档案柜右侧「快速预览与属性」在最窄宽度下删除图标越界裁切的问题',
            en: 'Added tactile rubber-band resistance and spring snap-back to archive splitters and table column resizing, and fixed toolbar overflow in the archive preview pane'
          }
        ]
      }
    ]
  },
  {
    version: 'v0.2.9',
    date: '2026-12-02',
    sections: [
      {
        icon: 'lucide:sparkles',
        titleZh: '新增功能',
        titleEn: 'New Features',
        items: [
          {
            icon: 'lucide:folder-tree',
            titleZh: '本地工作「档案柜」',
            titleEn: 'Local Archive Cabinet',
            zh: '新增类似系统文件管理器的「档案柜」，支持按学期与月份归档留存公文、台账和活动资料，可自定义本地目录与模板',
            en: 'Added a Finder/Explorer-style Archive Cabinet to organize documents, ledgers, and activity files locally by semester and month',
            detailZh:
              '支持左右分栏拖拽调宽、文件夹置顶、列表/网格切换、隐藏文件显隐、安全回收站与快速预览（PDF/图片大图预览、Markdown/文本在线编辑），并可直接新建 Word、Excel、PPT、Markdown 等常见文件；材料库、三会一课、党费、花名册等页面导出时均可一键存入档案柜。',
            detailEn:
              'Supports resizable sidebars, folder pinning, list/grid views, safe recycle bin, inline preview/editing, offline creation of Word/Excel/PPT/Markdown files, and one-click archiving from business modules.'
          },
          {
            icon: 'lucide:list-checks',
            titleZh: '台历「本月必办」拖拽排期',
            titleEn: 'Monthly Must-Do Drag Scheduling',
            zh: '台历右侧栏新增「本月必办」周期清单，可将支委会、主题党日等固定工作直接拖入日历快速排期并追踪进度',
            en: 'Added a Monthly Must-Do checklist in the calendar sidebar to drag routine branch tasks straight onto dates and track monthly progress',
            detailZh:
              '支持自定义支部专属必办模板与频次目标，自动按当前月份统计完成进度；适当收束「今日日程」高度，确保右侧清单与日程同屏清晰可见。',
            detailEn:
              'Supports custom routine templates with target counts and automatic monthly progress tracking alongside a compact Today list.'
          },
          {
            icon: 'lucide:network',
            titleZh: '组织架构动态委员与职责编辑',
            titleEn: 'Flexible Committee Roles & Duties',
            zh: '支委会岗位支持按需自由增删委员并自定义修改默认岗位职责，架构图卡片更加精简聚焦',
            en: 'Add or remove optional committee seats freely and customize default role duties from a unified role detail modal',
            detailZh:
              '点击任意岗位卡片即可在一个弹窗内完成指派/更换任职党员、编辑岗位名称与职责说明、清空任职或删除非必设委员；无副书记时连线自动由书记直连各委员。',
            detailEn:
              'Click any role card to manage occupant assignment, role title, duties, clearing, or removal in one clean modal.'
          }
        ]
      },
      {
        icon: 'lucide:sliders-horizontal',
        titleZh: '体验优化与修复',
        titleEn: 'Improvements & Fixes',
        items: [
          {
            icon: 'lucide:users-round',
            titleZh: '党小组编辑增强与异常修复',
            titleEn: 'Party Groups Editing & Fix',
            zh: '党小组编辑模式新增「撤回一步」与「取消编辑」，修复全部删除党小组后异常恢复默认分组的问题',
            en: 'Added step-by-step undo and cancel to Party Groups edit mode, and fixed deleted groups respawning defaults'
          },
          {
            icon: 'lucide:palette',
            titleZh: '党建红默认主色与主题适配',
            titleEn: 'Default Theme Red & Visual Polish',
            zh: '全局默认主色统一升级为党建红（#BC0000），修复主题配置重置主色未清除自定义色的问题，并完善界面密度与右键菜单交互',
            en: 'Unified default primary color to Party Red (#BC0000), fixed theme color reset, and refined density scaling and context menus'
          },
          {
            icon: 'lucide:blocks',
            titleZh: '模块管理与使用引导同步',
            titleEn: 'Module Manager & Tour Refresh',
            zh: '统一模块管理与侧边栏的模块名称，同步补充档案柜使用指南并将跨页新手引导动画精简至更紧凑的核心流程',
            en: 'Aligned Module Manager labels with the sidebar, updated the User Guide for Archive Cabinet, and streamlined the interactive tour'
          }
        ]
      }
    ]
  },
  {
    version: 'v0.2.8',
    date: '2026-11-26',
    sections: [
      {
        icon: 'lucide:sparkles',
        titleZh: '新增功能',
        titleEn: 'New Features',
        items: [
          {
            icon: 'lucide:send',
            titleZh: '组织关系转接闭环',
            titleEn: 'Organization Transfer Lifecycle',
            zh: '人员页新增在册、转出中、转入待核查、流动党员、历史归档 5 态管理，支持单人/批量转出与防误删归档',
            en: '5-state member lifecycle management with single/batch outgoing transfer and archive protection',
            detailZh:
              '转出不再直接删除成员，完整记录转出流程与回执；转入支持多人档案核查矩阵，缺件可一键导出《商请核实函》或《自提申请书》。',
            detailEn:
              'Tracks full transfer steps and receipts instead of deleting members, plus an incoming archive audit matrix with one-click letter exports.'
          },
          {
            icon: 'lucide:heart-handshake',
            titleZh: '志愿时长台账',
            titleEn: 'Volunteer Hours Ledger',
            zh: '新增志愿服务记录与成员累计时长统计，支持台历活动引入、微信群接龙智能识人与公示导出',
            en: 'Track volunteer activities and member totals with calendar import, WeChat list parsing & public exports',
            detailZh:
              '粘贴群接龙名单可自动匹配支部成员、识别单人时长与岗位备注；导出 Excel 自动包含活动明细与成员汇总双表。',
            detailEn:
              'Paste WeChat sign-up lists to match branch members, hours, and roles automatically; exports dual-sheet Excel reports.'
          },
          {
            icon: 'lucide:refresh-cw',
            titleZh: '党员积分一键同步草稿',
            titleEn: 'Points One-Click Draft Sync',
            zh: '党员积分支持一键扫描三会一课考勤、党费与志愿时长生成待核实草稿，省去手工核对算分',
            en: 'Scan attendance, party dues, and volunteer hours into pending point drafts with one click'
          },
          {
            icon: 'lucide:chart-pie',
            titleZh: '统计总览新增 6 项图表',
            titleEn: '6 New Dashboard Charts',
            zh: '新增支部健康雷达、积分仪表盘、志愿来源环、成员生命周期矩阵、谈话温度计与党小组活力环',
            en: 'Added health radar, points gauge, volunteer donut, lifecycle matrix, talk thermometer & group rings'
          },
          {
            icon: 'lucide:file-text',
            titleZh: '党支部公文模板与 .docx 导出',
            titleEn: 'Branch Templates & .docx Export',
            zh: '材料库扩充至 14 套高校党支部高频公文模板，Word 导出全面升级为标准公文排版的 .docx 格式',
            en: 'Expanded to 14 university branch document templates and upgraded Word export to standard-formatted .docx',
            detailZh:
              '新增换届选举请示/报告/公告、设立支部请示、政审综合报告、发展公示、支部大会决议、组织生活会请示等模板，导出的 .docx 打开即呈规范公文版式。',
            detailEn:
              'Includes election requests/reports/notices, branch setup, political review, publicity notices, resolutions & life meeting templates ready to print.'
          },
          {
            icon: 'lucide:blocks',
            titleZh: '侧栏左下角模块管理',
            titleEn: 'Sidebar Module Manager',
            zh: '左下角新增「模块管理」，可随时自由开关左侧菜单中的功能模块，关闭后仅隐藏入口不丢数据',
            en: 'Toggle sidebar modules anytime from the bottom-left Module Manager without losing existing data'
          },
          {
            icon: 'lucide:columns-3',
            titleZh: '花名册自定义扩展字段',
            titleEn: 'Custom Roster Fields',
            zh: '人员页「列设置」中可直接新增与管理自定义字段，灵活补充支部特色信息',
            en: 'Add and manage custom member fields directly inside the Members table column settings'
          },
          {
            icon: 'lucide:compass',
            titleZh: '使用指南与新手引导动画',
            titleEn: 'User Guide & Spotlight Tour',
            zh: '新增 2 步支部初始化、15 模块可检索「使用指南」手册与跨页新手引导动画，侧栏左下角随时重温',
            en: '2-step setup modal, searchable 15-module manual, and interactive cross-page walkthrough in the bottom-left corner'
          },
          {
            icon: 'lucide:shield-check',
            titleZh: '全站默认脱敏导出',
            titleEn: 'Masked Exports by Default',
            zh: '花名册、转接表、志愿公示与积分导出统一默认脱敏，切换全量敏感信息导出需二次确认',
            en: 'Key table exports mask sensitive fields by default, requiring confirmation before exporting full details'
          }
        ]
      },
      {
        icon: 'lucide:sliders-horizontal',
        titleZh: '体验优化',
        titleEn: 'Experience Improvements',
        items: [
          {
            icon: 'lucide:bar-chart-3',
            zh: '党员积分保留经典台账与独立录入弹窗，并新增彩色分段积分构成进度条',
            en: 'Preserved the classic Party Points layout and entry modal while adding segmented score breakdown bars'
          },
          {
            icon: 'lucide:panel-right-close',
            zh: '台历右侧「今日日程」栏与顶部菜单栏支持窄屏自适应收起，小屏浏览更从容',
            en: 'Calendar sidebar and top header now adapt cleanly to narrow windows'
          },
          {
            icon: 'lucide:trash-2',
            zh: '知识库卡片点开后支持二次确认删除，并可随时一键「恢复内置」',
            en: 'Knowledge base cards support confirmed deletion with one-click restore for built-in items'
          },
          {
            icon: 'lucide:book-open',
            zh: '政策文件单击阅读弹窗样式焕新，并精简设置页排版、统一「关于」视图风格',
            en: 'Refreshed the Policy reader modal, streamlined Settings layout, and unified the About section'
          }
        ]
      },
      {
        icon: 'lucide:wrench',
        titleZh: '问题修复',
        titleEn: 'Bug Fixes',
        items: [
          {
            icon: 'lucide:folder-check',
            zh: '修复 Windows 端选择中文数据目录及导出含特殊字符文件名时可能失败的问题',
            en: 'Fixed Chinese folder selection and special-character export filenames on Windows'
          },
          {
            icon: 'lucide:archive-restore',
            zh: '修复跨版本升级与恢复交接包时，新增内置公文模板与知识库隐藏状态未正确同步的问题',
            en: 'Fixed missing built-in doc templates and hidden knowledge states when upgrading or restoring backups'
          },
          {
            icon: 'lucide:bug',
            zh: '修复其他若干已知问题与界面交互细节',
            en: 'Fixed other minor known issues and UI interaction details'
          }
        ]
      }
    ]
  },
  {
    version: 'v0.2.6',
    date: '2026-11-24',
    sections: [
      {
        icon: 'lucide:sparkles',
        titleZh: '新增功能',
        titleEn: 'New Features',
        items: [
          {
            icon: 'lucide:arrow-left-right',
            titleZh: '跨阶段查看材料清单',
            titleEn: 'Cross-Stage Material Checklist',
            zh: '党员发展右侧栏新增五阶段翻页轨，支持随时切换查看上一阶段或下一阶段的独立材料清单',
            en: 'Stage stepper in Party Development sidebar to switch & view independent checklists across all 5 stages',
            detailZh:
              '点击右侧栏顶部的 1~5 阶段轨或「上一阶段 / 下一阶段」，即可单独查看对应阶段的完整材料清单（非拼接展示），并可直接补录或修改历史阶段的归档状态与日期。',
            detailEn:
              'Click the 1–5 stage track or Prev/Next buttons to view and edit that stage’s standalone checklist and archive dates.'
          },
          {
            icon: 'lucide:git-branch',
            titleZh: '党员发展时间线',
            titleEn: 'Party Development Timeline',
            badge: 'Preview',
            zh: '党员发展新增「查看发展时间线」弹窗，以 S 型圆点里程碑轨道展示各阶段关键节点与进度',
            en: 'S-curve milestone timeline modal showing key stages, archive dates & material progress',
            detailZh:
              '支持「精简里程碑（12 节点）」与「完整流程（25 节点）」双视图切换；点击任意节点圆环或下方卡片可在底部展开查看工作要求、对应日期并快捷变更归档状态。',
            detailEn:
              'Switch between 12 key milestones and full 25 steps on an S-curve track; click any node to view details and update status.'
          },
          {
            icon: 'lucide:folder-check',
            titleZh: '按阶段一键归档材料',
            titleEn: 'One-Click Stage Material Archiving',
            zh: '党员发展右侧栏与时间线弹窗均新增「一键归档」，支持单页集中完成整阶段材料的批量归档与日期录入',
            en: 'Batch archive an entire development stage from the sidebar or timeline modal on a single page',
            detailZh:
              '支持「不设置日期（全无）」「同页逐条依次设置」「统一设为同一日期」三种模式，可快捷勾选「同时包含前序未归档阶段」；已归档材料默认保留原日期不覆盖。',
            detailEn:
              'Supports no-date, per-item dates on one page, or uniform date, plus optional prior unarchived stages while preserving existing archive dates by default.'
          },
          {
            icon: 'lucide:calendar-off',
            titleZh: '归档日期支持「无」',
            titleEn: 'Optional Archive Date',
            zh: '党员发展材料变更状态时，归档日期新增「无」选项，方便暂未确定日期的材料先行登记',
            en: 'Added "None" option for archive date when updating material status in Party Development'
          },
          {
            icon: 'lucide:wallet-cards',
            titleZh: '党费批量设为已缴',
            titleEn: 'Batch Mark Dues as Paid',
            zh: '党费收缴新增「批量设为已缴」与表头单月「全员已缴」，支持一键完成多人多月党费登记',
            en: 'Batch mark-as-paid toolbar and single-month header quick action in Party Dues',
            detailZh:
              '可通过顶部工具栏按人员与起止月份批量标记已缴（支持跳过已有记录），也可直接点击表格中任意月份列头的「✓ 全员已缴」一键将该月未缴人员全部设为已缴。',
            detailEn:
              'Batch mark selected members and month ranges as paid from the toolbar, or click the month column header to mark all unpaid members for that month.'
          },
          {
            icon: 'lucide:message-square-plus',
            titleZh: '谈心谈话快捷新建',
            titleEn: 'Quick Talk Creation',
            zh: '谈心谈话支持点击顶部成员卡片快速弹出「新建谈心谈话」窗口，并自动填入该名党员',
            en: 'Click any member card in Heart-to-Heart Talks to immediately open the new talk modal with that member pre-filled'
          },
          {
            icon: 'lucide:cake',
            titleZh: '政治生日近 30/60 天快加',
            titleEn: '30/60-Day Birthday Quick-Add',
            zh: '政治生日提醒范围升级为「近 30 天 / 近 60 天」切换，并支持按需勾选名单快速加入台账',
            en: 'Political Birthday reminder upgraded to 30/60-day toggle with selective quick-add',
            detailZh:
              '点击「快速添加」可自由勾选近期过政治生日的党员（已添加人员自动标识防重复），也可一键直接载入贺卡预览或批量创建纪念事项。',
            detailEn:
              'Selectively check upcoming birthday members to add to the ledger or load directly into the greeting card preview.'
          },
          {
            icon: 'lucide:package-check',
            titleZh: '专属 .sctpack 交接包与按需导入导出',
            titleEn: 'Exclusive .sctpack Selective Import/Export',
            badge: 'Preview',
            zh: '换届交接与数据备份升级为专属「.sctpack」安全封装格式，新增「导入数据包」入口与按模块勾选导出/导入',
            en: 'Exclusive .sctpack package format with selective module export and new Import Data Package entry',
            detailZh:
              '导出的数据包不再暴露为明文文件，支持按需勾选导出模块（如排除个人外观偏好）及设置可选交接口令；导入时可先预览包含的模块与记录数，按需勾选恢复，同时兼容旧版备份文件导入。',
            detailEn:
              'Protected .sctpack format prevents plain-text exposure, supports choosing modules and optional password on export, and previews modules before selective import.'
          },
          {
            icon: 'lucide:folder-cog',
            titleZh: '自定义数据存储路径',
            titleEn: 'Custom Data Storage Directory',
            zh: '桌面端支持自定义数据存储文件夹路径，更改后可将现有全部台账与快照无缝迁移至新目录',
            en: 'Custom data storage directory on desktop with one-click seamless migration of existing data and snapshots'
          },
          {
            icon: 'lucide:cloud-download',
            titleZh: '版本自动检测与一键更新',
            titleEn: 'Auto Update Check & One-Click Install',
            badge: 'Preview',
            zh: '新增版本自动检测更新，发现新版本时在页面右上角弹出提醒卡片，支持一键下载并自动安装更新',
            en: 'Automatic update detection with top-right notification card and one-click download & install',
            detailZh:
              '可在「设置」中开启启动自动检查或手动点击检查更新；执行更新前系统会自动生成一份保护快照，确保跨版本升级时历史台账数据安全无损。',
            detailEn:
              'Auto-check on startup or manually in Settings; automatically creates a safety snapshot before applying updates.'
          },
          {
            icon: 'lucide:sliders',
            titleZh: '界面密度与 150% 字号缩放',
            titleEn: 'UI Density & 150% Font Scale',
            zh: '外观设置新增「界面密度（紧凑 / 舒适 / 宽松）」切换，并将全局字号缩放上限提升至 150%',
            en: 'Added UI Density (Compact / Comfortable / Spacious) setting and raised font scale limit to 150%'
          }
        ]
      },
      {
        icon: 'lucide:sliders-horizontal',
        titleZh: '体验优化',
        titleEn: 'Experience Improvements',
        items: [
          {
            icon: 'lucide:pen-line',
            zh: '政治生日撰写专属寄语旁醒目显示当前寄语对象，并在编辑时实时联动右侧贺卡内页预览',
            en: 'Highlighted current recipient above the Political Birthday wishes editor with live inner-page preview'
          },
          {
            icon: 'lucide:users-round',
            zh: '谈心谈话年度覆盖统计与待办提醒精准聚焦「预备党员 + 正式党员」，不再将申请人等计入未谈话分母',
            en: 'Heart-to-Heart Talks coverage matrix and reminders now accurately target Probationary and Full Party Members'
          },
          {
            icon: 'lucide:columns-3',
            zh: '统一党员发展五泳道顶部卡片在浅色与深色模式下的底色质感，本阶段及前序材料齐备后展示泳道同色系「本阶段材料已备齐」标识，并优化人员档案与党员积分操作列按钮样式',
            en: 'Unified 5 swimlane header cards across light/dark modes, added lane-colored "Stage ready" badges, and enhanced action buttons in Members & Party Points'
          },
          {
            icon: 'lucide:search',
            zh: '拓宽党费收缴搜索框宽度以完整显示提示文字；设置页自动与手动快照均扩充至 10 份；移除无明显效果的主题圆角配置',
            en: 'Widened Party Dues search input, expanded auto/manual snapshots to 10 each, and removed ineffective border-radius setting'
          },
          {
            icon: 'lucide:panel-left',
            zh: '默认布局模式调整为「左侧菜单布局」，浏览器网页标签统一显示为「页面名 · 三尺台」',
            en: 'Set Left Sidebar as default layout and unified browser tab titles to "Page · 三尺台"'
          }
        ]
      },
      {
        icon: 'lucide:wrench',
        titleZh: '问题修复',
        titleEn: 'Bug Fixes',
        items: [
          {
            icon: 'lucide:check-circle-2',
            zh: '修复党员发展中当全部材料已归档后，卡片与详情页仍显示下一步待办「材料归档」的问题',
            en: 'Fixed stale "Archive Materials" next-step todo remaining after all materials are archived'
          },
          {
            icon: 'lucide:file-text',
            zh: '修复材料库缺少内置默认模板，以及清空业务数据后默认模板未能自动保留的问题',
            en: 'Fixed missing built-in document templates in Document Library and preserved them when clearing data'
          },
          {
            icon: 'lucide:hand',
            zh: '修复桌面端在统计总览编排组件、组织与流程划分党小组、党员发展泳道拖放卡片时无法拖拽的问题',
            en: 'Fixed drag-and-drop not working on desktop in Dashboard widgets, Party Group assignment, and Development lanes'
          },
          {
            icon: 'lucide:contrast',
            zh: '修复浅色模式下党员发展阶段切换器选中项文字看不清，以及深色模式下部分泳道顶栏底色不统一的问题',
            en: 'Fixed unreadable text on selected stage in light mode and inconsistent swimlane header backgrounds in dark mode'
          },
          {
            icon: 'lucide:bug',
            zh: '修复其他已知若干问题',
            en: 'Fixed other minor known issues'
          }
        ]
      }
    ]
  },
  {
    version: 'v0.2.5',
    date: '2026-11-22',
    sections: [
      {
        icon: 'lucide:award',
        titleZh: '党员积分与党务资源',
        titleEn: 'Party Points & Library',
        items: [
          {
            zh: '新增「党员积分」：支持年度加减分登记、待核实审批、预警筛选，以及 Excel 导出与《支部记录表》打印',
            en: 'New Party Member Points: annual scoring, review workflow, alerts, Excel export & printable record sheet',
            badge: 'Preview'
          },
          {
            zh: '升级「材料库」：支持自定义新增与导入模板、双栏实时预览，以及归档材料在线编辑与复用',
            en: 'Upgraded Document Library: custom/imported templates, dual-pane preview, archive editing & reuse',
            badge: 'Preview'
          },
          {
            zh: '升级「政策文件」：支持点击卡片弹窗阅读、自定义增删改法规要点，并修复权威原文直达链接',
            en: 'Upgraded Policy Documents: reading modal card, custom policy CRUD & verified official links',
            badge: 'Preview'
          }
        ]
      },
      {
        icon: 'lucide:git-fork',
        titleZh: '组织架构与台账体验',
        titleEn: 'Organization & Workbench UX',
        items: [
          {
            zh: '组织架构全面改用「支部党小组」：支持自定义添加多名青年委员，并可开启编辑模式拖拽人员重新分组',
            en: 'Party Groups in Org Chart: custom Youth Committee roles & drag-and-drop member regrouping'
          },
          {
            zh: '三会一课支持「按学年 / 按年度」筛选；台历新增拖拽改期确认弹窗与撕纸删除撤销动效',
            en: 'Academic/Calendar year filter for Meetings; drag reschedule confirmation & paper-tear delete with undo'
          },
          {
            zh: '统计总览新增数据加载动效与自定义布局摇晃反馈；设置页升级为双栏排版与自动/手动双快照区',
            en: 'Dashboard entrance animations & layout jiggle mode; compact 2-column Settings with dual snapshot rings'
          }
        ]
      }
    ]
  },
  {
    version: 'v0.2.4',
    date: '2026-11-21',
    sections: [
      {
        icon: 'lucide:users',
        titleZh: '人员档案与导入',
        titleEn: 'Members & Import',
        items: [
          {
            zh: '兼容 19 列花名册，支持 Excel / CSV 智能映射批量导入',
            en: 'Full 19-column roster schema with smart Excel/CSV batch import'
          },
          {
            zh: '填写入党/转正时间自动计算党员身份；统一「支部缩写+3位」编号',
            en: 'Auto-compute party status from join/full dates; branch-abbr + 3-digit codes'
          },
          {
            zh: '支持自定义显示列；身份证号默认自动隐藏并脱敏展示',
            en: 'Customizable visible columns with auto-hidden & masked ID cards'
          }
        ]
      },
      {
        icon: 'lucide:layout-grid',
        titleZh: '座位图与党员发展',
        titleEn: 'Seat Map & Development',
        items: [
          {
            zh: '新增 4 套座位图预设，新建与编辑均支持改名与自定义行列',
            en: '4 seat map presets with customizable names and row/col dimensions'
          },
          {
            zh: '发展泳道支持纵向折叠、内部独立滚动与右上角搜索自动展开',
            en: 'Collapsible scrollable development lanes with auto-expand search'
          }
        ]
      },
      {
        icon: 'lucide:table-2',
        titleZh: '表格交互与排版',
        titleEn: 'Tables & Layout',
        items: [
          {
            zh: '列表支持拖拽换列与平滑调列宽（自动记忆 + 重置，不再误触排序）',
            en: 'Drag-to-reorder & smooth resize columns (saved + reset, no sort conflict)'
          },
          {
            zh: '筛选与搜索同行收拢；层次/年级彩色区分；谈心谈话覆盖矩阵升级',
            en: 'Single-row filter/search toolbars, colored pills & talk coverage matrix'
          }
        ]
      },
      {
        icon: 'lucide:shield-check',
        titleZh: '切换与数据安全',
        titleEn: 'Bridge & Data Safety',
        items: [
          {
            zh: '支持桌面端 ⇄ 指定浏览器双向同步切换，及关闭窗口行为控制（后台常驻 / 直接退出）',
            en: 'Desktop ⇄ preferred browser sync switching & window close behavior control'
          },
          {
            zh: '导出改为路径选择弹窗；清空/重置加文字确认；快照支持删除',
            en: 'Save-as file picker for exports, text-typed reset guard & snapshot delete'
          }
        ]
      }
    ]
  },
  {
    version: 'v0.2.3',
    date: '2026-11-18',
    sections: [
      {
        icon: 'lucide:palette',
        titleZh: '双皮肤与台账基础',
        titleEn: 'Dual Themes & Core Ledgers',
        items: [
          {
            zh: '推出默认「中式墨韵」与「电子纸（KONTUR）」两套主题皮肤，支持深浅模式切换',
            en: 'Default Ink and KONTUR E-Paper themes with light/dark mode support'
          },
          {
            zh: '上线台历、三会一课、党员发展、党费收缴、谈心谈话与政治生日贺卡核心工作流',
            en: 'Core workflows for Calendar, Meetings, Development, Dues, Talks & Birthday Cards'
          }
        ]
      }
    ]
  }
];

export const APP_VERSION = CHANGELOG_HISTORY[0].version;
export const APP_RELEASE_DATE = CHANGELOG_HISTORY[0].date;

const CHANGELOG_SEEN_KEY = 'sct:changelog:seen-version';

function readChangelogUnread(): boolean {
  try {
    return typeof localStorage !== 'undefined' && localStorage.getItem(CHANGELOG_SEEN_KEY) !== APP_VERSION;
  } catch {
    return false;
  }
}

export const hasUnreadChangelog = ref<boolean>(readChangelogUnread());

export function markChangelogSeen(): void {
  hasUnreadChangelog.value = false;
  try {
    if (typeof localStorage !== 'undefined') {
      localStorage.setItem(CHANGELOG_SEEN_KEY, APP_VERSION);
    }
  } catch {
    /* ignore */
  }
}
