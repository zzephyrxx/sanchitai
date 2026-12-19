//! 6 大菜单全子模块扩展 MCP 工具集
//!
//! 补齐台历必办模板、统计总览多维看板、花名册安全归档/恢复、会议考勤查询、
//! 志愿活动查询、知识库笔记、政策卡片/文件清单、材料库历史公文、政治生日、
//! 以及「组织与流程」（党小组、支委会/团委、座位图、25 步学院流程图）的全部能力。

use chrono::{Datelike, Local, NaiveDate};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

use crate::mcp::knowledge::{
    builtin_policy_cards, default_monthly_tasks, dev_nodes_json, effective_committee_slots,
    parse_iso_date,
};
use crate::mcp::privacy::{
    extract_member_names, project_member_advanced, scrub_free_text_zero_pii, scrub_json_zero_pii,
    scrub_sensitive_numbers,
};
use crate::mcp::tools_advanced::{days_until_anniversary, find_member_by_name_or_id};
use crate::mcp::tools_default::{
    ensure_array_field, ensure_payload_object, expand_calendar_events, is_member_active,
    is_member_in_branch_roster, make_short_id, parse_occurrence_id, ToolExecutionOutcome,
};
use crate::mcp::McpToolPolicy;

const KNOWLEDGE_CATEGORIES: &[&str] = &[
    "发展党员",
    "三会一课",
    "组织生活与评议",
    "谈心谈话",
    "党内法规图解",
    "综合",
];

