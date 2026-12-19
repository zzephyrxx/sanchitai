//! 高级档位（全功能工作流档）工具集
//!
//! - 默认开放成员姓名与五大高频业务台账（花名册与25步发展、接龙/考勤/党费/积分落账、
//!   谈心谈话、组织关系转接、档案柜受控文本/文档读取与整理）
//! - 身份证号（id_card）与完整手机号（phone）默认强制脱敏，仅当用户手动开启
//!   「允许读取完整敏感证件/电话」独立子开关时才放行原文
//! - 永久禁止清空全库、清空回收站、硬删有历史台账的成员、修改根目录、覆盖全库
//! - 所有普通单条删除与移入回收站均在执行前强制自动快照留底

use chrono::{Datelike, Duration, Local, NaiveDate};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::OnceLock;

use crate::archive_fs;
use crate::mcp::docx_engine::{extract_docx_text, extract_pdf_text};
use crate::mcp::knowledge::{
    compute_next_dev_node, default_point_rules, escape_csv_cell, find_matched_material,
    generate_next_member_code, parse_iso_date, parse_year_month, DEV_NODES, DEV_STAGE_ORDER,
};
use crate::mcp::privacy::{
    mask_id_card, mask_phone, project_member_advanced, scrub_json_sensitive_numbers,
    scrub_sensitive_numbers,
};
use crate::mcp::tools_default::{
    ensure_array_field, ensure_payload_object, expand_calendar_events, is_member_active,
    is_member_in_branch_roster, is_member_in_roster, make_short_id, parse_occurrence_id,
    upsert_archive_link_in_payload, write_exported_bytes, ExportWriteRequest, ToolExecutionOutcome,
};
use crate::mcp::McpToolPolicy;

const VALID_INCOMING_AUDIT_KEYS: &[&str] = &[
    "app_letter",
    "app_talk",
    "activist_approval",
    "inspection_book",
    "thought_reports",
    "dev_approval",
    "political_review",
    "oath_book",
    "full_approval",
];

const MAX_ARCHIVE_TEXT_READ_BYTES: u64 = 10 * 1024 * 1024;
const MAX_ARCHIVE_PLAIN_TEXT_BYTES: u64 = 2 * 1024 * 1024;
const MAX_RETURNED_TEXT_CHARS: usize = 60_000;

fn safe_ymd(year: i32, month: u32, day: u32) -> Option<NaiveDate> {
    NaiveDate::from_ymd_opt(year, month, day).or_else(|| NaiveDate::from_ymd_opt(year, month, 28))
}

fn round_score(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    (v * 100.0).round() / 100.0
}

fn normalize_rel_path(path: &str) -> String {
    path.replace('\\', "/").trim_matches('/').to_string()
}

fn remap_single_rel_path(raw: &str, mappings: &[(String, String)]) -> String {
    let clean = normalize_rel_path(raw);
    for (from, to) in mappings {
        if clean == *from {
            return to.clone();
        }
        let prefix = format!("{from}/");
        if let Some(rest) = clean.strip_prefix(&prefix) {
            return if to.is_empty() {
                rest.to_string()
            } else {
                format!("{to}/{rest}")
            };
        }
    }
    clean
}

fn remap_archive_links_and_pins(payload: &mut Value, raw_mappings: &[(String, String)]) {
    let mappings: Vec<(String, String)> = raw_mappings
        .iter()
        .map(|(f, t)| (normalize_rel_path(f), normalize_rel_path(t)))
        .filter(|(f, t)| !f.is_empty() && f != t)
        .collect();
    if mappings.is_empty() {
        return;
    }
    if let Some(links) = payload.get_mut("archive_links").and_then(|v| v.as_array_mut()) {
        for link in links.iter_mut() {
            if let Some(cur) = link.get("relPath").and_then(|v| v.as_str()).map(String::from) {
                let next = remap_single_rel_path(&cur, &mappings);
                if next != cur {
                    if let Some(obj) = link.as_object_mut() {
                        obj.insert("relPath".to_string(), Value::String(next));
                    }
                }
            }
        }
    }
    if let Some(pins) = payload
        .get_mut("archive_template_config")
        .and_then(|v| v.as_object_mut())
        .and_then(|c| c.get_mut("pinnedFolders"))
        .and_then(|v| v.as_array_mut())
    {
        let mut seen = HashSet::new();
        let mut next_pins = Vec::with_capacity(pins.len());
        for p in pins.iter() {
            if let Some(s) = p.as_str() {
                let mapped = remap_single_rel_path(s, &mappings);
                if !mapped.is_empty() && seen.insert(mapped.clone()) {
                    next_pins.push(Value::String(mapped));
                }
            }
        }
        *pins = next_pins;
    }
}

fn remove_archive_links_and_pins(payload: &mut Value, raw_prefixes: &[String]) {
    let prefixes: Vec<String> = raw_prefixes
        .iter()
        .map(|p| normalize_rel_path(p))
        .filter(|p| !p.is_empty())
        .collect();
    if prefixes.is_empty() {
        return;
    }
    let matches_any = |raw: &str| -> bool {
        let clean = normalize_rel_path(raw);
        prefixes.iter().any(|p| clean == *p || clean.starts_with(&format!("{p}/")))
    };
    if let Some(links) = payload.get_mut("archive_links").and_then(|v| v.as_array_mut()) {
        links.retain(|link| {
            let rel = link.get("relPath").and_then(|v| v.as_str()).unwrap_or("");
            !matches_any(rel)
        });
    }
    if let Some(pins) = payload
        .get_mut("archive_template_config")
        .and_then(|v| v.as_object_mut())
        .and_then(|c| c.get_mut("pinnedFolders"))
        .and_then(|v| v.as_array_mut())
    {
        pins.retain(|p| p.as_str().is_none_or(|s| !matches_any(s)));
    }
}

pub fn advanced_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "query_members",
            "description": "多条件检索花名册成员（支持按姓名/编号/学号关键词、身份类型、生命周期状态、党小组、专业/年级、是否即将预备期满或过政治生日筛选；默认脱敏身份证与手机号）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "keyword": { "type": "string", "description": "姓名/编号/学号/专业关键字" },
                    "member_type": { "type": "string", "description": "正式党员/预备党员/发展对象/入党积极分子/申请人" },
                    "lifecycle_status": { "type": "string", "description": "在册正常/转出办理中/转入待核查/流出党员/流入党员/已转出/停止发展/active（全部在册）" },
                    "group": { "type": "string", "description": "党小组名称" },
                    "probation_due_within_days": { "type": "integer", "description": "筛选未来 N 天内预备期届满的预备党员" },
                    "political_birthday_within_days": { "type": "integer", "description": "筛选未来 N 天内过政治生日（入党周年）的党员" },
                    "limit": { "type": "integer", "description": "最多返回条数（默认 100）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "upsert_member",
            "description": "新增成员或按 id/name 补全更新花名册成员信息（自动生成支部编号、按入党/转正日期自动同步预备/正式党员身份并初始化发展台账）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "更新已有成员时传入成员 ID（留空则新建）" },
                    "name": { "type": "string", "description": "姓名（新建时必填）" },
                    "type": { "type": "string", "description": "身份类型：正式党员/预备党员/发展对象/入党积极分子/申请人" },
                    "group": { "type": "string", "description": "所属党小组" },
                    "role": { "type": "string", "description": "支委职务（可选）" },
                    "student_id": { "type": "string" },
                    "gender": { "type": "string" },
                    "ethnicity": { "type": "string" },
                    "grade": { "type": "string" },
                    "level": { "type": "string" },
                    "major": { "type": "string" },
                    "class_name": { "type": "string" },
                    "dorm_building": { "type": "string" },
                    "dorm_room": { "type": "string" },
                    "advisor": { "type": "string" },
                    "join_date": { "type": "string", "description": "入党时间 YYYY-MM-DD" },
                    "full_date": { "type": "string", "description": "转正时间 YYYY-MM-DD" },
                    "fee_category": { "type": "string", "description": "学生党员 | 在职党员" },
                    "fee_monthly": { "type": "number", "description": "月应缴党费（元）" },
                    "note": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_member_action_alerts",
            "description": "获取具体到成员的精准待办提醒清单：谁欠缴/未登记党费、谁本年度尚未谈心谈话、谁近 30 天预备期届满、谁正在办理转出待回执、谁近 30/60 天过政治生日。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "year_month": { "type": "string", "description": "党费核查月份 YYYY-MM（默认本月）" },
                    "birthday_days": { "type": "integer", "description": "政治生日提前预警天数（默认 30）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "record_meeting_attendance",
            "description": "初始化或批量登记某场三会一课/组织生活会议考勤（支持直接传入签到人名文本、请假/迟到/未到会姓名列表，自动匹配花名册并计算到会率）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "event_id": { "type": "string", "description": "目标台历/会议事件 ID" },
                    "init_default_present": { "type": "boolean", "description": "若未初始化过考勤，是否先将在册党员默认设为到会（默认 true）" },
                    "present_names": { "type": "array", "items": { "type": "string" }, "description": "标记为「到会」的姓名列表" },
                    "leave_names": { "type": "array", "items": { "type": "string" }, "description": "标记为「请假」的姓名列表" },
                    "late_names": { "type": "array", "items": { "type": "string" }, "description": "标记为「迟到」的姓名列表" },
                    "absent_names": { "type": "array", "items": { "type": "string" }, "description": "标记为「未到会」的姓名列表" },
                    "raw_checkin_text": { "type": "string", "description": "可选：直接粘贴微信签到接龙文本，自动识别到会人员" }
                },
                "required": ["event_id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "record_volunteer_activity",
            "description": "新建或更新志愿服务活动并自动落账参与成员时长；传入 activity_id 时可更新或认定「待核实」活动；支持直接粘贴微信群接龙原文自动解析姓名、单人时长与岗位备注。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "activity_id": { "type": "string", "description": "可选：更新/认定已有志愿活动时传入活动 ID" },
                    "title": { "type": "string", "description": "志愿活动名称（新建时必填）" },
                    "date": { "type": "string", "description": "活动日期 YYYY-MM-DD（新建时必填）" },
                    "source": { "type": "string", "description": "支部内部/校院活动/社会公益/其他（默认支部内部）" },
                    "default_hours": { "type": "number", "description": "未单独标明时长时的默认工时（小时，新建时必填）" },
                    "status": { "type": "string", "description": "已认定 | 待核实（默认已认定）" },
                    "event_id": { "type": "string", "description": "关联台历事件 ID（可选）" },
                    "wechat_text": { "type": "string", "description": "微信群接龙或名单文本（如「1. 张三 2h（引导）\\n2. 李四 1.5小时」）" },
                    "participants": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "name": { "type": "string" },
                                "member_id": { "type": "string" },
                                "hours": { "type": "number" },
                                "role_note": { "type": "string" }
                            }
                        }
                    },
                    "note": { "type": "string" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "record_party_fees",
            "description": "查询指定月份或全年度党费汇总/明细、一键生成应缴名单、按人名列表或全员批量标记已缴/欠缴/减免（开启隐私保护时 query/year_summary 仅返回聚合统计不含姓名）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "query（查询本月明细/汇总）| year_summary（按年查全支部或单人全年党费汇总）| init_month（一键生成本月应缴）| mark_all_paid（单月全员已缴）| mark_members（指定成员状态）" },
                    "year_month": { "type": "string", "description": "月份 YYYY-MM（默认本月）" },
                    "year": { "type": "integer", "description": "action=year_summary 时的统计年度（默认今年）" },
                    "member_name": { "type": "string", "description": "action=year_summary 时可选查单人全年记录（需关闭隐私保护）" },
                    "status": { "type": "string", "description": "action=mark_members 时的状态：已缴/欠缴/减免/未在校（默认已缴）" },
                    "member_names": { "type": "array", "items": { "type": "string" }, "description": "成员姓名或 ID 列表" },
                    "paid_date": { "type": "string", "description": "缴费日期 YYYY-MM-DD（默认今日）" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "manage_party_points",
            "description": "管理高校 60+40 年度党员积分台账：查询年度汇总与明细、新增积分、审核认定/驳回「待核实」草稿、一键三源自动同步草稿与一票否决管理（隐私保护开启时 query 返回分数段聚合统计）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "query（查年度汇总）| list_records（查积分明细条目）| add_record（新增单条积分）| review_record（审核认定/驳回待核实条目）| sync_drafts（一键从考勤/党费/志愿生成待核实草稿）| set_veto（设置或解除年度一票否决）" },
                    "year": { "type": "integer", "description": "统计年度，如 2026（默认今年）" },
                    "member_name": { "type": "string", "description": "成员姓名或 ID" },
                    "record_id": { "type": "string", "description": "action=review_record 时的积分记录 ID" },
                    "category": { "type": "string", "description": "base/duty/bonus/penalty" },
                    "sub_category": { "type": "string", "description": "分桶编码，如 duty_volunteer / base_discipline_meeting / bonus" },
                    "rule_id": { "type": "string", "description": "关联积分细则 ID（可选）" },
                    "rule_label": { "type": "string", "description": "细则名称" },
                    "content": { "type": "string", "description": "事项说明" },
                    "note": { "type": "string", "description": "补充备注（可选）" },
                    "score": { "type": "number", "description": "分值（base/penalty 自动按扣分归一化为负，duty/bonus 为正）" },
                    "status": { "type": "string", "description": "已认定 | 待核实 | 未通过（默认已认定）" },
                    "date": { "type": "string", "description": "发生日期 YYYY-MM-DD" },
                    "veto_active": { "type": "boolean", "description": "action=set_veto 时是否启用一票否决" },
                    "veto_reason": { "type": "string", "description": "action=set_veto 时的原因说明" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_development_progress",
            "description": "查询全支部或指定成员的 25 步党员发展台账进度、阶段材料归档缺口与下一步待办节点（开启隐私保护时返回五阶段漏斗、归档完成率与 30 天内预备期满统计，不含个人姓名）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "member_name": { "type": "string", "description": "可选：按姓名或 ID 查单人详情（需关闭隐私保护）" },
                    "stage": { "type": "string", "description": "可选：按阶段筛选（申请人/入党积极分子/发展对象/预备党员/正式党员）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "update_development_stage",
            "description": "推进成员党员发展阶段（如积极分子 → 发展对象）、批量将某阶段发展材料标记为「已归档」，或维护关键节点时间线（申请/积极分子/发展对象/入党/转正日期）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "member_name": { "type": "string", "description": "成员姓名或 ID" },
                    "action": { "type": "string", "description": "move_stage（流转阶段）| archive_materials（归档材料）| update_key_dates（更新发展关键日期）" },
                    "target_stage": { "type": "string", "description": "action=move_stage 时的目标阶段" },
                    "archive_stage": { "type": "string", "description": "action=archive_materials 时按整个阶段一键归档（可选）" },
                    "material_names": { "type": "array", "items": { "type": "string" }, "description": "指定要归档的材料名称列表（可选）" },
                    "archive_date": { "type": "string", "description": "归档日期 YYYY-MM-DD（可留空表示无日期）" },
                    "key_dates": {
                        "type": "object",
                        "description": "action=update_key_dates 时的关键日期字典（推荐前端规范键 applied_at / active_since / probation_end / accepted_at / enrolled_at / next_review，同时兼容 application_date / activist_date / join_date，格式 YYYY-MM-DD）",
                        "properties": {
                            "applied_at": { "type": "string" },
                            "active_since": { "type": "string" },
                            "probation_end": { "type": "string" },
                            "accepted_at": { "type": "string" },
                            "enrolled_at": { "type": "string" },
                            "next_review": { "type": "string" },
                            "application_date": { "type": "string" },
                            "activist_date": { "type": "string" },
                            "join_date": { "type": "string" }
                        }
                    }
                },
                "required": ["member_name", "action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "manage_talks",
            "description": "查询年度谈心谈话覆盖率、检索谈话记录、录入新谈话或编辑已有谈话纪要（开启隐私保护时仅开放 coverage 年度聚合覆盖率统计）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "coverage（查年度覆盖率，支持隐私模式）| query | create | update" },
                    "id": { "type": "string", "description": "action=update 时的谈话记录 ID" },
                    "member_names": { "type": "array", "items": { "type": "string" }, "description": "谈话对象姓名或 ID 列表" },
                    "date": { "type": "string", "description": "谈话日期 YYYY-MM-DD" },
                    "talk_type": { "type": "string", "description": "谈话类型，如 常规谈心/发展考察/转正前谈话/思想帮扶" },
                    "location": { "type": "string" },
                    "initiator": { "type": "string", "description": "谈话人" },
                    "recorder": { "type": "string", "description": "记录人" },
                    "content": { "type": "string", "description": "谈话纪要正文" },
                    "follow_up": { "type": "string", "description": "后续跟进事项" },
                    "year": { "type": "integer", "description": "action=query / coverage 时按年份筛选" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "manage_transfers",
            "description": "组织关系转接全流程协办：查询转出/转入/流动党员记录（隐私模式下返各方向聚合计数）、发起/办结转出、发起/办结转入、更新转入核查项、追加流动党员定期联系日志。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "query | initiate_out | complete_out | initiate_in | complete_in | patch_in_audit | add_floating_log" },
                    "direction": { "type": "string", "description": "query 筛选：out/in/float_out/float_in" },
                    "member_names": { "type": "array", "items": { "type": "string" }, "description": "initiate_out / initiate_in 支持单人或批量" },
                    "transfer_id": { "type": "string", "description": "complete_out / complete_in / patch_in_audit / add_floating_log 时的转接单 ID" },
                    "target_committee": { "type": "string", "description": "接收上级党组织（转入时可填原上级党组织）" },
                    "target_branch": { "type": "string", "description": "接收党支部（转入时可填来源党支部）" },
                    "source_org": { "type": "string", "description": "initiate_in 时的原所属党组织全称" },
                    "source_branch": { "type": "string", "description": "initiate_in 时的转出/来源党支部（可选别名）" },
                    "transfer_mode": { "type": "string", "description": "线上系统转接 | 纸质介绍信 | 内部调转" },
                    "fee_paid_until": { "type": "string", "description": "党费交至 YYYY-MM" },
                    "receipt_no": { "type": "string" },
                    "receipt_date": { "type": "string" },
                    "audit_item_key": { "type": "string", "description": "patch_in_audit 核查项键名：app_letter / app_talk / activist_approval / inspection_book / thought_reports / dev_approval / political_review / oath_book / full_approval" },
                    "audit_state": { "type": "string", "description": "ok | missing | doubt | unchecked" },
                    "log_summary": { "type": "string", "description": "流动党员联系摘要" },
                    "note": { "type": "string" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "read_archive_file",
            "description": "安全读取本地档案柜中的纯文本（.md/.txt/.csv/.json）或提取 .docx/.pdf 文档纯文本用于摘要审查（限 10 MB，不传图片/扫描件二进制；未放行完整敏感字段时自动掩码文中身份证号与手机号）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rel_path": { "type": "string", "description": "档案柜内文件相对路径" },
                    "max_chars": { "type": "integer", "description": "最多返回字符数（默认 30000，上限 60000）" }
                },
                "required": ["rel_path"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "organize_archive_items",
            "description": "整理本地档案柜文件与目录：重命名、移动、建立业务关联索引、置顶/取消置顶常用文件夹，以及查看或恢复安全回收站条目（永久禁止清空回收站）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "action": { "type": "string", "description": "rename | move | link | pin | unpin | list_trash | restore_trash" },
                    "rel_path": { "type": "string", "description": "rename / link / pin / unpin 目标相对路径" },
                    "new_name": { "type": "string", "description": "action=rename 时的新名称" },
                    "src_rel_paths": { "type": "array", "items": { "type": "string" }, "description": "action=move 时的源路径列表" },
                    "dest_dir_rel_path": { "type": "string", "description": "action=move 时的目标文件夹路径" },
                    "trash_ids": { "type": "array", "items": { "type": "string" }, "description": "action=restore_trash 时的回收站条目 ID 列表" },
                    "source_module": { "type": "string", "description": "action=link 时的模块名" },
                    "source_id": { "type": "string" },
                    "source_label": { "type": "string" },
                    "event_date": { "type": "string" }
                },
                "required": ["action"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "export_member_report",
            "description": "导出成员级花名册/志愿/积分台账报表到档案柜或 AI 导出目录（默认脱敏公示版，仅在用户勾选「同时放行完整身份证与手机号」时允许导出全量报送版）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "report_type": { "type": "string", "description": "roster_csv（花名册 CSV）| volunteer_csv（志愿时长汇总 CSV）| political_birthday_md（近 N 天政治生日清单）" },
                    "privacy_mode": { "type": "string", "description": "masked（默认脱敏公示版）| full（全量报送版，需开启敏感子开关）" },
                    "days": { "type": "integer", "description": "political_birthday_md 的天数范围（默认 60）" },
                    "target_mode": { "type": "string", "description": "archive | ai_exports（默认）| mcp_exports" }
                },
                "required": ["report_type"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "delete_record_safe",
            "description": "【受控安全删除】删除单条台历事件、谈心谈话、志愿活动、积分记录、草稿文档，或将档案柜文件移入安全回收站（执行前系统强制自动创建可回滚快照；永久禁止清空全库、清空回收站、硬删有历史台账的成员）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "entity_type": { "type": "string", "description": "calendar_event | talk | volunteer_activity | point_record | doc | archive_trash" },
                    "id": { "type": "string", "description": "记录 ID（archive_trash 时填档案相对路径 rel_path）" },
                    "reason": { "type": "string", "description": "删除原因说明（记录入审计日志）" }
                },
                "required": ["entity_type", "id"],
                "additionalProperties": false
            }
        }),
    ]
}

