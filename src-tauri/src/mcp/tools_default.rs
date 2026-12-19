//! 默认档位（安全无隐私档）工具集：严格零个人身份暴露
//!
//! 所有查询工具均只返回聚合统计、纯事务对象、内置/自定义规范知识或档案柜目录元数据，
//! 不返回任何成员姓名、学号、身份证号、手机号、宿舍、谈话正文或个人台账明细。

use chrono::{Datelike, Duration, Local, NaiveDate, Weekday};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::archive_fs;
use crate::local_server::atomic_write_file;
use crate::mcp::audit::create_manual_snapshot;
use crate::mcp::config::now_millis;
use crate::mcp::docx_engine::build_official_docx_bytes;
use crate::mcp::knowledge::{
    builtin_doc_templates, builtin_policy_cards, default_monthly_tasks, dev_nodes_json,
    effective_committee_slots, escape_csv_cell, parse_iso_date, parse_year_month,
    resolve_archive_paths, resolve_semester_month_dirs, sanitize_archive_segment,
};
use crate::mcp::privacy::{
    extract_member_names, project_calendar_event_default, scrub_free_text_zero_pii,
    scrub_json_zero_pii,
};
use crate::mcp::{McpToolPolicy, APP_VERSION_STR};

static ID_SEQ: AtomicU64 = AtomicU64::new(1);

const VALID_CAL_CATEGORIES: &[&str] = &[
    "组织生活",
    "党务常规",
    "发展党员",
    "品牌活动",
    "服务实践",
    "工作例会",
    "理论学习",
];

const VALID_CAL_STATUSES: &[&str] = &["计划", "进行中", "已完成", "已取消"];

pub struct ToolExecutionOutcome {
    pub data: Value,
    pub mutated: bool,
    pub summary: String,
    pub snapshot_label: Option<String>,
}

pub fn default_tool_definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "get_workspace_overview",
            "description": "获取三尺台支部工作台基础概览（严格零个人隐私）：支部名称、开启模块、党小组名称、支委会岗位设置（不含姓名）、各身份/生命周期聚合人数、党费/考勤/志愿/日程汇总计数。",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            }
        }),
        json!({
            "name": "get_branch_health_report",
            "description": "生成支部月度/学期合规体检报告（严格零人名）：汇总本月必办进度、三会一课条例频次达标情况、党费缴纳率、发展各阶段漏斗计数、年度谈话覆盖率与待办提醒计数，便于直接起草月度总结、下月计划与整改清单。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "year_month": { "type": "string", "description": "统计月份 YYYY-MM，默认当前月份" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_calendar_events",
            "description": "查询指定时间范围内的台历事件（自动展开重复日程；隐私保护开启时自动脱敏或隐藏人名/电话/证件号）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "start_date": { "type": "string", "description": "开始日期 YYYY-MM-DD（默认本月 1 日）" },
                    "end_date": { "type": "string", "description": "结束日期 YYYY-MM-DD（默认本月末）" },
                    "category": { "type": "string", "description": "按分类筛选：组织生活/党务常规/发展党员/品牌活动/服务实践/工作例会/理论学习" },
                    "status": { "type": "string", "description": "按状态筛选：计划/进行中/已完成/已取消" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "create_calendar_event",
            "description": "在三尺台台历中新建日程或组织生活事件（支持关联本月必办模板 ID、时间、地点与议程列表）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "事件标题" },
                    "date": { "type": "string", "description": "日期 YYYY-MM-DD" },
                    "category": { "type": "string", "description": "分类：组织生活/党务常规/发展党员/品牌活动/服务实践/工作例会/理论学习" },
                    "kind": { "type": "string", "description": "细分类型：支委会/主题党日/党员大会/党课/党小组会/日常事务等" },
                    "start_time": { "type": "string", "description": "开始时间 HH:mm（可选）" },
                    "end_time": { "type": "string", "description": "结束时间 HH:mm（可选）" },
                    "location": { "type": "string", "description": "地点（可选）" },
                    "agenda": { "type": "array", "items": { "type": "string" }, "description": "议程列表（可选）" },
                    "monthly_task_id": { "type": "string", "description": "关联的本月必办模板 ID（如 mt-committee / mt-party-day）" },
                    "status": { "type": "string", "description": "状态：计划/进行中/已完成/已取消（默认计划）" },
                    "note": { "type": "string", "description": "备注说明（可选）" }
                },
                "required": ["title", "date", "category"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "update_calendar_event",
            "description": "修改已有台历事件的标题、日期、时间、地点、议程、状态或备注（支持将事件标记为已完成/已取消）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "事件 ID" },
                    "title": { "type": "string" },
                    "date": { "type": "string" },
                    "start_time": { "type": "string" },
                    "end_time": { "type": "string" },
                    "location": { "type": "string" },
                    "category": { "type": "string" },
                    "kind": { "type": "string" },
                    "status": { "type": "string" },
                    "agenda": { "type": "array", "items": { "type": "string" } },
                    "note": { "type": "string" }
                },
                "required": ["id"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_monthly_tasks",
            "description": "查看「本月必办」模板清单及指定月份的完成进度统计。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "year_month": { "type": "string", "description": "月份 YYYY-MM（默认当前月）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "generate_semester_schedule",
            "description": "依据《党支部工作条例》按规范频次一键幂等生成整学期三会一课排期（支委会/主题党日/季度党员大会/党课），支持预览或直接写入台历。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "semester_label": { "type": "string", "description": "学期名称，如 2026年秋季学期" },
                    "start_date": { "type": "string", "description": "学期开始日期 YYYY-MM-DD" },
                    "end_date": { "type": "string", "description": "学期结束日期 YYYY-MM-DD" },
                    "committee_nth": { "type": "integer", "description": "支委会每月第几个星期几（默认 2）" },
                    "committee_weekday": { "type": "integer", "description": "支委会星期几 0=周日..6=周六（默认 3 周三）" },
                    "party_day_nth": { "type": "integer", "description": "主题党日每月第几个星期几（默认 3）" },
                    "party_day_weekday": { "type": "integer", "description": "主题党日星期几（默认 5 周五）" },
                    "assembly_nth": { "type": "integer", "description": "党员大会每季末月第几个星期几（默认 4）" },
                    "assembly_weekday": { "type": "integer", "description": "党员大会星期几（默认 4 周四）" },
                    "lesson_merged_into_assembly": { "type": "boolean", "description": "是否将党课并入党员大会（默认 true）" },
                    "dry_run": { "type": "boolean", "description": "仅预览不写入（默认 false）" }
                },
                "required": ["semester_label", "start_date", "end_date"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_doc_templates",
            "description": "列出三尺台内置 14 套及自定义的党支部公文模板清单与占位符，可选传入 template_id 读取单套完整模板正文。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "template_id": { "type": "string", "description": "可选：指定模板 ID 返回完整模板正文" },
                    "category": { "type": "string", "description": "可选：按模板分类筛选" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "search_knowledge_and_policies",
            "description": "检索三尺台内置政策法规要点、25 步党员发展标准节点材料清单及本支部 60+40 积分细则。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "搜索关键词（留空返回全部摘要）" },
                    "scope": { "type": "string", "description": "范围：all / policy / dev_nodes / point_rules（默认 all）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "create_and_export_official_doc",
            "description": "起草公文材料并可选直接导出符合 GB/T 9704-2012 国标排版的 Word (.docx) 文件，自动按三尺台学期/月份模板存入本地档案柜（或 AI 导出目录）并记录业务关联。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string", "description": "公文标题" },
                    "body": { "type": "string", "description": "公文正文（支持一、/（一）/1./落款与日期排版识别）" },
                    "category": { "type": "string", "description": "材料分类，如 会议通知/会议记录/工作总结/请示报告" },
                    "template_id": { "type": "string", "description": "来源模板 ID（可选）" },
                    "event_id": { "type": "string", "description": "关联的台历事件 ID（可选）" },
                    "save_to_docs_ledger": { "type": "boolean", "description": "是否同时保存到三尺台材料库台账（默认 true）" },
                    "export_docx": { "type": "boolean", "description": "是否生成 GB/T 9704 标准 .docx 文件（默认 true）" },
                    "target_mode": { "type": "string", "description": "落盘位置：archive（默认，按学期/月份规则归入档案柜）| ai_exports（归入档案柜 AI导出/）| mcp_exports（数据目录 mcp-exports/）" },
                    "rel_dir": { "type": "string", "description": "可选：指定档案柜内目标子目录相对路径" },
                    "event_date": { "type": "string", "description": "用于推导学期/月份目录的日期 YYYY-MM-DD（默认今日）" }
                },
                "required": ["title", "body"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "list_archive_tree",
            "description": "浏览本地档案柜目录树、列出指定目录条目或按文件名搜索（仅元数据，不读取已有文件内容）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "rel_path": { "type": "string", "description": "相对路径，留空表示档案柜根目录" },
                    "mode": { "type": "string", "description": "list（列目录，默认）| tree（目录树）| search（按文件名搜索）| recent（最近修改文件）" },
                    "query": { "type": "string", "description": "mode=search 时的文件名关键词" },
                    "max_depth": { "type": "integer", "description": "mode=tree 时的最大深度（默认 3）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "inspect_archive_gaps",
            "description": "档案柜缺口巡检（仅扫描目录与关联元数据、不读文件内容）：排查哪些已完成或近期的组织生活会议尚未在档案柜建立关联归档，并给出推荐目录路径。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "start_date": { "type": "string", "description": "检查起止日期 YYYY-MM-DD（默认近 90 天）" },
                    "end_date": { "type": "string", "description": "结束日期 YYYY-MM-DD（默认今日）" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "init_archive_folders",
            "description": "按三尺台学期/月份/事项模板在本地档案柜创建规范文件夹（支持单目录、按事件自动建目录或一键初始化整学期月份骨架）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "description": "single（新建指定 rel_path）| task（按日期和事项名推导并建目录）| semester（一键初始化本学期全部月份目录）" },
                    "rel_path": { "type": "string", "description": "mode=single 时的相对路径" },
                    "date": { "type": "string", "description": "参考日期 YYYY-MM-DD（默认今日）" },
                    "task_title": { "type": "string", "description": "mode=task 时的事项名称" },
                    "include_preset_subfolders": { "type": "boolean", "description": "是否同时在月度目录下创建预设分类子文件夹（默认 false）" }
                },
                "required": ["mode"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "save_text_to_archive",
            "description": "将新建的 Markdown、会议纪要草稿、计划或 CSV 文本直接写入本地档案柜（仅允许新建或重命名避冲突，不覆写已有文件）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "filename": { "type": "string", "description": "文件名，如 2026-12月度工作计划.md" },
                    "content": { "type": "string", "description": "UTF-8 文本内容" },
                    "rel_dir": { "type": "string", "description": "可选：目标目录相对路径（留空则按学期/月份规则自动归档）" },
                    "target_mode": { "type": "string", "description": "archive（默认）| ai_exports" },
                    "source_module": { "type": "string", "description": "关联业务模块：docs/meetings/calendar/fees/manual（默认 manual）" },
                    "source_id": { "type": "string", "description": "关联业务记录 ID（可选）" },
                    "event_date": { "type": "string", "description": "归档参考日期 YYYY-MM-DD（可选）" }
                },
                "required": ["filename", "content"],
                "additionalProperties": false
            }
        }),
        json!({
            "name": "export_masked_report",
            "description": "导出严格零个人隐私的支部汇总统计报表（Markdown / CSV / JSON）或空白花名册导入模板到档案柜/AI导出目录。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "report_type": { "type": "string", "description": "branch_summary（支部汇总报表，默认）| fee_summary（党费按月汇总率）| blank_member_template（空白花名册 CSV 模板）" },
                    "format": { "type": "string", "description": "md（默认）| csv | json" },
                    "year_month": { "type": "string", "description": "统计月份 YYYY-MM（可选）" },
                    "target_mode": { "type": "string", "description": "archive | ai_exports（默认）| mcp_exports" }
                },
                "additionalProperties": false
            }
        }),
        json!({
            "name": "create_backup_snapshot",
            "description": "立即触发一份本地手动环形快照留底（存入桌面数据目录 snapshots/manual/，可在设置页随时查看与恢复）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "label": { "type": "string", "description": "快照备注名（可选）" }
                },
                "additionalProperties": false
            }
        }),
    ]
}