pub fn extended_tool_definitions() -> Vec<Value> {
    vec![
        // 1. 台历 · 本月必办模板管理
        json!({
            "name": "manage_monthly_tasks",
            "description": "新增、修改或启用/停用「本月必办」自定义任务模板（关联台历月度/季度/年度必办进度统计）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "upsert（新增或修改模板）| toggle（启用/停用模板）" },
                    "id": { "type": "string", "description": "模板 ID（修改或启停时必填，新建留空自动生成）" },
                    "title": { "type": "string", "description": "任务名称，如 支部委员会" },
                    "category": { "type": "string", "description": "分类：组织生活/党务常规/发展党员/品牌活动/服务实践/工作例会/理论学习" },
                    "kind": { "type": "string", "description": "细分类型：支委会/主题党日/党员大会/党课/党小组会/日常事务等" },
                    "cadence": { "type": "string", "description": "周期：monthly | quarterly | yearly | custom（默认 monthly）" },
                    "target_count": { "type": "integer", "description": "每周期目标次数（默认 1）" },
                    "default_start": { "type": "string", "description": "默认开始时间 HH:MM（默认 14:00）" },
                    "default_end": { "type": "string", "description": "默认结束时间 HH:MM（默认 16:00）" },
                    "default_location": { "type": "string", "description": "默认地点（可选）" },
                    "default_agenda": { "type": "array", "items": { "type": "string" }, "description": "默认议程列表（可选）" },
                    "note": { "type": "string", "description": "备注说明（可选）" },
                    "enabled": { "type": "boolean", "description": "是否启用（默认 true）" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        // 2. 统计总览 · 多维看板分析
        json!({
            "name": "get_dashboard_analytics",
            "description": "获取三尺台「统计总览」多维看板数据（严格零个人隐私）：按党小组/身份/年级/专业/性别/学历/入党年份分布、年度各月党费收缴趋势、志愿服务年度总工时与场次、党员发展漏斗与积分分数段分布。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "year": { "type": "integer", "description": "统计年度，如 2026（默认当年）" }
                },
                "additionalProperties": false
            }
        }),
        // 3. 党务台账 · 花名册安全归档/恢复
        json!({
            "name": "archive_or_restore_member",
            "description": "将花名册成员安全归档离队（状态改为「已转出」或「停止发展」，保留全部历史台账，绝非物理删除）或将已归档成员恢复为「在册正常」。归档时自动释放支委会/团委岗位与座位占位。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "member_name": { "type": "string", "description": "成员姓名或 ID" },
                    "action": { "type": "string", "description": "archive（安全归档）| restore（恢复在册正常）" },
                    "lifecycle_status": { "type": "string", "description": "action=archive 时的归档状态：已转出（默认）| 停止发展" },
                    "reason": { "type": "string", "description": "归档或恢复说明" }
                },
                "required": ["member_name", "action"],
                "additionalProperties": false
            }
        }),
        // 4. 党务台账 · 三会一课考勤查询
        json!({
            "name": "query_meeting_attendance",
            "description": "查询三会一课/组织生活会议考勤明细与年度出勤率（开启隐私保护时仅返回聚合应到/实到/请假/未到会人数与到会率；关闭隐私保护后可返回具体参会/缺席名单及个人出勤率）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "event_id": { "type": "string", "description": "可选：按指定会议事件 ID 查询单场考勤" },
                    "member_name": { "type": "string", "description": "可选：查询指定成员年度出勤记录（需关闭隐私保护）" },
                    "year": { "type": "integer", "description": "统计年度（默认今年）" }
                },
                "additionalProperties": false
            }
        }),
        // 5. 党务台账 · 志愿服务查询
        json!({
            "name": "query_volunteer_activities",
            "description": "查询志愿服务活动台账、认定状态与年度志愿时长统计（开启隐私保护时隐藏个人姓名，仅返回活动列表、参与人数与总工时；关闭隐私保护后返回完整参与人员与个人累计工时排行）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "year": { "type": "integer", "description": "按年度筛选（可选，留空查全部）" },
                    "status": { "type": "string", "description": "按状态筛选：已认定 | 待核实" },
                    "member_name": { "type": "string", "description": "可选：查指定成员参与的志愿活动（需关闭隐私保护）" }
                },
                "additionalProperties": false
            }
        }),
        // 6. 党务资源 · 知识库与笔记管理
        json!({
            "name": "manage_knowledge_notes",
            "description": "查询三尺台「知识库」自定义学习笔记与内置分类清单，或新增/更新自定义 Markdown 党务学习笔记。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "list（查询知识库笔记）| upsert（新增或更新 Markdown 笔记）" },
                    "query": { "type": "string", "description": "action=list 时的关键词" },
                    "category": { "type": "string", "description": "分类名称：发展党员 / 三会一课 / 组织生活与评议 / 谈心谈话 / 党内法规图解 / 综合（默认 综合）" },
                    "id": { "type": "string", "description": "action=upsert 修改已有笔记时传入 ID" },
                    "title": { "type": "string", "description": "笔记标题" },
                    "summary": { "type": "string", "description": "一句话摘要" },
                    "markdown": { "type": "string", "description": "Markdown 正文" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        // 7. 党务资源 · 政策要点卡与本单位归档文件清单
        json!({
            "name": "manage_policy_cards",
            "description": "查询政策要点卡与本单位归档政策文件清单，或新增/更新自定义政策法规要点卡。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "list（查政策卡与本单位文件清单）| upsert（新增或更新自定义政策要点卡）" },
                    "query": { "type": "string", "description": "搜索关键词" },
                    "id": { "type": "string", "description": "更新时传入卡片 ID" },
                    "title": { "type": "string", "description": "政策标题" },
                    "category": { "type": "string", "description": "分类：支部建设/发展党员/党员教育管理/组织生活/党费与党务公开/纪律与处分" },
                    "doc_no": { "type": "string", "description": "发文字号（可选）" },
                    "source": { "type": "string", "description": "依据来源（可选）" },
                    "points": { "type": "array", "items": { "type": "string" }, "description": "核心要点条文列表" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        // 8. 党务资源 · 材料库历史公文查询与编辑
        json!({
            "name": "manage_saved_docs",
            "description": "查询三尺台「公文与材料」库中已保存的历史公文清单、读取单篇公文正文，或修改历史公文的标题/分类/正文（开启隐私保护时自动脱敏正文中的人名与号码）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "list（列出历史公文）| get（读取单篇全文）| update（修改公文）" },
                    "id": { "type": "string", "description": "action=get / update 时的公文 ID" },
                    "query": { "type": "string", "description": "action=list 时的关键词" },
                    "category": { "type": "string", "description": "按分类筛选或修改" },
                    "title": { "type": "string", "description": "action=update 时的新标题" },
                    "body": { "type": "string", "description": "action=update 时的新正文" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        // 9. 党务资源 · 政治生日与祝福语查询
        json!({
            "name": "query_political_birthdays",
            "description": "查询未来 N 天（或指定月份）即将过政治生日的党员统计与党龄，并附带祝福语预设模板（开启隐私保护时仅返回人数与党龄分布；关闭隐私保护后返回具体姓名、入党日期、党龄与祝福语草稿）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "within_days": { "type": "integer", "description": "未来 N 天内（默认 60 天，上限 366）" },
                    "month": { "type": "integer", "description": "可选：直接按公历月份 1~12 筛选（设置后忽略 within_days）" }
                },
                "additionalProperties": false
            }
        }),
        // 10. 组织与流程 · 完整架构/座位图/25步流程图查询
        json!({
            "name": "get_organization_structure",
            "description": "查询「组织与流程」完整结构：党小组及各组人数、支委会与团委岗位设置与职责、会议座位图概览、以及本院自定义 25 步党员发展流程图（开启隐私保护时隐藏具体任职人姓名与成员名单）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_flow": { "type": "boolean", "description": "是否返回 25 步发展流程图配置（默认 true）" },
                    "include_seat_maps": { "type": "boolean", "description": "是否返回座位图概览（默认 true）" }
                },
                "additionalProperties": false
            }
        }),
        // 11. 组织与流程 · 党小组与支委岗位管理
        json!({
            "name": "manage_organization_structure",
            "description": "管理支部党小组（新增/重命名/删除）及支委会/团委岗位（新增/修改职责/指派或清空任职成员；涉及指派成员姓名时需关闭隐私保护）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "add_group | rename_group | remove_group | upsert_slot | assign_slot | clear_slot" },
                    "group_name": { "type": "string", "description": "党小组名称" },
                    "new_group_name": { "type": "string", "description": "rename_group 时的新名称" },
                    "slot_kind": { "type": "string", "description": "committee（支委会，默认；兼容传 youth 时自动归并入支委会）" },
                    "slot_id": { "type": "string", "description": "岗位 ID（修改/指派/清空时使用）" },
                    "level": { "type": "string", "description": "岗位级别：deputy（副书记）| committee（委员，默认）" },
                    "title": { "type": "string", "description": "岗位名称，如 组织委员" },
                    "duty": { "type": "string", "description": "岗位职责说明" },
                    "member_name": { "type": "string", "description": "assign_slot 时的任职成员姓名或 ID" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
    ]
}

pub fn is_extended_tool(name: &str) -> bool {
    matches!(
        name,
        "manage_monthly_tasks"
            | "get_dashboard_analytics"
            | "archive_or_restore_member"
            | "query_meeting_attendance"
            | "query_volunteer_activities"
            | "manage_knowledge_notes"
            | "manage_policy_cards"
            | "manage_saved_docs"
            | "query_political_birthdays"
            | "get_organization_structure"
            | "manage_organization_structure"
    )
}

pub fn execute_extended_tool(
    name: &str,
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    ensure_payload_object(payload);

    match name {
        "manage_monthly_tasks" => tool_manage_monthly_tasks(args, payload, policy),
        "get_dashboard_analytics" => tool_dashboard_analytics(args, payload, policy),
        "archive_or_restore_member" => tool_archive_or_restore_member(args, payload, policy.allow_sensitive_pii),
        "query_meeting_attendance" => tool_query_meeting_attendance(args, payload, policy.strict_zero_pii),
        "query_volunteer_activities" => tool_query_volunteer_activities(args, payload, policy.strict_zero_pii),
        "manage_knowledge_notes" => tool_manage_knowledge_notes(args, payload, policy),
        "manage_policy_cards" => tool_manage_policy_cards(args, payload, policy),
        "manage_saved_docs" => tool_manage_saved_docs(args, payload, policy),
        "query_political_birthdays" => tool_query_political_birthdays(args, payload, policy.strict_zero_pii),
        "get_organization_structure" => tool_get_organization_structure(args, payload, policy),
        "manage_organization_structure" => tool_manage_organization_structure(args, payload, policy),
        _ => Err(format!("未知扩展工具: {name}")),
    }
}

fn validate_year_range(y: i64) -> Result<i64, String> {
    if !(1949..=2100).contains(&y) {
        return Err(format!("非法年份: {y}（有效范围 1949~2100）"));
    }
    Ok(y)
}

fn tool_manage_monthly_tasks(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("upsert");
    let member_names = if policy.strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let has_custom = payload
        .get("monthly_task_templates")
        .and_then(|v| v.as_array())
        .is_some_and(|a| !a.is_empty());
    if !has_custom {
        payload.as_object_mut().unwrap().insert(
            "monthly_task_templates".to_string(),
            Value::Array(default_monthly_tasks()),
        );
    }
    let templates = ensure_array_field(payload, "monthly_task_templates");

    match action {
        "toggle" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "toggle 时 id 不能为空".to_string())?;
            let enabled = args
                .get("enabled")
                .and_then(|v| v.as_bool())
                .ok_or_else(|| "toggle 时 enabled 必须为布尔值".to_string())?;
            let target = templates
                .iter_mut()
                .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(id))
                .ok_or_else(|| format!("未找到本月必办模板: {id}"))?;
            if let Some(obj) = target.as_object_mut() {
                obj.insert("enabled".to_string(), Value::Bool(enabled));
            }
            let raw_title = target.get("title").and_then(|v| v.as_str()).unwrap_or(id).to_string();
            let title = if policy.strict_zero_pii {
                scrub_free_text_zero_pii(&raw_title, &member_names)
            } else {
                raw_title.clone()
            };
            let snap = if policy.strict_zero_pii {
                scrub_json_zero_pii(target, &member_names)
            } else {
                target.clone()
            };
            Ok(ToolExecutionOutcome {
                data: json!({ "updated": true, "template": snap }),
                mutated: true,
                summary: format!("{}本月必办模板「{title}」", if enabled { "启用" } else { "停用" }),
                snapshot_label: Some(format!("调整必办模板 {raw_title}")),
            })
        }
        "upsert" => {
            let id_opt = args
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let cadence = args.get("cadence").and_then(|v| v.as_str()).unwrap_or("monthly");
            if !matches!(cadence, "monthly" | "quarterly" | "yearly" | "custom") {
                return Err("cadence 仅支持 monthly / quarterly / yearly / custom".to_string());
            }
            if let Some(id) = id_opt {
                if let Some(existing) = templates
                    .iter_mut()
                    .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(id))
                {
                    let has_patch = [
                        "title",
                        "category",
                        "kind",
                        "cadence",
                        "target_count",
                        "default_start",
                        "default_end",
                        "default_location",
                        "default_agenda",
                        "note",
                        "enabled",
                    ]
                    .iter()
                    .any(|k| args.get(*k).is_some_and(|v| !v.is_null()));
                    if !has_patch {
                        return Err("更新必办模板时至少需要提供一个待修改字段".to_string());
                    }
                    if let Some(obj) = existing.as_object_mut() {
                        if let Some(t) = args.get("title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                            obj.insert("title".to_string(), Value::String(t.to_string()));
                        }
                        if let Some(c) = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                            obj.insert("category".to_string(), Value::String(c.to_string()));
                        }
                        if let Some(k) = args.get("kind").and_then(|v| v.as_str()).map(str::trim) {
                            obj.insert("kind".to_string(), Value::String(k.to_string()));
                        }
                        if args.get("cadence").is_some() {
                            obj.insert("cadence".to_string(), Value::String(cadence.to_string()));
                        }
                        if let Some(tc) = args.get("target_count").and_then(|v| v.as_u64()) {
                            obj.insert("targetCount".to_string(), json!(tc.max(1)));
                        }
                        if let Some(ds) = args.get("default_start").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                            obj.insert("defaultStart".to_string(), Value::String(ds.to_string()));
                        }
                        if let Some(de) = args.get("default_end").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                            obj.insert("defaultEnd".to_string(), Value::String(de.to_string()));
                        }
                        if let Some(loc) = args.get("default_location").and_then(|v| v.as_str()) {
                            obj.insert("defaultLocation".to_string(), Value::String(loc.trim().to_string()));
                        }
                        if let Some(ag) = args.get("default_agenda").and_then(|v| v.as_array()) {
                            obj.insert("defaultAgenda".to_string(), Value::Array(ag.clone()));
                        }
                        if let Some(n) = args.get("note").and_then(|v| v.as_str()) {
                            obj.insert("note".to_string(), Value::String(n.to_string()));
                        }
                        if let Some(en) = args.get("enabled").and_then(|v| v.as_bool()) {
                            obj.insert("enabled".to_string(), Value::Bool(en));
                        }
                    }
                    let raw_title = existing.get("title").and_then(|v| v.as_str()).unwrap_or(id).to_string();
                    let title = if policy.strict_zero_pii {
                        scrub_free_text_zero_pii(&raw_title, &member_names)
                    } else {
                        raw_title.clone()
                    };
                    let snap = if policy.strict_zero_pii {
                        scrub_json_zero_pii(existing, &member_names)
                    } else {
                        existing.clone()
                    };
                    return Ok(ToolExecutionOutcome {
                        data: json!({ "mode": "updated", "template": snap }),
                        mutated: true,
                        summary: format!("更新本月必办模板「{title}」"),
                        snapshot_label: Some(format!("更新必办模板 {raw_title}")),
                    });
                }
            }
            let title = args
                .get("title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "新建必办模板时 title 不能为空".to_string())?;
            let id = id_opt.map(String::from).unwrap_or_else(|| make_short_id("mt"));
            let mut row = json!({
                "id": id,
                "title": title,
                "category": args.get("category").and_then(|v| v.as_str()).unwrap_or("党务常规"),
                "kind": args.get("kind").and_then(|v| v.as_str()).unwrap_or("日常事务"),
                "cadence": cadence,
                "targetCount": args.get("target_count").and_then(|v| v.as_u64()).unwrap_or(1).max(1),
                "defaultStart": args.get("default_start").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or("14:00"),
                "defaultEnd": args.get("default_end").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()).unwrap_or("16:00"),
                "builtin": false,
                "enabled": args.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true)
            });
            if let Some(obj) = row.as_object_mut() {
                if let Some(loc) = args.get("default_location").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    obj.insert("defaultLocation".to_string(), Value::String(loc.to_string()));
                }
                if let Some(ag) = args.get("default_agenda").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) {
                    obj.insert("defaultAgenda".to_string(), Value::Array(ag.clone()));
                }
                if let Some(n) = args.get("note").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    obj.insert("note".to_string(), Value::String(n.to_string()));
                }
            }
            templates.push(row.clone());
            let out_row = if policy.strict_zero_pii {
                scrub_json_zero_pii(&row, &member_names)
            } else {
                row
            };
            Ok(ToolExecutionOutcome {
                data: json!({ "mode": "created", "template": out_row }),
                mutated: true,
                summary: format!("新增本月必办模板「{title}」"),
                snapshot_label: Some(format!("新增必办模板 {title}")),
            })
        }
        other => Err(format!("不支持的 action: {other}（仅支持 upsert / toggle）")),
    }
}