pub fn is_advanced_tool(name: &str) -> bool {
    matches!(
        name,
        "query_members"
            | "upsert_member"
            | "get_member_action_alerts"
            | "record_meeting_attendance"
            | "record_volunteer_activity"
            | "record_party_fees"
            | "manage_party_points"
            | "get_development_progress"
            | "update_development_stage"
            | "manage_talks"
            | "manage_transfers"
            | "read_archive_file"
            | "organize_archive_items"
            | "export_member_report"
            | "delete_record_safe"
    )
}

pub(crate) fn find_member_by_name_or_id<'a>(members: &'a [Value], query: &str) -> Option<&'a Value> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    members
        .iter()
        .find(|m| m.get("id").and_then(|v| v.as_str()) == Some(q))
        .or_else(|| {
            members
                .iter()
                .filter(|m| is_member_active(m))
                .find(|m| m.get("name").and_then(|v| v.as_str()).map(str::trim) == Some(q))
        })
        .or_else(|| {
            members
                .iter()
                .find(|m| m.get("name").and_then(|v| v.as_str()).map(str::trim) == Some(q))
        })
        .or_else(|| {
            members
                .iter()
                .find(|m| m.get("code").and_then(|v| v.as_str()).map(str::trim) == Some(q))
        })
}

pub(crate) fn days_until_anniversary(join_date: &str, today: NaiveDate) -> Option<i64> {
    let jd = NaiveDate::parse_from_str(join_date.trim(), "%Y-%m-%d").ok()?;
    let m = jd.month();
    let d = jd.day();
    let this_year = safe_ymd(today.year(), m, d)?;
    let target = if this_year >= today {
        this_year
    } else {
        safe_ymd(today.year() + 1, m, d)?
    };
    Some((target - today).num_days())
}

pub fn execute_advanced_tool(
    name: &str,
    args: &Value,
    payload: &mut Value,
    data_dir: &Path,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    ensure_payload_object(payload);

    match name {
        "query_members" => tool_query_members(args, payload, policy.allow_sensitive_pii),
        "upsert_member" => tool_upsert_member(args, payload, policy.allow_sensitive_pii),
        "get_member_action_alerts" => tool_member_action_alerts(args, payload, policy),
        "record_meeting_attendance" => tool_record_meeting_attendance(args, payload),
        "record_volunteer_activity" => tool_record_volunteer_activity(args, payload),
        "record_party_fees" => tool_record_party_fees(args, payload, policy.strict_zero_pii, policy.allow_write),
        "manage_party_points" => tool_manage_party_points(args, payload, policy),
        "get_development_progress" => tool_get_development_progress(args, payload, policy.strict_zero_pii),
        "update_development_stage" => tool_update_development_stage(args, payload),
        "manage_talks" => tool_manage_talks(
            args,
            payload,
            policy.strict_zero_pii,
            policy.allow_sensitive_pii,
            policy.allow_write,
        ),
        "manage_transfers" => tool_manage_transfers(args, payload, policy),
        "read_archive_file" => tool_read_archive_file(args, archive_dir, policy.allow_sensitive_pii),
        "organize_archive_items" => tool_organize_archive_items(args, payload, archive_dir, policy.allow_write),
        "export_member_report" => {
            tool_export_member_report(args, payload, data_dir, archive_dir, policy)
        }
        "delete_record_safe" => tool_delete_record_safe(args, payload, archive_dir, policy),
        _ => Err(format!("未知工具: {name}")),
    }
}

fn tool_query_members(
    args: &Value,
    payload: &Value,
    allow_sensitive_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let keyword = args.get("keyword").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    let m_type = args.get("member_type").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());
    let lc_filter = args
        .get("lifecycle_status")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty());
    let group_filter = args.get("group").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());
    let prob_days = args.get("probation_due_within_days").and_then(|v| v.as_i64());
    let bday_days = args.get("political_birthday_within_days").and_then(|v| v.as_i64());
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(100).min(500) as usize;

    let today = Local::now().date_naive();
    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);

    let mut matched = Vec::new();
    for m in members {
        if let Some(lc) = lc_filter {
            if lc == "active" {
                if !is_member_active(m) {
                    continue;
                }
            } else {
                let cur_lc = m.get("lifecycle_status").and_then(|v| v.as_str()).unwrap_or("在册正常");
                if cur_lc != lc {
                    continue;
                }
            }
        }
        if let Some(tp) = m_type {
            if m.get("type").and_then(|v| v.as_str()) != Some(tp) {
                continue;
            }
        }
        if let Some(g) = group_filter {
            if m.get("group").and_then(|v| v.as_str()).map(str::trim) != Some(g.trim()) {
                continue;
            }
        }
        if !keyword.is_empty() {
            let hay = format!(
                "{} {} {} {} {}",
                m.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                m.get("code").and_then(|v| v.as_str()).unwrap_or(""),
                m.get("student_id").and_then(|v| v.as_str()).unwrap_or(""),
                m.get("major").and_then(|v| v.as_str()).unwrap_or(""),
                m.get("role").and_then(|v| v.as_str()).unwrap_or("")
            )
            .to_lowercase();
            if !hay.contains(&keyword) {
                continue;
            }
        }
        if let Some(days) = prob_days {
            if m.get("type").and_then(|v| v.as_str()) != Some("预备党员") {
                continue;
            }
            let full_s = m.get("full_date").and_then(|v| v.as_str()).unwrap_or("");
            let Ok(fd) = NaiveDate::parse_from_str(full_s, "%Y-%m-%d") else {
                continue;
            };
            let diff = (fd - today).num_days();
            if diff < 0 || diff > days {
                continue;
            }
        }
        if let Some(days) = bday_days {
            let jd = m.get("join_date").and_then(|v| v.as_str()).unwrap_or("");
            let Some(diff) = days_until_anniversary(jd, today) else {
                continue;
            };
            if diff < 0 || diff > days {
                continue;
            }
        }
        matched.push(project_member_advanced(m, allow_sensitive_pii));
        if matched.len() >= limit {
            break;
        }
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "count": matched.len(),
            "sensitive_pii_unmasked": allow_sensitive_pii,
            "members": matched
        }),
        mutated: false,
        summary: format!("查询花名册成员（命中 {} 人）", matched.len()),
        snapshot_label: None,
    })
}

fn tool_upsert_member(
    args: &Value,
    payload: &mut Value,
    allow_sensitive_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let today = Local::now().date_naive();
    let today_s = today.format("%Y-%m-%d").to_string();
    let branch_name = payload
        .get("branch_name")
        .and_then(|v| v.as_str())
        .unwrap_or("智感硕博党支部")
        .to_string();

    if let Some(tp) = args.get("type").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        if !DEV_STAGE_ORDER.contains(&tp) {
            return Err(format!("非法的身份类型「{tp}」，仅支持五阶段：{}", DEV_STAGE_ORDER.join("/")));
        }
    }
    if let Some(jd) = args.get("join_date").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        parse_iso_date(jd).map_err(|_| "join_date 必须为合法的 YYYY-MM-DD 格式".to_string())?;
    }
    if let Some(fd) = args.get("full_date").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
        parse_iso_date(fd).map_err(|_| "full_date 必须为合法的 YYYY-MM-DD 格式".to_string())?;
    }
    if let Some(fee) = args.get("fee_monthly").and_then(|v| v.as_f64()) {
        if !fee.is_finite() || fee < 0.0 {
            return Err("fee_monthly 必须为非负有效数字".to_string());
        }
    }

    let existing_id = args.get("id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());

    if let Some(id) = existing_id {
        let (updated, prev_type, next_type, has_party_dates) = {
            let members = ensure_array_field(payload, "members");
            let idx = members
                .iter()
                .position(|m| m.get("id").and_then(|v| v.as_str()) == Some(id))
                .ok_or_else(|| format!("未找到成员 ID: {id}"))?;
            let prev_type = members[idx]
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or("申请人")
                .to_string();
            if let Some(obj) = members[idx].as_object_mut() {
                for field in [
                    "name",
                    "type",
                    "group",
                    "role",
                    "student_id",
                    "gender",
                    "ethnicity",
                    "grade",
                    "level",
                    "major",
                    "class_name",
                    "dorm_building",
                    "dorm_room",
                    "advisor",
                    "join_date",
                    "full_date",
                    "fee_category",
                    "note",
                ] {
                    if let Some(val) = args.get(field).and_then(|v| v.as_str()) {
                        let trimmed = val.trim();
                        if field == "name" && trimmed.is_empty() {
                            return Err("更新成员时 name 不能为空".to_string());
                        }
                        obj.insert(field.to_string(), Value::String(trimmed.to_string()));
                    }
                }
                if let Some(fee) = args.get("fee_monthly").and_then(|v| v.as_f64()) {
                    obj.insert("fee_monthly".to_string(), json!(fee));
                }
                normalize_member_party_dates(obj, &today_s);
            }
            let updated = members[idx].clone();
            let next_type = updated
                .get("type")
                .and_then(|v| v.as_str())
                .unwrap_or(&prev_type)
                .to_string();
            let has_party_dates = !updated.get("join_date").and_then(|v| v.as_str()).unwrap_or("").is_empty()
                || !updated.get("full_date").and_then(|v| v.as_str()).unwrap_or("").is_empty();
            (updated, prev_type, next_type, has_party_dates)
        };

        // 身份发生变更时同步 dev_stages（与前端 work-data/index.ts 一致）
        if next_type != prev_type {
            let stage_date = match next_type.as_str() {
                "正式党员" => updated
                    .get("full_date")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&today_s)
                    .to_string(),
                "预备党员" => updated
                    .get("join_date")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&today_s)
                    .to_string(),
                _ => today_s.clone(),
            };
            let stages = ensure_array_field(payload, "dev_stages");
            let pos = stages
                .iter()
                .position(|s| s.get("member_id").and_then(|v| v.as_str()) == Some(id));
            let mut mats = pos
                .and_then(|i| stages[i].get("materials").and_then(|v| v.as_array()).cloned())
                .unwrap_or_default();
            let mut timeline = pos
                .and_then(|i| stages[i].get("timeline").and_then(|v| v.as_array()).cloned())
                .unwrap_or_default();
            for node in DEV_NODES.iter().filter(|n| n.stage == next_type) {
                for m_name in node.materials {
                    if find_matched_material(&mats, node.no, m_name).is_none() {
                        mats.push(json!({ "no": node.no, "name": m_name, "status": "未开始", "date": "" }));
                    }
                }
            }
            timeline.push(json!({
                "node": format!("身份更新为{next_type}"),
                "date": today_s,
                "note": if has_party_dates { "按入党/转正时间自动计算" } else { "MCP 成员信息编辑" }
            }));
            let next_node = compute_next_dev_node(&next_type, &mats);
            let existing_next_due = pos
                .and_then(|i| stages[i].get("next_due").and_then(|v| v.as_str()).map(String::from))
                .filter(|s| !s.is_empty());
            let computed_next_due = if next_type == "预备党员" {
                updated
                    .get("full_date")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .or(existing_next_due)
            } else {
                existing_next_due
            };
            let mut next_row = json!({
                "member_id": id,
                "stage": next_type,
                "stage_date": stage_date,
                "next_node": next_node,
                "materials": mats,
                "timeline": timeline,
                "identity": "secretary"
            });
            if let Some(nd) = computed_next_due {
                if let Some(obj) = next_row.as_object_mut() {
                    obj.insert("next_due".to_string(), Value::String(nd));
                }
            }
            if let Some(i) = pos {
                stages[i] = next_row;
            } else {
                stages.push(next_row);
            }
        }

        let m_name = updated.get("name").and_then(|v| v.as_str()).unwrap_or(id).to_string();
        return Ok(ToolExecutionOutcome {
            data: json!({
                "mode": "updated",
                "member": project_member_advanced(&updated, allow_sensitive_pii)
            }),
            mutated: true,
            summary: format!("更新成员「{m_name}」档案"),
            snapshot_label: Some(format!("更新成员 {m_name}")),
        });
    }

    let name = args
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "新建成员时 name 不能为空".to_string())?;
    let m_type = args
        .get("type")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("申请人");

    let members = ensure_array_field(payload, "members");
    let code = generate_next_member_code(&branch_name, members);
    let id = make_short_id("M");
    let mut row = json!({
        "id": id,
        "code": code,
        "branch_name": branch_name,
        "name": name,
        "type": m_type,
        "lifecycle_status": "在册正常",
        "group": args.get("group").and_then(|v| v.as_str()).unwrap_or(""),
        "role": args.get("role").and_then(|v| v.as_str()).unwrap_or(""),
        "student_id": args.get("student_id").and_then(|v| v.as_str()).unwrap_or(""),
        "gender": args.get("gender").and_then(|v| v.as_str()).unwrap_or(""),
        "ethnicity": args.get("ethnicity").and_then(|v| v.as_str()).unwrap_or(""),
        "grade": args.get("grade").and_then(|v| v.as_str()).unwrap_or(""),
        "level": args.get("level").and_then(|v| v.as_str()).unwrap_or(""),
        "major": args.get("major").and_then(|v| v.as_str()).unwrap_or(""),
        "class_name": args.get("class_name").and_then(|v| v.as_str()).unwrap_or(""),
        "dorm_building": args.get("dorm_building").and_then(|v| v.as_str()).unwrap_or(""),
        "dorm_room": args.get("dorm_room").and_then(|v| v.as_str()).unwrap_or(""),
        "advisor": args.get("advisor").and_then(|v| v.as_str()).unwrap_or(""),
        "join_date": args.get("join_date").and_then(|v| v.as_str()).unwrap_or(""),
        "full_date": args.get("full_date").and_then(|v| v.as_str()).unwrap_or(""),
        "fee_category": args.get("fee_category").and_then(|v| v.as_str()).unwrap_or("学生党员"),
        "fee_monthly": args.get("fee_monthly").and_then(|v| v.as_f64()).unwrap_or(0.2),
        "id_card": "",
        "phone": "",
        "note": args.get("note").and_then(|v| v.as_str()).unwrap_or(""),
        "identity": "secretary"
    });
    if let Some(obj) = row.as_object_mut() {
        normalize_member_party_dates(obj, &today_s);
    }
    let final_type = row.get("type").and_then(|v| v.as_str()).unwrap_or(m_type).to_string();
    members.push(row.clone());

    // 同步初始化发展台账行
    let init_materials: Vec<Value> = DEV_NODES
        .iter()
        .filter(|n| n.stage == final_type)
        .flat_map(|n| {
            n.materials
                .iter()
                .map(move |m| json!({ "no": n.no, "name": m, "status": "未开始", "date": "" }))
        })
        .collect();
    let next_node = compute_next_dev_node(&final_type, &init_materials);
    ensure_array_field(payload, "dev_stages").push(json!({
        "member_id": id,
        "stage": final_type,
        "stage_date": today_s,
        "next_node": next_node,
        "materials": init_materials,
        "timeline": [{ "node": format!("MCP 录入成员（{final_type}）"), "date": today_s }],
        "identity": "secretary"
    }));

    Ok(ToolExecutionOutcome {
        data: json!({
            "mode": "created",
            "member": project_member_advanced(&row, allow_sensitive_pii)
        }),
        mutated: true,
        summary: format!("新增花名册成员「{name}」（{final_type}）"),
        snapshot_label: Some(format!("新增成员 {name}")),
    })
}

fn normalize_member_party_dates(obj: &mut serde_json::Map<String, Value>, today_s: &str) {
    let join_s = obj.get("join_date").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    let mut full_s = obj.get("full_date").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
    if join_s.is_empty() && full_s.is_empty() {
        return;
    }
    if full_s.is_empty() {
        if let Ok(jd) = NaiveDate::parse_from_str(&join_s, "%Y-%m-%d") {
            if let Some(next_y) = safe_ymd(jd.year() + 1, jd.month(), jd.day()) {
                full_s = next_y.format("%Y-%m-%d").to_string();
                obj.insert("full_date".to_string(), Value::String(full_s.clone()));
            }
        }
    }
    if !full_s.is_empty() && parse_iso_date(&full_s).is_ok() {
        let computed = if full_s.as_str() <= today_s { "正式党员" } else { "预备党员" };
        obj.insert("type".to_string(), Value::String(computed.to_string()));
    }
}