pub fn is_default_tool(name: &str) -> bool {
    matches!(
        name,
        "get_workspace_overview"
            | "get_branch_health_report"
            | "list_calendar_events"
            | "create_calendar_event"
            | "update_calendar_event"
            | "list_monthly_tasks"
            | "generate_semester_schedule"
            | "list_doc_templates"
            | "search_knowledge_and_policies"
            | "create_and_export_official_doc"
            | "list_archive_tree"
            | "inspect_archive_gaps"
            | "init_archive_folders"
            | "save_text_to_archive"
            | "export_masked_report"
            | "create_backup_snapshot"
    )
}

pub fn ensure_payload_object(payload: &mut Value) {
    if !payload.is_object() {
        *payload = json!({
            "schemaVersion": 8,
            "app_version": APP_VERSION_STR,
            "exported_at": chrono::Utc::now().to_rfc3339(),
            "branch_name": "智感硕博党支部",
            "members": [],
            "seat_maps": [],
            "cal_events": [],
            "dev_stages": [],
            "fee_records": [],
            "talks": [],
            "doc_templates": builtin_doc_templates(),
            "docs": [],
            "attendance": [],
            "point_records": [],
            "point_vetoes": [],
            "transfer_records": [],
            "volunteer_activities": []
        });
    }
}

pub fn ensure_array_field<'a>(payload: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    ensure_payload_object(payload);
    let obj = payload.as_object_mut().unwrap();
    if !obj.get(key).is_some_and(|v| v.is_array()) {
        obj.insert(key.to_string(), Value::Array(Vec::new()));
    }
    obj.get_mut(key).unwrap().as_array_mut().unwrap()
}

pub fn make_short_id(prefix: &str) -> String {
    let ts = now_millis();
    let tail = ts % 1_000_000_000;
    let seq = ID_SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}-{tail:x}-{seq:x}")
}

/// 活跃在册口径（与前端 workspace-presets.ts::isMemberActive 严格一致：不含转出办理中/转入待核查/已转出/停止发展）
pub fn is_member_active(m: &Value) -> bool {
    let status = m
        .get("lifecycle_status")
        .and_then(|v| v.as_str())
        .unwrap_or("在册正常");
    matches!(status, "在册正常" | "流出党员" | "流入党员")
}

/// 正式组织关系在本支部口径（用于党费应缴与支部正式统计，排除流入党员与转入待核查）
pub fn is_member_in_branch_roster(m: &Value) -> bool {
    let status = m
        .get("lifecycle_status")
        .and_then(|v| v.as_str())
        .unwrap_or("在册正常");
    matches!(status, "在册正常" | "流出党员" | "转出办理中")
}

/// 未归档成员口径（含在册与转入/转出办理中，排除已转出与停止发展）
pub fn is_member_in_roster(m: &Value) -> bool {
    let status = m
        .get("lifecycle_status")
        .and_then(|v| v.as_str())
        .unwrap_or("在册正常");
    !matches!(status, "已转出" | "停止发展")
}

/// 拆分重复事件展开实例 ID（支持 `{base}-occ-{YYYY-MM-DD}` 与 `{base}~occ~{YYYY-MM-DD}`）
pub fn parse_occurrence_id(raw_id: &str) -> Option<(&str, &str)> {
    for sep in ["-occ-", "~occ~"] {
        if let Some((base, occ_date)) = raw_id.rsplit_once(sep) {
            if !base.is_empty() && parse_iso_date(occ_date).is_ok() {
                return Some((base, occ_date));
            }
        }
    }
    None
}

fn month_end_date(year: i32, month: u32) -> Result<NaiveDate, String> {
    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    }
    .ok_or_else(|| format!("非法年月: {year}-{month:02}"))?;
    next_month
        .pred_opt()
        .ok_or_else(|| format!("无法计算月末日期: {year}-{month:02}"))
}

fn quarter_end_date(year: i32, q_start_month: u32) -> Result<NaiveDate, String> {
    let next_q = if q_start_month + 3 > 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, q_start_month + 3, 1)
    }
    .ok_or_else(|| format!("非法季度: {year}-Q{}", (q_start_month - 1) / 3 + 1))?;
    next_q
        .pred_opt()
        .ok_or_else(|| format!("无法计算季度末日期: {year}"))
}

const MAX_CALENDAR_EXPAND_DAYS: i64 = 1096;

/// 展开重复日程到 [range_start, range_end]（带 3 年跨度安全上限，支持 daily/weekly/monthly/yearly）
pub fn expand_calendar_events(cal_events: &[Value], range_start: &str, range_end: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let start_d = NaiveDate::parse_from_str(range_start, "%Y-%m-%d").ok();
    let end_d = NaiveDate::parse_from_str(range_end, "%Y-%m-%d").ok();
    let clamped_end_d = match (start_d, end_d) {
        (Some(s), Some(e)) => Some(e.min(s + Duration::days(MAX_CALENDAR_EXPAND_DAYS))),
        (_, e) => e,
    };

    for ev in cal_events {
        let rec = ev.get("recurrence").filter(|r| r.is_object());
        if rec.is_none() {
            let d = ev.get("date").and_then(|v| v.as_str()).unwrap_or("");
            if d >= range_start && d <= range_end {
                out.push(ev.clone());
            }
            continue;
        }
        let Some(r) = rec else { continue };
        let (Some(q_start), Some(q_end)) = (start_d, clamped_end_d) else {
            continue;
        };
        let freq = r.get("freq").and_then(|v| v.as_str()).unwrap_or("");
        let by = r.get("by").and_then(|v| v.as_str()).unwrap_or("");
        let r_start = r
            .get("range")
            .and_then(|v| v.as_array())
            .and_then(|a| a.first())
            .and_then(|v| v.as_str())
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .unwrap_or(q_start);
        let r_end = r
            .get("range")
            .and_then(|v| v.as_array())
            .and_then(|a| a.get(1))
            .and_then(|v| v.as_str())
            .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok())
            .unwrap_or(q_end);
        let scan_start = r_start.max(q_start - Duration::days(31));
        let scan_end = r_end.min(q_end + Duration::days(31));
        if scan_start > scan_end {
            continue;
        }
        let skip: HashSet<String> = r
            .get("skip")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
            .unwrap_or_default();
        let overrides: HashMap<String, Value> = r
            .get("overrides")
            .and_then(|v| v.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|o| {
                        let dt = o.get("date")?.as_str()?.to_string();
                        Some((dt, o.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default();

        let mut dates: Vec<String> = Vec::new();
        if freq == "daily" {
            let mut d = scan_start;
            while d <= scan_end && dates.len() < 1200 {
                dates.push(d.format("%Y-%m-%d").to_string());
                match d.succ_opt() {
                    Some(next) => d = next,
                    None => break,
                }
            }
        } else if freq == "yearly" {
            let base_d = ev
                .get("date")
                .and_then(|v| v.as_str())
                .and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok());
            if let Some(bd) = base_d {
                for y in scan_start.year()..=scan_end.year() {
                    if let Some(cand) = NaiveDate::from_ymd_opt(y, bd.month(), bd.day()) {
                        if cand >= scan_start && cand <= scan_end {
                            dates.push(cand.format("%Y-%m-%d").to_string());
                        }
                    }
                }
            }
        } else {
            let mut cy = scan_start.year();
            let mut cm = scan_start.month();
            while (cy, cm) <= (scan_end.year(), scan_end.month()) {
                if freq == "monthly" {
                    if let Some(cand) = monthly_candidate_date(cy, cm, by) {
                        if cand >= scan_start && cand <= scan_end {
                            dates.push(cand.format("%Y-%m-%d").to_string());
                        }
                    }
                } else if freq == "weekly" {
                    if let Some(wd) = parse_weekday_en(by) {
                        if let Some(mut day) = NaiveDate::from_ymd_opt(cy, cm, 1) {
                            while day.month() == cm {
                                if day.weekday() == wd && day >= scan_start && day <= scan_end {
                                    dates.push(day.format("%Y-%m-%d").to_string());
                                }
                                let Some(next) = day.succ_opt() else { break };
                                day = next;
                            }
                        }
                    }
                }
                if cm == 12 {
                    cy += 1;
                    cm = 1;
                } else {
                    cm += 1;
                }
            }
        }

        let base_id = ev.get("id").and_then(|v| v.as_str()).unwrap_or("");
        for dt in dates {
            if skip.contains(&dt) {
                continue;
            }
            let ov = overrides.get(&dt);
            let eff_date = ov
                .and_then(|o| o.get("new_date"))
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(&dt)
                .to_string();
            if eff_date.as_str() < range_start || eff_date.as_str() > range_end {
                continue;
            }
            let mut inst = ev.clone();
            if let Some(obj) = inst.as_object_mut() {
                if let Some(ov_obj) = ov.and_then(|v| v.as_object()) {
                    for (k, v) in ov_obj {
                        obj.insert(k.clone(), v.clone());
                    }
                }
                obj.insert("id".to_string(), Value::String(format!("{base_id}-occ-{dt}")));
                obj.insert("date".to_string(), Value::String(eff_date));
                obj.insert("recurrence".to_string(), Value::Null);
            }
            out.push(inst);
        }
    }
    out.sort_by(|a, b| {
        let da = a.get("date").and_then(|v| v.as_str()).unwrap_or("");
        let db = b.get("date").and_then(|v| v.as_str()).unwrap_or("");
        da.cmp(db)
    });
    out
}

fn parse_weekday_en(s: &str) -> Option<Weekday> {
    match s.to_ascii_lowercase().as_str() {
        "sunday" => Some(Weekday::Sun),
        "monday" => Some(Weekday::Mon),
        "tuesday" => Some(Weekday::Tue),
        "wednesday" => Some(Weekday::Wed),
        "thursday" => Some(Weekday::Thu),
        "friday" => Some(Weekday::Fri),
        "saturday" => Some(Weekday::Sat),
        _ => None,
    }
}

fn weekday_from_js_index(idx: i64) -> Weekday {
    match idx.rem_euclid(7) {
        0 => Weekday::Sun,
        1 => Weekday::Mon,
        2 => Weekday::Tue,
        3 => Weekday::Wed,
        4 => Weekday::Thu,
        5 => Weekday::Fri,
        _ => Weekday::Sat,
    }
}

pub fn nth_weekday_of_month(year: i32, month: u32, weekday: Weekday, nth: i32) -> Option<NaiveDate> {
    let first = NaiveDate::from_ymd_opt(year, month, 1)?;
    let next_month = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)?
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)?
    };
    let last = next_month.pred_opt()?;
    if nth == -1 {
        let mut d = last;
        while d.weekday() != weekday {
            d = d.pred_opt()?;
        }
        return Some(d);
    }
    let mut d = first;
    let mut count = 0;
    while d <= last {
        if d.weekday() == weekday {
            count += 1;
            if count == nth {
                return Some(d);
            }
        }
        d = d.succ_opt()?;
    }
    None
}

fn monthly_candidate_date(year: i32, month: u32, by: &str) -> Option<NaiveDate> {
    if let Some(rest) = by.strip_prefix("day_") {
        let day: u32 = rest.parse().ok()?;
        return NaiveDate::from_ymd_opt(year, month, day);
    }
    let (ord_s, wd_s) = by.split_once('_')?;
    let nth = match ord_s {
        "first" => 1,
        "second" => 2,
        "third" => 3,
        "fourth" => 4,
        "fifth" => 5,
        "last" => -1,
        _ => return None,
    };
    let wd = parse_weekday_en(wd_s)?;
    nth_weekday_of_month(year, month, wd, nth)
}

