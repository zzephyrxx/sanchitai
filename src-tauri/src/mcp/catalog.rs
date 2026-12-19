//! MCP 工具注册表、权限校验与 6 大菜单能力目录（单一事实来源）
//!
//! - 为全部 MCP 工具统一注入 MCP 2025-03-26 `annotations`（readOnlyHint / destructiveHint / idempotentHint / openWorldHint）
//! - 统一按「模块开关 + 隐私保护开关 + 允许写入开关」过滤 tools/list 与拦截 tools/call
//! - 向设置页返回结构化的 6 大菜单能力目录，便于用户直观查看并自由勾选开放模块

use serde_json::{json, Value};

use crate::mcp::config::{McpConfig, McpEnabledModules};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolWriteMode {
    /// 纯只读查询：不受「允许 AI 修改数据」关闭影响
    ReadOnly,
    /// 纯写入/修改/删除：关闭「允许 AI 修改数据」时自动隐藏并拦截
    WriteOnly,
    /// 读写混合（带 action 参数）：只读模式下仍可调用查询类 action，写入类 action 自动拦截
    Hybrid,
}

#[derive(Debug, Clone, Copy)]
pub struct McpToolMeta {
    pub name: &'static str,
    pub title: &'static str,
    pub module_scope: &'static str,
    pub write_mode: ToolWriteMode,
    pub is_destructive: bool,
    pub is_idempotent: bool,
    /// true 表示工具本身强依赖成员个人身份，开启「隐私保护」时隐藏并拦截；
    /// false 表示开启隐私保护时也能安全运行（自动返回聚合统计或零隐私脱敏结果）
    pub requires_privacy_off: bool,
    pub summary: &'static str,
}