fn tool_dashboard_analytics(
    args: &Value,
    payload: &Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let eff = policy.eff_modules;
    let year = validate_year_range(
        args.get("year")
            .and_then(|v| v.as_i64())
            .unwrap_or(Local::now().year() as i64),
    )?;
    let year_prefix = format!("{year}-");

    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let active_members: Vec<&Value> = members.iter().filter(|m| is_member_active(m)).collect();
    let roster_party_count = members
        .iter()
        .filter(|m| is_member_in_branch_roster(m))
        .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
        .count();

    let mut data = serde_json::Map::new();
    data.insert("privacy_protection".to_string(), Value::Bool(policy.strict_zero_pii));
    data.insert("year".to_string(), json!(year));
    data.insert(
        "branch_name".to_string(),
        Value::String(
            payload
                .get("branch_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
        ),
    );

    if eff.is_scope_enabled("ledger.members") {
        let mut by_type: HashMap<String, usize> = HashMap::new();
        let mut by_group: HashMap<String, usize> = HashMap::new();
        let mut by_grade: HashMap<String, usize> = HashMap::new();
        let mut by_major: HashMap<String, usize> = HashMap::new();
        let mut by_gender: HashMap<String, usize> = HashMap::new();
        let mut by_level: HashMap<String, usize> = HashMap::new();
        let mut by_join_year: HashMap<String, usize> = HashMap::new();

        for m in &active_members {
            let inc = |map: &mut HashMap<String, usize>, key: &str, fallback: &str| {
                let val = m.get(key).and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or(fallback);
                *map.entry(val.to_string()).or_insert(0) += 1;
            };
            inc(&mut by_type, "type", "其他");
            inc(&mut by_group, "group", "未分组");
            inc(&mut by_grade, "grade", "未填写");
            inc(&mut by_major, "major", "未填写");
            inc(&mut by_gender, "gender", "未填写");
            inc(&mut by_level, "level", "未填写");
            if let Some(jd) = m.get("join_date").and_then(|v| v.as_str()).map(str::trim) {
                if let Ok(d) = parse_iso_date(jd) {
                    *by_join_year.entry(d.year().to_string()).or_insert(0) += 1;
                }
            }
        }
        data.insert("active_member_count".to_string(), json!(active_members.len()));
        data.insert(
            "member_distributions".to_string(),
            json!({
                "by_type": by_type,
                "by_party_group": by_group,
                "by_grade": by_grade,
                "by_major": by_major,
                "by_gender": by_gender,
                "by_education_level": by_level,
                "by_join_year": by_join_year
            }),
        );
    }

    if eff.is_scope_enabled("calendar") || eff.is_scope_enabled("ledger.meetings") {
        let cal_events = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let expanded_year = expand_calendar_events(cal_events, &format!("{year:04}-01-01"), &format!("{year:04}-12-31"));
        let mut events_by_kind: HashMap<String, usize> = HashMap::new();
        let mut events_completed = 0usize;
        for ev in &expanded_year {
            if ev.get("status").and_then(|v| v.as_str()) == Some("已取消") {
                continue;
            }
            if ev.get("status").and_then(|v| v.as_str()) == Some("已完成") {
                events_completed += 1;
            }
            let kind = ev
                .get("kind")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .or_else(|| ev.get("category").and_then(|v| v.as_str()))
                .unwrap_or("其他");
            *events_by_kind.entry(kind.to_string()).or_insert(0) += 1;
        }
        data.insert(
            "yearly_events".to_string(),
            json!({
                "total_non_cancelled": events_by_kind.values().sum::<usize>(),
                "completed": events_completed,
                "by_kind": events_by_kind
            }),
        );
    }

    if eff.is_scope_enabled("ledger.fees") {
        let fees = payload.get("fee_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let mut monthly_fees = Vec::new();
        for month in 1..=12u32 {
            let ym = format!("{year:04}-{month:02}");
            let mut paid = 0usize;
            let mut unpaid = 0usize;
            let mut exempt = 0usize;
            let mut amount = 0.0f64;
            for f in fees {
                if f.get("year_month").and_then(|v| v.as_str()) != Some(ym.as_str()) {
                    continue;
                }
                match f.get("status").and_then(|v| v.as_str()).unwrap_or("") {
                    "已缴" => {
                        paid += 1;
                        amount += f.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    }
                    "欠缴" => unpaid += 1,
                    "减免" | "未在校" => exempt += 1,
                    _ => {}
                }
            }
            if paid + unpaid + exempt > 0 {
                monthly_fees.push(json!({
                    "year_month": ym,
                    "eligible": roster_party_count,
                    "paid": paid,
                    "unpaid": unpaid,
                    "exempt_or_away": exempt,
                    "amount": (amount * 100.0).round() / 100.0
                }));
            }
        }
        data.insert("yearly_fees_trend".to_string(), Value::Array(monthly_fees));
    }

    if eff.is_scope_enabled("ledger.volunteer") {
        let vols = payload
            .get("volunteer_activities")
            .and_then(|v| v.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]);
        let mut vol_approved_acts = 0usize;
        let mut vol_pending_acts = 0usize;
        let mut vol_total_hours = 0.0f64;
        let mut vol_participant_times = 0usize;
        let mut vol_unique_members: HashSet<String> = HashSet::new();
        for v in vols {
            if !v.get("date").and_then(|x| x.as_str()).is_some_and(|d| d.starts_with(&year_prefix)) {
                continue;
            }
            let st = v.get("status").and_then(|x| x.as_str()).unwrap_or("已认定");
            if st == "已认定" {
                vol_approved_acts += 1;
                if let Some(parts) = v.get("participants").and_then(|x| x.as_array()) {
                    for p in parts {
                        vol_participant_times += 1;
                        vol_total_hours += p.get("hours").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        if let Some(mid) = p.get("member_id").and_then(|x| x.as_str()) {
                            vol_unique_members.insert(mid.to_string());
                        }
                    }
                }
            } else {
                vol_pending_acts += 1;
            }
        }
        data.insert(
            "yearly_volunteer".to_string(),
            json!({
                "approved_activities": vol_approved_acts,
                "pending_activities": vol_pending_acts,
                "total_hours": (vol_total_hours * 100.0).round() / 100.0,
                "participant_times": vol_participant_times,
                "unique_participants": vol_unique_members.len()
            }),
        );
    }

    if eff.is_scope_enabled("ledger.points") {
        let pts = payload.get("point_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let pts_approved = pts
            .iter()
            .filter(|r| r.get("year").and_then(|v| v.as_i64()) == Some(year) && r.get("status").and_then(|v| v.as_str()) == Some("已认定"))
            .count();
        let pts_pending = pts
            .iter()
            .filter(|r| r.get("year").and_then(|v| v.as_i64()) == Some(year) && r.get("status").and_then(|v| v.as_str()) == Some("待核实"))
            .count();
        data.insert(
            "yearly_points_overview".to_string(),
            json!({
                "approved_records": pts_approved,
                "pending_review_records": pts_pending
            }),
        );
    }

    Ok(ToolExecutionOutcome {
        data: Value::Object(data),
        mutated: false,
        summary: format!("获取 {year} 年度支部多维统计总览看板"),
        snapshot_label: None,
    })
}

fn tool_archive_or_restore_member(
    args: &Value,
    payload: &mut Value,
    allow_sensitive_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let q = args
        .get("member_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "member_name 不能为空".to_string())?;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("archive");
    let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("").trim();
    let today_s = Local::now().format("%Y-%m-%d").to_string();

    let members_snap = payload.get("members").and_then(|v| v.as_array()).cloned().unwrap_or_default();
    let m = find_member_by_name_or_id(&members_snap, q).ok_or_else(|| format!("未找到成员：{q}"))?;
    let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(q).to_string();

    let (target_status, summary_text) = match action {
        "archive" => {
            let st = args.get("lifecycle_status").and_then(|v| v.as_str()).unwrap_or("已转出");
            if !matches!(st, "已转出" | "停止发展") {
                return Err("归档状态仅支持「已转出」或「停止发展」".to_string());
            }
            (st, format!("安全归档成员「{mname}」（{st}，历史台账完整保留）"))
        }
        "restore" => ("在册正常", format!("将已归档成员「{mname}」恢复为「在册正常」")),
        other => return Err(format!("不支持的 action: {other}（仅支持 archive / restore）")),
    };

    let updated_member = {
        let members = ensure_array_field(payload, "members");
        let target = members
            .iter_mut()
            .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(mid.as_str()))
            .ok_or_else(|| format!("未找到成员：{q}"))?;
        if let Some(obj) = target.as_object_mut() {
            obj.insert("lifecycle_status".to_string(), Value::String(target_status.to_string()));
            if action == "archive" {
                obj.insert("archived_at".to_string(), Value::String(today_s));
                obj.insert(
                    "archive_reason".to_string(),
                    Value::String(if reason.is_empty() { target_status.to_string() } else { reason.to_string() }),
                );
                obj.insert("seat".to_string(), Value::Null);
                obj.insert("role".to_string(), Value::String(String::new()));
            } else {
                obj.remove("archived_at");
                obj.remove("archive_reason");
            }
        }
        target.clone()
    };

    if action == "archive" {
        for slot_key in ["committee_slots", "youth_committee_slots"] {
            if let Some(slots) = payload.get_mut(slot_key).and_then(|v| v.as_array_mut()) {
                for slot in slots.iter_mut() {
                    if slot.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str()) {
                        if let Some(sobj) = slot.as_object_mut() {
                            sobj.insert("member_id".to_string(), Value::Null);
                        }
                    }
                }
            }
        }
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "action": action,
            "lifecycle_status": target_status,
            "member": project_member_advanced(&updated_member, allow_sensitive_pii)
        }),
        mutated: true,
        summary: summary_text,
        snapshot_label: Some(format!("{}成员 {mname}", if action == "archive" { "归档" } else { "恢复" })),
    })
}