pub fn upsert_archive_link_in_payload(
    payload: &mut Value,
    rel_path: &str,
    source_module: &str,
    source_id: Option<&str>,
    source_label: Option<&str>,
    event_date: Option<&str>,
) {
    let clean = rel_path.replace('\\', "/").trim_matches('/').to_string();
    if clean.is_empty() {
        return;
    }
    let links = ensure_array_field(payload, "archive_links");
    links.retain(|it| it.get("relPath").and_then(|v| v.as_str()) != Some(clean.as_str()));
    let mut entry = serde_json::Map::new();
    entry.insert("id".to_string(), Value::String(make_short_id("al")));
    entry.insert("relPath".to_string(), Value::String(clean));
    entry.insert("sourceModule".to_string(), Value::String(source_module.to_string()));
    if let Some(sid) = source_id.filter(|s| !s.trim().is_empty()) {
        entry.insert("sourceId".to_string(), Value::String(sid.to_string()));
    }
    if let Some(lbl) = source_label.filter(|s| !s.trim().is_empty()) {
        entry.insert("sourceLabel".to_string(), Value::String(lbl.to_string()));
    }
    if let Some(ed) = event_date.filter(|s| !s.trim().is_empty()) {
        entry.insert("eventDate".to_string(), Value::String(ed.to_string()));
    }
    entry.insert("archivedAt".to_string(), Value::String(chrono::Utc::now().to_rfc3339()));
    links.push(Value::Object(entry));
}

pub struct ExportWriteRequest<'a> {
    pub target_mode: &'a str,
    pub rel_dir: Option<&'a str>,
    pub filename: &'a str,
    pub bytes: &'a [u8],
    pub event_date: Option<&'a str>,
    pub source_module: &'a str,
    pub source_id: Option<&'a str>,
    pub source_label: Option<&'a str>,
    /// 当工作台/MCP 已关闭「档案柜」模块时为 false，自动降级为仅写入独立 mcp-exports/ 目录且不写 archive_links
    pub allow_archive_write: bool,
}