pub const TOOL_CATALOG: &[McpToolMeta] = &[
    // ==================== 1. 台历 ====================
    McpToolMeta {
        name: "list_calendar_events",
        title: "查询台历日程",
        module_scope: "calendar",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "按日期/分类查询台历事件与重复日程展开",
    },
    McpToolMeta {
        name: "create_calendar_event",
        title: "新建台历事件",
        module_scope: "calendar",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "在台历新建会议、组织生活或事务提醒",
    },
    McpToolMeta {
        name: "update_calendar_event",
        title: "修改台历事件",
        module_scope: "calendar",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "修改事件时间、地点、状态或重复单次实例",
    },
    McpToolMeta {
        name: "list_monthly_tasks",
        title: "查询本月必办进度",
        module_scope: "calendar",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查看月度/季度必办模板清单与完成进度",
    },
    McpToolMeta {
        name: "manage_monthly_tasks",
        title: "管理本月必办模板",
        module_scope: "calendar",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "新增、修改或启停「本月必办」自定义模板",
    },
    McpToolMeta {
        name: "generate_semester_schedule",
        title: "一键生成学期排期",
        module_scope: "calendar",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "按条例频次幂等生成整学期三会一课排期",
    },
    // ==================== 2. 统计总览 ====================
    McpToolMeta {
        name: "get_workspace_overview",
        title: "工作台概览统计",
        module_scope: "dashboard",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "支部基础概况与各模块汇总计数（零个人隐私）",
    },
    McpToolMeta {
        name: "get_branch_health_report",
        title: "月度合规体检报告",
        module_scope: "dashboard",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "三会一课达标率、党费/谈话进度与整改建议",
    },
    McpToolMeta {
        name: "get_dashboard_analytics",
        title: "多维统计总览看板",
        module_scope: "dashboard",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "党小组/年级/专业/性别分布、党费与志愿年度趋势",
    },
    McpToolMeta {
        name: "export_masked_report",
        title: "导出脱敏统计报表",
        module_scope: "dashboard",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "导出零隐私统计报表（MD/CSV/JSON）与空白模板",
    },
    McpToolMeta {
        name: "create_backup_snapshot",
        title: "创建本地保护快照",
        module_scope: "dashboard",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "立即生成一份本地手动快照留底",
    },
    // ==================== 3. 党务台账 ====================
    McpToolMeta {
        name: "query_members",
        title: "检索花名册成员",
        module_scope: "ledger.members",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: true,
        summary: "按姓名、身份、党小组、专业或预备期满条件检索成员",
    },
    McpToolMeta {
        name: "get_member_action_alerts",
        title: "精准待办提醒名单",
        module_scope: "ledger.members",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: true,
        summary: "列出欠费、未谈话、预备期届满与待回执转出人员",
    },
    McpToolMeta {
        name: "upsert_member",
        title: "新增或更新成员档案",
        module_scope: "ledger.members",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: true,
        summary: "新建花名册成员或更新基本资料与入党/转正时间",
    },
    McpToolMeta {
        name: "archive_or_restore_member",
        title: "归档离队或恢复在册",
        module_scope: "ledger.members",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: true,
        is_idempotent: true,
        requires_privacy_off: true,
        summary: "将成员安全归档（已转出/停止发展）或恢复在册（非硬删）",
    },
    McpToolMeta {
        name: "export_member_report",
        title: "导出成员台账报表",
        module_scope: "ledger.members",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: true,
        summary: "导出花名册、志愿汇总或政治生日名单",
    },
    McpToolMeta {
        name: "query_meeting_attendance",
        title: "查询会议考勤与出勤率",
        module_scope: "ledger.meetings",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查单场会议签到详情或年度出勤率（隐私模式下仅返聚合率）",
    },
    McpToolMeta {
        name: "record_meeting_attendance",
        title: "登记会议考勤签到",
        module_scope: "ledger.meetings",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: true,
        summary: "初始化应到名单或按签到接龙批量登记到会/请假/缺席",
    },
    McpToolMeta {
        name: "get_development_progress",
        title: "查询党员发展 25 步进度",
        module_scope: "ledger.development",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查询党员发展五阶段进度与材料缺口（隐私模式下返漏斗聚合统计）",
    },
    McpToolMeta {
        name: "update_development_stage",
        title: "推进发展阶段与归档材料",
        module_scope: "ledger.development",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: true,
        summary: "流转党员发展阶段、记录关键日期或批量归档节点材料",
    },
    McpToolMeta {
        name: "record_party_fees",
        title: "查询与登记党费收缴",
        module_scope: "ledger.fees",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查询月度/年度党费汇总，或一键初始化与批量标记缴费",
    },
    McpToolMeta {
        name: "manage_talks",
        title: "查询与管理谈心谈话",
        module_scope: "ledger.talks",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "查年度覆盖率、检索谈话记录、录入或编辑谈话纪要",
    },
    McpToolMeta {
        name: "manage_party_points",
        title: "党员 60+40 积分管理",
        module_scope: "ledger.points",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "查年度汇总与明细、录分、审核草稿、三源自动同步与一票否决",
    },
    McpToolMeta {
        name: "query_volunteer_activities",
        title: "查询志愿服务与时长",
        module_scope: "ledger.volunteer",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查询志愿活动台账与年度工时统计（隐私模式下隐藏个人名单）",
    },
    McpToolMeta {
        name: "record_volunteer_activity",
        title: "录入或认定志愿活动",
        module_scope: "ledger.volunteer",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: true,
        summary: "从微信接龙自动录志愿时长，或认定/更新待核实志愿活动",
    },
    McpToolMeta {
        name: "manage_transfers",
        title: "组织关系转接协办",
        module_scope: "ledger.transfers",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: true,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "查转接统计，发起/办结转出与转入核查、记录流动党员联系",
    },
    // ==================== 4. 党务资源 ====================
    McpToolMeta {
        name: "manage_knowledge_notes",
        title: "知识库与学习笔记",
        module_scope: "library.knowledge",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "检索内置图解与自定义知识库，新增或更新 Markdown 笔记",
    },
    McpToolMeta {
        name: "search_knowledge_and_policies",
        title: "检索政策法规与细则",
        module_scope: "library.policy",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "检索三会一课条例、25 步发展细则与 60+40 积分规则",
    },
    McpToolMeta {
        name: "manage_policy_cards",
        title: "管理政策要点卡与文件清单",
        module_scope: "library.policy",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "新增/编辑自定义政策要点卡，查看本单位归档政策文件清单",
    },
    McpToolMeta {
        name: "list_doc_templates",
        title: "查看公文模板库",
        module_scope: "library.docs",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "列出 14 套内置及自定义公文模板与占位符",
    },
    McpToolMeta {
        name: "manage_saved_docs",
        title: "查询与编辑材料库公文",
        module_scope: "library.docs",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "检索、读取或更新材料库中已保存的历史公文",
    },
    McpToolMeta {
        name: "create_and_export_official_doc",
        title: "起草并导出国标 Word 公文",
        module_scope: "library.docs",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "生成符合 GB/T 9704 排版的 .docx 文件并自动归档",
    },
    McpToolMeta {
        name: "query_political_birthdays",
        title: "查询政治生日与贺卡祝福",
        module_scope: "library.birthday",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查询近 N 天政治生日、党龄与祝福语模板（隐私模式下返人数统计）",
    },
    // ==================== 5. 档案柜 ====================
    McpToolMeta {
        name: "list_archive_tree",
        title: "浏览档案柜目录",
        module_scope: "archive",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "浏览本地档案柜目录树、最近文件或搜索文件名",
    },
    McpToolMeta {
        name: "inspect_archive_gaps",
        title: "巡检会议归档缺口",
        module_scope: "archive",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "排查近期组织生活会议是否已完成档案柜归档",
    },
    McpToolMeta {
        name: "init_archive_folders",
        title: "初始化规范归档文件夹",
        module_scope: "archive",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "按学期/月份/事项模板自动创建规范目录",
    },
    McpToolMeta {
        name: "save_text_to_archive",
        title: "新建文本写入档案柜",
        module_scope: "archive",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "将新建的 Markdown/纪要/计划/CSV 直接写入档案柜",
    },
    McpToolMeta {
        name: "read_archive_file",
        title: "读取档案柜文本与文档",
        module_scope: "archive",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: true,
        summary: "提取档案柜内纯文本及 .docx/.pdf 文档内容用于核查总结",
    },
    McpToolMeta {
        name: "organize_archive_items",
        title: "整理档案、置顶与回收站恢复",
        module_scope: "archive",
        write_mode: ToolWriteMode::Hybrid,
        is_destructive: false,
        is_idempotent: false,
        requires_privacy_off: true,
        summary: "重命名、移动、关联业务、置顶目录，或查看/恢复回收站文件",
    },
    // ==================== 6. 组织与流程 ====================
    McpToolMeta {
        name: "get_organization_structure",
        title: "查询组织架构、座位图与流程图",
        module_scope: "structure",
        write_mode: ToolWriteMode::ReadOnly,
        is_destructive: false,
        is_idempotent: true,
        requires_privacy_off: false,
        summary: "查看党小组、支委会/团委岗位、座位图及本院 25 步发展流程图",
    },
    McpToolMeta {
        name: "manage_organization_structure",
        title: "管理党小组与支委岗位",
        module_scope: "structure",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: true,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "增改或移除党小组、配置支委会岗位职责与任职指派",
    },
    // ==================== 受控单条安全删除 ====================
    McpToolMeta {
        name: "delete_record_safe",
        title: "安全删除单条记录或移入回收站",
        module_scope: "safety",
        write_mode: ToolWriteMode::WriteOnly,
        is_destructive: true,
        is_idempotent: false,
        requires_privacy_off: false,
        summary: "单条删除日程/谈话/志愿/积分/公文或移入回收站（执行前自动打快照，禁删成员）",
    },
];