fn tool_member_action_alerts(
    args: &Value,
    payload: &Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let eff = policy.eff_modules;
    let today = Local::now().date_naive();
    let today_s = today.format("%Y-%m-%d").to_string();
    let (year_num, _month_num, ym) = match args
        .get("year_month")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_year_month(raw)?,
        None => (today.year(), today.month(), today.format("%Y-%m").to_string()),
    };
    let bday_days = args.get("birthday_days").and_then(|v| v.as_i64()).unwrap_or(30);
    let year_prefix = format!("{year_num:04}-");

    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let fees = payload.get("fee_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let talks = payload.get("talks").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let transfers = payload
        .get("transfer_records")
        .and_then(|v| v.as_array())
        .map(|a| a.as_slice())
        .unwrap_or(&[]);

    let mut fee_status_map: HashMap<&str, &str> = HashMap::new();
    if eff.is_scope_enabled("ledger.fees") {
        for f in fees {
            if f.get("year_month").and_then(|v| v.as_str()) == Some(ym.as_str()) {
                if let (Some(mid), Some(st)) = (
                    f.get("member_id").and_then(|v| v.as_str()),
                    f.get("status").and_then(|v| v.as_str()),
                ) {
                    fee_status_map.insert(mid, st);
                }
            }
        }
    }

    let mut talked_this_year: HashSet<&str> = HashSet::new();
    if eff.is_scope_enabled("ledger.talks") {
        for t in talks {
            if t.get("date").and_then(|v| v.as_str()).is_some_and(|d| d.starts_with(&year_prefix)) {
                if let Some(mids) = t.get("member_ids").and_then(|v| v.as_array()) {
                    for id in mids.iter().filter_map(|v| v.as_str()) {
                        talked_this_year.insert(id);
                    }
                }
            }
        }
    }

    let mut unpaid_fees = Vec::new();
    let mut missing_talks = Vec::new();
    let mut probation_due = Vec::new();
    let mut upcoming_birthdays = Vec::new();
    let in_30d = (today + Duration::days(30)).format("%Y-%m-%d").to_string();

    for m in members {
        let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let tp = m.get("type").and_then(|v| v.as_str()).unwrap_or("");
        let grp = m.get("group").and_then(|v| v.as_str()).unwrap_or("");
        let is_party_member = matches!(tp, "正式党员" | "预备党员");

        // 党费应缴按正式组织关系在本支部口径（含在册/流出/转出办理中，排除流入党员与转入待核查）
        if eff.is_scope_enabled("ledger.fees") && is_member_in_branch_roster(m) && is_party_member {
            let fst = fee_status_map.get(id).copied().unwrap_or("未登记");
            if fst == "欠缴" || fst == "未登记" {
                unpaid_fees.push(json!({ "member_id": id, "name": name, "group": grp, "status": fst }));
            }
        }
        if !is_member_active(m) {
            continue;
        }
        // 与前端谈心谈话口径一致：仅统计正式党员/预备党员
        if eff.is_scope_enabled("ledger.talks") && is_party_member && !talked_this_year.contains(id) {
            missing_talks.push(json!({ "member_id": id, "name": name, "type": tp, "group": grp }));
        }
        if eff.is_scope_enabled("ledger.development") && tp == "预备党员" {
            let full = m.get("full_date").and_then(|v| v.as_str()).unwrap_or("");
            if !full.is_empty() && full >= today_s.as_str() && full <= in_30d.as_str() {
                probation_due.push(json!({ "member_id": id, "name": name, "full_date": full }));
            }
        }
        if eff.is_scope_enabled("library.birthday") && is_party_member {
            let jd = m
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
                });
            if let Some(jd) = jd {
                if let Some(diff) = days_until_anniversary(jd, today) {
                    if diff >= 0 && diff <= bday_days {
                        upcoming_birthdays.push(json!({
                            "member_id": id,
                            "name": name,
                            "join_date": jd,
                            "days_remaining": diff
                        }));
                    }
                }
            }
        }
    }

    let mut data = serde_json::Map::new();
    data.insert("year_month".to_string(), Value::String(ym.clone()));
    if eff.is_scope_enabled("ledger.fees") {
        data.insert("unpaid_or_unrecorded_fees".to_string(), Value::Array(unpaid_fees));
    }
    if eff.is_scope_enabled("ledger.talks") {
        data.insert("uncovered_talks_this_year".to_string(), Value::Array(missing_talks));
    }
    if eff.is_scope_enabled("ledger.development") {
        data.insert("probation_due_within_30_days".to_string(), Value::Array(probation_due));
    }
    if eff.is_scope_enabled("library.birthday") {
        data.insert("upcoming_political_birthdays".to_string(), Value::Array(upcoming_birthdays));
    }
    if eff.is_scope_enabled("ledger.transfers") {
        let pending_transfers: Vec<Value> = transfers
            .iter()
            .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some("办理中"))
            .map(|r| {
                json!({
                    "transfer_id": r.get("id"),
                    "member_id": r.get("member_id"),
                    "name": r.get("member_name_snapshot"),
                    "direction": r.get("direction"),
                    "source_org": r.get("source_org"),
                    "target_branch": r.get("target_branch"),
                    "receipt_received": r.get("receipt_received")
                })
            })
            .collect();
        data.insert("pending_transfers".to_string(), Value::Array(pending_transfers));
    }

    Ok(ToolExecutionOutcome {
        data: Value::Object(data),
        mutated: false,
        summary: format!("获取 {ym} 成员精准待办提醒名单"),
        snapshot_label: None,
    })
}

fn leading_list_num_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex::Regex::new(r"^\s*(?:[\(（]\s*\d+\s*[\)）]|\d+\s*[\.、\)）])\s*").unwrap()
    })
}

fn hours_regex() -> &'static regex::Regex {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    RE.get_or_init(|| regex::Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*(?:小时|时|h)").unwrap())
}

fn is_valid_hours_match(text: &str, end: usize) -> bool {
    text[end..]
        .chars()
        .next()
        .is_none_or(|c| !c.is_ascii_alphabetic())
}

fn strip_hours_phrases(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0usize;
    for m in hours_regex().find_iter(text) {
        if is_valid_hours_match(text, m.end()) {
            out.push_str(&text[last..m.start()]);
            out.push(' ');
            last = m.end();
        }
    }
    out.push_str(&text[last..]);
    out
}

/// 仅在括号外按顿号/逗号/分号拆分，避免「张三 2h（摄影、引导）」被误拆
fn split_line_outside_parens(line: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut depth: i32 = 0;
    for ch in line.chars() {
        match ch {
            '(' | '（' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | '）' => {
                if depth > 0 {
                    depth -= 1;
                }
                cur.push(ch);
            }
            '、' | ',' | '，' | ';' | '；' if depth == 0 => {
                let s = cur.trim();
                if !s.is_empty() {
                    parts.push(s.to_string());
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    let tail = cur.trim();
    if !tail.is_empty() {
        parts.push(tail.to_string());
    }
    parts
}

fn strip_paren_blocks(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    let mut depth: i32 = 0;
    for ch in seg.chars() {
        match ch {
            '(' | '（' => depth += 1,
            ')' | '）' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

type ParsedVolunteerMatch = (String, String, f64, String);

fn parse_wechat_names_with_hours(
    raw_text: &str,
    members: &[Value],
    default_hours: f64,
) -> (Vec<ParsedVolunteerMatch>, Vec<String>) {
    let mut active_members: Vec<&Value> = members.iter().filter(|m| is_member_in_roster(m)).collect();
    active_members.sort_by(|a, b| {
        let na = a.get("name").and_then(|v| v.as_str()).unwrap_or("").chars().count();
        let nb = b.get("name").and_then(|v| v.as_str()).unwrap_or("").chars().count();
        nb.cmp(&na)
    });

    let mut matched = Vec::new();
    let mut unmatched = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for raw_line in raw_text.replace('\r', "\n").lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with("#接龙")
            || trimmed.starts_with("接龙")
            || trimmed.starts_with("活动")
            || trimmed.starts_with("时间")
            || trimmed.starts_with("地点")
        {
            continue;
        }
        // 仅剥离规范列表序号（如 `1.` / `2、` / `(1)`），不误剥 `(摄影)张三`
        let no_num = leading_list_num_regex().replace(trimmed, "");
        for piece in split_line_outside_parens(&no_num) {
            let seg = piece.trim();
            if seg.is_empty() {
                continue;
            }
            let hours = extract_hours_from_segment(seg).unwrap_or(default_hours);
            let role_note = extract_paren_note(seg);
            // 剥离括号备注与工时短语后再匹配成员姓名，防止备注里含他人姓名或数字干扰
            let without_parens = strip_paren_blocks(seg);
            let name_cand = strip_hours_phrases(&without_parens).trim().to_string();
            let hit = active_members
                .iter()
                .find(|m| {
                    let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                    !name.is_empty() && name_cand == name
                })
                .or_else(|| {
                    active_members.iter().find(|m| {
                        let name = m.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
                        !name.is_empty() && name_cand.contains(name)
                    })
                });
            if let Some(m) = hit {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if seen.insert(mid.clone()) {
                    matched.push((mid, mname, hours, role_note));
                }
            } else {
                unmatched.push(seg.to_string());
            }
        }
    }
    (matched, unmatched)
}

fn extract_hours_from_segment(seg: &str) -> Option<f64> {
    for caps in hours_regex().captures_iter(seg) {
        let full = caps.get(0)?;
        if !is_valid_hours_match(seg, full.end()) {
            continue;
        }
        let hrs = caps.get(1)?.as_str().parse::<f64>().ok()?;
        if hrs.is_finite() && hrs >= 0.0 {
            return Some(hrs);
        }
    }
    None
}

fn extract_paren_note(seg: &str) -> String {
    if let Some(start) = seg.find(['(', '（']) {
        let rest = &seg[start + seg[start..].chars().next().map(char::len_utf8).unwrap_or(1)..];
        if let Some(end) = rest.find([')', '）']) {
            return rest[..end].trim().to_string();
        }
    }
    String::new()
}

fn tool_record_meeting_attendance(args: &Value, payload: &mut Value) -> Result<ToolExecutionOutcome, String> {
    let event_id = args
        .get("event_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "event_id 不能为空".to_string())?;
    let base_event_id = parse_occurrence_id(event_id).map(|(b, _)| b).unwrap_or(event_id);
    let event_exists = payload
        .get("cal_events")
        .and_then(|v| v.as_array())
        .is_some_and(|arr| {
            arr.iter()
                .any(|e| e.get("id").and_then(|v| v.as_str()).is_some_and(|id| id == event_id || id == base_event_id))
        });
    if !event_exists {
        return Err(format!("未找到对应的台历会议事件 ID: {event_id}（请先通过 list_calendar_events 或 create_calendar_event 获取有效 event_id）"));
    }
    let init_default = args
        .get("init_default_present")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let attendance = ensure_array_field(payload, "attendance");
    let has_existing = attendance
        .iter()
        .any(|a| a.get("event_id").and_then(|v| v.as_str()) == Some(event_id));

    if !has_existing && init_default {
        for m in members_snapshot.iter().filter(|m| is_member_active(m)) {
            if matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")) {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                attendance.push(json!({
                    "id": format!("{event_id}::{mid}"),
                    "event_id": event_id,
                    "member_id": mid,
                    "status": "到会",
                    "identity": "secretary"
                }));
            }
        }
    }

    let mut unmatched: Vec<String> = Vec::new();
    let mut updated_count = 0usize;

    let mut set_status_for = |names: &[String], status: &str| {
        for raw in names {
            if let Some(m) = find_member_by_name_or_id(&members_snapshot, raw) {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let row_id = format!("{event_id}::{mid}");
                attendance.retain(|a| a.get("id").and_then(|v| v.as_str()) != Some(row_id.as_str()));
                attendance.push(json!({
                    "id": row_id,
                    "event_id": event_id,
                    "member_id": mid,
                    "status": status,
                    "identity": "secretary"
                }));
                updated_count += 1;
            } else {
                unmatched.push(raw.clone());
            }
        }
    };

    let mut extra_unmatched: Vec<String> = Vec::new();
    if let Some(raw_text) = args.get("raw_checkin_text").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        let (matched, um) = parse_wechat_names_with_hours(raw_text, &members_snapshot, 0.0);
        let names: Vec<String> = matched.into_iter().map(|(mid, _, _, _)| mid).collect();
        set_status_for(&names, "到会");
        extra_unmatched.extend(um);
    }

    for (key, status) in [
        ("present_names", "到会"),
        ("leave_names", "请假"),
        ("late_names", "迟到"),
        ("absent_names", "未到会"),
    ] {
        if let Some(arr) = args.get(key).and_then(|v| v.as_array()) {
            let list: Vec<String> = arr.iter().filter_map(|x| x.as_str().map(String::from)).collect();
            set_status_for(&list, status);
        }
    }
    drop(set_status_for);
    unmatched.extend(extra_unmatched);

    let event_rows: Vec<&Value> = attendance
        .iter()
        .filter(|a| a.get("event_id").and_then(|v| v.as_str()) == Some(event_id))
        .collect();
    let due = event_rows.len();
    let present = event_rows
        .iter()
        .filter(|a| matches!(a.get("status").and_then(|v| v.as_str()), Some("到会" | "迟到")))
        .count();
    let rate = if due == 0 { 0.0 } else { (present as f64) / (due as f64) };

    Ok(ToolExecutionOutcome {
        data: json!({
            "event_id": event_id,
            "updated_count": updated_count,
            "present": present,
            "due": due,
            "attendance_rate": rate,
            "unmatched_names": unmatched
        }),
        mutated: true,
        summary: format!("登记会议 {event_id} 考勤（实到 {present}/{due}）"),
        snapshot_label: Some(format!("登记考勤 {event_id}")),
    })
}

fn tool_record_volunteer_activity(args: &Value, payload: &mut Value) -> Result<ToolExecutionOutcome, String> {
    // 若传入 activity_id，则更新或认定已有志愿活动
    if let Some(aid) = args
        .get("activity_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(st) = args.get("status").and_then(|v| v.as_str()) {
            if !matches!(st, "已认定" | "待核实") {
                return Err(format!("非法的志愿活动状态「{st}」，仅支持 已认定 / 待核实"));
            }
        }
        let now_s = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let vols = ensure_array_field(payload, "volunteer_activities");
        let target = vols
            .iter_mut()
            .find(|v| v.get("id").and_then(|x| x.as_str()) == Some(aid))
            .ok_or_else(|| format!("未找到志愿活动 ID: {aid}"))?;
        if let Some(obj) = target.as_object_mut() {
            if let Some(t) = args.get("title").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("title".to_string(), Value::String(t.to_string()));
            }
            if let Some(d) = args.get("date").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                let valid = parse_iso_date(d)?.format("%Y-%m-%d").to_string();
                obj.insert("date".to_string(), Value::String(valid));
            }
            if let Some(st) = args.get("status").and_then(|v| v.as_str()) {
                obj.insert("status".to_string(), Value::String(st.to_string()));
            }
            if let Some(src) = args.get("source").and_then(|v| v.as_str()) {
                obj.insert("source".to_string(), Value::String(src.to_string()));
            }
            if let Some(n) = args.get("note").and_then(|v| v.as_str()) {
                obj.insert("note".to_string(), Value::String(n.to_string()));
            }
            obj.insert("updated_at".to_string(), Value::String(now_s));
        }
        let snap = target.clone();
        let title_after = snap.get("title").and_then(|v| v.as_str()).unwrap_or(aid).to_string();
        return Ok(ToolExecutionOutcome {
            data: json!({ "updated": true, "activity_id": aid, "activity": snap }),
            mutated: true,
            summary: format!("更新志愿活动「{title_after}」（{aid}）"),
            snapshot_label: Some(format!("更新志愿活动 {title_after}")),
        });
    }

    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "title 不能为空".to_string())?;
    let date_raw = args
        .get("date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "date 必须为 YYYY-MM-DD".to_string())?;
    let date = parse_iso_date(date_raw)?.format("%Y-%m-%d").to_string();
    let default_hours = args.get("default_hours").and_then(|v| v.as_f64()).unwrap_or(2.0);
    if !default_hours.is_finite() || default_hours < 0.0 {
        return Err("default_hours 必须为非负有效数字".to_string());
    }
    let source = args.get("source").and_then(|v| v.as_str()).unwrap_or("支部内部");
    let status = args.get("status").and_then(|v| v.as_str()).unwrap_or("已认定");
    if !matches!(status, "已认定" | "待核实") {
        return Err(format!("非法的志愿活动状态「{status}」，仅支持 已认定 / 待核实"));
    }

    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let mut participants: Vec<Value> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut unmatched: Vec<String> = Vec::new();

    if let Some(wt) = args.get("wechat_text").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        let (matched, um) = parse_wechat_names_with_hours(wt, &members_snapshot, default_hours);
        for (mid, mname, hrs, rnote) in matched {
            if seen_ids.insert(mid.clone()) {
                participants.push(json!({
                    "member_id": mid,
                    "name_snapshot": mname,
                    "hours": (hrs * 100.0).round() / 100.0,
                    "role_note": rnote
                }));
            }
        }
        unmatched.extend(um);
    }

    if let Some(arr) = args.get("participants").and_then(|v| v.as_array()) {
        for p in arr {
            let query = p
                .get("member_id")
                .and_then(|v| v.as_str())
                .or_else(|| p.get("name").and_then(|v| v.as_str()))
                .unwrap_or("");
            if let Some(m) = find_member_by_name_or_id(&members_snapshot, query) {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let hrs = p.get("hours").and_then(|v| v.as_f64()).unwrap_or(default_hours);
                if !hrs.is_finite() || hrs < 0.0 {
                    return Err(format!("参与者「{mname}」的工时 hours 必须为非负有效数字"));
                }
                let rnote = p.get("role_note").and_then(|v| v.as_str()).unwrap_or("");
                if seen_ids.insert(mid.clone()) {
                    participants.push(json!({
                        "member_id": mid,
                        "name_snapshot": mname,
                        "hours": (hrs * 100.0).round() / 100.0,
                        "role_note": rnote
                    }));
                }
            } else if !query.is_empty() {
                unmatched.push(query.to_string());
            }
        }
    }

    let id = make_short_id("vol");
    let now_s = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let mut row = json!({
        "id": id,
        "title": title,
        "date": date,
        "source": source,
        "default_hours": default_hours,
        "status": status,
        "participants": participants,
        "note": args.get("note").and_then(|v| v.as_str()).unwrap_or(""),
        "created_at": now_s,
        "updated_at": now_s,
        "identity": "secretary"
    });
    if let Some(eid) = args
        .get("event_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(obj) = row.as_object_mut() {
            obj.insert("event_id".to_string(), Value::String(eid.to_string()));
        }
    }
    ensure_array_field(payload, "volunteer_activities").push(row.clone());

    Ok(ToolExecutionOutcome {
        data: json!({
            "activity_id": id,
            "matched_participants": participants.len(),
            "unmatched_names": unmatched,
            "activity": row
        }),
        mutated: true,
        summary: format!("录入志愿活动「{title}」（匹配 {} 人）", participants.len()),
        snapshot_label: Some(format!("志愿活动 {title}")),
    })
}