pub fn format_task_folder_name(cfg: Option<&Value>, date: &str, kind: &str, title: &str) -> String {
    let pattern = cfg
        .and_then(|c| c.get("taskFolderPattern"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("{date}_{title}");
    let clean_kind = if kind.trim().is_empty() { "事项" } else { kind.trim() };
    let rendered = pattern
        .replace("{date}", date)
        .replace("{kind}", clean_kind)
        .replace("{title}", title);
    sanitize_archive_segment(&rendered)
}

/// 写入导出文件：返回 (rel_path, abs_path, mutated_payload_archive_links)
pub fn write_exported_bytes(
    data_dir: &Path,
    archive_dir: &Path,
    payload: &mut Value,
    req: ExportWriteRequest<'_>,
) -> Result<(String, PathBuf, bool), String> {
    if !matches!(req.target_mode, "archive" | "ai_exports" | "mcp_exports") {
        return Err(format!(
            "不支持的 target_mode: {}（仅允许 archive / ai_exports / mcp_exports）",
            req.target_mode
        ));
    }
    let effective_mode = if !req.allow_archive_write && req.target_mode != "mcp_exports" {
        "mcp_exports"
    } else {
        req.target_mode
    };
    let validated_event_date = match req.event_date.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => Some(parse_iso_date(raw)?),
        None => None,
    };
    let clean_name = sanitize_archive_segment(req.filename);
    if clean_name.is_empty() {
        return Err("导出文件名不合法".to_string());
    }
    if effective_mode == "mcp_exports" {
        let ym = validated_event_date
            .map(|d| format!("{:04}-{:02}", d.year(), d.month()))
            .unwrap_or_else(|| Local::now().format("%Y-%m").to_string());
        let out_dir = data_dir.join("mcp-exports").join(&ym);
        fs::create_dir_all(&out_dir).map_err(|e| e.to_string())?;
        let target = out_dir.join(&clean_name);
        let tmp_name = format!("{}.{}.tmp", clean_name, make_short_id("exp"));
        atomic_write_file(&out_dir, &target, &tmp_name, req.bytes)?;
        return Ok((format!("mcp-exports/{ym}/{clean_name}"), target, false));
    }

    let dir_rel = if let Some(custom) = req.rel_dir.filter(|s| !s.trim().is_empty()) {
        custom.replace('\\', "/").trim_matches('/').to_string()
    } else if effective_mode == "ai_exports" {
        let ym = validated_event_date
            .map(|d| format!("{:04}-{:02}", d.year(), d.month()))
            .unwrap_or_else(|| Local::now().format("%Y-%m").to_string());
        format!("AI导出/{ym}")
    } else {
        let cfg = payload.get("archive_template_config");
        let date_str = validated_event_date.map(|d| d.format("%Y-%m-%d").to_string());
        let (_, _, full_dir) = resolve_archive_paths(date_str.as_deref(), cfg, None);
        full_dir
    };

    let rel_path = if dir_rel.is_empty() {
        clean_name.clone()
    } else {
        format!("{dir_rel}/{clean_name}")
    };
    let b64 = encode_base64(req.bytes);
    let entry = archive_fs::write_file_base64(archive_dir, &rel_path, &b64, "rename")?;
    upsert_archive_link_in_payload(
        payload,
        &entry.rel_path,
        req.source_module,
        req.source_id,
        req.source_label,
        req.event_date,
    );
    let abs = archive_dir.join(&entry.rel_path);
    Ok((entry.rel_path, abs, true))
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = *chunk.get(1).unwrap_or(&0);
        let b2 = *chunk.get(2).unwrap_or(&0);
        out.push(TABLE[(b0 >> 2) as usize] as char);
        out.push(TABLE[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(b2 & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn execute_default_tool(
    name: &str,
    args: &Value,
    payload: &mut Value,
    data_dir: &Path,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    ensure_payload_object(payload);

    match name {
        "get_workspace_overview" => tool_workspace_overview(payload, policy),
        "get_branch_health_report" => tool_branch_health_report(args, payload, policy),
        "list_calendar_events" => tool_list_calendar_events(args, payload, policy),
        "create_calendar_event" => tool_create_calendar_event(args, payload, policy.strict_zero_pii),
        "update_calendar_event" => tool_update_calendar_event(args, payload, policy.strict_zero_pii),
        "list_monthly_tasks" => tool_list_monthly_tasks(args, payload, policy.strict_zero_pii),
        "generate_semester_schedule" => tool_generate_semester_schedule(args, payload, policy),
        "list_doc_templates" => tool_list_doc_templates(args, payload, policy.strict_zero_pii),
        "search_knowledge_and_policies" => tool_search_knowledge_and_policies(args, payload, policy),
        "create_and_export_official_doc" => {
            tool_create_and_export_official_doc(args, payload, data_dir, archive_dir, policy)
        }
        "list_archive_tree" => tool_list_archive_tree(args, payload, archive_dir, policy.strict_zero_pii),
        "inspect_archive_gaps" => tool_inspect_archive_gaps(args, payload, archive_dir, policy),
        "init_archive_folders" => tool_init_archive_folders(args, payload, archive_dir),
        "save_text_to_archive" => tool_save_text_to_archive(args, payload, data_dir, archive_dir, policy),
        "export_masked_report" => tool_export_masked_report(args, payload, data_dir, archive_dir, policy),
        "create_backup_snapshot" => tool_create_backup_snapshot(args, payload, data_dir),
        _ => Err(format!("未知工具: {name}")),
    }
}

fn tool_workspace_overview(payload: &Value, policy: McpToolPolicy<'_>) -> Result<ToolExecutionOutcome, String> {
    let eff = policy.eff_modules;
    let raw_branch_name = payload
        .get("branch_name")
        .and_then(|v| v.as_str())
        .unwrap_or("未命名党支部");
    let member_names = if policy.strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let branch_name = if policy.strict_zero_pii {
        scrub_free_text_zero_pii(raw_branch_name, &member_names)
    } else {
        raw_branch_name.to_string()
    };

    let mut data = serde_json::Map::new();
    data.insert("privacy_protection".to_string(), Value::Bool(policy.strict_zero_pii));
    data.insert("branch_name".to_string(), Value::String(branch_name.clone()));

    if eff.is_scope_enabled("ledger.members") {
        let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let mut by_type: HashMap<String, usize> = HashMap::new();
        let mut by_lifecycle: HashMap<String, usize> = HashMap::new();
        let mut active_count = 0usize;
        for m in members {
            let lc = m.get("lifecycle_status").and_then(|v| v.as_str()).unwrap_or("在册正常");
            *by_lifecycle.entry(lc.to_string()).or_insert(0) += 1;
            if is_member_active(m) {
                active_count += 1;
                let tp = m.get("type").and_then(|v| v.as_str()).unwrap_or("其他");
                *by_type.entry(tp.to_string()).or_insert(0) += 1;
            }
        }
        data.insert(
            "member_counts".to_string(),
            json!({
                "total_records": members.len(),
                "active_roster": active_count,
                "by_type": by_type,
                "by_lifecycle": by_lifecycle
            }),
        );
    }

    if eff.is_scope_enabled("structure") {
        let party_groups: Vec<String> = payload
            .get("party_groups")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str())
                    .map(|s| {
                        if policy.strict_zero_pii {
                            scrub_free_text_zero_pii(s, &member_names)
                        } else {
                            s.to_string()
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let committee_structure: Vec<Value> = effective_committee_slots(payload)
            .iter()
            .map(|s| {
                let title_raw = s.get("title").and_then(|v| v.as_str()).unwrap_or("");
                let duty_raw = s.get("duty").and_then(|v| v.as_str()).unwrap_or("");
                json!({
                    "title": if policy.strict_zero_pii { scrub_free_text_zero_pii(title_raw, &member_names) } else { title_raw.to_string() },
                    "level": s.get("level").and_then(|v| v.as_str()).unwrap_or("committee"),
                    "duty": if policy.strict_zero_pii { scrub_free_text_zero_pii(duty_raw, &member_names) } else { duty_raw.to_string() },
                    "occupied": s.get("member_id").is_some_and(|v| v.is_string() && !v.as_str().unwrap_or("").is_empty())
                })
            })
            .collect();
        data.insert("party_groups".to_string(), json!(party_groups));
        data.insert("committee_structure".to_string(), json!(committee_structure));
    }

    let mut module_counts = serde_json::Map::new();
    if eff.is_scope_enabled("calendar") {
        let cal_count = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        module_counts.insert("calendar_events".to_string(), json!(cal_count));
    }
    if eff.is_scope_enabled("library.docs") {
        let docs_count = payload.get("docs").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        let tpl_count = payload
            .get("doc_templates")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .filter(|&n| n > 0)
            .unwrap_or_else(|| builtin_doc_templates().len());
        module_counts.insert("doc_templates".to_string(), json!(tpl_count));
        module_counts.insert("saved_docs".to_string(), json!(docs_count));
    }
    if eff.is_scope_enabled("ledger.talks") {
        let talks_count = payload.get("talks").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
        module_counts.insert("talks".to_string(), json!(talks_count));
    }
    if eff.is_scope_enabled("ledger.volunteer") {
        let vol_count = payload
            .get("volunteer_activities")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        module_counts.insert("volunteer_activities".to_string(), json!(vol_count));
    }
    if eff.is_scope_enabled("archive") {
        let archive_links_count = payload
            .get("archive_links")
            .and_then(|v| v.as_array())
            .map(|a| a.len())
            .unwrap_or(0);
        module_counts.insert("archive_links".to_string(), json!(archive_links_count));
    }
    data.insert("module_counts".to_string(), Value::Object(module_counts));

    Ok(ToolExecutionOutcome {
        data: Value::Object(data),
        mutated: false,
        summary: format!("读取工作台聚合概览（{branch_name}）"),
        snapshot_label: None,
    })
}

fn tool_branch_health_report(
    args: &Value,
    payload: &Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let eff = policy.eff_modules;
    let today = Local::now().date_naive();
    let (year_num, month_num, ym) = match args
        .get("year_month")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_year_month(raw)?,
        None => (today.year(), today.month(), today.format("%Y-%m").to_string()),
    };
    let month_start = format!("{year_num:04}-{month_num:02}-01");
    let month_end = month_end_date(year_num, month_num)?.format("%Y-%m-%d").to_string();
    let today_str = today.format("%Y-%m-%d").to_string();
    let members = payload.get("members").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);

    let mut data = serde_json::Map::new();
    let mut suggestions: Vec<String> = Vec::new();
    data.insert("privacy_protection".to_string(), Value::Bool(policy.strict_zero_pii));
    data.insert("year_month".to_string(), Value::String(ym.clone()));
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

    if eff.is_scope_enabled("calendar") || eff.is_scope_enabled("ledger.meetings") {
        let cal_events = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let expanded_month = expand_calendar_events(cal_events, &month_start, &month_end);
        let q_start_m = ((month_num - 1) / 3) * 3 + 1;
        let q_start = format!("{year_num:04}-{q_start_m:02}-01");
        let q_end = quarter_end_date(year_num, q_start_m)?.format("%Y-%m-%d").to_string();
        let expanded_quarter = expand_calendar_events(cal_events, &q_start, &q_end);

        let count_kind = |list: &[Value], kind: &str| -> usize {
            list.iter()
                .filter(|e| e.get("status").and_then(|v| v.as_str()) != Some("已取消"))
                .filter(|e| e.get("kind").and_then(|v| v.as_str()) == Some(kind))
                .count()
        };

        let committee_cnt = count_kind(&expanded_month, "支委会");
        let party_day_cnt = count_kind(&expanded_month, "主题党日");
        let group_cnt = count_kind(&expanded_month, "党小组会");
        let assembly_q_cnt = count_kind(&expanded_quarter, "党员大会");
        let lesson_q_cnt = count_kind(&expanded_quarter, "党课");

        let overdue_events = expanded_month
            .iter()
            .filter(|e| {
                let st = e.get("status").and_then(|v| v.as_str()).unwrap_or("计划");
                let dt = e.get("date").and_then(|v| v.as_str()).unwrap_or("");
                (st == "计划" || st == "进行中") && dt < today_str.as_str()
            })
            .count();

        if committee_cnt == 0 {
            suggestions.push(format!("{ym} 尚未安排支部委员会（条例要求每月至少 1 次）"));
        }
        if party_day_cnt == 0 {
            suggestions.push(format!("{ym} 尚未安排主题党日活动（条例要求每月 1 天）"));
        }
        if assembly_q_cnt == 0 {
            suggestions.push("本季度尚未安排支部党员大会（条例要求每季度 1 次）".to_string());
        }
        if lesson_q_cnt == 0 {
            suggestions.push("本季度尚未安排党课（条例要求每季度至少 1 次，可并入党员大会）".to_string());
        }
        data.insert(
            "meetings_compliance".to_string(),
            json!({
                "monthly_committee": { "count": committee_cnt, "target": 1, "met": committee_cnt >= 1 },
                "monthly_party_day": { "count": party_day_cnt, "target": 1, "met": party_day_cnt >= 1 },
                "monthly_party_group": { "count": group_cnt, "target": 1, "met": group_cnt >= 1 },
                "quarterly_assembly": { "count": assembly_q_cnt, "target": 1, "met": assembly_q_cnt >= 1 },
                "quarterly_lesson": { "count": lesson_q_cnt, "target": 1, "met": lesson_q_cnt >= 1 },
                "overdue_events_in_month": overdue_events
            }),
        );
    }

    if eff.is_scope_enabled("ledger.fees") {
        let fee_eligible_ids: HashSet<&str> = members
            .iter()
            .filter(|m| is_member_in_branch_roster(m))
            .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
            .filter_map(|m| m.get("id").and_then(|v| v.as_str()))
            .collect();
        let fees = payload.get("fee_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let mut fee_paid = 0usize;
        let mut fee_unpaid = 0usize;
        let mut fee_exempt = 0usize;
        for f in fees {
            if f.get("year_month").and_then(|v| v.as_str()) != Some(ym.as_str()) {
                continue;
            }
            let mid = f.get("member_id").and_then(|v| v.as_str()).unwrap_or("");
            if !fee_eligible_ids.contains(mid) {
                continue;
            }
            match f.get("status").and_then(|v| v.as_str()).unwrap_or("") {
                "已缴" => fee_paid += 1,
                "欠缴" => fee_unpaid += 1,
                "减免" | "未在校" => fee_exempt += 1,
                _ => {}
            }
        }
        let fee_unrecorded = fee_eligible_ids
            .len()
            .saturating_sub(fee_paid + fee_unpaid + fee_exempt);
        if fee_unpaid + fee_unrecorded > 0 {
            suggestions.push(format!(
                "{ym} 尚有 {} 名党员未完成党费登记或欠缴，建议及时核对",
                fee_unpaid + fee_unrecorded
            ));
        }
        data.insert(
            "fees_summary".to_string(),
            json!({
                "eligible_party_members": fee_eligible_ids.len(),
                "paid": fee_paid,
                "unpaid": fee_unpaid,
                "exempt_or_away": fee_exempt,
                "unrecorded": fee_unrecorded,
                "paid_rate": if fee_eligible_ids.is_empty() { 1.0 } else { (fee_paid as f64) / (fee_eligible_ids.len() as f64) }
            }),
        );
    }

    if eff.is_scope_enabled("ledger.talks") {
        // 与前端谈心谈话页统计口径一致：仅统计在册正式党员 + 预备党员
        let party_member_ids: HashSet<&str> = members
            .iter()
            .filter(|m| is_member_active(m))
            .filter(|m| matches!(m.get("type").and_then(|v| v.as_str()), Some("正式党员" | "预备党员")))
            .filter_map(|m| m.get("id").and_then(|v| v.as_str()))
            .collect();
        let talks = payload.get("talks").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
        let year_prefix = format!("{year_num}-");
        let mut talked_this_year: HashSet<&str> = HashSet::new();
        for t in talks {
            if t.get("date")
                .and_then(|v| v.as_str())
                .is_some_and(|d| d.starts_with(&year_prefix))
            {
                if let Some(mids) = t.get("member_ids").and_then(|v| v.as_array()) {
                    for id in mids.iter().filter_map(|v| v.as_str()) {
                        if party_member_ids.contains(id) {
                            talked_this_year.insert(id);
                        }
                    }
                }
            }
        }
        let talk_gap_count = party_member_ids.len().saturating_sub(talked_this_year.len());
        if talk_gap_count > 0 {
            suggestions.push(format!(
                "{year_num} 年度仍有 {talk_gap_count} 位党员尚未记录谈心谈话"
            ));
        }
        data.insert(
            "talks_summary".to_string(),
            json!({
                "year": year_num,
                "party_members": party_member_ids.len(),
                "active_members": party_member_ids.len(),
                "covered_count": talked_this_year.len(),
                "uncovered_gap_count": talk_gap_count
            }),
        );
    }

    if eff.is_scope_enabled("ledger.development") {
        let mut dev_funnel: HashMap<String, usize> = HashMap::new();
        let mut probation_due_30d = 0usize;
        let in_30d = (today + Duration::days(30)).format("%Y-%m-%d").to_string();
        for m in members.iter().filter(|m| is_member_active(m)) {
            let tp = m.get("type").and_then(|v| v.as_str()).unwrap_or("其他");
            *dev_funnel.entry(tp.to_string()).or_insert(0) += 1;
            if tp == "预备党员" {
                let full = m.get("full_date").and_then(|v| v.as_str()).unwrap_or("");
                if !full.is_empty() && full >= today_str.as_str() && full <= in_30d.as_str() {
                    probation_due_30d += 1;
                }
            }
        }
        if probation_due_30d > 0 {
            suggestions.push(format!(
                "未来 30 天内有 {probation_due_30d} 位预备党员预备期届满，建议提前筹备转正流程"
            ));
        }
        data.insert("development_funnel".to_string(), json!(dev_funnel));
        data.insert("probation_due_within_30_days".to_string(), json!(probation_due_30d));
    }

    if eff.is_scope_enabled("ledger.transfers") {
        let transfers = payload
            .get("transfer_records")
            .and_then(|v| v.as_array())
            .map(|a| a.as_slice())
            .unwrap_or(&[]);
        let open_transfer_out = transfers
            .iter()
            .filter(|r| {
                r.get("direction").and_then(|v| v.as_str()) == Some("out")
                    && r.get("status").and_then(|v| v.as_str()) == Some("办理中")
            })
            .count();
        let open_transfer_in = transfers
            .iter()
            .filter(|r| {
                r.get("direction").and_then(|v| v.as_str()) == Some("in")
                    && r.get("status").and_then(|v| v.as_str()) == Some("办理中")
            })
            .count();
        data.insert(
            "transfers_in_progress".to_string(),
            json!({
                "outgoing_pending_receipt": open_transfer_out,
                "incoming_pending_audit": open_transfer_in
            }),
        );
    }

    data.insert("action_suggestions".to_string(), json!(suggestions));

    Ok(ToolExecutionOutcome {
        data: Value::Object(data),
        mutated: false,
        summary: format!("生成 {ym} 支部合规体检报告"),
        snapshot_label: None,
    })
}

fn tool_list_calendar_events(
    args: &Value,
    payload: &Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let today = Local::now().date_naive();
    let default_start = format!("{:04}-{:02}-01", today.year(), today.month());
    let default_end = month_end_date(today.year(), today.month())?.format("%Y-%m-%d").to_string();

    let start_d = match args
        .get("start_date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_iso_date(raw)?,
        None => parse_iso_date(&default_start)?,
    };
    let end_d = match args
        .get("end_date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_iso_date(raw)?,
        None => parse_iso_date(&default_end)?,
    };
    if start_d > end_d {
        return Err("start_date 不能晚于 end_date".to_string());
    }
    if (end_d - start_d).num_days() > MAX_CALENDAR_EXPAND_DAYS {
        return Err("单次日程查询跨度不能超过 3 年（1096 天）".to_string());
    }
    let start_date = start_d.format("%Y-%m-%d").to_string();
    let end_date = end_d.format("%Y-%m-%d").to_string();
    let category_filter = args.get("category").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());
    let status_filter = args.get("status").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());

    let cal_events = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let member_names = if policy.strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let expanded = expand_calendar_events(cal_events, &start_date, &end_date);

    let items: Vec<Value> = expanded
        .iter()
        .filter(|e| category_filter.is_none_or(|c| e.get("category").and_then(|v| v.as_str()) == Some(c)))
        .filter(|e| status_filter.is_none_or(|s| e.get("status").and_then(|v| v.as_str()) == Some(s)))
        .map(|e| {
            if policy.strict_zero_pii {
                project_calendar_event_default(e, &member_names)
            } else {
                e.clone()
            }
        })
        .collect();

    Ok(ToolExecutionOutcome {
        data: json!({
            "start_date": start_date,
            "end_date": end_date,
            "count": items.len(),
            "events": items
        }),
        mutated: false,
        summary: format!("查询台历日程 {start_date} ~ {end_date}（{} 条）", items.len()),
        snapshot_label: None,
    })
}

fn tool_create_calendar_event(
    args: &Value,
    payload: &mut Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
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
        .ok_or_else(|| "date 必须为合法的 YYYY-MM-DD 格式".to_string())?;
    let date = parse_iso_date(date_raw)?.format("%Y-%m-%d").to_string();
    let category = args
        .get("category")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("组织生活");
    if !VALID_CAL_CATEGORIES.contains(&category) {
        return Err(format!(
            "非法的 category「{category}」，仅支持：{}",
            VALID_CAL_CATEGORIES.join("/")
        ));
    }
    let status = args
        .get("status")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("计划");
    if !VALID_CAL_STATUSES.contains(&status) {
        return Err(format!(
            "非法的 status「{status}」，仅支持：{}",
            VALID_CAL_STATUSES.join("/")
        ));
    }

    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };

    let id = make_short_id("ev");
    let mut row = json!({
        "id": id,
        "title": title,
        "date": date,
        "start_time": args.get("start_time").and_then(|v| v.as_str()).unwrap_or(""),
        "end_time": args.get("end_time").and_then(|v| v.as_str()).unwrap_or(""),
        "location": args.get("location").and_then(|v| v.as_str()).unwrap_or(""),
        "category": category,
        "kind": args.get("kind").and_then(|v| v.as_str()).unwrap_or(""),
        "agenda": args.get("agenda").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
        "status": status,
        "note": args.get("note").and_then(|v| v.as_str()).unwrap_or(""),
        "identity": "secretary"
    });
    if let Some(mtid) = args
        .get("monthly_task_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(obj) = row.as_object_mut() {
            obj.insert("monthly_task_id".to_string(), Value::String(mtid.to_string()));
        }
    }

    ensure_array_field(payload, "cal_events").push(row.clone());

    let returned = if strict_zero_pii {
        project_calendar_event_default(&row, &member_names)
    } else {
        row
    };

    Ok(ToolExecutionOutcome {
        data: json!({ "created": true, "event": returned }),
        mutated: true,
        summary: format!("新建台历事件「{title}」（{date}）"),
        snapshot_label: Some(format!("新建事件 {title}")),
    })
}

fn tool_update_calendar_event(
    args: &Value,
    payload: &mut Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let raw_id = args
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "id 不能为空".to_string())?;

    if let Some(title) = args.get("title").and_then(|v| v.as_str()) {
        if title.trim().is_empty() {
            return Err("title 不能为空".to_string());
        }
    }
    let validated_date = match args.get("date").and_then(|v| v.as_str()) {
        Some(raw) => Some(parse_iso_date(raw)?.format("%Y-%m-%d").to_string()),
        None => None,
    };
    if let Some(cat) = args.get("category").and_then(|v| v.as_str()) {
        if !VALID_CAL_CATEGORIES.contains(&cat.trim()) {
            return Err(format!(
                "非法的 category「{cat}」，仅支持：{}",
                VALID_CAL_CATEGORIES.join("/")
            ));
        }
    }
    if let Some(st) = args.get("status").and_then(|v| v.as_str()) {
        if !VALID_CAL_STATUSES.contains(&st.trim()) {
            return Err(format!(
                "非法的 status「{st}」，仅支持：{}",
                VALID_CAL_STATUSES.join("/")
            ));
        }
    }

    let has_patch = [
        "title",
        "date",
        "start_time",
        "end_time",
        "location",
        "category",
        "kind",
        "status",
        "note",
        "agenda",
    ]
    .iter()
    .any(|k| args.get(*k).is_some_and(|v| !v.is_null()));
    if !has_patch {
        return Err("至少需要提供一个待修改的字段".to_string());
    }

    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };

    let events = ensure_array_field(payload, "cal_events");
    let (snapshot, title_after) = if let Some(target) = events
        .iter_mut()
        .find(|e| e.get("id").and_then(|v| v.as_str()) == Some(raw_id))
    {
        let mut title_after = target
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        if let Some(obj) = target.as_object_mut() {
            for field in [
                "title",
                "start_time",
                "end_time",
                "location",
                "category",
                "kind",
                "status",
                "note",
            ] {
                if let Some(val) = args.get(field).and_then(|v| v.as_str()) {
                    let clean = if matches!(field, "title" | "category" | "status") {
                        val.trim()
                    } else {
                        val
                    };
                    obj.insert(field.to_string(), Value::String(clean.to_string()));
                    if field == "title" {
                        title_after = clean.to_string();
                    }
                }
            }
            if let Some(ref d) = validated_date {
                obj.insert("date".to_string(), Value::String(d.clone()));
            }
            if let Some(agenda) = args.get("agenda").and_then(|v| v.as_array()) {
                obj.insert("agenda".to_string(), Value::Array(agenda.clone()));
            }
        }
        (target.clone(), title_after)
    } else if let Some((base_id, occ_date)) = parse_occurrence_id(raw_id) {
        // 支持对 list_calendar_events 展开出的重复事件单次实例写入 recurrence.overrides
        let base = events
            .iter_mut()
            .find(|e| e.get("id").and_then(|v| v.as_str()) == Some(base_id))
            .ok_or_else(|| format!("未找到 ID 为 {raw_id} 的台历事件"))?;
        if !base.get("recurrence").is_some_and(|r| r.is_object()) {
            return Err(format!("事件 {base_id} 并非重复日程，无法按实例 ID {raw_id} 修改"));
        }
        let rec_obj = base
            .get_mut("recurrence")
            .and_then(|v| v.as_object_mut())
            .ok_or_else(|| "重复规则格式异常".to_string())?;
        if !rec_obj.get("overrides").is_some_and(|v| v.is_array()) {
            rec_obj.insert("overrides".to_string(), Value::Array(Vec::new()));
        }
        let ov_list = rec_obj
            .get_mut("overrides")
            .and_then(|v| v.as_array_mut())
            .unwrap();
        let ov_entry = if let Some(existing) = ov_list
            .iter_mut()
            .find(|o| o.get("date").and_then(|v| v.as_str()) == Some(occ_date))
        {
            existing
        } else {
            ov_list.push(json!({ "date": occ_date }));
            ov_list.last_mut().unwrap()
        };
        if let Some(ov_obj) = ov_entry.as_object_mut() {
            for field in [
                "title",
                "start_time",
                "end_time",
                "location",
                "category",
                "kind",
                "status",
                "note",
            ] {
                if let Some(val) = args.get(field).and_then(|v| v.as_str()) {
                    let clean = if matches!(field, "title" | "category" | "status") {
                        val.trim()
                    } else {
                        val
                    };
                    ov_obj.insert(field.to_string(), Value::String(clean.to_string()));
                }
            }
            if let Some(ref d) = validated_date {
                ov_obj.insert("new_date".to_string(), Value::String(d.clone()));
            }
            if let Some(agenda) = args.get("agenda").and_then(|v| v.as_array()) {
                ov_obj.insert("agenda".to_string(), Value::Array(agenda.clone()));
            }
        }
        let applied_ov = ov_entry.clone();
        let mut inst = base.clone();
        if let Some(inst_obj) = inst.as_object_mut() {
            if let Some(ov_obj) = applied_ov.as_object() {
                for (k, v) in ov_obj {
                    inst_obj.insert(k.clone(), v.clone());
                }
            }
            let eff_date = applied_ov
                .get("new_date")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or(occ_date);
            inst_obj.insert("id".to_string(), Value::String(raw_id.to_string()));
            inst_obj.insert("date".to_string(), Value::String(eff_date.to_string()));
            inst_obj.insert("recurrence".to_string(), Value::Null);
        }
        let title_after = inst
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        (inst, title_after)
    } else {
        return Err(format!("未找到 ID 为 {raw_id} 的台历事件"));
    };

    let returned = if strict_zero_pii {
        project_calendar_event_default(&snapshot, &member_names)
    } else {
        snapshot
    };
    let safe_summary_title = if strict_zero_pii {
        scrub_free_text_zero_pii(&title_after, &member_names)
    } else {
        title_after.clone()
    };

    Ok(ToolExecutionOutcome {
        data: json!({ "updated": true, "event": returned }),
        mutated: true,
        summary: format!("更新台历事件「{safe_summary_title}」（{raw_id}）"),
        snapshot_label: Some(format!("更新事件 {title_after}")),
    })
}