pub fn find_tool_meta(name: &str) -> Option<&'static McpToolMeta> {
    TOOL_CATALOG.iter().find(|t| t.name == name)
}

pub fn scope_label_zh(scope: &str) -> &'static str {
    match scope {
        "calendar" => "台历",
        "dashboard" => "统计总览",
        "ledger" => "党务台账",
        "ledger.members" => "党务台账 · 花名册",
        "ledger.meetings" => "党务台账 · 三会一课与考勤",
        "ledger.development" => "党务台账 · 党员发展",
        "ledger.fees" => "党务台账 · 党费收缴",
        "ledger.talks" => "党务台账 · 谈心谈话",
        "ledger.points" => "党务台账 · 党员积分",
        "ledger.volunteer" => "党务台账 · 志愿服务",
        "ledger.transfers" => "党务台账 · 组织关系转接",
        "library" => "党务资源",
        "library.knowledge" => "党务资源 · 知识库",
        "library.policy" => "党务资源 · 政策文件",
        "library.docs" => "党务资源 · 公文与材料",
        "library.birthday" => "党务资源 · 政治生日",
        "archive" => "档案柜",
        "structure" => "组织与流程",
        "safety" => "通用安全删除",
        _ => "对应业务模块",
    }
}

/// 将 MCP 模块域映射到前端左下角「模块管理」中的可选模块 key；返回 None 表示核心必留模块（始终开启）
pub fn workspace_module_key_for_scope(scope: &str) -> Option<&'static str> {
    match scope {
        "calendar" => Some("calendar"),
        "archive" => Some("archive"),
        "structure" => Some("structure"),
        "ledger.meetings" => Some("meetings"),
        "ledger.development" => Some("development"),
        "ledger.fees" => Some("fees"),
        "ledger.talks" => Some("talks"),
        "ledger.points" => Some("points"),
        "ledger.volunteer" => Some("volunteer"),
        "library.knowledge" => Some("knowledge"),
        "library.policy" => Some("policy"),
        "library.docs" => Some("docs"),
        "library.birthday" => Some("birthday"),
        _ => None,
    }
}