fn tool_record_party_fees(
    args: &Value,
    payload: &mut Value,
    strict_zero_pii: bool,
    allow_write: bool,
) -> Result<ToolExecutionOutcome, String> {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("query");
    let today = Local::now().date_naive();
    let (_, _, ym) = match args
        .get("year_month")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_year_month(raw)?,
        None => (today.year(), today.month(), today.format("%Y-%m").to_string()),
    };
    let paid_date = match args
        .get("paid_date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_iso_date(raw)?.format("%Y-%m-%d").to_string(),
        None => today.format("%Y-%m-%d").to_string(),
    };

    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let eligible: Vec<&Value> = members_snapshot
        .iter()
        .filter(|m| is_member_in_branch_roster(m))
        .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
        .collect();

    if action == "year_summary" {
        let year = args.get("year").and_then(|v| v.as_i64()).unwrap_or(today.year() as i64);
        let year_prefix = format!("{year:04}-");
        let fees = payload.get("fee_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        if let Some(mq) = args.get("member_name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
            if strict_zero_pii {
                return Err("隐私保护已开启：按成员姓名查询全年党费明细需先关闭隐私保护".to_string());
            }
            let m = find_member_by_name_or_id(&members_snapshot, mq).ok_or_else(|| format!("未找到成员：{mq}"))?;
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(mq);
            let mut rows = Vec::new();
            let mut paid_total = 0.0f64;
            for f in fees {
                if f.get("member_id").and_then(|v| v.as_str()) == Some(mid)
                    && f.get("year_month").and_then(|v| v.as_str()).is_some_and(|s| s.starts_with(&year_prefix))
                {
                    if f.get("status").and_then(|v| v.as_str()) == Some("已缴") {
                        paid_total += f.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    }
                    rows.push(f.clone());
                }
            }
            return Ok(ToolExecutionOutcome {
                data: json!({
                    "year": year,
                    "member_id": mid,
                    "name": mname,
                    "paid_amount_total": round_score(paid_total),
                    "records": rows
                }),
                mutated: false,
                summary: format!("查询「{mname}」{year} 年度党费记录（{} 条）", rows.len()),
                snapshot_label: None,
            });
        }
        let mut by_ym: HashMap<String, (usize, usize, usize, f64)> = HashMap::new();
        for f in fees {
            let Some(fym) = f.get("year_month").and_then(|v| v.as_str()) else { continue };
            if !fym.starts_with(&year_prefix) {
                continue;
            }
            let e = by_ym.entry(fym.to_string()).or_insert((0, 0, 0, 0.0));
            match f.get("status").and_then(|v| v.as_str()).unwrap_or("") {
                "已缴" => {
                    e.0 += 1;
                    e.3 += f.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
                }
                "欠缴" => e.1 += 1,
                "减免" | "未在校" => e.2 += 1,
                _ => {}
            }
        }
        let mut months: Vec<Value> = by_ym
            .into_iter()
            .map(|(m_ym, (paid, unpaid, exempt, amt))| {
                json!({
                    "year_month": m_ym,
                    "eligible": eligible.len(),
                    "paid": paid,
                    "unpaid": unpaid,
                    "exempt_or_away": exempt,
                    "paid_amount": round_score(amt)
                })
            })
            .collect();
        months.sort_by(|a, b| a["year_month"].as_str().unwrap_or("").cmp(b["year_month"].as_str().unwrap_or("")));
        return Ok(ToolExecutionOutcome {
            data: json!({ "privacy_protected": strict_zero_pii, "year": year, "eligible_party_members": eligible.len(), "months": months }),
            mutated: false,
            summary: format!("查询 {year} 年度党费收缴汇总（{} 个月份）", months.len()),
            snapshot_label: None,
        });
    }

    if action == "query" {
        let fees = payload.get("fee_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let mut by_mid: HashMap<&str, &Value> = HashMap::new();
        for f in fees {
            if f.get("year_month").and_then(|v| v.as_str()) == Some(ym.as_str()) {
                if let Some(mid) = f.get("member_id").and_then(|v| v.as_str()) {
                    by_mid.insert(mid, f);
                }
            }
        }
        if strict_zero_pii {
            let mut paid = 0usize;
            let mut unpaid = 0usize;
            let mut exempt = 0usize;
            let mut unrecorded = 0usize;
            let mut total_amt = 0.0f64;
            for m in &eligible {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                match by_mid.get(mid).and_then(|r| r.get("status")).and_then(|v| v.as_str()) {
                    Some("已缴") => {
                        paid += 1;
                        total_amt += by_mid.get(mid).and_then(|r| r.get("amount")).and_then(|v| v.as_f64()).unwrap_or(0.0);
                    }
                    Some("欠缴") => unpaid += 1,
                    Some("减免" | "未在校") => exempt += 1,
                    _ => unrecorded += 1,
                }
            }
            return Ok(ToolExecutionOutcome {
                data: json!({
                    "privacy_protected": true,
                    "year_month": ym,
                    "eligible": eligible.len(),
                    "paid": paid,
                    "unpaid": unpaid,
                    "exempt_or_away": exempt,
                    "unrecorded": unrecorded,
                    "paid_amount": round_score(total_amt)
                }),
                mutated: false,
                summary: format!("查询 {ym} 党费收缴聚合统计（已缴 {paid}/{}）", eligible.len()),
                snapshot_label: None,
            });
        }
        let rows: Vec<Value> = eligible
            .iter()
            .map(|m| {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let rec = by_mid.get(mid).copied();
                json!({
                    "member_id": mid,
                    "name": m.get("name"),
                    "group": m.get("group"),
                    "monthly_standard": m.get("fee_monthly").and_then(|v| v.as_f64()).unwrap_or(0.2),
                    "status": rec.and_then(|r| r.get("status")).and_then(|v| v.as_str()).unwrap_or("未登记"),
                    "paid_date": rec.and_then(|r| r.get("paid_date")).and_then(|v| v.as_str()).unwrap_or("")
                })
            })
            .collect();
        return Ok(ToolExecutionOutcome {
            data: json!({ "year_month": ym, "count": rows.len(), "records": rows }),
            mutated: false,
            summary: format!("查询 {ym} 党费明细（{} 人）", rows.len()),
            snapshot_label: None,
        });
    }

    if !allow_write {
        return Err("当前为只读模式：禁止修改党费收缴台账".to_string());
    }
    if strict_zero_pii {
        return Err("隐私保护已开启：写入个人党费记录需先在「设置 → MCP」关闭隐私保护".to_string());
    }

    let fees = ensure_array_field(payload, "fee_records");
    let mut touched = 0usize;
    let mut unmatched = Vec::new();

    match action {
        "init_month" => {
            for m in &eligible {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let exists = fees.iter().any(|f| {
                    f.get("member_id").and_then(|v| v.as_str()) == Some(mid)
                        && f.get("year_month").and_then(|v| v.as_str()) == Some(ym.as_str())
                });
                if !exists {
                    let amt = m.get("fee_monthly").and_then(|v| v.as_f64()).unwrap_or(0.2);
                    fees.push(json!({
                        "member_id": mid,
                        "year_month": ym,
                        "amount": amt,
                        "status": "欠缴",
                        "paid_date": "",
                        "identity": "secretary"
                    }));
                    touched += 1;
                }
            }
        }
        "mark_all_paid" => {
            for m in &eligible {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let amt = m.get("fee_monthly").and_then(|v| v.as_f64()).unwrap_or(0.2);
                fees.retain(|f| {
                    !(f.get("member_id").and_then(|v| v.as_str()) == Some(mid)
                        && f.get("year_month").and_then(|v| v.as_str()) == Some(ym.as_str()))
                });
                fees.push(json!({
                    "member_id": mid,
                    "year_month": ym,
                    "amount": amt,
                    "status": "已缴",
                    "paid_date": paid_date,
                    "identity": "secretary"
                }));
                touched += 1;
            }
        }
        "mark_members" => {
            let status = args.get("status").and_then(|v| v.as_str()).unwrap_or("已缴");
            if !matches!(status, "已缴" | "欠缴" | "减免" | "未在校") {
                return Err(format!("非法的党费状态「{status}」，仅支持 已缴/欠缴/减免/未在校"));
            }
            let list: Vec<String> = args
                .get("member_names")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            for raw in list {
                if let Some(m) = find_member_by_name_or_id(&members_snapshot, &raw) {
                    let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let amt = m.get("fee_monthly").and_then(|v| v.as_f64()).unwrap_or(0.2);
                    fees.retain(|f| {
                        !(f.get("member_id").and_then(|v| v.as_str()) == Some(mid)
                            && f.get("year_month").and_then(|v| v.as_str()) == Some(ym.as_str()))
                    });
                    fees.push(json!({
                        "member_id": mid,
                        "year_month": ym,
                        "amount": amt,
                        "status": status,
                        "paid_date": if status == "已缴" { paid_date.as_str() } else { "" },
                        "identity": "secretary"
                    }));
                    touched += 1;
                } else {
                    unmatched.push(raw);
                }
            }
        }
        other => return Err(format!("不支持的党费 action: {other}")),
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "action": action,
            "year_month": ym,
            "updated_count": touched,
            "unmatched_names": unmatched
        }),
        mutated: touched > 0,
        summary: format!("更新 {ym} 党费状态（{action}，影响 {touched} 条）"),
        snapshot_label: if touched > 0 { Some(format!("党费操作 {ym}")) } else { None },
    })
}

fn tool_manage_party_points(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let allow_write = policy.allow_write;
    let eff = policy.eff_modules;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("query");
    let year = args
        .get("year")
        .and_then(|v| v.as_i64())
        .unwrap_or(Local::now().year() as i64);
    if !(1949..=2100).contains(&year) {
        return Err(format!("非法年份: {year}（有效范围 1949~2100）"));
    }
    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let is_read_action = matches!(action, "query" | "list_records");
    if !is_read_action && !allow_write {
        return Err("当前为只读模式：禁止新增、审核或同步党员积分记录".to_string());
    }
    if strict_zero_pii && action != "query" {
        return Err("隐私保护已开启：仅开放 query 年度分数段聚合统计，查个人明细或写分需关闭隐私保护".to_string());
    }

    match action {
        "query" => {
            let requested_member = args
                .get("member_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if strict_zero_pii && requested_member.is_some() {
                return Err("隐私保护已开启：按成员姓名查个人积分需先关闭隐私保护".to_string());
            }
            let filter_mid = if let Some(q) = requested_member {
                let hit = find_member_by_name_or_id(&members_snapshot, q)
                    .ok_or_else(|| format!("未找到成员：{q}"))?;
                Some(hit.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string())
            } else {
                None
            };
            let records = payload
                .get("point_records")
                .and_then(|v| v.as_array())
                .map(|a| a.as_slice())
                .unwrap_or(&[]);
            let vetoes: HashSet<String> = payload
                .get("point_vetoes")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter(|v| {
                            v.get("year").and_then(|x| x.as_i64()) == Some(year)
                                && v.get("active").and_then(|x| x.as_bool()) == Some(true)
                        })
                        .filter_map(|v| v.get("member_id").and_then(|x| x.as_str()).map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let members_with_year_activity: HashSet<&str> = records
                .iter()
                .filter(|r| r.get("year").and_then(|v| v.as_i64()) == Some(year))
                .filter_map(|r| r.get("member_id").and_then(|v| v.as_str()))
                .collect();

            // 固定 60+40 分桶上限（与 src/constants/party-points.ts & src/utils/party-points.ts 一致）
            const BASE_BUCKETS: &[(&str, f64)] = &[
                ("base_politics_study", 15.0),
                ("base_politics_task", 10.0),
                ("base_discipline_meeting", 15.0),
                ("base_discipline_fee", 10.0),
                ("base_morality", 10.0),
            ];
            const DUTY_BUCKETS: &[(&str, f64)] = &[
                ("duty_study", 15.0),
                ("duty_practice", 10.0),
                ("duty_volunteer", 15.0),
            ];

            let mut summaries = Vec::new();
            for m in &members_snapshot {
                let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let is_party_member = matches!(
                    m.get("type").and_then(|v| v.as_str()),
                    Some("正式党员" | "预备党员")
                );
                if let Some(ref want) = filter_mid {
                    if want != mid {
                        continue;
                    }
                } else if !(is_member_active(m) && is_party_member)
                    && !members_with_year_activity.contains(mid)
                    && !vetoes.contains(mid)
                {
                    continue;
                }

                let mut base_deducts: HashMap<&str, f64> = HashMap::new();
                let mut duty_gains: HashMap<&str, f64> = HashMap::new();
                let mut bonus = 0.0f64;
                let mut penalty_deduction = 0.0f64;
                let mut pending_cnt = 0usize;

                for r in records {
                    if r.get("member_id").and_then(|v| v.as_str()) != Some(mid)
                        || r.get("year").and_then(|v| v.as_i64()) != Some(year)
                    {
                        continue;
                    }
                    let st = r.get("status").and_then(|v| v.as_str()).unwrap_or("已认定");
                    if st == "待核实" {
                        pending_cnt += 1;
                        continue;
                    }
                    if st != "已认定" {
                        continue;
                    }
                    let sc = r.get("score").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let cat = r.get("category").and_then(|v| v.as_str()).unwrap_or("");
                    let sub = r.get("sub_category").and_then(|v| v.as_str()).unwrap_or("");
                    if let Some((bkey, _)) = BASE_BUCKETS.iter().find(|(k, _)| *k == sub) {
                        *base_deducts.entry(*bkey).or_insert(0.0) += sc.abs();
                    } else if let Some((dkey, _)) = DUTY_BUCKETS.iter().find(|(k, _)| *k == sub) {
                        *duty_gains.entry(*dkey).or_insert(0.0) += sc.max(0.0);
                    } else {
                        match cat {
                            "base" => {
                                *base_deducts.entry("base_politics_study").or_insert(0.0) += sc.abs();
                            }
                            "duty" => {
                                *duty_gains.entry("duty_study").or_insert(0.0) += sc.max(0.0);
                            }
                            "bonus" => bonus += sc.max(0.0),
                            "penalty" => penalty_deduction += sc.abs(),
                            _ => {}
                        }
                    }
                }

                let vetoed = vetoes.contains(mid);
                let base_score = if vetoed {
                    0.0
                } else {
                    round_score(
                        BASE_BUCKETS
                            .iter()
                            .map(|(k, init)| {
                                let ded = round_score(*base_deducts.get(*k).unwrap_or(&0.0));
                                (init - ded).max(0.0)
                            })
                            .sum(),
                    )
                };
                let duty_study = round_score(duty_gains.get("duty_study").copied().unwrap_or(0.0).min(15.0));
                let duty_practice = round_score(duty_gains.get("duty_practice").copied().unwrap_or(0.0).min(10.0));
                let duty_volunteer = round_score(duty_gains.get("duty_volunteer").copied().unwrap_or(0.0).min(15.0));
                let duty_score = round_score((duty_study + duty_practice + duty_volunteer).min(40.0));
                let bonus_score = round_score(bonus);
                let penalty_ded = round_score(penalty_deduction);
                let total = round_score(base_score + duty_score + bonus_score - penalty_ded);

                summaries.push(json!({
                    "member_id": mid,
                    "name": m.get("name"),
                    "base_score": base_score,
                    "duty_score": duty_score,
                    "duty_study_score": duty_study,
                    "duty_practice_score": duty_practice,
                    "duty_volunteer_score": duty_volunteer,
                    "bonus": bonus_score,
                    "penalty_deduction": penalty_ded,
                    "penalty": if penalty_ded > 0.0 { -penalty_ded } else { 0.0 },
                    "vetoed": vetoed,
                    "total_score": total,
                    "pending_records": pending_cnt
                }));
            }
            if strict_zero_pii {
                let count = summaries.len();
                let mut sum_total = 0.0f64;
                let mut ge_90 = 0usize;
                let mut s_80_89 = 0usize;
                let mut s_60_79 = 0usize;
                let mut lt_60 = 0usize;
                let mut vetoed_cnt = 0usize;
                let mut pending_total = 0usize;
                for s in &summaries {
                    let t = s["total_score"].as_f64().unwrap_or(0.0);
                    sum_total += t;
                    if t >= 90.0 {
                        ge_90 += 1;
                    } else if t >= 80.0 {
                        s_80_89 += 1;
                    } else if t >= 60.0 {
                        s_60_79 += 1;
                    } else {
                        lt_60 += 1;
                    }
                    if s["vetoed"].as_bool() == Some(true) {
                        vetoed_cnt += 1;
                    }
                    pending_total += s["pending_records"].as_u64().unwrap_or(0) as usize;
                }
                let avg = if count == 0 { 0.0 } else { round_score(sum_total / count as f64) };
                return Ok(ToolExecutionOutcome {
                    data: json!({
                        "privacy_protected": true,
                        "year": year,
                        "member_count": count,
                        "average_score": avg,
                        "distribution": { "90_and_above": ge_90, "80_to_89": s_80_89, "60_to_79": s_60_79, "below_60": lt_60 },
                        "vetoed_count": vetoed_cnt,
                        "pending_review_records": pending_total
                    }),
                    mutated: false,
                    summary: format!("查询 {year} 年度党员积分分数段汇总（{count} 人，均分 {avg}）"),
                    snapshot_label: None,
                });
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "year": year, "count": summaries.len(), "summaries": summaries }),
                mutated: false,
                summary: format!("查询 {year} 年度党员 60+40 积分汇总"),
                snapshot_label: None,
            })
        }
        "list_records" => {
            let member_q = args.get("member_name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let status_q = args.get("status").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
            let filter_mid = if let Some(q) = member_q {
                let m = find_member_by_name_or_id(&members_snapshot, q).ok_or_else(|| format!("未找到成员：{q}"))?;
                Some(m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string())
            } else {
                None
            };
            let id_to_name: HashMap<&str, &str> = members_snapshot
                .iter()
                .filter_map(|m| Some((m.get("id")?.as_str()?, m.get("name")?.as_str()?)))
                .collect();
            let records = payload.get("point_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
            let list: Vec<Value> = records
                .iter()
                .filter(|r| r.get("year").and_then(|v| v.as_i64()) == Some(year))
                .filter(|r| filter_mid.as_ref().is_none_or(|mid| r.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str())))
                .filter(|r| status_q.is_none_or(|st| r.get("status").and_then(|v| v.as_str()) == Some(st)))
                .map(|r| {
                    let mid = r.get("member_id").and_then(|v| v.as_str()).unwrap_or("");
                    let mut obj = r.clone();
                    if let Some(m) = obj.as_object_mut() {
                        m.insert("member_name".to_string(), Value::String(id_to_name.get(mid).copied().unwrap_or(mid).to_string()));
                    }
                    obj
                })
                .collect();
            Ok(ToolExecutionOutcome {
                data: json!({ "year": year, "count": list.len(), "records": list }),
                mutated: false,
                summary: format!("查询 {year} 年党员积分明细（{} 条）", list.len()),
                snapshot_label: None,
            })
        }
        "review_record" => {
            let rid = args
                .get("record_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "review_record 时 record_id 不能为空".to_string())?;
            let next_st = args.get("status").and_then(|v| v.as_str()).unwrap_or("已认定");
            if !matches!(next_st, "已认定" | "未通过" | "待核实") {
                return Err("status 仅支持 已认定 / 未通过 / 待核实".to_string());
            }
            let pts = ensure_array_field(payload, "point_records");
            let target = pts
                .iter_mut()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(rid))
                .ok_or_else(|| format!("未找到积分记录: {rid}"))?;
            if let Some(obj) = target.as_object_mut() {
                obj.insert("status".to_string(), Value::String(next_st.to_string()));
            }
            let snap = target.clone();
            Ok(ToolExecutionOutcome {
                data: json!({ "updated": true, "record": snap }),
                mutated: true,
                summary: format!("审核积分记录 {rid} -> {next_st}"),
                snapshot_label: Some(format!("审核积分 {rid}")),
            })
        }
        "set_veto" => {
            let q = args
                .get("member_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "set_veto 时 member_name 不能为空".to_string())?;
            let m = find_member_by_name_or_id(&members_snapshot, q).ok_or_else(|| format!("未找到成员：{q}"))?;
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(q).to_string();
            let active = args.get("veto_active").and_then(|v| v.as_bool()).unwrap_or(true);
            let reason = args.get("veto_reason").and_then(|v| v.as_str()).unwrap_or("").trim();
            let vetoes = ensure_array_field(payload, "point_vetoes");
            // 与前端 work-data/index.ts::setPointVeto 严格一致：主键 "{mid}::{year}"，解除时直接删除避免僵尸行遮蔽
            let veto_id = format!("{mid}::{year}");
            let legacy_reversed_id = format!("{year}::{mid}");
            vetoes.retain(|v| {
                let id_str = v.get("id").and_then(|x| x.as_str()).unwrap_or("");
                let same_pair = v.get("member_id").and_then(|x| x.as_str()) == Some(mid.as_str())
                    && v.get("year").and_then(|x| x.as_i64()) == Some(year);
                !same_pair && id_str != veto_id && id_str != legacy_reversed_id
            });
            if active {
                let row = json!({
                    "id": veto_id,
                    "member_id": mid,
                    "year": year,
                    "active": true,
                    "reason": reason,
                    "updated_at": Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
                    "identity": "secretary"
                });
                vetoes.push(row.clone());
                Ok(ToolExecutionOutcome {
                    data: json!({ "updated": true, "veto": row }),
                    mutated: true,
                    summary: format!("启用「{mname}」{year} 年度积分一票否决"),
                    snapshot_label: Some(format!("积分一票否决 {mname}")),
                })
            } else {
                Ok(ToolExecutionOutcome {
                    data: json!({
                        "updated": true,
                        "veto": { "id": veto_id, "member_id": mid, "year": year, "active": false }
                    }),
                    mutated: true,
                    summary: format!("解除「{mname}」{year} 年度积分一票否决"),
                    snapshot_label: Some(format!("解除积分一票否决 {mname}")),
                })
            }
        }
        "add_record" => {
            let q = args
                .get("member_name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "member_name 不能为空".to_string())?;
            let m = find_member_by_name_or_id(&members_snapshot, q)
                .ok_or_else(|| format!("未找到成员：{q}"))?;
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(q).to_string();
            let score = args
                .get("score")
                .and_then(|v| v.as_f64())
                .ok_or_else(|| "score 不能为空".to_string())?;
            if !score.is_finite() {
                return Err("score 必须为有效数字".to_string());
            }
            let category = args.get("category").and_then(|v| v.as_str()).unwrap_or("duty");
            if !matches!(category, "base" | "duty" | "bonus" | "penalty") {
                return Err(format!("非法的积分分类「{category}」，仅支持 base/duty/bonus/penalty"));
            }
            let sub_category = match args
                .get("sub_category")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(sc) => {
                    let valid = match category {
                        "base" => matches!(
                            sc,
                            "base_politics_study"
                                | "base_politics_task"
                                | "base_discipline_meeting"
                                | "base_discipline_fee"
                                | "base_morality"
                        ),
                        "duty" => matches!(sc, "duty_study" | "duty_practice" | "duty_volunteer"),
                        "bonus" => sc == "bonus",
                        "penalty" => sc == "penalty",
                        _ => false,
                    };
                    if !valid {
                        return Err(format!("分桶 sub_category「{sc}」与分类 category「{category}」不匹配"));
                    }
                    sc.to_string()
                }
                None => match category {
                    "base" => "base_politics_study".to_string(),
                    "duty" => "duty_practice".to_string(),
                    "bonus" => "bonus".to_string(),
                    "penalty" => "penalty".to_string(),
                    _ => "duty_practice".to_string(),
                },
            };
            // 与前端 member-points-drawer.vue 一致：base/penalty 归一化为负分，duty/bonus 归一化为正分
            let normalized_score = match category {
                "base" | "penalty" => -round_score(score.abs()),
                _ => round_score(score.abs()),
            };
            let status = args.get("status").and_then(|v| v.as_str()).unwrap_or("已认定");
            if !matches!(status, "已认定" | "待核实" | "未通过") {
                return Err(format!("非法的积分状态「{status}」，仅支持 已认定/待核实/未通过"));
            }
            let id = make_short_id("pt");
            let now_s = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let date = match args
                .get("date")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => parse_iso_date(raw)?.format("%Y-%m-%d").to_string(),
                None => Local::now().format("%Y-%m-%d").to_string(),
            };
            let mut row = json!({
                "id": id,
                "member_id": mid,
                "year": year,
                "date": date,
                "category": category,
                "sub_category": sub_category,
                "rule_label": args.get("rule_label").and_then(|v| v.as_str()).unwrap_or("MCP 录入积分项"),
                "content": args.get("content").and_then(|v| v.as_str()).unwrap_or(""),
                "score": normalized_score,
                "status": status,
                "created_at": now_s,
                "identity": "secretary"
            });
            if let Some(obj) = row.as_object_mut() {
                if let Some(rid) = args.get("rule_id").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    obj.insert("rule_id".to_string(), Value::String(rid.to_string()));
                }
                if let Some(note) = args.get("note").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    obj.insert("note".to_string(), Value::String(note.to_string()));
                }
            }
            ensure_array_field(payload, "point_records").push(row.clone());
            Ok(ToolExecutionOutcome {
                data: json!({ "created": true, "record": row }),
                mutated: true,
                summary: format!("录入「{mname}」{year} 年积分（{normalized_score:+} 分）"),
                snapshot_label: Some(format!("新增积分 {mname}")),
            })
        }
        "sync_drafts" => {
            // 与前端 src/utils/party-points.ts::buildPointDraftSuggestions 完全对齐：
            // 仅同步已开启模块对应的来源（三会一课考勤缺席 / 党费欠缴 / 志愿时长增量 20h=1分），使用相同 source_ref 防重
            let sync_meetings = eff.is_scope_enabled("ledger.meetings");
            let sync_fees = eff.is_scope_enabled("ledger.fees");
            let sync_volunteer = eff.is_scope_enabled("ledger.volunteer");
            let year_prefix = format!("{year}-");
            let range_start = format!("{year}-01-01");
            let range_end = format!("{year}-12-31");
            let today = Local::now().date_naive();
            let default_sync_date = if year == today.year() as i64 {
                today.format("%Y-%m-%d").to_string()
            } else {
                range_end.clone()
            };
            let now_s = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();

            let rules: Vec<Value> = payload
                .get("point_rules")
                .and_then(|v| v.as_array())
                .filter(|a| !a.is_empty())
                .cloned()
                .unwrap_or_else(default_point_rules);

            let meeting_rule = rules.iter().find(|r| {
                r.get("id").and_then(|v| v.as_str()) == Some("base-meeting-absent")
                    && r.get("enabled").and_then(|v| v.as_bool()) != Some(false)
            });
            let fee_rule = rules.iter().find(|r| {
                r.get("id").and_then(|v| v.as_str()) == Some("base-fee-late")
                    && r.get("enabled").and_then(|v| v.as_bool()) != Some(false)
            });
            let vol_rule = rules.iter().find(|r| {
                (r.get("calc_mode").and_then(|v| v.as_str()) == Some("hours_20")
                    || r.get("id").and_then(|v| v.as_str()) == Some("duty-volunteer-hours"))
                    && r.get("enabled").and_then(|v| v.as_bool()) != Some(false)
            });

            let att_unit = -meeting_rule
                .and_then(|r| r.get("default_score").and_then(|v| v.as_f64()))
                .unwrap_or(-1.0)
                .abs();
            let att_label = meeting_rule
                .and_then(|r| r.get("label").and_then(|v| v.as_str()))
                .unwrap_or("缺席「三会一课」/ 主题党日")
                .to_string();

            let fee_unit = -fee_rule
                .and_then(|r| r.get("default_score").and_then(|v| v.as_f64()))
                .unwrap_or(-3.0)
                .abs();
            let fee_label = fee_rule
                .and_then(|r| r.get("label").and_then(|v| v.as_str()))
                .unwrap_or("无故迟交党费")
                .to_string();

            let vol_unit_per_20h = vol_rule
                .and_then(|r| r.get("default_score").and_then(|v| v.as_f64()))
                .unwrap_or(1.0)
                .abs();
            let vol_label = vol_rule
                .and_then(|r| r.get("label").and_then(|v| v.as_str()))
                .map(String::from)
                .unwrap_or_else(|| format!("志愿服务时长换算（每 20h = {vol_unit_per_20h} 分）"));

            let member_ids: HashSet<String> = members_snapshot
                .iter()
                .filter_map(|m| m.get("id").and_then(|v| v.as_str()).map(String::from))
                .collect();

            // 展开当年台历事件以匹配重复会议考勤
            let cal_events = payload
                .get("cal_events")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut event_map: HashMap<String, (String, String)> = HashMap::new();
            for ev in &cal_events {
                if let Some(eid) = ev.get("id").and_then(|v| v.as_str()) {
                    let dt = ev.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let ttl = ev.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    event_map.insert(eid.to_string(), (dt, ttl));
                }
            }
            for occ in expand_calendar_events(&cal_events, &range_start, &range_end) {
                if let Some(eid) = occ.get("id").and_then(|v| v.as_str()) {
                    let dt = occ.get("date").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let ttl = occ.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    event_map.insert(eid.to_string(), (dt, ttl));
                }
            }

            let attendance = payload
                .get("attendance")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let fee_records = payload
                .get("fee_records")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let vols = payload
                .get("volunteer_activities")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();

            let mut vol_stats: HashMap<String, (f64, usize)> = HashMap::new();
            for v in &vols {
                if v.get("status").and_then(|x| x.as_str()) != Some("已认定") {
                    continue;
                }
                if !v
                    .get("date")
                    .and_then(|x| x.as_str())
                    .is_some_and(|d| d.starts_with(&year_prefix))
                {
                    continue;
                }
                if let Some(parts) = v.get("participants").and_then(|x| x.as_array()) {
                    for p in parts {
                        if let Some(mid) = p.get("member_id").and_then(|x| x.as_str()) {
                            if !member_ids.contains(mid) {
                                continue;
                            }
                            let h = p.get("hours").and_then(|x| x.as_f64()).unwrap_or(0.0);
                            if h > 0.0 && h.is_finite() {
                                let entry = vol_stats.entry(mid.to_string()).or_insert((0.0, 0));
                                entry.0 = round_score(entry.0 + h);
                                entry.1 += 1;
                            }
                        }
                    }
                }
            }

            let pts = ensure_array_field(payload, "point_records");
            let mut existing_refs: HashSet<String> = pts
                .iter()
                .filter_map(|r| r.get("source_ref").and_then(|v| v.as_str()).map(String::from))
                .collect();

            let mut att_added = 0usize;
            let mut fee_added = 0usize;
            let mut vol_added = 0usize;

            // 1. 考勤未到会（仅当三会一课与考勤模块开启时同步）
            if sync_meetings {
                for att in &attendance {
                    if att.get("status").and_then(|v| v.as_str()) != Some("未到会") {
                        continue;
                    }
                    let Some(mid) = att.get("member_id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let Some(eid) = att.get("event_id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if !member_ids.contains(mid) {
                        continue;
                    }
                    let ev_info = event_map.get(eid).cloned().or_else(|| {
                        let (base_id, occ_date) = parse_occurrence_id(eid)?;
                        let (_, title) = event_map.get(base_id)?;
                        Some((occ_date.to_string(), title.clone()))
                    });
                    let Some((ev_date, ev_title)) = ev_info else {
                        continue;
                    };
                    if !ev_date.starts_with(&year_prefix) {
                        continue;
                    }
                    let sref = format!("sync:att:{year}:{mid}:{eid}");
                    if !existing_refs.insert(sref.clone()) {
                        continue;
                    }
                    pts.push(json!({
                        "id": make_short_id("pt"),
                        "member_id": mid,
                        "year": year,
                        "date": ev_date,
                        "category": "base",
                        "sub_category": "base_discipline_meeting",
                        "rule_id": "base-meeting-absent",
                        "rule_label": att_label,
                        "content": format!("考勤同步：{ev_date} 未到会「{ev_title}」"),
                        "score": round_score(att_unit),
                        "status": "待核实",
                        "source_ref": sref,
                        "calc_meta": { "count": 1, "base_score": round_score(att_unit) },
                        "created_at": now_s,
                        "identity": "secretary"
                    }));
                    att_added += 1;
                }
            }

            // 2. 党费欠缴（仅当党费收缴模块开启时同步）
            if sync_fees {
                for fee in &fee_records {
                    if fee.get("status").and_then(|v| v.as_str()) != Some("欠缴") {
                        continue;
                    }
                    let Some(mid) = fee.get("member_id").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    let Some(ym) = fee.get("year_month").and_then(|v| v.as_str()) else {
                        continue;
                    };
                    if !member_ids.contains(mid) || !ym.starts_with(&year_prefix) {
                        continue;
                    }
                    let sref = format!("sync:fee:{year}:{mid}:{ym}");
                    if !existing_refs.insert(sref.clone()) {
                        continue;
                    }
                    pts.push(json!({
                        "id": make_short_id("pt"),
                        "member_id": mid,
                        "year": year,
                        "date": format!("{ym}-28"),
                        "category": "base",
                        "sub_category": "base_discipline_fee",
                        "rule_id": "base-fee-late",
                        "rule_label": fee_label,
                        "content": format!("党费同步：{ym} 党费欠缴"),
                        "score": round_score(fee_unit),
                        "status": "待核实",
                        "source_ref": sref,
                        "calc_meta": { "count": 1, "base_score": round_score(fee_unit) },
                        "created_at": now_s,
                        "identity": "secretary"
                    }));
                    fee_added += 1;
                }
            }

            // 3. 志愿时长增量同步（仅当志愿服务模块开启时同步，20h = unit_per_20h，默认 1 分）
            if sync_volunteer {
                for (mid, (total_hrs, act_cnt)) in vol_stats {
                    if total_hrs <= 0.0 {
                        continue;
                    }
                    let legacy_ref = format!("vol-sync::{year}::{mid}");
                    if existing_refs.contains(&legacy_ref) {
                        continue;
                    }
                    let vol_prefix = format!("sync:vol:{year}:{mid}");
                    let prev_synced_hours: f64 = round_score(
                        pts.iter()
                            .filter(|r| {
                                r.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str())
                                    && r.get("status").and_then(|v| v.as_str()) != Some("未通过")
                                    && r.get("source_ref")
                                        .and_then(|v| v.as_str())
                                        .is_some_and(|sr| sr.starts_with(&vol_prefix))
                            })
                            .map(|r| {
                                r.get("calc_meta")
                                    .and_then(|cm| cm.get("hours"))
                                    .and_then(|v| v.as_f64())
                                    .unwrap_or(0.0)
                            })
                            .sum(),
                    );
                    let delta_hours = round_score(total_hrs - prev_synced_hours);
                    if delta_hours <= 0.0 {
                        continue;
                    }
                    let score = round_score((delta_hours / 20.0) * vol_unit_per_20h);
                    if score <= 0.0 {
                        continue;
                    }
                    let sref = format!("sync:vol:{year}:{mid}:{total_hrs}");
                    if !existing_refs.insert(sref.clone()) {
                        continue;
                    }
                    let content = if prev_synced_hours > 0.0 {
                        format!("志愿台账增量同步：本年新增 {delta_hours} 小时（累计 {total_hrs} 小时 / {act_cnt} 场）")
                    } else {
                        format!("志愿台账同步：{year} 年度已认定 {act_cnt} 场活动，累计 {total_hrs} 小时")
                    };
                    pts.push(json!({
                        "id": make_short_id("pt"),
                        "member_id": mid,
                        "year": year,
                        "date": default_sync_date,
                        "category": "duty",
                        "sub_category": "duty_volunteer",
                        "rule_id": "duty-volunteer-hours",
                        "rule_label": vol_label,
                        "content": content,
                        "score": score,
                        "status": "待核实",
                        "source_ref": sref,
                        "calc_meta": { "hours": delta_hours, "base_score": vol_unit_per_20h },
                        "created_at": now_s,
                        "identity": "secretary"
                    }));
                    vol_added += 1;
                }
            }

            let added = att_added + fee_added + vol_added;
            Ok(ToolExecutionOutcome {
                data: json!({
                    "year": year,
                    "drafts_created": added,
                    "breakdown": {
                        "attendance": att_added,
                        "fee": fee_added,
                        "volunteer": vol_added
                    }
                }),
                mutated: added > 0,
                summary: format!(
                    "同步生成 {year} 年待核实积分草稿 {added} 条（考勤 {att_added} / 党费 {fee_added} / 志愿 {vol_added}）"
                ),
                snapshot_label: if added > 0 { Some(format!("同步积分草稿 {year}")) } else { None },
            })
        }
        other => Err(format!("不支持的积分 action: {other}")),
    }
}