fn tool_list_monthly_tasks(
    args: &Value,
    payload: &Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let today = Local::now().date_naive();
    let (year_num, month_num, ym) = match args
        .get("year_month")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_year_month(raw)?,
        None => (today.year(), today.month(), today.format("%Y-%m").to_string()),
    };

    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let templates: Vec<Value> = payload
        .get("monthly_task_templates")
        .and_then(|v| v.as_array())
        .filter(|a| !a.is_empty())
        .cloned()
        .unwrap_or_else(default_monthly_tasks);
    let cal_events = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);

    let m_start = format!("{year_num:04}-{month_num:02}-01");
    let m_end = month_end_date(year_num, month_num)?.format("%Y-%m-%d").to_string();
    let q_start_m = ((month_num - 1) / 3) * 3 + 1;
    let q_start = format!("{year_num:04}-{q_start_m:02}-01");
    let q_end = quarter_end_date(year_num, q_start_m)?.format("%Y-%m-%d").to_string();

    let mut progress = Vec::new();
    for tpl in templates.iter().filter(|t| t.get("enabled").and_then(|v| v.as_bool()) != Some(false)) {
        let cadence = tpl.get("cadence").and_then(|v| v.as_str()).unwrap_or("monthly");
        let year_s = format!("{year_num}-01-01");
        let year_e = format!("{year_num}-12-31");
        let (rs, re) = match cadence {
            "quarterly" => (q_start.as_str(), q_end.as_str()),
            "yearly" => (year_s.as_str(), year_e.as_str()),
            _ => (m_start.as_str(), m_end.as_str()),
        };
        let expanded = expand_calendar_events(cal_events, rs, re);
        let tpl_id = tpl.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let tpl_kind = tpl.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        let tpl_title_raw = tpl.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let tpl_title_lower = tpl_title_raw.to_lowercase();
        let tpl_prefix4: String = tpl_title_lower.chars().take(4).collect();
        let tpl_has_prefix4 = tpl_title_lower.chars().count() >= 4;
        let target = tpl.get("targetCount").and_then(|v| v.as_u64()).unwrap_or(1) as usize;

        let matched: usize = expanded
            .iter()
            .filter(|e| e.get("status").and_then(|v| v.as_str()) != Some("已取消"))
            .filter(|e| {
                if let Some(mid) = e
                    .get("monthly_task_id")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    return mid == tpl_id;
                }
                if matches!(
                    tpl_kind,
                    "支委会" | "主题党日" | "党小组会" | "党员大会" | "党课" | "组织生活会" | "民主评议"
                ) {
                    return e.get("kind").and_then(|v| v.as_str()) == Some(tpl_kind);
                }
                let ev_title = e
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_lowercase();
                if (!tpl_title_lower.is_empty() && ev_title.contains(&tpl_title_lower))
                    || (tpl_has_prefix4 && ev_title.contains(&tpl_prefix4))
                {
                    return true;
                }
                if tpl_id == "mt-fee-check" && ev_title.contains("党费") {
                    return true;
                }
                if tpl_id == "mt-talks" && (ev_title.contains("谈心") || ev_title.contains("谈话")) {
                    return true;
                }
                false
            })
            .count();

        let safe_title = if strict_zero_pii {
            scrub_free_text_zero_pii(tpl_title_raw, &member_names)
        } else {
            tpl_title_raw.to_string()
        };
        let safe_kind = if strict_zero_pii {
            scrub_free_text_zero_pii(tpl_kind, &member_names)
        } else {
            tpl_kind.to_string()
        };
        progress.push(json!({
            "id": tpl_id,
            "title": safe_title,
            "category": tpl.get("category").and_then(|v| v.as_str()).unwrap_or(""),
            "kind": safe_kind,
            "cadence": cadence,
            "target_count": target,
            "scheduled_count": matched,
            "completed": matched >= target
        }));
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "year_month": ym,
            "tasks": progress
        }),
        mutated: false,
        summary: format!("查询 {ym} 本月必办模板与进度"),
        snapshot_label: None,
    })
}