/// 检查工作台左下角「模块管理」中指定特性/模块是否开启（未配置时默认开启）
pub fn is_workspace_feature_enabled(feature_key: &str, payload: &Value) -> bool {
    payload
        .get("workspace_config")
        .and_then(|w| w.get("enabledModules"))
        .and_then(|m| m.get(feature_key))
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

/// 检查某 MCP 模块域对应的工作台模块是否已开启
pub fn is_workspace_module_enabled(scope: &str, payload: &Value) -> bool {
    if scope == "library" {
        return ["knowledge", "policy", "docs", "birthday"]
            .iter()
            .any(|k| is_workspace_feature_enabled(k, payload));
    }
    match workspace_module_key_for_scope(scope) {
        Some(key) => is_workspace_feature_enabled(key, payload),
        None => true,
    }
}

/// 将 MCP 设置页模块开关与工作台「模块管理」开关取交集，得到当前实际生效的模块集合
pub fn effective_enabled_modules(cfg_mods: &McpEnabledModules, payload: &Value) -> McpEnabledModules {
    let mut out = cfg_mods.clone();
    out.calendar = out.calendar && is_workspace_feature_enabled("calendar", payload);
    out.ledger_meetings = out.ledger_meetings && is_workspace_feature_enabled("meetings", payload);
    out.ledger_development = out.ledger_development && is_workspace_feature_enabled("development", payload);
    out.ledger_fees = out.ledger_fees && is_workspace_feature_enabled("fees", payload);
    out.ledger_talks = out.ledger_talks && is_workspace_feature_enabled("talks", payload);
    out.ledger_points = out.ledger_points && is_workspace_feature_enabled("points", payload);
    out.ledger_volunteer = out.ledger_volunteer && is_workspace_feature_enabled("volunteer", payload);
    out.library_knowledge = out.library_knowledge && is_workspace_feature_enabled("knowledge", payload);
    out.library_policy = out.library_policy && is_workspace_feature_enabled("policy", payload);
    out.library_docs = out.library_docs && is_workspace_feature_enabled("docs", payload);
    out.library_birthday = out.library_birthday && is_workspace_feature_enabled("birthday", payload);
    out.library = out.library && is_workspace_module_enabled("library", payload);
    out.archive = out.archive && is_workspace_feature_enabled("archive", payload);
    out.structure = out.structure && is_workspace_feature_enabled("structure", payload);
    out
}

/// 判断工具在当前配置 + 工作台模块开关下是否应对外部 Agent 开放（同时用于 tools/list 与 tools/call）
pub fn check_tool_permission(
    tool_name: &str,
    cfg: &McpConfig,
    payload: &Value,
) -> Result<&'static McpToolMeta, String> {
    let Some(meta) = find_tool_meta(tool_name) else {
        return Err(format!("未知工具: {tool_name}"));
    };
    if !is_workspace_module_enabled(meta.module_scope, payload) {
        return Err(format!(
            "工作台模块未开启：「{}」当前在软件「模块管理」中已关闭，对应 MCP 接口不对外开放。如需使用，请先在左下角「模块管理」开启该模块。",
            scope_label_zh(meta.module_scope)
        ));
    }
    let eff = effective_enabled_modules(&cfg.enabled_modules, payload);
    if meta.module_scope == "safety" {
        let any_deletable = if cfg.privacy_protection {
            eff.is_scope_enabled("calendar") || eff.is_scope_enabled("library.docs")
        } else {
            eff.is_scope_enabled("calendar")
                || eff.is_scope_enabled("ledger.talks")
                || eff.is_scope_enabled("ledger.volunteer")
                || eff.is_scope_enabled("ledger.points")
                || eff.is_scope_enabled("library.docs")
                || eff.is_scope_enabled("archive")
        };
        if !any_deletable {
            return Err("当前无可操作的目标模块，安全删除接口未开放。".to_string());
        }
        if !cfg.allow_write {
            return Err(format!(
                "当前为只读模式：已禁止 AI 修改或写入数据，工具 `{tool_name}` 已被拦截。如需使用，请在「三尺台 → 设置 → MCP」开启「允许 AI 修改数据」与「允许 AI 删除数据」。"
            ));
        }
        if !cfg.allow_delete {
            return Err(format!(
                "删除保护拦截：当前未开启「允许 AI 删除数据」，工具 `{tool_name}` 已禁用。如需删除，请前往「三尺台 → 设置 → MCP」显式开启。"
            ));
        }
        return Ok(meta);
    } else if !eff.is_scope_enabled(meta.module_scope) {
        return Err(format!(
            "模块未开放：「{}」当前已关闭，请在「三尺台 → 设置 → MCP」勾选开启后再试。",
            scope_label_zh(meta.module_scope)
        ));
    }
    if meta.requires_privacy_off && cfg.privacy_protection {
        return Err(format!(
            "隐私保护拦截：工具 `{tool_name}` 涉及成员姓名或个人台账，当前已开启「隐私保护」。如需使用，请在「三尺台 → 设置 → MCP」关闭隐私保护。"
        ));
    }
    if meta.write_mode == ToolWriteMode::WriteOnly && !cfg.allow_write {
        return Err(format!(
            "当前为只读模式：已禁止 AI 修改或写入数据，工具 `{tool_name}` 已被拦截。如需写入，请在「三尺台 → 设置 → MCP」开启「允许 AI 修改数据」。"
        ));
    }
    Ok(meta)
}