fn tool_get_development_progress(
    args: &Value,
    payload: &Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let stages = payload.get("dev_stages").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let stage_map: HashMap<&str, &Value> = stages
        .iter()
        .filter_map(|s| Some((s.get("member_id")?.as_str()?, s)))
        .collect();

    let name_q = args.get("member_name").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());
    let stage_q = args.get("stage").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty());

    if strict_zero_pii && name_q.is_some() {
        return Err("隐私保护已开启：按成员姓名查个人发展档案需先在「设置 → MCP」关闭隐私保护（不传 member_name 可查全支部五阶段聚合进度）".to_string());
    }

    let today = Local::now().date_naive();
    let today_s = today.format("%Y-%m-%d").to_string();
    let in_30d = (today + Duration::days(30)).format("%Y-%m-%d").to_string();

    if strict_zero_pii {
        let mut stage_stats: HashMap<&str, (usize, usize, usize, usize)> = HashMap::new();
        let mut probation_due_30d = 0usize;
        for st in DEV_STAGE_ORDER {
            stage_stats.insert(st, (0, 0, 0, 0));
        }
        for m in members.iter().filter(|m| is_member_active(m)) {
            let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let ds = stage_map.get(mid).copied();
            let cur_stage = ds
                .and_then(|s| s.get("stage"))
                .and_then(|v| v.as_str())
                .or_else(|| m.get("type").and_then(|v| v.as_str()))
                .unwrap_or("申请人");
            if let Some(sq) = stage_q {
                if cur_stage != sq {
                    continue;
                }
            }
            if cur_stage == "预备党员" {
                let full = m.get("full_date").and_then(|v| v.as_str()).unwrap_or("");
                if !full.is_empty() && full >= today_s.as_str() && full <= in_30d.as_str() {
                    probation_due_30d += 1;
                }
            }
            let mats = ds
                .and_then(|s| s.get("materials"))
                .and_then(|v| v.as_array())
                .map(|a| a.as_slice())
                .unwrap_or(&[]);
            let mut archived = 0usize;
            let mut total = 0usize;
            for node in DEV_NODES.iter().filter(|n| n.stage == cur_stage) {
                for expected in node.materials {
                    total += 1;
                    if find_matched_material(mats, node.no, expected)
                        .and_then(|x| x.get("status"))
                        .and_then(|v| v.as_str())
                        == Some("已归档")
                    {
                        archived += 1;
                    }
                }
            }
            if let Some(entry) = stage_stats.get_mut(cur_stage) {
                entry.0 += 1;
                entry.1 += archived;
                entry.2 += total;
                if total > 0 && archived == total {
                    entry.3 += 1;
                }
            }
        }
        let funnel: Vec<Value> = DEV_STAGE_ORDER
            .iter()
            .filter(|st| stage_q.is_none_or(|sq| sq == **st))
            .map(|st| {
                let (cnt, arch, tot, full_cnt) = stage_stats.get(st).copied().unwrap_or((0, 0, 0, 0));
                let rate = if tot == 0 { 1.0 } else { ((arch as f64 / tot as f64) * 1000.0).round() / 1000.0 };
                json!({
                    "stage": st,
                    "member_count": cnt,
                    "fully_archived_members": full_cnt,
                    "archived_materials": arch,
                    "total_expected_materials": tot,
                    "material_completion_rate": rate
                })
            })
            .collect();
        return Ok(ToolExecutionOutcome {
            data: json!({
                "privacy_protected": true,
                "probation_due_within_30_days": probation_due_30d,
                "stages_summary": funnel
            }),
            mutated: false,
            summary: "查询党员发展 25 步五阶段聚合进度（隐私保护模式）".to_string(),
            snapshot_label: None,
        });
    }

    let mut rows = Vec::new();
    for m in members.iter().filter(|m| is_member_active(m)) {
        if let Some(q) = name_q {
            let hit = find_member_by_name_or_id(members, q);
            if hit.and_then(|h| h.get("id")) != m.get("id") {
                continue;
            }
        }
        let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let ds = stage_map.get(mid).copied();
        let cur_stage = ds
            .and_then(|s| s.get("stage"))
            .and_then(|v| v.as_str())
            .or_else(|| m.get("type").and_then(|v| v.as_str()))
            .unwrap_or("申请人");
        if let Some(sq) = stage_q {
            if cur_stage != sq {
                continue;
            }
        }
        let mats = ds
            .and_then(|s| s.get("materials"))
            .and_then(|v| v.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]);
        let mut missing_materials = Vec::new();
        let mut archived_count = 0usize;
        let mut total_stage_mats = 0usize;
        for node in DEV_NODES.iter().filter(|n| n.stage == cur_stage) {
            for expected in node.materials {
                total_stage_mats += 1;
                let st = find_matched_material(mats, node.no, expected)
                    .and_then(|x| x.get("status"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("未开始");
                if st == "已归档" {
                    archived_count += 1;
                } else {
                    missing_materials.push(format!("[节点{}] {}", node.no, expected));
                }
            }
        }
        rows.push(json!({
            "member_id": mid,
            "name": m.get("name"),
            "stage": cur_stage,
            "stage_date": ds.and_then(|s| s.get("stage_date")).cloned().unwrap_or(json!("")),
            "next_due": ds.and_then(|s| s.get("next_due")).cloned().unwrap_or(Value::Null),
            "key_dates": m
                .get("key_dates")
                .filter(|v| v.is_object())
                .or_else(|| ds.and_then(|s| s.get("key_dates")).filter(|v| v.is_object()))
                .cloned()
                .unwrap_or(json!({})),
            "next_node": compute_next_dev_node(cur_stage, mats),
            "stage_archived_count": archived_count,
            "stage_total_materials": total_stage_mats,
            "missing_materials": missing_materials
        }));
    }

    Ok(ToolExecutionOutcome {
        data: json!({ "privacy_protected": false, "count": rows.len(), "items": rows }),
        mutated: false,
        summary: format!("查询 25 步发展台账进度（{} 人）", rows.len()),
        snapshot_label: None,
    })
}