fn tool_generate_semester_schedule(
    args: &Value,
    payload: &mut Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    if !policy.eff_modules.is_scope_enabled("ledger.meetings") {
        return Err("模块未开放：「党务台账 · 三会一课与考勤」当前已关闭，无法自动生成三会一课学期排期。".to_string());
    }
    let label = args
        .get("semester_label")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "semester_label 不能为空".to_string())?;
    let start_s = args
        .get("start_date")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "start_date 必填".to_string())?;
    let end_s = args
        .get("end_date")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "end_date 必填".to_string())?;
    let start = parse_iso_date(start_s).map_err(|_| "start_date 格式非法（应为 YYYY-MM-DD）".to_string())?;
    let end = parse_iso_date(end_s).map_err(|_| "end_date 格式非法（应为 YYYY-MM-DD）".to_string())?;
    if start > end {
        return Err("start_date 不能晚于 end_date".to_string());
    }
    let span_months = (end.year() - start.year()) * 12 + (end.month() as i32 - start.month() as i32);
    if span_months > 24 {
        return Err("单次学期排期跨度不能超过 24 个月".to_string());
    }

    let c_nth = args.get("committee_nth").and_then(|v| v.as_i64()).unwrap_or(2) as i32;
    let c_wd = weekday_from_js_index(args.get("committee_weekday").and_then(|v| v.as_i64()).unwrap_or(3));
    let pd_nth = args.get("party_day_nth").and_then(|v| v.as_i64()).unwrap_or(3) as i32;
    let pd_wd = weekday_from_js_index(args.get("party_day_weekday").and_then(|v| v.as_i64()).unwrap_or(5));
    let a_nth = args.get("assembly_nth").and_then(|v| v.as_i64()).unwrap_or(3) as i32;
    let a_wd = weekday_from_js_index(args.get("assembly_weekday").and_then(|v| v.as_i64()).unwrap_or(3));
    for (param_name, nth) in [
        ("committee_nth", c_nth),
        ("party_day_nth", pd_nth),
        ("assembly_nth", a_nth),
    ] {
        if !(nth == -1 || (1..=5).contains(&nth)) {
            return Err(format!("{param_name} 必须为 1~5 或 -1（月末）"));
        }
    }
    let merge_lesson = args
        .get("lesson_merged_into_assembly")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let dry_run = args.get("dry_run").and_then(|v| v.as_bool()).unwrap_or(false);

    let mut drafts: Vec<Value> = Vec::new();
    let mut cy = start.year();
    let mut cm = start.month();
    while (cy, cm) <= (end.year(), end.month()) {
        if let Some(d) = nth_weekday_of_month(cy, cm, c_wd, c_nth) {
            if d >= start && d <= end {
                let ds = d.format("%Y-%m-%d").to_string();
                drafts.push(json!({
                    "id": format!("gen-{ds}-committee"),
                    "title": format!("支部委员会（{cm}月）"),
                    "date": ds,
                    "start_time": "14:00",
                    "end_time": "16:00",
                    "location": "",
                    "category": "组织生活",
                    "kind": "支委会",
                    "monthly_task_id": "mt-committee",
                    "agenda": ["审议本月工作安排", "上月任务销号"],
                    "status": "计划",
                    "note": format!("学期排期（{label}）自动生成"),
                    "identity": "secretary"
                }));
            }
        }
        if let Some(d) = nth_weekday_of_month(cy, cm, pd_wd, pd_nth) {
            if d >= start && d <= end {
                let ds = d.format("%Y-%m-%d").to_string();
                drafts.push(json!({
                    "id": format!("gen-{ds}-partyday"),
                    "title": format!("主题党日（{cm}月）"),
                    "date": ds,
                    "start_time": "14:00",
                    "end_time": "15:30",
                    "location": "",
                    "category": "组织生活",
                    "kind": "主题党日",
                    "monthly_task_id": "mt-party-day",
                    "agenda": ["主题政治学习", "交流研讨"],
                    "status": "计划",
                    "note": format!("学期排期（{label}）自动生成"),
                    "identity": "secretary"
                }));
            }
        }
        if matches!(cm, 3 | 6 | 9 | 12) {
            if let Some(d) = nth_weekday_of_month(cy, cm, a_wd, a_nth) {
                if d >= start && d <= end {
                    let ds = d.format("%Y-%m-%d").to_string();
                    let asm_id = format!("gen-{ds}-assembly");
                    drafts.push(json!({
                        "id": asm_id,
                        "title": format!("支部党员大会（{cm}月）"),
                        "date": ds,
                        "start_time": "16:30",
                        "end_time": "18:00",
                        "location": "",
                        "category": "组织生活",
                        "kind": "党员大会",
                        "monthly_task_id": "mt-assembly",
                        "agenda": ["传达上级精神", "支部重大事项讨论表决"],
                        "status": "计划",
                        "note": format!("学期排期（{label}）自动生成"),
                        "identity": "secretary"
                    }));
                    let mut lesson = json!({
                        "id": format!("gen-{ds}-lesson"),
                        "title": format!("专题党课（{cm}月）"),
                        "date": ds,
                        "start_time": "17:15",
                        "end_time": "18:00",
                        "location": "",
                        "category": "理论学习",
                        "kind": "党课",
                        "monthly_task_id": "mt-lesson",
                        "agenda": ["专题党课讲授", "交流体会"],
                        "status": "计划",
                        "note": format!("学期排期（{label}）自动生成"),
                        "identity": "secretary"
                    });
                    if merge_lesson {
                        lesson.as_object_mut().unwrap().insert(
                            "merged_into".to_string(),
                            Value::String(format!("gen-{ds}-assembly")),
                        );
                    }
                    drafts.push(lesson);
                }
            }
        }
        if cm == 12 {
            cy += 1;
            cm = 1;
        } else {
            cm += 1;
        }
    }

    if dry_run {
        return Ok(ToolExecutionOutcome {
            data: json!({
                "dry_run": true,
                "semester_label": label,
                "count": drafts.len(),
                "drafts": drafts
            }),
            mutated: false,
            summary: format!("预览学期排期「{label}」（{} 场）", drafts.len()),
            snapshot_label: None,
        });
    }

    let events = ensure_array_field(payload, "cal_events");
    let existing_ids: HashSet<String> = events
        .iter()
        .filter_map(|e| e.get("id").and_then(|v| v.as_str()).map(String::from))
        .collect();
    let mut inserted = 0usize;
    let mut skipped = 0usize;
    for d in &drafts {
        let id = d.get("id").and_then(|v| v.as_str()).unwrap_or("");
        if existing_ids.contains(id) {
            skipped += 1;
        } else {
            events.push(d.clone());
            inserted += 1;
        }
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "dry_run": false,
            "semester_label": label,
            "inserted": inserted,
            "skipped_duplicates": skipped,
            "events": drafts
        }),
        mutated: inserted > 0,
        summary: format!("生成学期排期「{label}」（新增 {inserted} 条，去重跳过 {skipped} 条）"),
        snapshot_label: if inserted > 0 {
            Some(format!("学期排期 {label}"))
        } else {
            None
        },
    })
}

fn tool_list_doc_templates(
    args: &Value,
    payload: &Value,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let mut templates = payload
        .get("doc_templates")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();
    if templates.is_empty() {
        templates = builtin_doc_templates();
    } else if strict_zero_pii {
        templates = templates
            .into_iter()
            .map(|t| scrub_json_zero_pii(&t, &member_names))
            .collect();
    }
    if let Some(tid) = args.get("template_id").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        let hit = templates
            .iter()
            .find(|t| t.get("id").and_then(|v| v.as_str()) == Some(tid))
            .cloned()
            .ok_or_else(|| format!("未找到模板 ID: {tid}"))?;
        return Ok(ToolExecutionOutcome {
            data: json!({ "template": hit }),
            mutated: false,
            summary: format!("读取公文模板 {tid}"),
            snapshot_label: None,
        });
    }

    let cat_filter = args.get("category").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty());
    let list: Vec<Value> = templates
        .iter()
        .filter(|t| cat_filter.is_none_or(|c| t.get("category").and_then(|v| v.as_str()) == Some(c)))
        .map(|t| {
            json!({
                "id": t.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                "name": t.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                "category": t.get("category").and_then(|v| v.as_str()).unwrap_or(""),
                "placeholders": t.get("placeholders").cloned().unwrap_or(json!([]))
            })
        })
        .collect();

    Ok(ToolExecutionOutcome {
        data: json!({ "count": list.len(), "templates": list }),
        mutated: false,
        summary: format!("列出公文模板（{} 套）", list.len()),
        snapshot_label: None,
    })
}

fn tool_search_knowledge_and_policies(
    args: &Value,
    payload: &Value,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let eff = policy.eff_modules;
    let strict_zero_pii = policy.strict_zero_pii;
    let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("").trim().to_lowercase();
    let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("all");
    if !matches!(scope, "all" | "policy" | "dev_nodes" | "point_rules") {
        return Err(format!("不支持的 scope「{scope}」，仅支持 all / policy / dev_nodes / point_rules"));
    }
    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };

    let allow_policy = eff.is_scope_enabled("library.policy");
    let allow_dev_nodes = eff.is_scope_enabled("ledger.development") || eff.is_scope_enabled("structure");
    let allow_point_rules = eff.is_scope_enabled("ledger.points");

    if scope == "dev_nodes" && !allow_dev_nodes {
        return Err("模块未开放：需开启「党员发展」或「组织与流程」模块才可检索发展流程节点。".to_string());
    }
    if scope == "point_rules" && !allow_point_rules {
        return Err("模块未开放：「党务台账 · 党员积分」当前已关闭，无法检索积分细则。".to_string());
    }

    let mut policies = if allow_policy {
        payload
            .get("policy_cards")
            .and_then(|v| v.as_array())
            .cloned()
            .filter(|a| !a.is_empty())
            .map(|a| {
                if strict_zero_pii {
                    a.into_iter()
                        .map(|p| scrub_json_zero_pii(&p, &member_names))
                        .collect()
                } else {
                    a
                }
            })
            .unwrap_or_else(builtin_policy_cards)
    } else {
        Vec::new()
    };
    if !query.is_empty() {
        policies.retain(|p| p.to_string().to_lowercase().contains(&query));
    }

    let mut dev_nodes = if allow_dev_nodes {
        dev_nodes_json().as_array().cloned().unwrap_or_default()
    } else {
        Vec::new()
    };
    if !query.is_empty() {
        dev_nodes.retain(|n| n.to_string().to_lowercase().contains(&query));
    }

    let mut point_rules = if allow_point_rules {
        payload
            .get("point_rules")
            .and_then(|v| v.as_array())
            .cloned()
            .filter(|a| !a.is_empty())
            .map(|a| {
                if strict_zero_pii {
                    a.into_iter()
                        .map(|r| scrub_json_zero_pii(&r, &member_names))
                        .collect()
                } else {
                    a
                }
            })
            .unwrap_or_else(crate::mcp::knowledge::default_point_rules)
    } else {
        Vec::new()
    };
    if !query.is_empty() {
        point_rules.retain(|r| r.to_string().to_lowercase().contains(&query));
    }

    let result = match scope {
        "policy" => json!({ "policies": policies }),
        "dev_nodes" => json!({ "dev_nodes": dev_nodes }),
        "point_rules" => json!({ "point_rules": point_rules }),
        _ => {
            let mut obj = serde_json::Map::new();
            if allow_policy {
                obj.insert("policies".to_string(), json!(policies));
            }
            if allow_dev_nodes {
                obj.insert("dev_nodes".to_string(), json!(dev_nodes));
            }
            if allow_point_rules {
                obj.insert("point_rules".to_string(), json!(point_rules));
            }
            Value::Object(obj)
        }
    };

    Ok(ToolExecutionOutcome {
        data: result,
        mutated: false,
        summary: format!("检索党务政策与规范（scope={scope}, query=\"{query}\"）"),
        snapshot_label: None,
    })
}