fn tool_query_meeting_attendance(
    args: &Value,
    payload: &Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let year = validate_year_range(
        args.get("year")
            .and_then(|v| v.as_i64())
            .unwrap_or(Local::now().year() as i64),
    )?;
    let year_prefix = format!("{year}-");
    let event_id_filter = args.get("event_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let member_name_filter = args.get("member_name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());

    if strict_zero_pii && member_name_filter.is_some() {
        return Err("隐私保护已开启：按个人姓名查询考勤需先在「设置 → MCP」关闭隐私保护".to_string());
    }

    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let member_names_for_scrub = if strict_zero_pii { extract_member_names(payload) } else { Vec::new() };
    let id_to_name: HashMap<&str, &str> = members
        .iter()
        .filter_map(|m| Some((m.get("id")?.as_str()?, m.get("name")?.as_str()?)))
        .collect();

    let cal_events = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let mut event_info: HashMap<String, (String, String, String)> = HashMap::new();
    for ev in cal_events {
        if let Some(eid) = ev.get("id").and_then(|v| v.as_str()) {
            let dt = ev.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let raw_t = ev.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let title = if strict_zero_pii {
                scrub_free_text_zero_pii(raw_t, &member_names_for_scrub)
            } else {
                raw_t.to_string()
            };
            let raw_k = ev.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let kind = if strict_zero_pii {
                scrub_free_text_zero_pii(raw_k, &member_names_for_scrub)
            } else {
                raw_k.to_string()
            };
            event_info.insert(eid.to_string(), (dt, title, kind));
        }
    }
    for occ in expand_calendar_events(cal_events, &format!("{year:04}-01-01"), &format!("{year:04}-12-31")) {
        if let Some(eid) = occ.get("id").and_then(|v| v.as_str()) {
            let dt = occ.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let raw_t = occ.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let title = if strict_zero_pii {
                scrub_free_text_zero_pii(raw_t, &member_names_for_scrub)
            } else {
                raw_t.to_string()
            };
            let raw_k = occ.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let kind = if strict_zero_pii {
                scrub_free_text_zero_pii(raw_k, &member_names_for_scrub)
            } else {
                raw_k.to_string()
            };
            event_info.insert(eid.to_string(), (dt, title, kind));
        }
    }

    let attendance = payload.get("attendance").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);

    if let Some(q) = member_name_filter {
        let m = find_member_by_name_or_id(members, q).ok_or_else(|| format!("未找到成员：{q}"))?;
        let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(q);
        let mut records = Vec::new();
        let mut present = 0usize;
        let mut late = 0usize;
        let mut leave = 0usize;
        let mut absent = 0usize;
        for a in attendance {
            if a.get("member_id").and_then(|v| v.as_str()) != Some(mid) {
                continue;
            }
            let eid = a.get("event_id").and_then(|v| v.as_str()).unwrap_or("");
            let (dt, title, kind) = event_info.get(eid).cloned().or_else(|| {
                let (base_id, occ_date) = parse_occurrence_id(eid)?;
                let (_, t, k) = event_info.get(base_id)?;
                Some((occ_date.to_string(), t.clone(), k.clone()))
            }).unwrap_or_else(|| (String::new(), eid.to_string(), String::new()));
            if !dt.is_empty() && !dt.starts_with(&year_prefix) {
                continue;
            }
            let st = a.get("status").and_then(|v| v.as_str()).unwrap_or("");
            match st {
                "到会" => present += 1,
                "迟到" => late += 1,
                "请假" => leave += 1,
                "未到会" => absent += 1,
                _ => {}
            }
            records.push(json!({ "event_id": eid, "date": dt, "title": title, "kind": kind, "status": st }));
        }
        let total = records.len();
        let rate = if total == 0 { 1.0 } else { ((present + late) as f64) / (total as f64) };
        return Ok(ToolExecutionOutcome {
            data: json!({
                "member_id": mid,
                "name": mname,
                "year": year,
                "summary": { "total": total, "present": present, "late": late, "leave": leave, "absent": absent, "attendance_rate": (rate * 1000.0).round() / 1000.0 },
                "records": records
            }),
            mutated: false,
            summary: format!("查询「{mname}」{year} 年会议考勤（共 {total} 场）"),
            snapshot_label: None,
        });
    }

    // 按会议聚合（单场或全年）
    let mut by_event: HashMap<String, Vec<&Value>> = HashMap::new();
    for a in attendance {
        let Some(eid) = a.get("event_id").and_then(|v| v.as_str()) else { continue };
        if let Some(want) = event_id_filter {
            if eid != want {
                continue;
            }
        } else {
            let dt = event_info.get(eid).map(|x| x.0.as_str()).or_else(|| parse_occurrence_id(eid).map(|(_, d)| d)).unwrap_or("");
            if !dt.is_empty() && !dt.starts_with(&year_prefix) {
                continue;
            }
        }
        by_event.entry(eid.to_string()).or_default().push(a);
    }

    let mut meetings = Vec::new();
    for (eid, rows) in by_event {
        let (dt, title, kind) = event_info.get(&eid).cloned().unwrap_or_else(|| (String::new(), eid.clone(), String::new()));
        let mut present = 0usize;
        let mut late = 0usize;
        let mut leave = 0usize;
        let mut absent = 0usize;
        let mut details = Vec::new();
        for r in &rows {
            let st = r.get("status").and_then(|v| v.as_str()).unwrap_or("");
            match st {
                "到会" => present += 1,
                "迟到" => late += 1,
                "请假" => leave += 1,
                "未到会" => absent += 1,
                _ => {}
            }
            if !strict_zero_pii {
                let mid = r.get("member_id").and_then(|v| v.as_str()).unwrap_or("");
                details.push(json!({
                    "member_id": mid,
                    "name": id_to_name.get(mid).copied().unwrap_or(mid),
                    "status": st
                }));
            }
        }
        let due = rows.len();
        let rate = if due == 0 { 0.0 } else { ((present + late) as f64) / (due as f64) };
        let mut item = json!({
            "event_id": eid,
            "date": dt,
            "title": title,
            "kind": kind,
            "due": due,
            "present": present,
            "late": late,
            "leave": leave,
            "absent": absent,
            "attendance_rate": (rate * 1000.0).round() / 1000.0
        });
        if !strict_zero_pii {
            item.as_object_mut().unwrap().insert("records".to_string(), Value::Array(details));
        }
        meetings.push(item);
    }
    meetings.sort_by(|a, b| {
        b.get("date").and_then(|v| v.as_str()).unwrap_or("").cmp(a.get("date").and_then(|v| v.as_str()).unwrap_or(""))
    });

    Ok(ToolExecutionOutcome {
        data: json!({
            "privacy_protected": strict_zero_pii,
            "year": year,
            "meeting_count": meetings.len(),
            "meetings": meetings
        }),
        mutated: false,
        summary: format!("查询会议考勤记录（{} 场{}）", meetings.len(), if strict_zero_pii { "，隐私脱敏汇总" } else { "" }),
        snapshot_label: None,
    })
}