fn tool_update_development_stage(args: &Value, payload: &mut Value) -> Result<ToolExecutionOutcome, String> {
    let q = args
        .get("member_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "member_name 不能为空".to_string())?;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(action, "move_stage" | "update_key_dates" | "archive_materials") {
        return Err(format!(
            "不支持的发展台账 action「{action}」，仅支持 move_stage / archive_materials / update_key_dates"
        ));
    }
    let today_s = Local::now().format("%Y-%m-%d").to_string();

    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let m = find_member_by_name_or_id(&members_snapshot, q)
        .ok_or_else(|| format!("未找到成员：{q}"))?;
    let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(q).to_string();
    let cur_type = m.get("type").and_then(|v| v.as_str()).unwrap_or("申请人").to_string();

    if action == "move_stage" {
        let target_stage = args
            .get("target_stage")
            .and_then(|v| v.as_str())
            .filter(|s| DEV_STAGE_ORDER.contains(s))
            .ok_or_else(|| "target_stage 必须为五阶段之一".to_string())?;
        let mut next_due_val: Option<String> = None;
        let members = ensure_array_field(payload, "members");
        if let Some(mrow) = members
            .iter_mut()
            .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(mid.as_str()))
        {
            if let Some(obj) = mrow.as_object_mut() {
                obj.insert("type".to_string(), Value::String(target_stage.to_string()));
                if !obj.get("key_dates").is_some_and(|v| v.is_object()) {
                    obj.insert("key_dates".to_string(), json!({}));
                }
                if matches!(target_stage, "申请人" | "入党积极分子" | "发展对象") {
                    obj.insert("join_date".to_string(), Value::String(String::new()));
                    obj.insert("full_date".to_string(), Value::String(String::new()));
                    if let Some(kd) = obj.get_mut("key_dates").and_then(|v| v.as_object_mut()) {
                        kd.remove("probation_end");
                        if target_stage == "申请人" {
                            kd.entry("applied_at".to_string())
                                .or_insert_with(|| Value::String(today_s.clone()));
                        } else if target_stage == "入党积极分子" {
                            kd.entry("active_since".to_string())
                                .or_insert_with(|| Value::String(today_s.clone()));
                        }
                    }
                } else if target_stage == "预备党员" {
                    let cur_join = obj
                        .get("join_date")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    let join_date = if cur_join.is_empty() { today_s.clone() } else { cur_join };
                    obj.insert("join_date".to_string(), Value::String(join_date.clone()));
                    if let Ok(jd) = parse_iso_date(&join_date) {
                        if let Some(next_y) = safe_ymd(jd.year() + 1, jd.month(), jd.day()) {
                            let full_d = next_y.format("%Y-%m-%d").to_string();
                            obj.insert("full_date".to_string(), Value::String(full_d.clone()));
                            next_due_val = Some(full_d.clone());
                            if let Some(kd) = obj.get_mut("key_dates").and_then(|v| v.as_object_mut()) {
                                kd.insert("accepted_at".to_string(), Value::String(join_date));
                                kd.insert("probation_end".to_string(), Value::String(full_d));
                            }
                        }
                    }
                } else if target_stage == "正式党员" {
                    let cur_full = obj.get("full_date").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                    let final_full = if cur_full.is_empty() || cur_full.as_str() > today_s.as_str() {
                        today_s.clone()
                    } else {
                        cur_full
                    };
                    obj.insert("full_date".to_string(), Value::String(final_full.clone()));
                    let cur_join = obj.get("join_date").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
                    if cur_join.is_empty() {
                        if let Ok(fd) = parse_iso_date(&final_full) {
                            if let Some(prev_y) = safe_ymd(fd.year() - 1, fd.month(), fd.day()) {
                                let backfilled_join = prev_y.format("%Y-%m-%d").to_string();
                                obj.insert("join_date".to_string(), Value::String(backfilled_join.clone()));
                                if let Some(kd) = obj.get_mut("key_dates").and_then(|v| v.as_object_mut()) {
                                    kd.entry("accepted_at".to_string())
                                        .or_insert_with(|| Value::String(backfilled_join));
                                }
                            }
                        }
                    }
                    if let Some(kd) = obj.get_mut("key_dates").and_then(|v| v.as_object_mut()) {
                        kd.insert("probation_end".to_string(), Value::String(final_full));
                    }
                }
            }
        }
        let stages = ensure_array_field(payload, "dev_stages");
        let existing_pos = stages
            .iter()
            .position(|s| s.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str()));
        let mut mats = existing_pos
            .and_then(|i| stages[i].get("materials").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default();
        let mut timeline = existing_pos
            .and_then(|i| stages[i].get("timeline").and_then(|v| v.as_array()).cloned())
            .unwrap_or_default();
        for node in DEV_NODES.iter().filter(|n| n.stage == target_stage) {
            for m_name in node.materials {
                if find_matched_material(&mats, node.no, m_name).is_none() {
                    mats.push(json!({ "no": node.no, "name": m_name, "status": "未开始", "date": "" }));
                }
            }
        }
        timeline.push(json!({ "node": format!("确定为{target_stage}"), "date": today_s, "note": "MCP 阶段流转" }));
        let next_node = compute_next_dev_node(target_stage, &mats);
        let mut next_row = json!({
            "member_id": mid,
            "stage": target_stage,
            "stage_date": today_s,
            "next_node": next_node,
            "materials": mats,
            "timeline": timeline,
            "identity": "secretary"
        });
        if let Some(nd) = next_due_val {
            if let Some(obj) = next_row.as_object_mut() {
                obj.insert("next_due".to_string(), Value::String(nd));
            }
        }
        if let Some(i) = existing_pos {
            stages[i] = next_row;
        } else {
            stages.push(next_row);
        }
        return Ok(ToolExecutionOutcome {
            data: json!({ "member_id": mid, "name": mname, "stage": target_stage, "next_node": next_node }),
            mutated: true,
            summary: format!("将「{mname}」流转至「{target_stage}」阶段"),
            snapshot_label: Some(format!("阶段流转 {mname}")),
        });
    }

    if action == "update_key_dates" {
        let kd_patch = args
            .get("key_dates")
            .and_then(|v| v.as_object())
            .ok_or_else(|| "update_key_dates 时 key_dates 对象不能为空".to_string())?;
        // 统一写入前端规范字段 members[*].key_dates（同时兼容历史 MCP 别名键名）
        let key_mappings: &[(&str, &str)] = &[
            ("applied_at", "applied_at"),
            ("application_date", "applied_at"),
            ("active_since", "active_since"),
            ("activist_date", "active_since"),
            ("probation_end", "probation_end"),
            ("accepted_at", "accepted_at"),
            ("join_date", "accepted_at"),
            ("enrolled_at", "enrolled_at"),
            ("next_review", "next_review"),
            ("target_date", "next_review"),
        ];
        let mut validated: HashMap<String, String> = HashMap::new();
        for (in_key, canonical_key) in key_mappings {
            if let Some(raw) = kd_patch.get(*in_key).and_then(|v| v.as_str()) {
                let t = raw.trim();
                if t.is_empty() {
                    validated.insert((*canonical_key).to_string(), String::new());
                } else {
                    let iso = parse_iso_date(t)?.format("%Y-%m-%d").to_string();
                    validated.insert((*canonical_key).to_string(), iso);
                }
            }
        }
        if validated.is_empty() {
            return Err("key_dates 未提供任何有效日期字段".to_string());
        }
        let mut kd_snap = json!({});
        let members = ensure_array_field(payload, "members");
        if let Some(mrow) = members
            .iter_mut()
            .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(mid.as_str()))
        {
            if let Some(mobj) = mrow.as_object_mut() {
                if !mobj.get("key_dates").is_some_and(|v| v.is_object()) {
                    mobj.insert("key_dates".to_string(), json!({}));
                }
                if let Some(map) = mobj.get_mut("key_dates").and_then(|v| v.as_object_mut()) {
                    for (k, v) in &validated {
                        if v.is_empty() {
                            map.remove(k);
                        } else {
                            map.insert(k.clone(), Value::String(v.clone()));
                        }
                    }
                }
                if let Some(acc) = validated.get("accepted_at") {
                    mobj.insert("join_date".to_string(), Value::String(acc.clone()));
                }
                if let Some(pe) = validated.get("probation_end") {
                    mobj.insert("full_date".to_string(), Value::String(pe.clone()));
                }
                if validated.contains_key("accepted_at") || validated.contains_key("probation_end") {
                    normalize_member_party_dates(mobj, &today_s);
                }
                kd_snap = mobj.get("key_dates").cloned().unwrap_or(json!({}));
            }
        }
        if let Some(pe) = validated.get("probation_end").filter(|s| !s.is_empty()) {
            let stages = ensure_array_field(payload, "dev_stages");
            if let Some(ds) = stages
                .iter_mut()
                .find(|s| s.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str()))
            {
                if let Some(sobj) = ds.as_object_mut() {
                    sobj.insert("next_due".to_string(), Value::String(pe.clone()));
                }
            }
        }
        return Ok(ToolExecutionOutcome {
            data: json!({ "member_id": mid, "name": mname, "key_dates": kd_snap }),
            mutated: true,
            summary: format!("更新「{mname}」党员发展关键节点日期"),
            snapshot_label: Some(format!("更新发展关键日期 {mname}")),
        });
    }

    // archive_materials
    let archive_date = args.get("archive_date").and_then(|v| v.as_str()).unwrap_or("").trim();
    if !archive_date.is_empty() {
        parse_iso_date(archive_date).map_err(|_| "archive_date 必须为合法的 YYYY-MM-DD 格式".to_string())?;
    }
    let target_stage = args.get("archive_stage").and_then(|v| v.as_str());
    let explicit_names: Vec<String> = args
        .get("material_names")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();

    let stages = ensure_array_field(payload, "dev_stages");
    let pos = stages
        .iter()
        .position(|s| s.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str()));
    let mut row = pos
        .map(|i| stages[i].clone())
        .unwrap_or_else(|| json!({ "member_id": mid, "stage": cur_type, "stage_date": today_s, "materials": [], "timeline": [], "identity": "secretary" }));
    let cur_stage = row.get("stage").and_then(|v| v.as_str()).unwrap_or(&cur_type).to_string();
    let mut mats = row
        .get("materials")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    let mut archived_cnt = 0usize;

    let stage_to_archive = target_stage.unwrap_or(cur_stage.as_str());
    if explicit_names.is_empty() {
        for node in DEV_NODES.iter().filter(|n| n.stage == stage_to_archive) {
            for m_name in node.materials {
                if let Some(idx) = mats.iter().position(|item| {
                    find_matched_material(std::slice::from_ref(item), node.no, m_name).is_some()
                }) {
                    if let Some(obj) = mats[idx].as_object_mut() {
                        obj.insert("status".to_string(), Value::String("已归档".to_string()));
                        obj.insert("date".to_string(), Value::String(archive_date.to_string()));
                    }
                } else {
                    mats.push(json!({ "no": node.no, "name": m_name, "status": "已归档", "date": archive_date }));
                }
                archived_cnt += 1;
            }
        }
    } else {
        for wanted in &explicit_names {
            let matched_node = DEV_NODES
                .iter()
                .find(|n| n.materials.iter().any(|mn| mn.contains(wanted.as_str()) || wanted.contains(*mn)));
            let node_no = matched_node.map(|n| n.no).unwrap_or("0");
            if let Some(idx) = mats.iter().position(|item| {
                item.get("name")
                    .and_then(|v| v.as_str())
                    .is_some_and(|s| s.contains(wanted.as_str()) || wanted.contains(s))
            }) {
                if let Some(obj) = mats[idx].as_object_mut() {
                    obj.insert("status".to_string(), Value::String("已归档".to_string()));
                    obj.insert("date".to_string(), Value::String(archive_date.to_string()));
                }
            } else {
                mats.push(json!({ "no": node_no, "name": wanted, "status": "已归档", "date": archive_date }));
            }
            archived_cnt += 1;
        }
    }

    let next_node = compute_next_dev_node(&cur_stage, &mats);
    if let Some(obj) = row.as_object_mut() {
        obj.insert("materials".to_string(), Value::Array(mats));
        obj.insert("next_node".to_string(), Value::String(next_node.clone()));
    }
    if let Some(i) = pos {
        stages[i] = row;
    } else {
        stages.push(row);
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "member_id": mid,
            "name": mname,
            "archived_count": archived_cnt,
            "next_node": next_node
        }),
        mutated: archived_cnt > 0,
        summary: format!("归档「{mname}」发展材料 {archived_cnt} 项"),
        snapshot_label: Some(format!("归档发展材料 {mname}")),
    })
}

fn tool_manage_talks(
    args: &Value,
    payload: &mut Value,
    strict_zero_pii: bool,
    allow_sensitive_pii: bool,
    allow_write: bool,
) -> Result<ToolExecutionOutcome, String> {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if !matches!(action, "coverage" | "query" | "create" | "update") {
        return Err(format!(
            "不支持的谈心谈话 action「{action}」，仅支持 coverage / query / create / update"
        ));
    }
    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if action == "coverage" {
        let year = args.get("year").and_then(|v| v.as_i64()).unwrap_or(Local::now().year() as i64);
        if !(1949..=2100).contains(&year) {
            return Err(format!("非法年份: {year}"));
        }
        let year_prefix = format!("{year}-");
        // 与前端谈心谈话页统计口径一致：仅统计在册正式党员 + 预备党员
        let party_ids: HashSet<&str> = members_snapshot
            .iter()
            .filter(|m| is_member_active(m))
            .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
            .filter_map(|m| m.get("id").and_then(|v| v.as_str()))
            .collect();
        let talks = payload.get("talks").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let mut talked: HashSet<&str> = HashSet::new();
        let mut talk_count = 0usize;
        for t in talks {
            if t.get("date").and_then(|v| v.as_str()).is_some_and(|d| d.starts_with(&year_prefix)) {
                talk_count += 1;
                if let Some(mids) = t.get("member_ids").and_then(|v| v.as_array()) {
                    for id in mids.iter().filter_map(|v| v.as_str()) {
                        if party_ids.contains(id) {
                            talked.insert(id);
                        }
                    }
                }
            }
        }
        let gap = party_ids.len().saturating_sub(talked.len());
        let rate = if party_ids.is_empty() { 1.0 } else { ((talked.len() as f64 / party_ids.len() as f64) * 1000.0).round() / 1000.0 };
        let mut out = json!({
            "privacy_protected": strict_zero_pii,
            "year": year,
            "talk_records_count": talk_count,
            "party_members": party_ids.len(),
            "active_members": party_ids.len(),
            "covered_count": talked.len(),
            "uncovered_gap_count": gap,
            "coverage_rate": rate
        });
        if !strict_zero_pii {
            let uncovered_names: Vec<String> = members_snapshot
                .iter()
                .filter(|m| is_member_active(m))
                .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
                .filter(|m| m.get("id").and_then(|v| v.as_str()).is_some_and(|id| !talked.contains(id)))
                .filter_map(|m| m.get("name").and_then(|v| v.as_str()).map(String::from))
                .collect();
            out.as_object_mut().unwrap().insert("uncovered_names".to_string(), json!(uncovered_names));
        }
        return Ok(ToolExecutionOutcome {
            data: out,
            mutated: false,
            summary: format!("查询 {year} 年度谈心谈话覆盖率（{}/{}）", talked.len(), party_ids.len()),
            snapshot_label: None,
        });
    }

    if strict_zero_pii {
        return Err("隐私保护已开启：查看或编辑谈心谈话正文需先关闭隐私保护（可使用 action=\"coverage\" 查年度聚合覆盖率）".to_string());
    }
    if !matches!(action, "query" | "coverage") && !allow_write {
        return Err("当前为只读模式：禁止录入或编辑谈心谈话记录".to_string());
    }

    if action == "update" {
        let tid = args
            .get("id")
            .and_then(|v| v.as_str())
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "update 时 id 不能为空".to_string())?;
        let talks = ensure_array_field(payload, "talks");
        let target = talks
            .iter_mut()
            .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(tid))
            .ok_or_else(|| format!("未找到谈话记录: {tid}"))?;
        if let Some(obj) = target.as_object_mut() {
            if let Some(d) = args.get("date").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                obj.insert("date".to_string(), Value::String(parse_iso_date(d)?.format("%Y-%m-%d").to_string()));
            }
            for (arg_k, field_k) in [
                ("talk_type", "type"),
                ("location", "location"),
                ("initiator", "initiator"),
                ("recorder", "recorder"),
                ("content", "content"),
                ("follow_up", "follow_up"),
            ] {
                if let Some(v) = args.get(arg_k).and_then(|x| x.as_str()) {
                    obj.insert(field_k.to_string(), Value::String(v.to_string()));
                }
            }
        }
        let snap = target.clone();
        return Ok(ToolExecutionOutcome {
            data: json!({ "updated": true, "talk": snap }),
            mutated: true,
            summary: format!("更新谈心谈话记录 {tid}"),
            snapshot_label: Some(format!("更新谈话 {tid}")),
        });
    }

    if action == "query" {
        let year = args.get("year").and_then(|v| v.as_i64());
        let requested_names: Vec<String> = args
            .get("member_names")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let mut filter_ids: HashSet<String> = HashSet::new();
        let mut unmatched_names: Vec<String> = Vec::new();
        for q in &requested_names {
            if let Some(mid) = find_member_by_name_or_id(&members_snapshot, q)
                .and_then(|m| m.get("id").and_then(|v| v.as_str()))
            {
                filter_ids.insert(mid.to_string());
            } else {
                unmatched_names.push(q.clone());
            }
        }
        if !requested_names.is_empty() && filter_ids.is_empty() {
            return Ok(ToolExecutionOutcome {
                data: json!({ "count": 0, "talks": [], "unmatched_names": unmatched_names }),
                mutated: false,
                summary: "查询谈心谈话记录（0 条，未匹配到指定成员）".to_string(),
                snapshot_label: None,
            });
        }
        let id_to_name: HashMap<&str, &str> = members_snapshot
            .iter()
            .filter_map(|m| Some((m.get("id")?.as_str()?, m.get("name")?.as_str()?)))
            .collect();

        let talks = payload.get("talks").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let items: Vec<Value> = talks
            .iter()
            .filter(|t| {
                year.is_none_or(|y| {
                    t.get("date")
                        .and_then(|v| v.as_str())
                        .is_some_and(|d| d.starts_with(&format!("{y}-")))
                })
            })
            .filter(|t| {
                filter_ids.is_empty()
                    || t.get("member_ids")
                        .and_then(|v| v.as_array())
                        .is_some_and(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str())
                                .any(|id| filter_ids.contains(id))
                        })
            })
            .map(|t| {
                let names: Vec<String> = t
                    .get("member_ids")
                    .and_then(|v| v.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str())
                            .map(|id| id_to_name.get(id).copied().unwrap_or(id).to_string())
                            .collect()
                    })
                    .unwrap_or_default();
                let scrub = |raw: &str| -> String {
                    if allow_sensitive_pii {
                        raw.to_string()
                    } else {
                        scrub_sensitive_numbers(raw)
                    }
                };
                let content = scrub(t.get("content").and_then(|v| v.as_str()).unwrap_or(""));
                let follow_up = scrub(t.get("follow_up").and_then(|v| v.as_str()).unwrap_or(""));
                let location = scrub(t.get("location").and_then(|v| v.as_str()).unwrap_or(""));
                json!({
                    "id": t.get("id"),
                    "date": t.get("date"),
                    "type": t.get("type"),
                    "location": location,
                    "member_names": names,
                    "initiator": t.get("initiator"),
                    "recorder": t.get("recorder"),
                    "content": content,
                    "follow_up": follow_up
                })
            })
            .collect();
        return Ok(ToolExecutionOutcome {
            data: json!({
                "count": items.len(),
                "talks": items,
                "unmatched_names": unmatched_names
            }),
            mutated: false,
            summary: format!("查询谈心谈话记录（{} 条）", items.len()),
            snapshot_label: None,
        });
    }

    // create
    let content = args
        .get("content")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "谈话正文 content 不能为空".to_string())?;
    let date = match args
        .get("date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_iso_date(raw)?.format("%Y-%m-%d").to_string(),
        None => Local::now().format("%Y-%m-%d").to_string(),
    };
    let raw_names: Vec<String> = args
        .get("member_names")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default();
    let mut member_ids = Vec::new();
    let mut unmatched = Vec::new();
    for rn in raw_names {
        if let Some(m) = find_member_by_name_or_id(&members_snapshot, &rn) {
            if let Some(id) = m.get("id").and_then(|v| v.as_str()) {
                member_ids.push(id.to_string());
            }
        } else {
            unmatched.push(rn);
        }
    }
    if member_ids.is_empty() {
        return Err("未能匹配到有效的谈话对象 member_names".to_string());
    }
    let id = make_short_id("tk");
    let row = json!({
        "id": id,
        "date": date,
        "location": args.get("location").and_then(|v| v.as_str()).unwrap_or(""),
        "type": args.get("talk_type").and_then(|v| v.as_str()).unwrap_or("常规谈心"),
        "member_ids": member_ids,
        "initiator": args.get("initiator").and_then(|v| v.as_str()).unwrap_or(""),
        "recorder": args.get("recorder").and_then(|v| v.as_str()).unwrap_or(""),
        "content": content,
        "follow_up": args.get("follow_up").and_then(|v| v.as_str()).unwrap_or(""),
        "identity": "secretary"
    });
    ensure_array_field(payload, "talks").push(row.clone());
    Ok(ToolExecutionOutcome {
        data: json!({ "created": true, "talk": row, "unmatched_names": unmatched }),
        mutated: true,
        summary: format!("录入谈心谈话记录（{date}，对象 {} 人）", member_ids.len()),
        snapshot_label: Some(format!("录入谈话 {date}")),
    })
}