pub fn is_tool_visible_in_list(meta: &McpToolMeta, cfg: &McpConfig, payload: &Value) -> bool {
    check_tool_permission(meta.name, cfg, payload).is_ok()
}

/// 为 MCP tools/list 中的单个工具定义注入标准 MCP 2025-03-26 Tool Annotations
pub fn attach_mcp_annotations(mut def: Value, meta: &McpToolMeta, cfg: &McpConfig) -> Value {
    let effective_read_only = match meta.write_mode {
        ToolWriteMode::ReadOnly => true,
        ToolWriteMode::WriteOnly => false,
        ToolWriteMode::Hybrid => !cfg.allow_write,
    };
    let effective_destructive = !effective_read_only && meta.is_destructive;

    if let Some(obj) = def.as_object_mut() {
        if !cfg.allow_write && meta.write_mode == ToolWriteMode::Hybrid {
            if let Some(desc) = obj.get("description").and_then(|v| v.as_str()).map(String::from) {
                obj.insert(
                    "description".to_string(),
                    Value::String(format!("【当前只读模式·仅开放查询】{desc}")),
                );
            }
        }
        obj.insert(
            "annotations".to_string(),
            json!({
                "title": meta.title,
                "readOnlyHint": effective_read_only,
                "destructiveHint": effective_destructive,
                "idempotentHint": meta.is_idempotent,
                "openWorldHint": false
            }),
        );
    }
    def
}

fn tool_summary_json(meta: &McpToolMeta, cfg: &McpConfig, payload: &Value) -> Value {
    let active = is_tool_visible_in_list(meta, cfg, payload);
    let read_only = match meta.write_mode {
        ToolWriteMode::ReadOnly => true,
        ToolWriteMode::WriteOnly => false,
        ToolWriteMode::Hybrid => !cfg.allow_write,
    };
    json!({
        "name": meta.name,
        "title": meta.title,
        "summary": meta.summary,
        "readOnly": read_only,
        "destructive": meta.is_destructive,
        "requiresPrivacyOff": meta.requires_privacy_off,
        "active": active
    })
}