fn tool_create_and_export_official_doc(
    args: &Value,
    payload: &mut Value,
    data_dir: &Path,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let title = args
        .get("title")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "title 不能为空".to_string())?;
    let body = args
        .get("body")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| "body 不能为空".to_string())?;
    let category = args
        .get("category")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("其他");
    let template_id = args
        .get("template_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let event_id = args
        .get("event_id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let save_to_docs = args.get("save_to_docs_ledger").and_then(|v| v.as_bool()).unwrap_or(true);
    let export_docx = args.get("export_docx").and_then(|v| v.as_bool()).unwrap_or(true);
    let target_mode = args.get("target_mode").and_then(|v| v.as_str()).unwrap_or("archive");
    let rel_dir = args.get("rel_dir").and_then(|v| v.as_str());
    let event_date = args.get("event_date").and_then(|v| v.as_str());

    let now_iso = chrono::Utc::now().to_rfc3339();
    let doc_id = make_short_id("doc");

    if save_to_docs {
        let mut doc_obj = serde_json::Map::new();
        doc_obj.insert("id".to_string(), Value::String(doc_id.clone()));
        if let Some(tid) = template_id {
            doc_obj.insert("template_id".to_string(), Value::String(tid.to_string()));
        }
        if let Some(eid) = event_id {
            doc_obj.insert("event_id".to_string(), Value::String(eid.to_string()));
        }
        doc_obj.insert("title".to_string(), Value::String(title.to_string()));
        doc_obj.insert("category".to_string(), Value::String(category.to_string()));
        doc_obj.insert("body".to_string(), Value::String(body.to_string()));
        doc_obj.insert("created_at".to_string(), Value::String(now_iso.clone()));
        doc_obj.insert("updated_at".to_string(), Value::String(now_iso));
        doc_obj.insert("identity".to_string(), Value::String("secretary".to_string()));
        ensure_array_field(payload, "docs").push(Value::Object(doc_obj));
    }

    let mut exported_file = Value::Null;
    let mut mutated_links = false;
    let archive_enabled = policy.eff_modules.is_scope_enabled("archive");
    if export_docx {
        let docx_bytes = build_official_docx_bytes(title, body)?;
        let stem = sanitize_archive_segment(title);
        let fname = if stem.is_empty() {
            "未命名公文.docx".to_string()
        } else {
            format!("{stem}.docx")
        };
        let (rel_path, abs_path, wrote_link) = write_exported_bytes(
            data_dir,
            archive_dir,
            payload,
            ExportWriteRequest {
                target_mode,
                rel_dir,
                filename: &fname,
                bytes: &docx_bytes,
                event_date,
                source_module: "docs",
                source_id: Some(&doc_id),
                source_label: Some(title),
                allow_archive_write: archive_enabled,
            },
        )?;
        mutated_links = wrote_link;
        exported_file = json!({
            "format": "GB/T 9704-2012 .docx",
            "rel_path": rel_path,
            "abs_path": abs_path.to_string_lossy().to_string(),
            "bytes": docx_bytes.len(),
            "fallback_to_mcp_exports": !archive_enabled && target_mode != "mcp_exports"
        });
    }

    let mutated = save_to_docs || mutated_links;
    Ok(ToolExecutionOutcome {
        data: json!({
            "doc_id": if save_to_docs { Some(&doc_id) } else { None },
            "title": title,
            "saved_to_docs_ledger": save_to_docs,
            "exported_file": exported_file
        }),
        mutated,
        summary: format!("生成并导出标准公文「{title}」"),
        snapshot_label: if mutated {
            Some(format!("起草公文 {title}"))
        } else {
            None
        },
    })
}

fn scrub_archive_metadata_value(val: Value, member_names: &[String]) -> Value {
    match val {
        Value::Object(mut map) => {
            if let Some(Value::String(name)) = map.get("name") {
                let scrubbed = scrub_free_text_zero_pii(name, member_names);
                map.insert("name".to_string(), Value::String(scrubbed));
            }
            if let Some(Value::String(rel)) = map.get("relPath") {
                let scrubbed = scrub_free_text_zero_pii(rel, member_names);
                map.insert("relPath".to_string(), Value::String(scrubbed));
            }
            if let Some(children) = map.remove("children") {
                map.insert(
                    "children".to_string(),
                    scrub_archive_metadata_value(children, member_names),
                );
            }
            Value::Object(map)
        }
        Value::Array(arr) => Value::Array(
            arr.into_iter()
                .map(|item| scrub_archive_metadata_value(item, member_names))
                .collect(),
        ),
        other => other,
    }
}

fn tool_list_archive_tree(
    args: &Value,
    payload: &Value,
    archive_dir: &Path,
    strict_zero_pii: bool,
) -> Result<ToolExecutionOutcome, String> {
    let mode = args.get("mode").and_then(|v| v.as_str()).unwrap_or("list");
    if !matches!(mode, "list" | "tree" | "search" | "recent") {
        return Err(format!("不支持的 mode「{mode}」，仅支持 list / tree / search / recent"));
    }
    let rel_path = args.get("rel_path").and_then(|v| v.as_str()).unwrap_or("");
    let _ = fs::create_dir_all(archive_dir);
    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    if strict_zero_pii && !rel_path.trim().is_empty() {
        let scrubbed_probe = scrub_free_text_zero_pii(rel_path, &member_names);
        if scrubbed_probe != rel_path {
            return Err("隐私保护拦截：rel_path 中不得包含成员姓名、手机号或证件号进行目录探测。".to_string());
        }
    }

    let data = match mode {
        "tree" => {
            let depth = args.get("max_depth").and_then(|v| v.as_u64()).unwrap_or(3).min(6) as usize;
            let nodes = archive_fs::get_tree(archive_dir, rel_path, depth, false)?;
            let nodes_val = serde_json::to_value(nodes).unwrap_or(json!([]));
            let nodes_out = if strict_zero_pii {
                scrub_archive_metadata_value(nodes_val, &member_names)
            } else {
                nodes_val
            };
            json!({
                "mode": "tree",
                "rel_path": if strict_zero_pii { scrub_free_text_zero_pii(rel_path, &member_names) } else { rel_path.to_string() },
                "redacted_for_zero_pii": strict_zero_pii,
                "nodes": nodes_out
            })
        }
        "search" => {
            let q = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            let needle = q.trim().to_lowercase();
            let entries = if needle.is_empty() {
                Vec::new()
            } else if strict_zero_pii {
                // 默认档先脱敏再匹配，彻底杜绝通过搜索人名/手机号探测档案柜的侧信道
                archive_fs::search_entries_matching(archive_dir, rel_path, 80, false, |raw_name| {
                    let scrubbed = scrub_free_text_zero_pii(raw_name, &member_names);
                    scrubbed.to_lowercase().contains(&needle)
                })?
            } else {
                archive_fs::search_entries(archive_dir, q, rel_path, 80, false)?
            };
            let count = entries.len();
            let entries_val = serde_json::to_value(entries).unwrap_or(json!([]));
            let entries_out = if strict_zero_pii {
                scrub_archive_metadata_value(entries_val, &member_names)
            } else {
                entries_val
            };
            json!({
                "mode": "search",
                "query": q,
                "count": count,
                "redacted_for_zero_pii": strict_zero_pii,
                "entries": entries_out
            })
        }
        "recent" => {
            let entries = archive_fs::list_recent_files(archive_dir, 30, false)?;
            let count = entries.len();
            let entries_val = serde_json::to_value(entries).unwrap_or(json!([]));
            let entries_out = if strict_zero_pii {
                scrub_archive_metadata_value(entries_val, &member_names)
            } else {
                entries_val
            };
            json!({
                "mode": "recent",
                "count": count,
                "redacted_for_zero_pii": strict_zero_pii,
                "entries": entries_out
            })
        }
        _ => {
            let entries = archive_fs::list_dir(archive_dir, rel_path, false)?;
            let count = entries.len();
            let entries_val = serde_json::to_value(entries).unwrap_or(json!([]));
            let entries_out = if strict_zero_pii {
                scrub_archive_metadata_value(entries_val, &member_names)
            } else {
                entries_val
            };
            json!({
                "mode": "list",
                "rel_path": if strict_zero_pii { scrub_free_text_zero_pii(rel_path, &member_names) } else { rel_path.to_string() },
                "count": count,
                "redacted_for_zero_pii": strict_zero_pii,
                "entries": entries_out
            })
        }
    };

    Ok(ToolExecutionOutcome {
        data,
        mutated: false,
        summary: format!("浏览档案柜元数据（mode={mode}, path=\"{rel_path}\"）"),
        snapshot_label: None,
    })
}

fn tool_inspect_archive_gaps(
    args: &Value,
    payload: &Value,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    if !policy.eff_modules.is_scope_enabled("calendar") {
        return Err("模块未开放：「台历」当前已关闭，无法比对日程归档缺口。".to_string());
    }
    let today = Local::now().date_naive();
    let default_start = (today - Duration::days(90)).format("%Y-%m-%d").to_string();
    let default_end = today.format("%Y-%m-%d").to_string();
    let start_d = match args
        .get("start_date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_iso_date(raw)?,
        None => parse_iso_date(&default_start)?,
    };
    let end_d = match args
        .get("end_date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => parse_iso_date(raw)?,
        None => parse_iso_date(&default_end)?,
    };
    if start_d > end_d {
        return Err("start_date 不能晚于 end_date".to_string());
    }
    if (end_d - start_d).num_days() > MAX_CALENDAR_EXPAND_DAYS {
        return Err("单次归档缺口巡检跨度不能超过 3 年（1096 天）".to_string());
    }
    let start_date = start_d.format("%Y-%m-%d").to_string();
    let end_date = end_d.format("%Y-%m-%d").to_string();

    let cal_events = payload.get("cal_events").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let links = payload.get("archive_links").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
    let linked_source_ids: HashSet<&str> = links
        .iter()
        .filter_map(|l| l.get("sourceId").and_then(|v| v.as_str()))
        .collect();
    let member_names = if policy.strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let cfg = payload.get("archive_template_config");

    let expanded = expand_calendar_events(cal_events, &start_date, &end_date);
    let mut missing = Vec::new();
    for ev in &expanded {
        if ev.get("status").and_then(|v| v.as_str()) == Some("已取消") {
            continue;
        }
        let id = ev.get("id").and_then(|v| v.as_str()).unwrap_or("");
        let base_id = parse_occurrence_id(id).map(|(b, _)| b).unwrap_or(id);
        if linked_source_ids.contains(id) || linked_source_ids.contains(base_id) {
            continue;
        }
        let date = ev.get("date").and_then(|v| v.as_str()).unwrap_or("");
        let raw_title = ev.get("title").and_then(|v| v.as_str()).unwrap_or("未命名事项");
        let raw_kind = ev.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        // 先用原始标题与 taskFolderPattern 检查真实目录是否存在，避免先脱敏导致误报缺档
        let raw_task_folder = format_task_folder_name(cfg, date, raw_kind, raw_title);
        let (_, _, raw_recommended_dir) = resolve_archive_paths(Some(date), cfg, Some(&raw_task_folder));
        let dir_exists = archive_dir.join(&raw_recommended_dir).is_dir();
        if !dir_exists {
            let out_title = if policy.strict_zero_pii {
                scrub_free_text_zero_pii(raw_title, &member_names)
            } else {
                raw_title.to_string()
            };
            let out_dir = if policy.strict_zero_pii {
                scrub_free_text_zero_pii(&raw_recommended_dir, &member_names)
            } else {
                raw_recommended_dir
            };
            missing.push(json!({
                "event_id": id,
                "date": date,
                "title": out_title,
                "category": ev.get("category").and_then(|v| v.as_str()).unwrap_or(""),
                "status": ev.get("status").and_then(|v| v.as_str()).unwrap_or(""),
                "recommended_archive_dir": out_dir
            }));
        }
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "start_date": start_date,
            "end_date": end_date,
            "checked_events": expanded.len(),
            "missing_archive_count": missing.len(),
            "missing_items": missing
        }),
        mutated: false,
        summary: format!("档案柜缺口巡检（发现 {} 项未建归档）", missing.len()),
        snapshot_label: None,
    })
}