fn scrub_transfer_record(rec: &Value, allow_sensitive_pii: bool) -> Value {
    if allow_sensitive_pii {
        return rec.clone();
    }
    scrub_json_sensitive_numbers(rec)
}

fn tool_manage_transfers(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let strict_zero_pii = policy.strict_zero_pii;
    let allow_sensitive_pii = policy.allow_sensitive_pii;
    let allow_write = policy.allow_write;
    let eff = policy.eff_modules;
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("query");
    let today_s = Local::now().format("%Y-%m-%d").to_string();
    let now_s = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let members_snapshot = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if action != "query" && !allow_write {
        return Err("当前为只读模式：禁止修改组织关系转接记录".to_string());
    }
    if strict_zero_pii && action != "query" {
        return Err("隐私保护已开启：办理个人组织关系转接需先关闭隐私保护（可使用 action=\"query\" 查看各方向在办汇总）".to_string());
    }

    match action {
        "query" => {
            let dir = args.get("direction").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());
            let raw_list: Vec<&Value> = payload
                .get("transfer_records")
                .and_then(|v| v.as_array())
                .map(|a| {
                    a.iter()
                        .filter(|r| dir.is_none_or(|d| r.get("direction").and_then(|v| v.as_str()) == Some(d)))
                        .collect()
                })
                .unwrap_or_default();
            if strict_zero_pii {
                let mut by_dir_status: HashMap<String, usize> = HashMap::new();
                for r in &raw_list {
                    let d = r.get("direction").and_then(|v| v.as_str()).unwrap_or("other");
                    let st = r.get("status").and_then(|v| v.as_str()).unwrap_or("未知");
                    *by_dir_status.entry(format!("{d}:{st}")).or_insert(0) += 1;
                }
                return Ok(ToolExecutionOutcome {
                    data: json!({
                        "privacy_protected": true,
                        "total_count": raw_list.len(),
                        "counts_by_direction_and_status": by_dir_status
                    }),
                    mutated: false,
                    summary: format!("查询组织关系转接聚合统计（{} 条）", raw_list.len()),
                    snapshot_label: None,
                });
            }
            let list: Vec<Value> = raw_list
                .into_iter()
                .map(|r| scrub_transfer_record(r, allow_sensitive_pii))
                .collect();
            Ok(ToolExecutionOutcome {
                data: json!({ "count": list.len(), "records": list }),
                mutated: false,
                summary: format!("查询组织关系转接记录（{} 条）", list.len()),
                snapshot_label: None,
            })
        }
        "initiate_out" => {
            let names: Vec<String> = args
                .get("member_names")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if names.is_empty() {
                return Err("member_names 不能为空".to_string());
            }
            let target_committee = args.get("target_committee").and_then(|v| v.as_str()).unwrap_or("");
            let target_branch = args.get("target_branch").and_then(|v| v.as_str()).unwrap_or("");
            let mode = args.get("transfer_mode").and_then(|v| v.as_str()).unwrap_or("线上系统转接");
            let fee_until = match args
                .get("fee_paid_until")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => parse_year_month(raw)?.2,
                None => Local::now().format("%Y-%m").to_string(),
            };
            let note = args.get("note").and_then(|v| v.as_str()).unwrap_or("");

            let mut created_ids = Vec::new();
            let mut unmatched = Vec::new();
            let mut updated_mids = Vec::new();
            {
                let transfers = ensure_array_field(payload, "transfer_records");
                for q in names {
                    if let Some(m) = find_member_by_name_or_id(&members_snapshot, &q) {
                        let mid = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        let mname = m.get("name").and_then(|v| v.as_str()).unwrap_or(&q).to_string();
                        // 自动取消该成员之前未完结的冲突在办转接单
                        for existing in transfers.iter_mut() {
                            if existing.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str())
                                && existing.get("status").and_then(|v| v.as_str()) == Some("办理中")
                            {
                                if let Some(eobj) = existing.as_object_mut() {
                                    eobj.insert("status".to_string(), Value::String("已取消".to_string()));
                                    eobj.insert("updated_at".to_string(), Value::String(now_s.clone()));
                                }
                            }
                        }
                        let tid = make_short_id("tf");
                        transfers.push(json!({
                            "id": tid,
                            "member_id": mid,
                            "member_name_snapshot": mname,
                            "direction": "out",
                            "status": "办理中",
                            "step": 1,
                            "initiated_date": today_s,
                            "transfer_mode": mode,
                            "target_committee": target_committee,
                            "target_branch": target_branch,
                            "fee_paid_until": fee_until,
                            "archive_dest": "随人事档案",
                            "receipt_received": false,
                            "note": note,
                            "updated_at": now_s,
                            "identity": "secretary"
                        }));
                        created_ids.push(tid);
                        updated_mids.push(mid);
                    } else {
                        unmatched.push(q);
                    }
                }
            }
            let members = ensure_array_field(payload, "members");
            for m in members.iter_mut() {
                if let Some(id) = m.get("id").and_then(|v| v.as_str()) {
                    if updated_mids.iter().any(|u| u == id) {
                        if let Some(obj) = m.as_object_mut() {
                            obj.insert("lifecycle_status".to_string(), Value::String("转出办理中".to_string()));
                        }
                    }
                }
            }
            Ok(ToolExecutionOutcome {
                data: json!({
                    "created_transfer_ids": created_ids,
                    "unmatched_names": unmatched
                }),
                mutated: !created_ids.is_empty(),
                summary: format!("发起组织关系转出（{} 人）", created_ids.len()),
                snapshot_label: Some(format!("组织关系转出 {} 人", created_ids.len())),
            })
        }
        "complete_out" => {
            let tid = args
                .get("transfer_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "transfer_id 不能为空".to_string())?;
            let r_date = match args
                .get("receipt_date")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => parse_iso_date(raw)?.format("%Y-%m-%d").to_string(),
                None => today_s.clone(),
            };
            let r_no = args.get("receipt_no").and_then(|v| v.as_str()).unwrap_or("");
            let target_mid: String;
            let target_branch: String;
            {
                let transfers = ensure_array_field(payload, "transfer_records");
                let idx = transfers
                    .iter()
                    .position(|r| r.get("id").and_then(|v| v.as_str()) == Some(tid))
                    .ok_or_else(|| format!("未找到转接单 {tid}"))?;
                let dir = transfers[idx].get("direction").and_then(|v| v.as_str()).unwrap_or("");
                let st = transfers[idx].get("status").and_then(|v| v.as_str()).unwrap_or("");
                if dir != "out" {
                    return Err(format!("转接单 {tid} 类型为 {dir}，不能作为转出单办结"));
                }
                if st != "办理中" {
                    return Err(format!("转接单 {tid} 当前状态为「{st}」，无法重复办结"));
                }
                target_mid = transfers[idx]
                    .get("member_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                target_branch = transfers[idx]
                    .get("target_branch")
                    .and_then(|v| v.as_str())
                    .unwrap_or("接收党组织")
                    .to_string();
                if let Some(obj) = transfers[idx].as_object_mut() {
                    obj.insert("status".to_string(), Value::String("已完成".to_string()));
                    obj.insert("step".to_string(), json!(4));
                    obj.insert("completed_date".to_string(), Value::String(r_date.clone()));
                    obj.insert("receipt_received".to_string(), Value::Bool(true));
                    obj.insert("receipt_date".to_string(), Value::String(r_date.clone()));
                    obj.insert("receipt_no".to_string(), Value::String(r_no.to_string()));
                    obj.insert("updated_at".to_string(), Value::String(now_s.clone()));
                }
                // 取消同成员其他未完结的在办转接单
                if !target_mid.is_empty() {
                    for other in transfers.iter_mut() {
                        if other.get("id").and_then(|v| v.as_str()) != Some(tid)
                            && other.get("member_id").and_then(|v| v.as_str()) == Some(target_mid.as_str())
                            && other.get("status").and_then(|v| v.as_str()) == Some("办理中")
                        {
                            if let Some(oobj) = other.as_object_mut() {
                                oobj.insert("status".to_string(), Value::String("已取消".to_string()));
                                oobj.insert("updated_at".to_string(), Value::String(now_s.clone()));
                            }
                        }
                    }
                }
            }
            if !target_mid.is_empty() {
                let members = ensure_array_field(payload, "members");
                if let Some(m) = members
                    .iter_mut()
                    .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(target_mid.as_str()))
                {
                    if let Some(obj) = m.as_object_mut() {
                        obj.insert("lifecycle_status".to_string(), Value::String("已转出".to_string()));
                        obj.insert("archived_at".to_string(), Value::String(r_date.clone()));
                        obj.insert(
                            "archive_reason".to_string(),
                            Value::String(format!("组织关系转往：{target_branch}")),
                        );
                        obj.insert("seat".to_string(), Value::Null);
                        obj.insert("role".to_string(), Value::String(String::new()));
                    }
                }
                // 同步释放支委会 / 团委岗位占位，避免留下幽灵任职
                for slot_key in ["committee_slots", "youth_committee_slots"] {
                    if let Some(slots) = payload.get_mut(slot_key).and_then(|v| v.as_array_mut()) {
                        for slot in slots.iter_mut() {
                            if slot.get("member_id").and_then(|v| v.as_str()) == Some(target_mid.as_str()) {
                                if let Some(sobj) = slot.as_object_mut() {
                                    sobj.insert("member_id".to_string(), Value::Null);
                                }
                            }
                        }
                    }
                }
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "completed": true, "transfer_id": tid }),
                mutated: true,
                summary: format!("办结组织关系转出单 {tid}"),
                snapshot_label: Some(format!("办结转出 {tid}")),
            })
        }
        "initiate_in" => {
            if !eff.is_scope_enabled("ledger.members") {
                return Err("模块未开放：「党务台账 · 花名册」当前已关闭，无法登记新成员转入。".to_string());
            }
            let names: Vec<String> = args
                .get("member_names")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if names.is_empty() {
                return Err("initiate_in 时 member_names 不能为空".to_string());
            }
            let src_branch = args
                .get("source_branch")
                .or_else(|| args.get("target_branch"))
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let src_committee = args.get("target_committee").and_then(|v| v.as_str()).unwrap_or("").trim();
            let source_org = args
                .get("source_org")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .unwrap_or_else(|| match (src_committee.is_empty(), src_branch.is_empty()) {
                    (false, false) => format!("{src_committee} · {src_branch}"),
                    (false, true) => src_committee.to_string(),
                    (true, false) => src_branch.to_string(),
                    (true, true) => String::new(),
                });
            let mode = args.get("transfer_mode").and_then(|v| v.as_str()).unwrap_or("线上系统转接");
            let note = args.get("note").and_then(|v| v.as_str()).unwrap_or("");
            let branch_name = payload
                .get("branch_name")
                .and_then(|v| v.as_str())
                .unwrap_or("智感硕博党支部")
                .to_string();

            let mut created_ids = Vec::new();
            let mut seen_batch: HashSet<String> = HashSet::new();
            for q in names {
                let q_trim = q.trim();
                if q_trim.is_empty() || !seen_batch.insert(q_trim.to_string()) {
                    continue;
                }
                let current_members = payload.get("members").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let (mid, mname) = if let Some(m) = find_member_by_name_or_id(&current_members, q_trim) {
                    let id = m.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let nm = m.get("name").and_then(|v| v.as_str()).unwrap_or(q_trim).to_string();
                    let members = ensure_array_field(payload, "members");
                    if let Some(mrow) = members.iter_mut().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str())) {
                        if let Some(obj) = mrow.as_object_mut() {
                            obj.insert("lifecycle_status".to_string(), Value::String("转入待核查".to_string()));
                        }
                    }
                    (id, nm)
                } else {
                    let members = ensure_array_field(payload, "members");
                    let code = generate_next_member_code(&branch_name, members);
                    let id = make_short_id("M");
                    members.push(json!({
                        "id": id,
                        "code": code,
                        "branch_name": branch_name,
                        "name": q_trim,
                        "type": "正式党员",
                        "lifecycle_status": "转入待核查",
                        "group": "",
                        "role": "",
                        "student_id": "",
                        "gender": "",
                        "ethnicity": "",
                        "grade": "",
                        "level": "",
                        "major": "",
                        "class_name": "",
                        "dorm_building": "",
                        "dorm_room": "",
                        "advisor": "",
                        "join_date": "",
                        "full_date": "",
                        "fee_category": "学生党员",
                        "fee_monthly": 0.2,
                        "id_card": "",
                        "phone": "",
                        "note": if source_org.is_empty() { "转入待核查".to_string() } else { format!("转入待核查（来源：{source_org}）") },
                        "identity": "secretary"
                    }));
                    // 同步初始化发展台账记录，避免新转入成员在党员发展看板中隐身
                    let init_mats: Vec<Value> = DEV_NODES
                        .iter()
                        .filter(|n| n.stage == "正式党员")
                        .flat_map(|n| {
                            n.materials
                                .iter()
                                .map(move |mat| json!({ "no": n.no, "name": mat, "status": "未开始", "date": "" }))
                        })
                        .collect();
                    let next_node = compute_next_dev_node("正式党员", &init_mats);
                    ensure_array_field(payload, "dev_stages").push(json!({
                        "member_id": id,
                        "stage": "正式党员",
                        "stage_date": today_s,
                        "next_node": next_node,
                        "materials": init_mats,
                        "timeline": [{ "node": "组织关系转入待核查", "date": today_s }],
                        "identity": "secretary"
                    }));
                    (id, q_trim.to_string())
                };
                // 自动取消同一成员冲突的在办转接单（与前端 work-data/index.ts::createTransferRecord 一致）
                let transfers = ensure_array_field(payload, "transfer_records");
                for existing_tf in transfers.iter_mut() {
                    if existing_tf.get("member_id").and_then(|v| v.as_str()) == Some(mid.as_str())
                        && existing_tf.get("status").and_then(|v| v.as_str()) == Some("办理中")
                    {
                        if let Some(obj) = existing_tf.as_object_mut() {
                            obj.insert("status".to_string(), Value::String("已取消".to_string()));
                            obj.insert("updated_at".to_string(), Value::String(now_s.clone()));
                        }
                    }
                }
                let tid = make_short_id("tf");
                transfers.push(json!({
                    "id": tid,
                    "member_id": mid,
                    "member_name_snapshot": mname,
                    "direction": "in",
                    "status": "办理中",
                    "step": 1,
                    "initiated_date": today_s,
                    "transfer_mode": mode,
                    "source_org": source_org,
                    "target_committee": src_committee,
                    "target_branch": src_branch,
                    "audit_items": {},
                    "audit_notes": {},
                    "note": note,
                    "updated_at": now_s,
                    "identity": "secretary"
                }));
                created_ids.push(tid);
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "created_transfer_ids": created_ids }),
                mutated: !created_ids.is_empty(),
                summary: format!("登记组织关系转入待核查（{} 人）", created_ids.len()),
                snapshot_label: Some(format!("登记转入 {} 人", created_ids.len())),
            })
        }
        "complete_in" => {
            let tid = args
                .get("transfer_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "transfer_id 不能为空".to_string())?;
            let target_mid: String;
            {
                let transfers = ensure_array_field(payload, "transfer_records");
                let idx = transfers
                    .iter()
                    .position(|r| r.get("id").and_then(|v| v.as_str()) == Some(tid))
                    .ok_or_else(|| format!("未找到转入单 {tid}"))?;
                if transfers[idx].get("direction").and_then(|v| v.as_str()) != Some("in") {
                    return Err(format!("转接单 {tid} 并非转入单"));
                }
                if transfers[idx].get("status").and_then(|v| v.as_str()) != Some("办理中") {
                    return Err(format!("转入单 {tid} 当前不在办理中，无法重复办结"));
                }
                target_mid = transfers[idx]
                    .get("member_id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Some(obj) = transfers[idx].as_object_mut() {
                    obj.insert("status".to_string(), Value::String("已完成".to_string()));
                    obj.insert("step".to_string(), json!(4));
                    obj.insert("completed_date".to_string(), Value::String(today_s.clone()));
                    obj.insert("updated_at".to_string(), Value::String(now_s.clone()));
                }
            }
            if !target_mid.is_empty() {
                let members = ensure_array_field(payload, "members");
                if let Some(m) = members
                    .iter_mut()
                    .find(|x| x.get("id").and_then(|v| v.as_str()) == Some(target_mid.as_str()))
                {
                    if let Some(obj) = m.as_object_mut() {
                        obj.insert("lifecycle_status".to_string(), Value::String("在册正常".to_string()));
                    }
                }
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "completed": true, "transfer_id": tid, "member_id": target_mid }),
                mutated: true,
                summary: format!("办结组织关系转入单 {tid} 并转为在册正常"),
                snapshot_label: Some(format!("办结转入 {tid}")),
            })
        }
        "patch_in_audit" => {
            let tid = args
                .get("transfer_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "transfer_id 不能为空".to_string())?;
            let item_key = args
                .get("audit_item_key")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "audit_item_key 不能为空".to_string())?;
            if !VALID_INCOMING_AUDIT_KEYS.contains(&item_key) {
                return Err(format!(
                    "非法的转入核查项键名「{item_key}」，仅支持：{}",
                    VALID_INCOMING_AUDIT_KEYS.join(" / ")
                ));
            }
            let state = args.get("audit_state").and_then(|v| v.as_str()).unwrap_or("ok");
            if !matches!(state, "ok" | "missing" | "doubt" | "unchecked") {
                return Err(format!("非法的核查状态「{state}」，仅支持 ok/missing/doubt/unchecked"));
            }
            let transfers = ensure_array_field(payload, "transfer_records");
            let rec = transfers
                .iter_mut()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(tid))
                .ok_or_else(|| format!("未找到转入核查单 {tid}"))?;
            if let Some(obj) = rec.as_object_mut() {
                if !obj.get("audit_items").is_some_and(|v| v.is_object()) {
                    obj.insert("audit_items".to_string(), json!({}));
                }
                if let Some(map) = obj.get_mut("audit_items").and_then(|v| v.as_object_mut()) {
                    map.insert(item_key.to_string(), Value::String(state.to_string()));
                }
                if let Some(note_str) = args.get("note").and_then(|v| v.as_str()).map(str::trim).filter(|s| !s.is_empty()) {
                    if !obj.get("audit_notes").is_some_and(|v| v.is_object()) {
                        obj.insert("audit_notes".to_string(), json!({}));
                    }
                    if let Some(nmap) = obj.get_mut("audit_notes").and_then(|v| v.as_object_mut()) {
                        nmap.insert(item_key.to_string(), Value::String(note_str.to_string()));
                    }
                }
                obj.insert("updated_at".to_string(), Value::String(now_s));
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "updated": true, "transfer_id": tid, "item": item_key, "state": state }),
                mutated: true,
                summary: format!("更新转入核查项 {item_key} -> {state}"),
                snapshot_label: Some(format!("更新转入核查 {tid}")),
            })
        }
        "add_floating_log" => {
            let tid = args
                .get("transfer_id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "transfer_id 不能为空".to_string())?;
            let log_summary = args
                .get("log_summary")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "log_summary 不能为空".to_string())?;
            let transfers = ensure_array_field(payload, "transfer_records");
            let rec = transfers
                .iter_mut()
                .find(|r| r.get("id").and_then(|v| v.as_str()) == Some(tid))
                .ok_or_else(|| format!("未找到流动党员记录 {tid}"))?;
            if let Some(obj) = rec.as_object_mut() {
                if !obj.get("contact_logs").is_some_and(|v| v.is_array()) {
                    obj.insert("contact_logs".to_string(), Value::Array(Vec::new()));
                }
                if let Some(arr) = obj.get_mut("contact_logs").and_then(|v| v.as_array_mut()) {
                    arr.push(json!({ "date": today_s, "summary": log_summary }));
                }
                obj.insert("updated_at".to_string(), Value::String(now_s));
            }
            Ok(ToolExecutionOutcome {
                data: json!({ "added": true, "transfer_id": tid }),
                mutated: true,
                summary: format!("追加流动党员联系日志（{tid}）"),
                snapshot_label: Some(format!("流动党员联系日志 {tid}")),
            })
        }
        other => Err(format!("不支持的转接 action: {other}")),
    }
}