fn tool_query_volunteer_activities(
    args: &Value,
    payload: &Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let year_filter = match args.get("year").and_then(|v| v.as_i64()) {
        Some(y) => Some(validate_year_range(y)?),
        None => None,
    };
    let status_filter = args.get("status").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let member_q = args.get("member_name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());

    if strict_zero_pii && member_q.is_some() {
        return Err("隐私保护已开启：按成员姓名查询志愿明细需先在「设置 → MCP」关闭隐私保护".to_string());
    }

    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let member_names_for_scrub = if strict_zero_pii { extract_member_names(payload) } else { Vec::new() };
    let filter_mid = if let Some(q) = member_q {
        let m = find_member_by_name_or_id(members, q).ok_or_else(|| format!("未找到成员：{q}"))?;
        Some(m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string())
    } else {
        None
    };

    let vols = payload
        .get("volunteer_activities")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);
    let mut activities = Vec::new();
    let mut total_hours = 0.0f64;
    let mut member_totals: HashMap<String, (String, f64, usize)> = HashMap::new();

    for v in vols {
        if let Some(y) = year_filter {
            if !v.get("date").and_then(|x| x.as_str()).is_some_and(|d| d.starts_with(&format!("{y}-"))) {
                continue;
            }
        }
        if let Some(st) = status_filter {
            if v.get("status").and_then(|x| x.as_str()) != Some(st) {
                continue;
            }
        }
        let parts = v.get("participants").and_then(|x| x.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        if let Some(ref want) = filter_mid {
            if !parts.iter().any(|p| p.get("member_id").and_then(|x| x.as_str()) == Some(want.as_str())) {
                continue;
            }
        }
        let act_hours: f64 = parts
            .iter()
            .map(|p| p.get("hours").and_then(|x| x.as_f64()).unwrap_or(0.0))
            .sum();
        if v.get("status").and_then(|x| x.as_str()) == Some("已认定") {
            total_hours += act_hours;
            if !strict_zero_pii {
                for p in parts {
                    let mid = p.get("member_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let mname = p.get("name_snapshot").and_then(|x| x.as_str()).unwrap_or("").to_string();
                    let h = p.get("hours").and_then(|x| x.as_f64()).unwrap_or(0.0);
                    let entry = member_totals.entry(mid).or_insert((mname, 0.0, 0));
                    entry.1 += h;
                    entry.2 += 1;
                }
            }
        }

        let raw_title = v.get("title").and_then(|x| x.as_str()).unwrap_or("");
        let title = if strict_zero_pii {
            scrub_free_text_zero_pii(raw_title, &member_names_for_scrub)
        } else {
            raw_title.to_string()
        };
        let mut row = json!({
            "id": v.get("id"),
            "title": title,
            "date": v.get("date"),
            "source": v.get("source"),
            "status": v.get("status"),
            "default_hours": v.get("default_hours"),
            "participant_count": parts.len(),
            "total_hours": (act_hours * 100.0).round() / 100.0
        });
        if !strict_zero_pii {
            row.as_object_mut().unwrap().insert("participants".to_string(), json!(parts));
            row.as_object_mut().unwrap().insert("note".to_string(), v.get("note").cloned().unwrap_or(json!("")));
        }
        activities.push(row);
    }

    let mut out = json!({
        "privacy_protected": strict_zero_pii,
        "count": activities.len(),
        "approved_total_hours": (total_hours * 100.0).round() / 100.0,
        "activities": activities
    });
    if !strict_zero_pii {
        let mut ranking: Vec<Value> = member_totals
            .into_iter()
            .map(|(mid, (name, hrs, cnt))| {
                json!({ "member_id": mid, "name": name, "approved_hours": (hrs * 100.0).round() / 100.0, "activity_count": cnt })
            })
            .collect();
        ranking.sort_by(|a, b| {
            b["approved_hours"]
                .as_f64()
                .unwrap_or(0.0)
                .partial_cmp(&a["approved_hours"].as_f64().unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        out.as_object_mut().unwrap().insert("member_hours_summary".to_string(), Value::Array(ranking));
    }

    Ok(ToolExecutionOutcome {
        data: out,
        mutated: false,
        summary: format!("查询志愿服务台账（{} 场活动）", activities.len()),
        snapshot_label: None,
    })
}

fn strip_knowledge_image_field(mut it: Value) -> Value {
    if let Some(obj) = it.as_object_mut() {
        if obj.remove("imageDataUrl").is_some() {
            obj.insert("hasImage".to_string(), Value::Bool(true));
        }
    }
    it
}

fn tool_manage_knowledge_notes(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let allow_write = policy.allow_write;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("list");
    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    if action == "list" {
        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
        let cat = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
        let mut items: Vec<Value> = payload
            .get("knowledge_custom_items")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            // 先剥离超大 base64 imageDataUrl，再脱敏和检索，避免正则扫描图片数据与误匹配
            .map(strip_knowledge_image_field)
            .map(|it| {
                if strict_zero_pii {
                    scrub_json_zero_pii(&it, &member_names)
                } else {
                    it
                }
            })
            .collect();
        if let Some(c) = cat {
            items.retain(|i| i.get("category").and_then(|v| v.as_str()) == Some(c));
        }
        if !q.is_empty() {
            items.retain(|i| i.to_string().to_lowercase().contains(&q));
        }
        return Ok(ToolExecutionOutcome {
            data: json!({
                "builtin_categories": KNOWLEDGE_CATEGORIES,
                "custom_notes_count": items.len(),
                "custom_notes": items
            }),
            mutated: false,
            summary: format!("查询知识库自定义笔记（{} 条）", items.len()),
            snapshot_label: None,
        });
    }

    if !allow_write {
        return Err("当前为只读模式：无法新建或修改知识库笔记".to_string());
    }
    if action != "upsert" {
        return Err(format!("不支持的知识库 action: {action}（仅支持 list / upsert）"));
    }

    let id_opt = args.get("id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let title = args.get("title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let markdown = args.get("markdown").and_then(|v| v.as_str());
    let cat_arg = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    if let Some(c) = cat_arg {
        if !KNOWLEDGE_CATEGORIES.contains(&c) {
            return Err(format!(
                "非法的知识库分类「{c}」，仅支持：{}",
                KNOWLEDGE_CATEGORIES.join(" / ")
            ));
        }
    }
    let now_date = Local::now().format("%Y-%m-%d").to_string();

    let items = ensure_array_field(payload, "knowledge_custom_items");
    if let Some(id) = id_opt {
        if let Some(existing) = items.iter_mut().find(|i| i.get("id").and_then(|v| v.as_str()) == Some(id)) {
            let has_patch = title.is_some()
                || cat_arg.is_some()
                || args.get("summary").is_some_and(|v| v.is_string())
                || markdown.is_some()
                || args.get("tags").is_some_and(|v| v.is_array());
            if !has_patch {
                return Err("更新知识库笔记时至少需要提供一个待修改字段（title / category / markdown 等）".to_string());
            }
            if let Some(obj) = existing.as_object_mut() {
                if let Some(t) = title {
                    obj.insert("title".to_string(), Value::String(t.to_string()));
                }
                if let Some(c) = cat_arg {
                    obj.insert("category".to_string(), Value::String(c.to_string()));
                }
                if let Some(s) = args.get("summary").and_then(|v| v.as_str()) {
                    obj.insert("summary".to_string(), Value::String(s.to_string()));
                }
                if let Some(md) = markdown {
                    obj.insert("markdown".to_string(), Value::String(md.to_string()));
                }
                if let Some(tags) = args.get("tags").and_then(|v| v.as_array()) {
                    obj.insert("tags".to_string(), Value::Array(tags.clone()));
                }
            }
            let stripped = strip_knowledge_image_field(existing.clone());
            let snap = if strict_zero_pii {
                scrub_json_zero_pii(&stripped, &member_names)
            } else {
                stripped
            };
            let t_label = snap.get("title").and_then(|v| v.as_str()).unwrap_or(id).to_string();
            return Ok(ToolExecutionOutcome {
                data: json!({ "mode": "updated", "note": snap }),
                mutated: true,
                summary: format!("更新知识库笔记「{t_label}」"),
                snapshot_label: Some(format!("更新知识库笔记 {t_label}")),
            });
        }
    }

    let title_str = title.ok_or_else(|| "新建知识库笔记时 title 不能为空".to_string())?;
    let md_str = markdown.filter(|s| !s.trim().is_empty()).ok_or_else(|| "新建知识库笔记时 markdown 正文不能为空".to_string())?;
    let new_id = id_opt.map(String::from).unwrap_or_else(|| make_short_id("kn"));
    let mut row = json!({
        "id": new_id,
        "title": title_str,
        "category": cat_arg.unwrap_or("综合"),
        "isCustom": true,
        "customType": "markdown",
        "markdown": md_str,
        "createdAt": now_date
    });
    if let Some(obj) = row.as_object_mut() {
        if let Some(s) = args.get("summary").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
            obj.insert("summary".to_string(), Value::String(s.to_string()));
        }
        if let Some(tags) = args.get("tags").and_then(|v| v.as_array()).filter(|a| !a.is_empty()) {
            obj.insert("tags".to_string(), Value::Array(tags.clone()));
        }
    }
    items.push(row.clone());
    let out_row = if strict_zero_pii {
        scrub_json_zero_pii(&row, &member_names)
    } else {
        row
    };
    Ok(ToolExecutionOutcome {
        data: json!({ "mode": "created", "note": out_row }),
        mutated: true,
        summary: format!("新建知识库 Markdown 笔记「{title_str}」"),
        snapshot_label: Some(format!("新建知识库笔记 {title_str}")),
    })
}

fn tool_manage_policy_cards(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let allow_write = policy.allow_write;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("list");
    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    if action == "list" {
        let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
        let mut cards = payload
            .get("policy_cards")
            .and_then(|v| v.as_array())
            .cloned()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(builtin_policy_cards);
        if strict_zero_pii {
            cards = cards.into_iter().map(|c| scrub_json_zero_pii(&c, &member_names)).collect();
        }
        if !q.is_empty() {
            cards.retain(|c| c.to_string().to_lowercase().contains(&q));
        }

        // 本单位归档政策文件元数据清单：前端存储结构为 { meta: { id, name, mime, size, added_at }, data: number[] }
        let policy_files: Vec<Value> = payload
            .get("policy_files")
            .and_then(|v| v.as_object())
            .map(|map| {
                map.iter()
                    .map(|(k, v)| {
                        let meta = v.get("meta").filter(|m| m.is_object()).unwrap_or(v);
                        let raw_name = meta
                            .get("name")
                            .or_else(|| meta.get("title"))
                            .and_then(|x| x.as_str())
                            .unwrap_or(k);
                        let name = if strict_zero_pii {
                            scrub_free_text_zero_pii(raw_name, &member_names)
                        } else {
                            raw_name.to_string()
                        };
                        let safe_key = if strict_zero_pii {
                            scrub_free_text_zero_pii(k, &member_names)
                        } else {
                            k.clone()
                        };
                        let raw_cat = meta.get("category").and_then(|x| x.as_str()).unwrap_or("");
                        let cat = if strict_zero_pii {
                            scrub_free_text_zero_pii(raw_cat, &member_names)
                        } else {
                            raw_cat.to_string()
                        };
                        json!({
                            "id": meta.get("id").and_then(|x| x.as_str()).unwrap_or(&safe_key),
                            "key": safe_key,
                            "name": name,
                            "category": cat,
                            "mime": meta.get("mime").or_else(|| meta.get("type")).and_then(|x| x.as_str()).unwrap_or(""),
                            "size": meta.get("size"),
                            "added_at": meta.get("added_at")
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();

        return Ok(ToolExecutionOutcome {
            data: json!({
                "cards_count": cards.len(),
                "policy_cards": cards,
                "local_policy_files_count": policy_files.len(),
                "local_policy_files": policy_files
            }),
            mutated: false,
            summary: format!("查询政策要点卡（{} 条）与本单位归档政策文件（{} 份）", cards.len(), policy_files.len()),
            snapshot_label: None,
        });
    }

    if !allow_write {
        return Err("当前为只读模式：无法新增或修改政策要点卡".to_string());
    }
    if action != "upsert" {
        return Err(format!("不支持的政策 action: {action}（仅支持 list / upsert）"));
    }

    let has_cards = payload.get("policy_cards").and_then(|v| v.as_array()).is_some_and(|a| !a.is_empty());
    if !has_cards {
        payload
            .as_object_mut()
            .unwrap()
            .insert("policy_cards".to_string(), Value::Array(builtin_policy_cards()));
    }
    let cards = ensure_array_field(payload, "policy_cards");
    let id_opt = args.get("id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());

    if let Some(id) = id_opt {
        if let Some(existing) = cards.iter_mut().find(|c| c.get("id").and_then(|v| v.as_str()) == Some(id)) {
            let has_patch = ["title", "category", "doc_no", "source", "points", "tags"]
                .iter()
                .any(|k| args.get(*k).is_some_and(|v| !v.is_null()));
            if !has_patch {
                return Err("更新政策要点卡时至少需要提供一个待修改字段".to_string());
            }
            if let Some(obj) = existing.as_object_mut() {
                if let Some(t) = args.get("title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    obj.insert("title".to_string(), Value::String(t.to_string()));
                }
                if let Some(c) = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    obj.insert("category".to_string(), Value::String(c.to_string()));
                }
                if let Some(dn) = args.get("doc_no").and_then(|v| v.as_str()) {
                    obj.insert("docNo".to_string(), Value::String(dn.to_string()));
                }
                if let Some(src) = args.get("source").and_then(|v| v.as_str()) {
                    obj.insert("source".to_string(), Value::String(src.to_string()));
                }
                if let Some(pts) = args.get("points").and_then(|v| v.as_array()) {
                    obj.insert("points".to_string(), Value::Array(pts.clone()));
                }
                if let Some(tags) = args.get("tags").and_then(|v| v.as_array()) {
                    obj.insert("tags".to_string(), Value::Array(tags.clone()));
                }
            }
            let snap = if strict_zero_pii {
                scrub_json_zero_pii(existing, &member_names)
            } else {
                existing.clone()
            };
            let title = snap.get("title").and_then(|v| v.as_str()).unwrap_or(id).to_string();
            return Ok(ToolExecutionOutcome {
                data: json!({ "mode": "updated", "card": snap }),
                mutated: true,
                summary: format!("更新政策要点卡「{title}」"),
                snapshot_label: Some(format!("更新政策卡 {title}")),
            });
        }
    }

    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "新建政策要点卡时 title 不能为空".to_string())?;
    let points = args
        .get("points")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .cloned()
        .ok_or_else(|| "新建政策要点卡时 points 条文列表不能为空".to_string())?;
    let id = id_opt.map(String::from).unwrap_or_else(|| make_short_id("pol"));
    let row = json!({
        "id": id,
        "title": title,
        "category": args.get("category").and_then(|v| v.as_str()).unwrap_or("支部建设"),
        "docNo": args.get("doc_no").and_then(|v| v.as_str()).unwrap_or(""),
        "source": args.get("source").and_then(|v| v.as_str()).unwrap_or("本支部自定义政策要点"),
        "tags": args.get("tags").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
        "points": points,
        "isCustom": true
    });
    cards.push(row.clone());
    let out_row = if strict_zero_pii {
        scrub_json_zero_pii(&row, &member_names)
    } else {
        row
    };
    Ok(ToolExecutionOutcome {
        data: json!({ "mode": "created", "card": out_row }),
        mutated: true,
        summary: format!("新增自定义政策要点卡「{title}」"),
        snapshot_label: Some(format!("新增政策卡 {title}")),
    })
}

fn tool_manage_saved_docs(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let allow_sensitive_pii = policy.allow_sensitive_pii;
    let allow_write = policy.allow_write;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("list");
    let member_names = if strict_zero_pii { extract_member_names(payload) } else { Vec::new() };
    let scrub_doc_text = |raw: &str| -> String {
        if strict_zero_pii {
            scrub_free_text_zero_pii(raw, &member_names)
        } else if !allow_sensitive_pii {
            scrub_sensitive_numbers(raw)
        } else {
            raw.to_string()
        }
    };

    match action {
        "list" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
            let cat = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let docs = payload.get("docs").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
            let mut list: Vec<Value> = docs
                .iter()
                .filter(|d| cat.is_none_or(|c| d.get("category").and_then(|v| v.as_str()) == Some(c)))
                .map(|d| {
                    let title = scrub_doc_text(d.get("title").and_then(|v| v.as_str()).unwrap_or(""));
                    let body = scrub_doc_text(d.get("body").and_then(|v| v.as_str()).unwrap_or(""));
                    let preview: String = body.chars().take(120).collect();
                    json!({
                        "id": d.get("id"),
                        "title": title,
                        "category": d.get("category"),
                        "template_id": d.get("template_id"),
                        "event_id": d.get("event_id"),
                        "created_at": d.get("created_at"),
                        "updated_at": d.get("updated_at"),
                        "body_preview": preview
                    })
                })
                .filter(|row| q.is_empty() || row.to_string().to_lowercase().contains(&q))
                .collect();
            list.sort_by(|a, b| {
                let ta = a["updated_at"].as_str().filter(|s| !s.is_empty()).or_else(|| a["created_at"].as_str()).unwrap_or("");
                let tb = b["updated_at"].as_str().filter(|s| !s.is_empty()).or_else(|| b["created_at"].as_str()).unwrap_or("");
                tb.cmp(ta)
            });
            Ok(ToolExecutionOutcome {
                data: json!({ "count": list.len(), "docs": list }),
                mutated: false,
                summary: format!("查询材料库历史公文（{} 篇）", list.len()),
                snapshot_label: None,
            })
        }
        "get" => {
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "id 不能为空".to_string())?;
            let docs = payload.get("docs").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
            let hit = docs
                .iter()
                .find(|d| d.get("id").and_then(|v| v.as_str()) == Some(id))
                .ok_or_else(|| format!("未找到公文 ID: {id}"))?;
            let out = json!({
                "id": hit.get("id"),
                "title": scrub_doc_text(hit.get("title").and_then(|v| v.as_str()).unwrap_or("")),
                "category": hit.get("category"),
                "template_id": hit.get("template_id"),
                "event_id": hit.get("event_id"),
                "created_at": hit.get("created_at"),
                "updated_at": hit.get("updated_at"),
                "body": scrub_doc_text(hit.get("body").and_then(|v| v.as_str()).unwrap_or(""))
            });
            Ok(ToolExecutionOutcome {
                data: json!({ "doc": out }),
                mutated: false,
                summary: format!("读取材料库历史公文 {id}"),
                snapshot_label: None,
            })
        }
        "update" => {
            if !allow_write {
                return Err("当前为只读模式：无法修改材料库公文".to_string());
            }
            let id = args
                .get("id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "id 不能为空".to_string())?;
            let new_title = args.get("title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let new_cat = args.get("category").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let new_body = args.get("body").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());
            if new_title.is_none() && new_cat.is_none() && new_body.is_none() {
                return Err("更新公文时至少需要提供 title / category / body 中的一项".to_string());
            }
            let docs = ensure_array_field(payload, "docs");
            let target = docs
                .iter_mut()
                .find(|d| d.get("id").and_then(|v| v.as_str()) == Some(id))
                .ok_or_else(|| format!("未找到公文 ID: {id}"))?;
            if let Some(obj) = target.as_object_mut() {
                if let Some(t) = new_title {
                    obj.insert("title".to_string(), Value::String(t.to_string()));
                }
                if let Some(c) = new_cat {
                    obj.insert("category".to_string(), Value::String(c.to_string()));
                }
                if let Some(b) = new_body {
                    obj.insert("body".to_string(), Value::String(b.to_string()));
                }
                obj.insert("updated_at".to_string(), Value::String(chrono::Utc::now().to_rfc3339()));
            }
            let title_out = scrub_doc_text(target.get("title").and_then(|v| v.as_str()).unwrap_or(id));
            let body_out = scrub_doc_text(target.get("body").and_then(|v| v.as_str()).unwrap_or(""));
            Ok(ToolExecutionOutcome {
                data: json!({
                    "updated": true,
                    "doc": {
                        "id": id,
                        "title": title_out,
                        "category": target.get("category"),
                        "body": body_out,
                        "updated_at": target.get("updated_at")
                    }
                }),
                mutated: true,
                summary: format!("更新材料库公文「{title_out}」"),
                snapshot_label: Some(format!("更新公文 {id}")),
            })
        }
        other => Err(format!("不支持的公文 action: {other}（仅支持 list / get / update）")),
    }
}

fn tool_query_political_birthdays(
    args: &Value,
    payload: &Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let today = Local::now().date_naive();
    let within_days = args.get("within_days").and_then(|v| v.as_i64()).unwrap_or(60).clamp(1, 366);
    let month_filter = match args.get("month").and_then(|v| v.as_i64()) {
        Some(m) if (1..=12).contains(&m) => Some(m as u32),
        Some(bad) => return Err(format!("非法月份 month={bad}，应为 1~12")),
        None => None,
    };
    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);

    let wish_presets = json!([
        { "label": "初心使命", "text": "希望你牢记入党时的铮铮誓言，常思入党初心、常担党员之责，在学习与工作中当先锋、作表率，以实干实绩为党旗增辉。" },
        { "label": "先锋表率", "text": "希望你始终以党员标准严格要求自己，坚定理想信念，永葆政治本色，在科研攻关与平凡岗位上践行为人民服务的宗旨。" },
        { "label": "理论学习", "text": "希望你坚持读原著、学原文、悟原理，把理论学习成果转化为干事创业的本领，做到知行合一、久久为功。" },
        { "label": "实干担当", "text": "希望你把政治生日作为新的起点，勇于担当、善于作为，以实干实绩回应组织的信任与师生的期待。" }
    ]);

    let mut matched = Vec::new();
    let mut party_age_dist: HashMap<String, usize> = HashMap::new();
    let mut by_month: HashMap<String, usize> = HashMap::new();

    for m in members
        .iter()
        .filter(|m| is_member_active(m))
        .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
    {
        // 与前端 birthday/index.vue 一致：优先 join_date，兜底 key_dates.accepted_at
        let jd_str = m
            .get("join_date")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                m.get("key_dates")
                    .and_then(|kd| kd.get("accepted_at"))
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or("");
        let Ok(jd) = NaiveDate::parse_from_str(jd_str, "%Y-%m-%d") else { continue };
        let Some(days_rem) = days_until_anniversary(jd_str, today) else { continue };
        let hit = match month_filter {
            Some(mon) => jd.month() == mon,
            None => days_rem >= 0 && days_rem <= within_days,
        };
        if !hit {
            continue;
        }
        let target_year = if month_filter.is_some() {
            today.year()
        } else {
            (today + chrono::Duration::days(days_rem)).year()
        };
        let party_age = (target_year - jd.year()).max(0);
        *party_age_dist.entry(format!("{party_age}年")).or_insert(0) += 1;
        *by_month.entry(format!("{:02}月", jd.month())).or_insert(0) += 1;

        if !strict_zero_pii {
            matched.push(json!({
                "member_id": m.get("id"),
                "name": m.get("name"),
                "type": m.get("type"),
                "group": m.get("group"),
                "join_date": jd_str,
                "party_age_years": party_age,
                "days_remaining": days_rem
            }));
        }
    }
    matched.sort_by_key(|x| x["days_remaining"].as_i64().unwrap_or(999));

    let total_count: usize = by_month.values().sum();
    let mut data = json!({
        "privacy_protected": strict_zero_pii,
        "within_days": within_days,
        "month_filter": month_filter,
        "count": total_count,
        "by_month": by_month,
        "party_age_distribution": party_age_dist,
        "wish_presets": wish_presets
    });
    if !strict_zero_pii {
        data.as_object_mut().unwrap().insert("members".to_string(), Value::Array(matched));
    }

    Ok(ToolExecutionOutcome {
        data,
        mutated: false,
        summary: format!("查询政治生日统计（命中 {total_count} 人）"),
        snapshot_label: None,
    })
}

fn tool_get_organization_structure(
    args: &Value,
    payload: &Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let include_flow = args.get("include_flow").and_then(|v| v.as_bool()).unwrap_or(true);
    let include_seat_maps = args.get("include_seat_maps").and_then(|v| v.as_bool()).unwrap_or(true);

    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let active_members: Vec<&Value> = members.iter().filter(|m| is_member_active(m)).collect();
    let member_names = if strict_zero_pii { extract_member_names(payload) } else { Vec::new() };
    let id_to_name: HashMap<&str, &str> = members
        .iter()
        .filter_map(|m| Some((m.get("id")?.as_str()?, m.get("name")?.as_str()?)))
        .collect();

    // 党小组汇总
    let configured_groups: Vec<String> = payload
        .get("party_groups")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let mut group_counts: HashMap<String, usize> = HashMap::new();
    let mut group_members: HashMap<String, Vec<String>> = HashMap::new();
    for g in &configured_groups {
        group_counts.entry(g.clone()).or_insert(0);
    }
    for m in &active_members {
        let g = m.get("group").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("未分组").to_string();
        *group_counts.entry(g.clone()).or_insert(0) += 1;
        if !strict_zero_pii {
            if let Some(name) = m.get("name").and_then(|v| v.as_str()) {
                group_members.entry(g).or_default().push(name.to_string());
            }
        }
    }
    let party_groups: Vec<Value> = group_counts
        .into_iter()
        .map(|(name, count)| {
            let safe_name = if strict_zero_pii {
                scrub_free_text_zero_pii(&name, &member_names)
            } else {
                name.clone()
            };
            let mut row = json!({ "name": safe_name, "member_count": count });
            if !strict_zero_pii {
                row.as_object_mut().unwrap().insert("members".to_string(), json!(group_members.get(&name).cloned().unwrap_or_default()));
            }
            row
        })
        .collect();

    let committee_slots: Vec<Value> = effective_committee_slots(payload)
        .iter()
        .map(|s| {
            let mid = s.get("member_id").and_then(|v| v.as_str()).filter(|x| !x.is_empty());
            let raw_title = s.get("title").and_then(|v| v.as_str()).unwrap_or("");
            let raw_duty = s.get("duty").and_then(|v| v.as_str()).unwrap_or("");
            let mut item = json!({
                "id": s.get("id"),
                "title": if strict_zero_pii { scrub_free_text_zero_pii(raw_title, &member_names) } else { raw_title.to_string() },
                "level": s.get("level").and_then(|v| v.as_str()).unwrap_or("committee"),
                "duty": if strict_zero_pii { scrub_free_text_zero_pii(raw_duty, &member_names) } else { raw_duty.to_string() },
                "occupied": mid.is_some()
            });
            if !strict_zero_pii {
                item.as_object_mut().unwrap().insert("member_id".to_string(), json!(mid));
                item.as_object_mut().unwrap().insert(
                    "member_name".to_string(),
                    json!(mid.and_then(|id| id_to_name.get(id).copied())),
                );
            }
            item
        })
        .collect();

    let raw_branch = payload.get("branch_name").and_then(|v| v.as_str()).unwrap_or("");
    let mut data = json!({
        "privacy_protected": strict_zero_pii,
        "branch_name": if strict_zero_pii { scrub_free_text_zero_pii(raw_branch, &member_names) } else { raw_branch.to_string() },
        "party_groups": party_groups,
        "committee_slots": committee_slots
    });

    if include_seat_maps && crate::mcp::catalog::is_workspace_feature_enabled("seatmap", payload) {
        let maps: Vec<Value> = payload
            .get("seat_maps")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .map(|sm| {
                        let map_id = sm.get("map_id").and_then(|v| v.as_str()).unwrap_or("");
                        let rows = sm
                            .get("grid")
                            .and_then(|g| g.get("rows"))
                            .or_else(|| sm.get("rows"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        let cols = sm
                            .get("grid")
                            .and_then(|g| g.get("cols"))
                            .or_else(|| sm.get("cols"))
                            .cloned()
                            .unwrap_or(Value::Null);
                        // 座位分配真实存储在 active_members[*].seat = { map_id, x, y }
                        let assigned: Vec<Value> = active_members
                            .iter()
                            .filter_map(|m| {
                                let seat = m.get("seat")?;
                                if seat.get("map_id").and_then(|v| v.as_str()) != Some(map_id) {
                                    return None;
                                }
                                Some(json!({
                                    "member_id": m.get("id"),
                                    "name": m.get("name"),
                                    "x": seat.get("x"),
                                    "y": seat.get("y")
                                }))
                            })
                            .collect();
                        let raw_name = sm.get("name").and_then(|v| v.as_str()).unwrap_or("");
                        let mut item = json!({
                            "map_id": map_id,
                            "name": if strict_zero_pii { scrub_free_text_zero_pii(raw_name, &member_names) } else { raw_name.to_string() },
                            "rows": rows,
                            "cols": cols,
                            "assigned_seats": assigned.len()
                        });
                        if !strict_zero_pii {
                            item.as_object_mut().unwrap().insert("seats".to_string(), Value::Array(assigned));
                        }
                        item
                    })
                    .collect()
            })
            .unwrap_or_default();
        data.as_object_mut().unwrap().insert("seat_maps".to_string(), Value::Array(maps));
    }

    if include_flow {
        let custom_flow = payload.get("academy_flow").cloned().unwrap_or(Value::Null);
        let safe_flow = if strict_zero_pii {
            scrub_json_zero_pii(&custom_flow, &member_names)
        } else {
            custom_flow
        };
        data.as_object_mut().unwrap().insert(
            "development_flow".to_string(),
            json!({
                "standard_25_nodes": dev_nodes_json(),
                "custom_academy_flow": safe_flow
            }),
        );
    }

    Ok(ToolExecutionOutcome {
        data,
        mutated: false,
        summary: "查询组织与流程结构（党小组、支委岗位、座位图与流程图）".to_string(),
        snapshot_label: None,
    })
}

fn ensure_seeded_committee_slots(payload: &mut Value) {
    let is_empty = payload
        .get("committee_slots")
        .and_then(|v| v.as_array())
        .is_none_or(|a| a.is_empty());
    if is_empty {
        let seeded = effective_committee_slots(payload);
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("committee_slots".to_string(), Value::Array(seeded));
        }
    }
}

fn sync_member_role(payload: &mut Value, member_id: &str, new_role: &str) {
    if member_id.is_empty() {
        return;
    }
    if let Some(members) = payload.get_mut("members").and_then(|v| v.as_array_mut()) {
        for m in members.iter_mut() {
            if m.get("id").and_then(|v| v.as_str()) == Some(member_id) {
                if let Some(obj) = m.as_object_mut() {
                    obj.insert("role".to_string(), Value::String(new_role.to_string()));
                }
            }
        }
    }
}

fn tool_manage_organization_structure(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if let Some(sk) = args.get("slot_kind").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        if !matches!(sk, "committee" | "youth") {
            return Err(format!("不支持的 slot_kind「{sk}」，仅支持 committee"));
        }
    }
    let member_names = if strict_zero_pii { extract_member_names(payload) } else { Vec::new() };

    match action {
        "add_group" => {
            let gname = args
                .get("group_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "group_name 不能为空".to_string())?;
            let groups = ensure_array_field(payload, "party_groups");
            if groups.iter().any(|x| x.as_str() == Some(gname)) {
                return Err(format!("党小组「{gname}」已存在"));
            }
            groups.push(Value::String(gname.to_string()));
            Ok(ToolExecutionOutcome {
                data: json!({ "added": true, "group_name": gname }),
                mutated: true,
                summary: format!("新增党小组「{gname}」"),
                snapshot_label: Some(format!("新增党小组 {gname}")),
            })
        }
        "rename_group" => {
            let old_name = args
                .get("group_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "group_name 不能为空".to_string())?;
            let new_name = args
                .get("new_group_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "new_group_name 不能为空".to_string())?;
            let groups = ensure_array_field(payload, "party_groups");
            let mut found = false;
            for g in groups.iter_mut() {
                if g.as_str() == Some(old_name) {
                    *g = Value::String(new_name.to_string());
                    found = true;
                }
            }
            if !found {
                groups.push(Value::String(new_name.to_string()));
            }
            let members = ensure_array_field(payload, "members");
            let mut updated_members = 0usize;
            for m in members.iter_mut() {
                if m.get("group").and_then(|v| v.as_str()).map(str::trim) == Some(old_name) {
                    if let Some(obj) = m.as_object_mut() {
                        obj.insert("group".to_string(), Value::String(new_name.to_string()));
                        updated_members += 1;
                    }
                }
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "renamed": true, "from": old_name, "to": new_name, "updated_members": updated_members }),
                mutated: true,
                summary: format!("重命名党小组「{old_name}」→「{new_name}」（同步 {updated_members} 人）"),
                snapshot_label: Some(format!("重命名党小组 {old_name}")),
            })
        }
        "remove_group" => {
            if !policy.allow_delete {
                return Err("删除保护拦截：移除党小组需在「三尺台 → 设置 → MCP」开启「允许 AI 删除数据」。".to_string());
            }
            let gname = args
                .get("group_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "group_name 不能为空".to_string())?;
            let removed_from_list = {
                let groups = ensure_array_field(payload, "party_groups");
                let before = groups.len();
                groups.retain(|x| x.as_str() != Some(gname));
                groups.len() < before
            };
            // 同步清空成员的 group 字段，防止前端 partyGroupNames 从成员记录中将已删党小组“复活”
            let mut cleared_members = 0usize;
            for m in ensure_array_field(payload, "members").iter_mut() {
                if m.get("group").and_then(|v| v.as_str()).map(str::trim) == Some(gname) {
                    if let Some(obj) = m.as_object_mut() {
                        obj.insert("group".to_string(), Value::String(String::new()));
                        cleared_members += 1;
                    }
                }
            }
            if !removed_from_list && cleared_members == 0 {
                return Err(format!("未找到党小组「{gname}」"));
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "removed": true, "group_name": gname, "cleared_members": cleared_members }),
                mutated: true,
                summary: format!("移除党小组「{gname}」（同步解除 {cleared_members} 名成员分组）"),
                snapshot_label: Some(format!("移除党小组 {gname}")),
            })
        }
        "upsert_slot" => {
            ensure_seeded_committee_slots(payload);
            let slot_id = args.get("slot_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let title = args.get("title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let duty = args.get("duty").and_then(|v| v.as_str()).map(str::trim);
            let level_arg = args.get("level").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            if let Some(lv) = level_arg {
                if !matches!(lv, "deputy" | "committee") {
                    return Err(format!("不支持的岗位级别 level「{lv}」，仅支持 deputy / committee"));
                }
            }
            let mut updated_holder: Option<(String, String)> = None;
            let mut updated_snap: Option<Value> = None;
            if let Some(sid) = slot_id {
                let slots = ensure_array_field(payload, "committee_slots");
                if let Some(existing) = slots.iter_mut().find(|s| s.get("id").and_then(|v| v.as_str()) == Some(sid)) {
                    if title.is_none() && duty.is_none() && level_arg.is_none() {
                        return Err("更新岗位时至少需要提供 title / duty / level 中的一项".to_string());
                    }
                    let is_sec = existing.get("level").and_then(|v| v.as_str()) == Some("secretary");
                    if let Some(obj) = existing.as_object_mut() {
                        if let Some(t) = title {
                            obj.insert("title".to_string(), Value::String(t.to_string()));
                            if let Some(holder_id) = obj.get("member_id").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                                updated_holder = Some((holder_id.to_string(), t.to_string()));
                            }
                        }
                        if let Some(d) = duty {
                            obj.insert("duty".to_string(), Value::String(d.to_string()));
                        }
                        if let Some(lv) = level_arg {
                            if !is_sec {
                                obj.insert("level".to_string(), Value::String(lv.to_string()));
                            }
                        }
                    }
                    updated_snap = Some(existing.clone());
                }
            }
            if let Some((holder_id, new_title)) = updated_holder {
                sync_member_role(payload, &holder_id, &new_title);
            }
            if let Some(snap_raw) = updated_snap {
                let sid = slot_id.unwrap_or("");
                let snap = if strict_zero_pii {
                    scrub_json_zero_pii(&snap_raw, &member_names)
                } else {
                    snap_raw
                };
                return Ok(ToolExecutionOutcome {
                    data: json!({ "mode": "updated", "slot": snap }),
                    mutated: true,
                    summary: format!("更新岗位配置（{sid}）"),
                    snapshot_label: Some(format!("更新岗位 {sid}")),
                });
            }
            let title_s = title.ok_or_else(|| "新建岗位时 title 不能为空".to_string())?;
            let new_id = slot_id.map(String::from).unwrap_or_else(|| make_short_id("slot"));
            let row = json!({
                "id": new_id,
                "title": title_s,
                "level": level_arg.unwrap_or("committee"),
                "duty": duty.unwrap_or(""),
                "member_id": Value::Null
            });
            ensure_array_field(payload, "committee_slots").push(row.clone());
            let out_row = if strict_zero_pii {
                scrub_json_zero_pii(&row, &member_names)
            } else {
                row
            };
            Ok(ToolExecutionOutcome {
                data: json!({ "mode": "created", "slot": out_row }),
                mutated: true,
                summary: format!("新增岗位「{title_s}」"),
                snapshot_label: Some(format!("新增岗位 {title_s}")),
            })
        }
        "assign_slot" => {
            if strict_zero_pii {
                return Err("隐私保护已开启：指派岗位任职成员涉及个人姓名，请先在「设置 → MCP」关闭隐私保护".to_string());
            }
            ensure_seeded_committee_slots(payload);
            let sid = args
                .get("slot_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "slot_id 不能为空".to_string())?;
            let mquery = args
                .get("member_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "member_name 不能为空".to_string())?;
            let members_snap = payload.get("members").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            let m = find_member_by_name_or_id(&members_snap, mquery).ok_or_else(|| format!("未找到成员：{mquery}"))?;
            if !is_member_active(m) {
                return Err("仅可指派在册成员担任支部委员会职务".to_string());
            }
            let mtype = m.get("type").and_then(|v| v.as_str()).unwrap_or("");
            if mtype != "正式党员" {
                return Err(format!("依据党章规定，仅正式党员可担任支部委员会职务（当前身份：{mtype}）"));
            }
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(mquery).to_string();

            let (title, prev_holder) = {
                let slots = ensure_array_field(payload, "committee_slots");
                if !slots.iter().any(|s| s.get("id").and_then(|v| v.as_str()) == Some(sid)) {
                    return Err(format!("未找到岗位 ID: {sid}"));
                }
                // 同一人不同时兼任两个席位：先清空该成员原本占用的其他席位
                for slot in slots.iter_mut() {
                    if slot.get("id").and_then(|v| v.as_str()) != Some(sid)
                        && slot.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str())
                    {
                        if let Some(obj) = slot.as_object_mut() {
                            obj.insert("member_id".to_string(), Value::Null);
                        }
                    }
                }
                let target = slots
                    .iter_mut()
                    .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(sid))
                    .unwrap();
                let title = target.get("title").and_then(|v| v.as_str()).unwrap_or(sid).to_string();
                let prev = target
                    .get("member_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty() && *s != mid.as_str())
                    .map(String::from);
                if let Some(obj) = target.as_object_mut() {
                    obj.insert("member_id".to_string(), Value::String(mid.clone()));
                }
                (title, prev)
            };
            if let Some(prev_id) = prev_holder {
                sync_member_role(payload, &prev_id, "");
            }
            sync_member_role(payload, &mid, &title);

            Ok(ToolExecutionOutcome {
                data: json!({ "assigned": true, "slot_id": sid, "title": title, "member_id": mid, "member_name": mname }),
                mutated: true,
                summary: format!("指派「{mname}」担任「{title}」"),
                snapshot_label: Some(format!("指派岗位 {title}")),
            })
        }
        "clear_slot" => {
            ensure_seeded_committee_slots(payload);
            let sid = args
                .get("slot_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "slot_id 不能为空".to_string())?;
            let (title, prev_holder) = {
                let slots = ensure_array_field(payload, "committee_slots");
                let target = slots
                    .iter_mut()
                    .find(|s| s.get("id").and_then(|v| v.as_str()) == Some(sid))
                    .ok_or_else(|| format!("未找到岗位 ID: {sid}"))?;
                let title = target.get("title").and_then(|v| v.as_str()).unwrap_or(sid).to_string();
                let prev = target
                    .get("member_id")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from);
                if let Some(obj) = target.as_object_mut() {
                    obj.insert("member_id".to_string(), Value::Null);
                }
                (title, prev)
            };
            if let Some(prev_id) = prev_holder {
                sync_member_role(payload, &prev_id, "");
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "cleared": true, "slot_id": sid, "title": title }),
                mutated: true,
                summary: format!("清空岗位「{title}」任职人员"),
                snapshot_label: Some(format!("清空岗位 {title}")),
            })
        }
        other => Err(format!("不支持的组织架构 action: {other}")),
    }
}