fn tool_init_archive_folders(
    args: &Value,
    payload: &Value,
    archive_dir: &Path,
) -> Result<ToolExecutionOutcome, String> {
    let mode = args.get("mode").and_then(|v| v.as_str()).unwrap_or("task");
    if !matches!(mode, "single" | "semester" | "task") {
        return Err(format!("不支持的 mode「{mode}」，仅支持 single / semester / task"));
    }
    let validated_date = match args
        .get("date")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(raw) => Some(parse_iso_date(raw)?.format("%Y-%m-%d").to_string()),
        None => None,
    };
    let date = validated_date.as_deref();
    let include_presets = args
        .get("include_preset_subfolders")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let cfg = payload.get("archive_template_config");
    let presets: Vec<String> = cfg
        .and_then(|c| c.get("presetSubfolders"))
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .filter(|v: &Vec<String>| !v.is_empty())
        .unwrap_or_else(|| {
            vec![
                "三会一课".to_string(),
                "发展党员".to_string(),
                "党费与台账".to_string(),
                "公文与材料".to_string(),
                "活动影像".to_string(),
            ]
        });

    let mut created: Vec<String> = Vec::new();
    match mode {
        "single" => {
            let rel = args
                .get("rel_path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "mode=single 时 rel_path 不能为空".to_string())?;
            let entry = archive_fs::create_dir(archive_dir, rel)?;
            created.push(entry.rel_path);
        }
        "semester" => {
            let (_, month_dirs) = resolve_semester_month_dirs(date, cfg);
            for mdir in month_dirs {
                let entry = archive_fs::create_dir(archive_dir, &mdir)?;
                created.push(entry.rel_path.clone());
                if include_presets {
                    for sub in &presets {
                        let sub_clean = sanitize_archive_segment(sub);
                        if !sub_clean.is_empty() {
                            if let Ok(se) = archive_fs::create_dir(archive_dir, &format!("{mdir}/{sub_clean}")) {
                                created.push(se.rel_path);
                            }
                        }
                    }
                }
            }
        }
        "task" => {
            let task_title = args
                .get("task_title")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let task_kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let d_prefix = date
                .map(String::from)
                .unwrap_or_else(|| Local::now().format("%Y-%m-%d").to_string());
            let sub = task_title.map(|t| format_task_folder_name(cfg, &d_prefix, task_kind, t));
            let (_, _, full) = resolve_archive_paths(date, cfg, sub.as_deref());
            let entry = archive_fs::create_dir(archive_dir, &full)?;
            created.push(entry.rel_path);
        }
        _ => unreachable!(),
    }

    Ok(ToolExecutionOutcome {
        data: json!({
            "mode": mode,
            "created_count": created.len(),
            "created_dirs": created
        }),
        mutated: false,
        summary: format!("在档案柜初始化 {} 个规范目录（mode={mode}）", created.len()),
        snapshot_label: None,
    })
}

fn tool_save_text_to_archive(
    args: &Value,
    payload: &mut Value,
    data_dir: &Path,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let filename = args
        .get("filename")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "filename 不能为空".to_string())?;
    let content = args
        .get("content")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "content 不能为空".to_string())?;
    let target_mode = args.get("target_mode").and_then(|v| v.as_str()).unwrap_or("archive");
    let rel_dir = args.get("rel_dir").and_then(|v| v.as_str());
    let source_module = args.get("source_module").and_then(|v| v.as_str()).unwrap_or("manual");
    let source_id = args.get("source_id").and_then(|v| v.as_str());
    let event_date = args.get("event_date").and_then(|v| v.as_str());

    let (rel_path, abs_path, mutated_links) = write_exported_bytes(
        data_dir,
        archive_dir,
        payload,
        ExportWriteRequest {
            target_mode,
            rel_dir,
            filename,
            bytes: content.as_bytes(),
            event_date,
            source_module,
            source_id,
            source_label: Some(filename),
            allow_archive_write: policy.eff_modules.is_scope_enabled("archive"),
        },
    )?;

    Ok(ToolExecutionOutcome {
        data: json!({
            "saved": true,
            "rel_path": rel_path,
            "abs_path": abs_path.to_string_lossy().to_string(),
            "bytes": content.len()
        }),
        mutated: mutated_links,
        summary: format!("写入新建文本至档案柜：{rel_path}"),
        snapshot_label: if mutated_links {
            Some(format!("归档文本 {filename}"))
        } else {
            None
        },
    })
}

fn tool_export_masked_report(
    args: &Value,
    payload: &mut Value,
    data_dir: &Path,
    archive_dir: &Path,
    policy: McpToolPolicy<'_>,
) -> Result<ToolExecutionOutcome, String> {
    let eff = policy.eff_modules;
    let report_type = args
        .get("report_type")
        .and_then(|v| v.as_str())
        .unwrap_or("branch_summary");
    if !matches!(report_type, "branch_summary" | "fee_summary" | "blank_member_template") {
        return Err(format!(
            "不支持的 report_type「{report_type}」，仅支持 branch_summary / fee_summary / blank_member_template"
        ));
    }
    let format = args.get("format").and_then(|v| v.as_str()).unwrap_or("md");
    if !matches!(format, "md" | "csv" | "json") {
        return Err(format!("不支持的 format「{format}」，仅支持 md / csv / json"));
    }
    let target_mode = args.get("target_mode").and_then(|v| v.as_str()).unwrap_or("ai_exports");
    let today_s = Local::now().format("%Y%m%d").to_string();

    let (filename, content) = match report_type {
        "blank_member_template" => {
            let csv = "\u{feff}姓名,身份类型,党小组,学号/工号,性别,民族,出生年月,年级,学历层次,专业,班级,宿舍楼栋,宿舍号,职务,入党时间,转正时间,党费类别,月党费标准,备注\n";
            (format!("三尺台花名册空白导入模板_{today_s}.csv"), csv.to_string())
        }
        "fee_summary" => {
            if !eff.is_scope_enabled("ledger.fees") {
                return Err("模块未开放：「党务台账 · 党费收缴」当前已关闭，无法导出党费汇总报表。".to_string());
            }
            let fees = payload.get("fee_records").and_then(|v| v.as_array()).map(|a| a.as_slice()).unwrap_or(&[]);
            let mut by_ym: HashMap<String, (usize, usize, f64)> = HashMap::new();
            for f in fees {
                let ym = f.get("year_month").and_then(|v| v.as_str()).unwrap_or("未知").to_string();
                let entry = by_ym.entry(ym).or_insert((0, 0, 0.0));
                if f.get("status").and_then(|v| v.as_str()) == Some("已缴") {
                    entry.0 += 1;
                    entry.2 += f.get("amount").and_then(|v| v.as_f64()).unwrap_or(0.0);
                } else {
                    entry.1 += 1;
                }
            }
            let mut rows: Vec<_> = by_ym.into_iter().collect();
            rows.sort_by(|a, b| a.0.cmp(&b.0));
            if format == "csv" {
                let mut csv = String::from("\u{feff}月份,已缴人数,未缴/其他人数,实缴金额(元)\n");
                for (ym, (paid, other, amt)) in rows {
                    csv.push_str(&format!(
                        "{},{paid},{other},{amt:.2}\n",
                        escape_csv_cell(&ym)
                    ));
                }
                (format!("党费按月汇总统计_{today_s}.csv"), csv)
            } else if format == "json" {
                let j = serde_json::to_string_pretty(&rows).unwrap_or_default();
                (format!("党费按月汇总统计_{today_s}.json"), j)
            } else {
                let mut md = format!("# 党费按月汇总统计（零个人隐私）\n\n导出日期：{today_s}\n\n| 月份 | 已缴人数 | 未缴/其他 | 实缴金额(元) |\n| --- | ---: | ---: | ---: |\n");
                for (ym, (paid, other, amt)) in rows {
                    md.push_str(&format!("| {ym} | {paid} | {other} | {amt:.2} |\n"));
                }
                (format!("党费按月汇总统计_{today_s}.md"), md)
            }
        }
        _ => {
            let health = tool_branch_health_report(args, payload, policy)?.data;
            let branch = health["branch_name"].as_str().unwrap_or("党支部");
            let ym = health["year_month"].as_str().unwrap_or("");
            if format == "json" {
                (
                    format!("{branch}_聚合统计报表_{today_s}.json"),
                    serde_json::to_string_pretty(&health).unwrap_or_default(),
                )
            } else if format == "csv" {
                let mut csv = String::from("\u{feff}指标项,数值\n");
                csv.push_str(&format!("统计月份,{}\n", escape_csv_cell(ym)));
                if let Some(fs) = health.get("fees_summary") {
                    csv.push_str(&format!("应缴党员人数,{}\n", fs["eligible_party_members"]));
                    csv.push_str(&format!("本月已缴人数,{}\n", fs["paid"]));
                }
                if let Some(ts) = health.get("talks_summary") {
                    csv.push_str(&format!("年度已谈话人数,{}\n", ts["covered_count"]));
                    csv.push_str(&format!("年度待谈话缺口,{}\n", ts["uncovered_gap_count"]));
                }
                (format!("{branch}_聚合统计报表_{today_s}.csv"), csv)
            } else {
                let mut md = format!(
                    "# {branch} 聚合统计体检报表（{ym}）\n\n> 本报表由三尺台 MCP 自动生成，严格不含任何个人身份信息。\n"
                );
                if let Some(mc) = health.get("meetings_compliance") {
                    md.push_str(&format!(
                        "\n## 三会一课与组织生活达标情况\n- 本月支委会：{} 次\n- 本月主题党日：{} 次\n- 本月党小组会：{} 次\n- 本季度党员大会：{} 次\n- 本季度专题党课：{} 次\n",
                        mc["monthly_committee"]["count"],
                        mc["monthly_party_day"]["count"],
                        mc["monthly_party_group"]["count"],
                        mc["quarterly_assembly"]["count"],
                        mc["quarterly_lesson"]["count"],
                    ));
                }
                if health.get("fees_summary").is_some() || health.get("talks_summary").is_some() {
                    md.push_str("\n## 党费与谈心谈话概览\n");
                    if let Some(fs) = health.get("fees_summary") {
                        md.push_str(&format!(
                            "- 本月党费：应缴 {} 人 / 已缴 {} 人 / 欠缴 {} 人 / 未登记 {} 人\n",
                            fs["eligible_party_members"], fs["paid"], fs["unpaid"], fs["unrecorded"],
                        ));
                    }
                    if let Some(ts) = health.get("talks_summary") {
                        md.push_str(&format!(
                            "- 年度谈心谈话：党员 {} 人 / 已覆盖 {} 人 / 缺口 {} 人\n",
                            ts["party_members"], ts["covered_count"], ts["uncovered_gap_count"],
                        ));
                    }
                }
                let sug = health["action_suggestions"]
                    .as_array()
                    .map(|a| {
                        if a.is_empty() {
                            "- 各项已开启模块常规指标均正常达标".to_string()
                        } else {
                            a.iter()
                                .filter_map(|x| x.as_str())
                                .map(|s| format!("- {s}"))
                                .collect::<Vec<_>>()
                                .join("\n")
                        }
                    })
                    .unwrap_or_default();
                md.push_str(&format!("\n## 建议跟进事项\n{sug}\n"));
                (format!("{branch}_聚合统计报表_{today_s}.md"), md)
            }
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
            source_module: "docs",
            source_id: None,
            source_label: Some(&filename),
            allow_archive_write: archive_enabled,
        },
    )?;

    Ok(ToolExecutionOutcome {
        data: json!({
            "exported": true,
            "report_type": report_type,
            "rel_path": rel_path,
            "abs_path": abs_path.to_string_lossy().to_string(),
            "bytes": content.len(),
            "fallback_to_mcp_exports": !archive_enabled && target_mode != "mcp_exports"
        }),
        mutated: mutated_links,
        summary: format!("导出零隐私统计报表：{rel_path}"),
        snapshot_label: if mutated_links {
            Some(format!("导出统计报表 {filename}"))
        } else {
            None
        },
    })
}

fn tool_create_backup_snapshot(
    args: &Value,
    payload: &Value,
    data_dir: &Path,
) -> Result<ToolExecutionOutcome, String> {
    let label = args.get("label").and_then(|v| v.as_str()).unwrap_or("MCP 手动快照");
    let key = create_manual_snapshot(data_dir, label, payload)?;
    Ok(ToolExecutionOutcome {
        data: json!({
            "ok": true,
            "snapshot_key": key,
            "label": label
        }),
        mutated: false,
        summary: format!("创建本地手动保护快照：{key}"),
        snapshot_label: None,
    })
}