fn tool_read_archive_file(
    args: &Value,
    archive_dir: &Path,
    allow_sensitive_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let rel_path = args
        .get("rel_path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "rel_path 不能为空".to_string())?;
    let max_chars = args
        .get("max_chars")
        .and_then(|v| v.as_u64())
        .unwrap_or(30_000)
        .min(MAX_RETURNED_TEXT_CHARS as u64) as usize;

    // 单次受限安全读盘（校验越界/符号链接/.sct-*，拒绝不支持的二进制扩展名，无 TOCTOU、无无效 Base64）
    let (entry, raw_bytes, is_text) = archive_fs::read_file_bytes_for_mcp(
        archive_dir,
        rel_path,
        MAX_ARCHIVE_PLAIN_TEXT_BYTES,
        MAX_ARCHIVE_TEXT_READ_BYTES,
    )?;
    let ext = entry.ext.to_ascii_lowercase();

    let raw_text = if is_text {
        String::from_utf8_lossy(&raw_bytes).into_owned()
    } else if ext == "docx" {
        extract_docx_text(&raw_bytes)?
    } else if ext == "pdf" {
        let text = extract_pdf_text(&raw_bytes)?;
        if text.trim().is_empty() {
            "（该 PDF 未检测到可提取文本层，可能为图片扫描件；出于隐私保护，MCP 不传输扫描件图片二进制）"
                .to_string()
        } else {
            text
        }
    } else {
        return Err(format!(
            "出于隐私与安全策略，暂不支持读取 .{ext} 二进制/图片文件，仅支持纯文本（md/txt/csv/json）及 .docx/.pdf 纯文本提取"
        ));
    };

    let filtered = if allow_sensitive_pii {
        raw_text
    } else {
        scrub_sensitive_numbers(&raw_text)
    };
    let truncated = filtered.chars().count() > max_chars;
    let out_text: String = filtered.chars().take(max_chars).collect();

    Ok(ToolExecutionOutcome {
        data: json!({
            "rel_path": entry.rel_path,
            "ext": ext,
            "truncated": truncated,
            "sensitive_numbers_masked": !allow_sensitive_pii,
            "content": out_text
        }),
        mutated: false,
        summary: format!("读取档案柜文本内容：{}", entry.rel_path),
        snapshot_label: None,
    })
}

fn tool_organize_archive_items(
    args: &Value,
    payload: &mut Value,
    archive_dir: &Path,
    allow_write: bool,
) -> Result<ToolExecutionOutcome, String> {
    let action = args.get("action").and_then(|v| v.as_str()).unwrap_or("");
    if action != "list_trash" && !allow_write {
        return Err("当前为只读模式：禁止整理、重命名、移动或恢复档案柜文件（可使用 action=\"list_trash\" 查看回收站）".to_string());
    }
    match action {
        "list_trash" => {
            let items = archive_fs::list_trash(archive_dir)?;
            Ok(ToolExecutionOutcome {
                data: json!({ "count": items.len(), "items": items }),
                mutated: false,
                summary: format!("查看档案柜回收站（{} 项）", items.len()),
                snapshot_label: None,
            })
        }
        "restore_trash" => {
            let ids: Vec<String> = args
                .get("trash_ids")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            if ids.is_empty() {
                return Err("restore_trash 时 trash_ids 不能为空".to_string());
            }
            let restored = archive_fs::restore_trash_items(archive_dir, &ids)?;
            Ok(ToolExecutionOutcome {
                data: json!({ "restored_count": restored.len(), "restored": restored }),
                mutated: false,
                summary: format!("从档案柜回收站恢复 {} 个条目", restored.len()),
                snapshot_label: None,
            })
        }
        "pin" | "unpin" => {
            let rel = args
                .get("rel_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "rel_path 不能为空".to_string())?;
            let clean = if action == "pin" {
                archive_fs::validate_existing_rel_path(archive_dir, rel)?
            } else {
                normalize_rel_path(rel)
            };
            // 安全防御：archive_template_config 或 pinnedFolders 为 Null/非预期类型时安全重建，绝不 panic 毒化 io_lock
            let root_obj = payload.as_object_mut().ok_or_else(|| "数据根对象异常".to_string())?;
            if !root_obj.get("archive_template_config").is_some_and(|v| v.is_object()) {
                root_obj.insert("archive_template_config".to_string(), json!({}));
            }
            let cfg_map = root_obj
                .get_mut("archive_template_config")
                .and_then(|v| v.as_object_mut())
                .ok_or_else(|| "archive_template_config 对象初始化失败".to_string())?;
            if !cfg_map.get("pinnedFolders").is_some_and(|v| v.is_array()) {
                cfg_map.insert("pinnedFolders".to_string(), Value::Array(Vec::new()));
            }
            let pins = cfg_map
                .get_mut("pinnedFolders")
                .and_then(|v| v.as_array_mut())
                .ok_or_else(|| "pinnedFolders 数组初始化失败".to_string())?;
            if action == "pin" {
                if !pins.iter().any(|x| x.as_str() == Some(clean.as_str())) {
                    pins.push(Value::String(clean.clone()));
                }
            } else {
                pins.retain(|x| x.as_str() != Some(clean.as_str()));
            }
            let pins_snap = pins.clone();
            Ok(ToolExecutionOutcome {
                data: json!({ "action": action, "rel_path": clean, "pinned_folders": pins_snap }),
                mutated: true,
                summary: format!("{}档案柜文件夹「{clean}」", if action == "pin" { "置顶" } else { "取消置顶" }),
                snapshot_label: Some(format!("{}档案目录 {clean}", if action == "pin" { "置顶" } else { "取消置顶" })),
            })
        }
        "rename" => {
            let rel = args
                .get("rel_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "rel_path 不能为空".to_string())?;
            let new_name = args
                .get("new_name")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "new_name 不能为空".to_string())?;
            let res = archive_fs::rename_item(archive_dir, rel, new_name)?;
            if let (Some(old_rel), Some(new_rel)) = (
                res.get("oldRelPath").and_then(|v| v.as_str()),
                res.get("newRelPath").and_then(|v| v.as_str()),
            ) {
                remap_archive_links_and_pins(payload, &[(old_rel.to_string(), new_rel.to_string())]);
            }
            Ok(ToolExecutionOutcome {
                data: res,
                mutated: true,
                summary: format!("重命名档案条目：{rel} -> {new_name}"),
                snapshot_label: Some(format!("重命名档案 {new_name}")),
            })
        }
        "move" => {
            let srcs: Vec<String> = args
                .get("src_rel_paths")
                .and_then(|v| v.as_array())
                .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let dest = args.get("dest_dir_rel_path").and_then(|v| v.as_str()).unwrap_or("");
            let moved = archive_fs::move_items(archive_dir, &srcs, dest)?;
            let mappings: Vec<(String, String)> =
                moved.iter().map(|m| (m.from.clone(), m.to.clone())).collect();
            remap_archive_links_and_pins(payload, &mappings);
            let did_move = !moved.is_empty();
            Ok(ToolExecutionOutcome {
                data: json!({ "moved": moved }),
                mutated: did_move,
                summary: format!("移动 {} 个档案条目至「{dest}」", mappings.len()),
                snapshot_label: if did_move {
                    Some(format!("移动档案 {} 项", mappings.len()))
                } else {
                    None
                },
            })
        }
        "link" => {
            let rel = args
                .get("rel_path")
                .and_then(|v| v.as_str())
                .ok_or_else(|| "rel_path 不能为空".to_string())?;
            let canonical_rel = archive_fs::validate_existing_rel_path(archive_dir, rel)?;
            let validated_date = match args
                .get("event_date")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(raw) => Some(parse_iso_date(raw)?.format("%Y-%m-%d").to_string()),
                None => None,
            };
            let module = args.get("source_module").and_then(|v| v.as_str()).unwrap_or("manual");
            upsert_archive_link_in_payload(
                payload,
                &canonical_rel,
                module,
                args.get("source_id").and_then(|v| v.as_str()),
                args.get("source_label").and_then(|v| v.as_str()),
                validated_date.as_deref(),
            );
            Ok(ToolExecutionOutcome {
                data: json!({ "linked": true, "rel_path": canonical_rel, "source_module": module }),
                mutated: true,
                summary: format!("建立档案关联索引：{canonical_rel} ({module})"),
                snapshot_label: Some(format!("关联档案 {canonical_rel}")),
            })
        }
        other => Err(format!("不支持的整理动作: {other}")),
    }
}

fn tool_export_member_report(
    args: &Value,
    payload: &mut Value,
    data_dir: &Path,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let allow_sensitive_pii = policy.allow_sensitive_pii;
    let eff = policy.eff_modules;
    let report_type = args
        .get("report_type")
        .and_then(|v| v.as_str())
        .unwrap_or("roster_csv");
    if !matches!(report_type, "roster_csv" | "volunteer_csv" | "political_birthday_md") {
        return Err(format!(
            "不支持的 report_type「{report_type}」，仅支持 roster_csv / volunteer_csv / political_birthday_md"
        ));
    }
    let req_mode = args.get("privacy_mode").and_then(|v| v.as_str()).unwrap_or("masked");
    if req_mode == "full" && !allow_sensitive_pii {
        return Err("导出「全量报送版（含完整身份证/手机号）」需要先在设置页开启「同时放行完整身份证号与手机号」子开关".to_string());
    }
    let use_full = req_mode == "full" && allow_sensitive_pii;
    let target_mode = args.get("target_mode").and_then(|v| v.as_str()).unwrap_or("ai_exports");
    let today = Local::now().date_naive();
    let today_s = today.format("%Y%m%d").to_string();
    let suffix = if use_full { "全量报送" } else { "脱敏公示" };

    let members = payload
        .get("members")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    let (filename, content) = match report_type {
        "volunteer_csv" => {
            if !eff.is_scope_enabled("ledger.volunteer") {
                return Err("模块未开放：「党务台账 · 志愿服务」当前已关闭，无法导出志愿时长台账。".to_string());
            }
            let vols = payload
                .get("volunteer_activities")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut hours_map: HashMap<String, (String, f64, usize)> = HashMap::new();
            for v in &vols {
                if v.get("status").and_then(|x| x.as_str()) != Some("已认定") {
                    continue;
                }
                if let Some(parts) = v.get("participants").and_then(|x| x.as_array()) {
                    for p in parts {
                        let mid = p.get("member_id").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let name = p.get("name_snapshot").and_then(|x| x.as_str()).unwrap_or("").to_string();
                        let h = p.get("hours").and_then(|x| x.as_f64()).unwrap_or(0.0);
                        let e = hours_map.entry(mid).or_insert((name, 0.0, 0));
                        e.1 += h;
                        e.2 += 1;
                    }
                }
            }
            let mut sorted: Vec<(String, f64, usize)> = hours_map.into_values().collect();
            sorted.sort_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.0.cmp(&b.0))
            });
            let mut csv = String::from("\u{feff}姓名,参与活动数,累计志愿时长(小时)\n");
            for (name, h, c) in sorted {
                csv.push_str(&format!("{},{c},{h:.2}\n", escape_csv_cell(&name)));
            }
            (format!("志愿时长台账_{suffix}_{today_s}.csv"), csv)
        }
        "political_birthday_md" => {
            if !eff.is_scope_enabled("library.birthday") {
                return Err("模块未开放：「党务资源 · 政治生日」当前已关闭，无法导出政治生日名单。".to_string());
            }
            let days = args.get("days").and_then(|v| v.as_i64()).unwrap_or(60).clamp(1, 366);
            let mut md = format!("# 近 {days} 天政治生日名单\n\n| 姓名 | 身份 | 入党时间 | 距政治生日(天) |\n| --- | --- | --- | ---: |\n");
            for m in members
                .iter()
                .filter(|m| is_member_active(m))
                .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
            {
                let jd = m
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
                if let Some(diff) = days_until_anniversary(jd, today) {
                    if diff >= 0 && diff <= days {
                        md.push_str(&format!(
                            "| {} | {} | {} | {} |\n",
                            m.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                            m.get("type").and_then(|v| v.as_str()).unwrap_or(""),
                            jd,
                            diff
                        ));
                    }
                }
            }
            (format!("政治生日名单_{today_s}.md"), md)
        }
        _ => {
            let mut csv = String::from("\u{feff}编号,姓名,身份类型,生命周期,党小组,职务,年级,专业,入党时间,转正时间,联系电话,身份证号\n");
            for m in members.iter().filter(|m| is_member_active(m)) {
                let raw_phone = m.get("phone").and_then(|v| v.as_str()).unwrap_or("");
                let raw_id = m.get("id_card").and_then(|v| v.as_str()).unwrap_or("");
                let phone_out = if use_full { raw_phone.to_string() } else { mask_phone(raw_phone) };
                let id_out = if use_full { raw_id.to_string() } else { mask_id_card(raw_id) };
                csv.push_str(&format!(
                    "{},{},{},{},{},{},{},{},{},{},{},{}\n",
                    escape_csv_cell(m.get("code").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("name").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("type").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("lifecycle_status").and_then(|v| v.as_str()).unwrap_or("在册正常")),
                    escape_csv_cell(m.get("group").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("role").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("grade").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("major").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("join_date").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(m.get("full_date").and_then(|v| v.as_str()).unwrap_or("")),
                    escape_csv_cell(&phone_out),
                    escape_csv_cell(&id_out)
                ));
            }
            (format!("支部花名册_{suffix}_{today_s}.csv"), csv)
        }
    };

    let archive_enabled = eff.is_scope_enabled("archive");
    let (rel_path, abs_path, mutated_links) = write_exported_bytes(
        data_dir,
        archive_dir,
        payload,
        ExportWriteRequest {
            target_mode,
            rel_dir: None,
            filename: &filename,
            bytes: content.as_bytes(),
            event_date: None,
            source_module: "members",
            source_id: None,
            source_label: Some(&filename),
            allow_archive_write: archive_enabled,
        },
    )?;

    Ok(ToolExecutionOutcome {
        data: json!({
            "exported": true,
            "privacy_mode": if use_full { "full" } else { "masked" },
            "rel_path": rel_path,
            "abs_path": abs_path.to_string_lossy().to_string(),
            "bytes": content.len(),
            "fallback_to_mcp_exports": !archive_enabled && target_mode != "mcp_exports"
        }),
        mutated: mutated_links,
        summary: format!("导出成员报表（{suffix}）：{rel_path}"),
        snapshot_label: if mutated_links {
            Some(format!("导出成员报表 {filename}"))
        } else {
            None
        },
    })
}

fn tool_delete_record_safe(
    args: &Value,
    payload: &mut Value,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    if !policy.allow_delete {
        return Err("删除保护拦截：当前未开启「允许 AI 删除数据」，如需删除请先在「三尺台 → 设置 → MCP」开启。".to_string());
    }
    let strict_zero_pii = policy.strict_zero_pii;
    let enabled_modules = policy.eff_modules;
    let entity_type = args
        .get("entity_type")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let id = args
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "id 不能为空".to_string())?;
    let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("未填写");

    // 细分校验：所属模块必须开启，且涉及个人台账/档案回收站需关闭隐私保护
    let required_scope = match entity_type {
        "calendar_event" => Some(("calendar", false)),
        "doc" => Some(("library.docs", false)),
        "talk" => Some(("ledger.talks", true)),
        "volunteer_activity" => Some(("ledger.volunteer", true)),
        "point_record" => Some(("ledger.points", true)),
        "archive_trash" => Some(("archive", true)),
        _ => None,
    };
    if let Some((scope, needs_privacy_off)) = required_scope {
        if !enabled_modules.is_scope_enabled(scope) {
            return Err(format!(
                "模块未开放：「{}」已关闭，无法删除 {entity_type}",
                crate::mcp::catalog::scope_label_zh(scope)
            ));
        }
        if needs_privacy_off && strict_zero_pii {
            return Err(format!(
                "隐私保护已开启：删除 {entity_type} 涉及个人台账或本地档案文件，请先在「设置 → MCP」关闭隐私保护"
            ));
        }
    }

    if entity_type == "archive_trash" {
        let items = archive_fs::trash_items(archive_dir, &[id.to_string()])?;
        let trashed_paths: Vec<String> = items.iter().map(|it| it.original_rel_path.clone()).collect();
        remove_archive_links_and_pins(payload, &trashed_paths);
        return Ok(ToolExecutionOutcome {
            data: json!({ "trashed": true, "items": items, "note": "已移入档案柜安全回收站，随时可恢复" }),
            mutated: true,
            summary: format!("将档案条目移入回收站：{id}（原因：{reason}）"),
            snapshot_label: Some(format!("移入回收站 {id}")),
        });
    }

    if entity_type == "calendar_event" {
        if let Some((base_id, occ_date)) = parse_occurrence_id(id) {
            let events = ensure_array_field(payload, "cal_events");
            if let Some(base) = events
                .iter_mut()
                .find(|item| item.get("id").and_then(|v| v.as_str()) == Some(base_id))
            {
                if let Some(rec_obj) = base.get_mut("recurrence").and_then(|v| v.as_object_mut()) {
                    if !rec_obj.get("skip").is_some_and(|v| v.is_array()) {
                        rec_obj.insert("skip".to_string(), Value::Array(Vec::new()));
                    }
                    let skip_arr = rec_obj.get_mut("skip").and_then(|v| v.as_array_mut()).unwrap();
                    if !skip_arr.iter().any(|x| x.as_str() == Some(occ_date)) {
                        skip_arr.push(Value::String(occ_date.to_string()));
                    }
                    // 清理该单次实例关联的孤立考勤记录
                    ensure_array_field(payload, "attendance")
                        .retain(|a| a.get("event_id").and_then(|v| v.as_str()) != Some(id));
                    return Ok(ToolExecutionOutcome {
                        data: json!({
                            "deleted": true,
                            "entity_type": entity_type,
                            "id": id,
                            "recurrence_occurrence_skipped": occ_date
                        }),
                        mutated: true,
                        summary: format!("跳过重复台历事件单次实例 {id}（原因：{reason}；操作前已自动快照）"),
                        snapshot_label: Some(format!("跳过重复事件 {id}")),
                    });
                }
            }
        }
    }

    let table_key = match entity_type {
        "calendar_event" => "cal_events",
        "talk" => "talks",
        "volunteer_activity" => "volunteer_activities",
        "point_record" => "point_records",
        "doc" => "docs",
        "member" | "members" | "all" | "trash" => {
            return Err("安全红线：禁止通过 MCP 直接硬删成员、清空全库或清空回收站；成员离队请使用组织关系转出或软件界面归档".to_string());
        }
        other => return Err(format!("不支持删除的实体类型: {other}")),
    };

    let arr = ensure_array_field(payload, table_key);
    let before = arr.len();
    arr.retain(|item| item.get("id").and_then(|v| v.as_str()) != Some(id));
    if arr.len() == before {
        return Err(format!("未找到要删除的 {entity_type} 记录: {id}"));
    }
    if entity_type == "calendar_event" {
        let occ_prefix_dash = format!("{id}-occ-");
        let occ_prefix_tilde = format!("{id}~occ~");
        ensure_array_field(payload, "attendance").retain(|a| {
            let eid = a.get("event_id").and_then(|v| v.as_str()).unwrap_or("");
            eid != id && !eid.starts_with(&occ_prefix_dash) && !eid.starts_with(&occ_prefix_tilde)
        });
    }

    Ok(ToolExecutionOutcome {
        data: json!({ "deleted": true, "entity_type": entity_type, "id": id }),
        mutated: true,
        summary: format!("安全删除 {entity_type}（{id}，原因：{reason}；操作前已自动快照）"),
        snapshot_label: Some(format!("删除 {entity_type} {id}")),
    })
}