fn tools_for_scope_json(scope: &str, cfg: &McpConfig, payload: &Value) -> Vec<Value> {
    TOOL_CATALOG
        .iter()
        .filter(|t| t.module_scope == scope)
        .map(|t| tool_summary_json(t, cfg, payload))
        .collect()
}

/// 生成供「设置 → MCP」展示的 6 大菜单能力目录（联动工作台模块管理与 MCP 开关）
pub fn build_module_catalog_json(cfg: &McpConfig, payload: &Value) -> Value {
    let m = &cfg.enabled_modules;
    let ledger_children = vec![
        ("ledgerMembers", "ledger.members", "人员花名册", "成员检索、新增更新、待办提醒、安全归档与报表导出", m.ledger_members),
        ("ledgerMeetings", "ledger.meetings", "三会一课与考勤", "查单场/年度出勤率、初始化并批量登记会议签到", m.ledger_meetings),
        ("ledgerDevelopment", "ledger.development", "党员发展", "查五阶段 25 步进度与材料缺口、推进阶段与批量归档", m.ledger_development),
        ("ledgerFees", "ledger.fees", "党费收缴", "查月度/年度党费汇总、生成应缴名单与批量标缴", m.ledger_fees),
        ("ledgerTalks", "ledger.talks", "谈心谈话", "查年度覆盖率、检索谈话记录、录入与编辑谈话纪要", m.ledger_talks),
        ("ledgerPoints", "ledger.points", "党员积分", "查 60+40 年度汇总与明细、三源自动同步、审核草稿", m.ledger_points),
        ("ledgerVolunteer", "ledger.volunteer", "志愿服务", "查志愿活动与工时统计、微信接龙自动录时长与认定", m.ledger_volunteer),
        ("ledgerTransfers", "ledger.transfers", "组织关系转接", "查转接统计、发起/办结转出与转入核查、流动日志", m.ledger_transfers),
    ];
    let library_children = vec![
        ("libraryKnowledge", "library.knowledge", "知识库", "检索内置图解与自定义笔记，新建或更新学习笔记", m.library_knowledge),
        ("libraryPolicy", "library.policy", "政策文件", "检索条例要点、管理自定义政策卡与本单位政策文件清单", m.library_policy),
        ("libraryDocs", "library.docs", "公文与材料", "查 14 套模板、读写历史公文、导出国标 Word (.docx)", m.library_docs),
        ("libraryBirthday", "library.birthday", "政治生日", "查近期政治生日、党龄统计与贺卡祝福语草稿", m.library_birthday),
    ];

    let ledger_children_json: Vec<Value> = ledger_children
        .into_iter()
        .map(|(key, scope, label, desc, enabled)| {
            let ws_enabled = is_workspace_module_enabled(scope, payload);
            let tools = tools_for_scope_json(scope, cfg, payload);
            let active_count = tools.iter().filter(|t| t["active"].as_bool() == Some(true)).count();
            json!({
                "key": key,
                "scope": scope,
                "label": label,
                "desc": desc,
                "enabled": enabled && ws_enabled,
                "workspaceEnabled": ws_enabled,
                "activeTools": active_count,
                "totalTools": tools.len(),
                "tools": tools
            })
        })
        .collect();

    let library_children_json: Vec<Value> = library_children
        .into_iter()
        .map(|(key, scope, label, desc, enabled)| {
            let ws_enabled = is_workspace_module_enabled(scope, payload);
            let tools = tools_for_scope_json(scope, cfg, payload);
            let active_count = tools.iter().filter(|t| t["active"].as_bool() == Some(true)).count();
            json!({
                "key": key,
                "scope": scope,
                "label": label,
                "desc": desc,
                "enabled": enabled && ws_enabled,
                "workspaceEnabled": ws_enabled,
                "activeTools": active_count,
                "totalTools": tools.len(),
                "tools": tools
            })
        })
        .collect();

    let single_module = |key: &str, scope: &str, label: &str, desc: &str, enabled: bool| {
        let ws_enabled = is_workspace_module_enabled(scope, payload);
        let tools = tools_for_scope_json(scope, cfg, payload);
        let active_count = tools.iter().filter(|t| t["active"].as_bool() == Some(true)).count();
        json!({
            "key": key,
            "scope": scope,
            "label": label,
            "desc": desc,
            "enabled": enabled && ws_enabled,
            "workspaceEnabled": ws_enabled,
            "activeTools": active_count,
            "totalTools": tools.len(),
            "tools": tools,
            "children": []
        })
    };

    let eff_mods = effective_enabled_modules(&cfg.enabled_modules, payload);
    let any_deletable_ws = if cfg.privacy_protection {
        eff_mods.is_scope_enabled("calendar") || eff_mods.is_scope_enabled("library.docs")
    } else {
        eff_mods.is_scope_enabled("calendar")
            || eff_mods.is_scope_enabled("ledger.talks")
            || eff_mods.is_scope_enabled("ledger.volunteer")
            || eff_mods.is_scope_enabled("ledger.points")
            || eff_mods.is_scope_enabled("library.docs")
            || eff_mods.is_scope_enabled("archive")
    };
    let safety_tools = tools_for_scope_json("safety", cfg, payload);
    let safety_active = safety_tools.iter().filter(|t| t["active"].as_bool() == Some(true)).count();

    let ledger_active: usize = ledger_children_json
        .iter()
        .filter_map(|c| c["activeTools"].as_u64())
        .sum::<u64>() as usize;
    let ledger_total: usize = ledger_children_json
        .iter()
        .filter_map(|c| c["totalTools"].as_u64())
        .sum::<u64>() as usize;
    let library_ws_enabled = is_workspace_module_enabled("library", payload);
    let library_active: usize = library_children_json
        .iter()
        .filter_map(|c| c["activeTools"].as_u64())
        .sum::<u64>() as usize;
    let library_total: usize = library_children_json
        .iter()
        .filter_map(|c| c["totalTools"].as_u64())
        .sum::<u64>() as usize;

    json!([
        single_module("calendar", "calendar", "台历", "日程查建改、月度必办进度与整学期三会一课排期", m.calendar),
        single_module("dashboard", "dashboard", "统计总览", "支部概览、月度合规体检、多维看板、脱敏导出与快照留底", m.dashboard),
        {
            "key": "ledger",
            "scope": "ledger",
            "label": "党务台账",
            "desc": "花名册、考勤、党员发展、党费、谈话、积分、志愿与组织关系转接",
            "enabled": m.ledger,
            "workspaceEnabled": true,
            "activeTools": ledger_active,
            "totalTools": ledger_total,
            "tools": [],
            "children": ledger_children_json
        },
        {
            "key": "library",
            "scope": "library",
            "label": "党务资源",
            "desc": "知识库笔记、政策法规要点、公文模板/材料库与政治生日",
            "enabled": m.library && library_ws_enabled,
            "workspaceEnabled": library_ws_enabled,
            "activeTools": library_active,
            "totalTools": library_total,
            "tools": [],
            "children": library_children_json
        },
        single_module("archive", "archive", "档案柜", "目录浏览、归档缺口巡检、建目录写文本、读文档与回收站恢复", m.archive),
        single_module("structure", "structure", "组织与流程", "党小组管理、支委岗位、会议座位图与 25 步发展流程图", m.structure),
        {
            "key": "safety",
            "scope": "safety",
            "label": "通用安全删除",
            "desc": "单条删除日程/谈话/志愿/积分/公文或移入回收站（由上方「允许 AI 删除数据」控制）",
            "enabled": cfg.allow_write && cfg.allow_delete && any_deletable_ws,
            "workspaceEnabled": any_deletable_ws,
            "systemControlled": true,
            "activeTools": safety_active,
            "totalTools": safety_tools.len(),
            "tools": safety_tools,
            "children": []
        }
    ])
}

pub fn count_active_tools(cfg: &McpConfig, payload: &Value) -> usize {
    TOOL_CATALOG
        .iter()
        .filter(|m| is_tool_visible_in_list(m, cfg, payload))
        .count()
}
