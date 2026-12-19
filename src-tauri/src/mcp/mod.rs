pub mod audit;
pub mod catalog;
pub mod config;
pub mod docx_engine;
pub mod http;
pub mod knowledge;
pub mod privacy;
pub mod stdio;
pub mod tools_advanced;
pub mod tools_default;
pub mod tools_extended;

use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use crate::local_server::{atomic_write_file, SyncEnvelope};
use crate::mcp::audit::{
    append_audit_entry, build_audit_entry, create_pre_mutation_snapshot, McpAuditEntry,
};
use crate::mcp::catalog::{
    attach_mcp_annotations, check_tool_permission, count_active_tools, effective_enabled_modules,
    find_tool_meta, is_tool_visible_in_list,
};
use crate::mcp::config::{
    now_millis, read_mcp_config, McpConfig, McpEnabledModules, MCP_PROTOCOL_VERSION, MCP_SERVER_NAME,
};
use crate::mcp::knowledge::{builtin_doc_templates, builtin_policy_cards, default_point_rules, dev_nodes_json};
use crate::mcp::privacy::{
    extract_member_names, extract_member_student_ids, scrub_json_sensitive_numbers,
    scrub_json_zero_pii_with_ids,
};
use crate::mcp::tools_advanced::{advanced_tool_definitions, execute_advanced_tool, is_advanced_tool};
use crate::mcp::tools_default::{default_tool_definitions, execute_default_tool, is_default_tool};
use crate::mcp::tools_extended::{execute_extended_tool, extended_tool_definitions, is_extended_tool};

pub const APP_VERSION_STR: &str = env!("CARGO_PKG_VERSION");

/// 传递给各工具执行器的统一权限与模块隔离策略
#[derive(Clone, Copy)]
pub struct McpToolPolicy<'a> {
    pub strict_zero_pii: bool,
    pub allow_sensitive_pii: bool,
    pub allow_write: bool,
    pub allow_delete: bool,
    pub eff_modules: &'a McpEnabledModules,
}

/// MCP 引擎运行时抽象：同时支持「桌面端在线运行」与「--mcp-stdio 离线直读数据目录」
pub struct McpContext {
    pub data_dir: PathBuf,
    pub archive_dir: PathBuf,
    pub transport: &'static str,
    pub io_lock: Arc<Mutex<()>>,
    /// 仅在线 Tauri 进程下由前端实时同步：为 true 表示应用锁当前处于锁定态
    pub is_app_locked_now: bool,
    /// true 表示当前处于无桌面进程运行的离线 stdio 模式
    pub is_offline_stdio: bool,
}

#[derive(Debug, Clone)]
pub struct McpDispatchResult {
    pub response: Option<Value>,
    pub mutated_sync_at: Option<u64>,
    pub audit_entry: Option<McpAuditEntry>,
}

fn jsonrpc_ok(id: Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result
    })
}

fn jsonrpc_err(id: Value, code: i64, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message.into()
        }
    })
}

fn read_sync_envelope(data_dir: &Path) -> SyncEnvelope {
    let path = data_dir.join("sync-data.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<SyncEnvelope>(&s).ok())
        .unwrap_or(SyncEnvelope {
            updated_at: 0,
            schema_version: 8,
            app_version: APP_VERSION_STR.to_string(),
            payload: Value::Null,
        })
}

const CURRENT_SCHEMA_VERSION: u32 = 8;

fn write_sync_envelope(data_dir: &Path, payload: Value) -> Result<u64, String> {
    let sync_path = data_dir.join("sync-data.json");
    let incoming_schema = payload
        .get("schemaVersion")
        .and_then(|v| v.as_u64())
        .unwrap_or(CURRENT_SCHEMA_VERSION as u64) as u32;

    // 防护：拒绝覆盖更高 Schema 版本的磁盘数据
    if let Ok(existing_str) = fs::read_to_string(&sync_path) {
        if let Ok(existing_env) = serde_json::from_str::<SyncEnvelope>(&existing_str) {
            let disk_schema = if existing_env.schema_version > 0 {
                existing_env.schema_version
            } else {
                existing_env
                    .payload
                    .get("schemaVersion")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0) as u32
            };
            if disk_schema > CURRENT_SCHEMA_VERSION.max(incoming_schema) {
                return Err(format!(
                    "disk_newer_schema:磁盘数据版本 (v{disk_schema}) 高于当前程序支持版本 (v{CURRENT_SCHEMA_VERSION})，已拒绝写入"
                ));
            }
        }
    }

    let now_ms = now_millis();
    let env = SyncEnvelope {
        updated_at: now_ms,
        schema_version: incoming_schema,
        app_version: APP_VERSION_STR.to_string(),
        payload,
    };
    let bytes = serde_json::to_vec(&env).map_err(|e| e.to_string())?;
    let tmp_name = format!("sync-data.mcp.{}.tmp", std::process::id());
    atomic_write_file(data_dir, &sync_path, &tmp_name, &bytes)?;
    Ok(now_ms)
}

fn check_access_gate(cfg: &McpConfig, ctx: &McpContext) -> Result<(), (i64, String)> {
    if !cfg.enabled {
        return Err((
            -32001,
            "三尺台 MCP 服务当前未开启，请先前往「三尺台 → 设置 → MCP」开启服务。".to_string(),
        ));
    }
    if ctx.is_offline_stdio && cfg.app_lock_enabled {
        return Err((
            -32002,
            "三尺台已启用应用锁，离线模式禁止绕过门禁访问数据，请先启动并解锁三尺台桌面端。".to_string(),
        ));
    }
    if !ctx.is_offline_stdio && cfg.app_lock_enabled && ctx.is_app_locked_now {
        return Err((
            -32002,
            "三尺台当前处于应用锁锁定状态，请先在桌面端解锁后再执行 MCP 操作。".to_string(),
        ));
    }
    Ok(())
}

/// 统一 MCP JSON-RPC 2.0 请求分发入口（HTTP 与 Stdio 共用同一套协议与权限引擎）
pub fn handle_mcp_jsonrpc(req: &Value, ctx: &McpContext) -> McpDispatchResult {
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let id = req.get("id").cloned();

    // JSON-RPC Notification（无 id）不返回响应体
    if id.is_none() {
        return McpDispatchResult {
            response: None,
            mutated_sync_at: None,
            audit_entry: None,
        };
    }
    let id = id.unwrap();
    let params = req.get("params").cloned().unwrap_or_else(|| json!({}));
    let cfg = read_mcp_config(&ctx.data_dir);

    match method {
        "ping" => McpDispatchResult {
            response: Some(jsonrpc_ok(id, json!({}))),
            mutated_sync_at: None,
            audit_entry: None,
        },
        "initialize" => {
            if let Err((code, msg)) = check_access_gate(&cfg, ctx) {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(id, code, msg)),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            let privacy_desc = if cfg.privacy_protection {
                "隐私保护已开启：自动隐藏成员姓名、证件、电话、谈话正文与档案文件内容，仅返回脱敏或聚合统计结果。"
            } else if cfg.allow_sensitive_pii {
                "隐私保护已关闭（含完整证件与手机号）：已开放花名册与全模块成员级读写。"
            } else {
                "隐私保护已关闭（身份证与手机号自动脱敏）：已开放成员姓名、发展材料与全模块工作流读写。"
            };
            let write_desc = if !cfg.allow_write {
                "当前为只读模式（仅允许查询与统计，禁止写入或删除数据）。"
            } else if cfg.allow_delete {
                "允许修改与删除数据（所有写入/删除自动留底回滚快照）。"
            } else {
                "允许新增与修改数据（自动留底回滚快照），删除操作默认禁止。"
            };
            let env_payload = {
                let _guard = ctx.io_lock.lock().ok();
                read_sync_envelope(&ctx.data_dir).payload
            };
            let active_count = count_active_tools(&cfg, &env_payload);
            McpDispatchResult {
                response: Some(jsonrpc_ok(
                    id,
                    json!({
                        "protocolVersion": MCP_PROTOCOL_VERSION,
                        "capabilities": {
                            "tools": { "listChanged": true },
                            "resources": { "subscribe": false, "listChanged": false },
                            "prompts": { "listChanged": false }
                        },
                        "serverInfo": {
                            "name": MCP_SERVER_NAME,
                            "title": "三尺台 · 学工与党务本地工作台 MCP",
                            "version": APP_VERSION_STR
                        },
                        "instructions": format!("三尺台本地工作台 MCP 服务（当前已开放 {active_count} 项接口）。{privacy_desc}{write_desc}")
                    }),
                )),
                mutated_sync_at: None,
                audit_entry: None,
            }
        }
        "tools/list" => {
            if let Err((code, msg)) = check_access_gate(&cfg, ctx) {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(id, code, msg)),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            let env_payload = {
                let _guard = ctx.io_lock.lock().ok();
                read_sync_envelope(&ctx.data_dir).payload
            };
            let mut all_defs = default_tool_definitions();
            all_defs.extend(advanced_tool_definitions());
            all_defs.extend(extended_tool_definitions());
            let tools: Vec<Value> = all_defs
                .into_iter()
                .filter_map(|def| {
                    let name = def.get("name").and_then(|v| v.as_str())?;
                    let meta = find_tool_meta(name)?;
                    if !is_tool_visible_in_list(meta, &cfg, &env_payload) {
                        return None;
                    }
                    Some(attach_mcp_annotations(def, meta, &cfg))
                })
                .collect();
            McpDispatchResult {
                response: Some(jsonrpc_ok(id, json!({ "tools": tools }))),
                mutated_sync_at: None,
                audit_entry: None,
            }
        }
        "resources/list" => {
            if let Err((code, msg)) = check_access_gate(&cfg, ctx) {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(id, code, msg)),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            let env_payload = {
                let _guard = ctx.io_lock.lock().ok();
                read_sync_envelope(&ctx.data_dir).payload
            };
            McpDispatchResult {
                response: Some(jsonrpc_ok(
                    id,
                    json!({ "resources": list_mcp_resources(&cfg, &env_payload) }),
                )),
                mutated_sync_at: None,
                audit_entry: None,
            }
        }
        "resources/read" => {
            if let Err((code, msg)) = check_access_gate(&cfg, ctx) {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(id, code, msg)),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            let uri = params.get("uri").and_then(|v| v.as_str()).unwrap_or("");
            match read_mcp_resource(uri, &cfg, ctx) {
                Ok(contents) => McpDispatchResult {
                    response: Some(jsonrpc_ok(id, json!({ "contents": contents }))),
                    mutated_sync_at: None,
                    audit_entry: None,
                },
                Err(e) => McpDispatchResult {
                    response: Some(jsonrpc_err(id, -32602, e)),
                    mutated_sync_at: None,
                    audit_entry: None,
                },
            }
        }
        "prompts/list" => {
            if let Err((code, msg)) = check_access_gate(&cfg, ctx) {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(id, code, msg)),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            let env_payload = {
                let _guard = ctx.io_lock.lock().ok();
                read_sync_envelope(&ctx.data_dir).payload
            };
            McpDispatchResult {
                response: Some(jsonrpc_ok(id, json!({ "prompts": list_mcp_prompts(&cfg, &env_payload) }))),
                mutated_sync_at: None,
                audit_entry: None,
            }
        }
        "prompts/get" => {
            if let Err((code, msg)) = check_access_gate(&cfg, ctx) {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(id, code, msg)),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            let env_payload = {
                let _guard = ctx.io_lock.lock().ok();
                read_sync_envelope(&ctx.data_dir).payload
            };
            let eff_mods = effective_enabled_modules(&cfg.enabled_modules, &env_payload);
            let pname = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            if pname == "monthly_branch_summary" && !eff_mods.is_scope_enabled("dashboard") {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(
                        id,
                        -32602,
                        "该 Prompt 需要开启「统计总览」模块后才可使用",
                    )),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            if pname == "wechat_relay_to_ledger"
                && (cfg.privacy_protection
                    || !cfg.allow_write
                    || (!eff_mods.is_scope_enabled("ledger.volunteer") && !eff_mods.is_scope_enabled("ledger.meetings")))
            {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(
                        id,
                        -32602,
                        "该 Prompt 需要关闭隐私保护、开启允许写入并开放志愿服务或三会一课模块后才可使用",
                    )),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            if pname == "notice_to_schedule_and_docx"
                && (!cfg.allow_write || !eff_mods.is_scope_enabled("calendar") || !eff_mods.is_scope_enabled("library.docs"))
            {
                return McpDispatchResult {
                    response: Some(jsonrpc_err(
                        id,
                        -32602,
                        "该 Prompt 需要开启台历、材料库模块并允许写入后才可使用",
                    )),
                    mutated_sync_at: None,
                    audit_entry: None,
                };
            }
            match get_mcp_prompt(pname, &params.get("arguments").cloned().unwrap_or_else(|| json!({}))) {
                Ok(res) => McpDispatchResult {
                    response: Some(jsonrpc_ok(id, res)),
                    mutated_sync_at: None,
                    audit_entry: None,
                },
                Err(e) => McpDispatchResult {
                    response: Some(jsonrpc_err(id, -32602, e)),
                    mutated_sync_at: None,
                    audit_entry: None,
                },
            }
        }
        "tools/call" => handle_tool_call(id, &params, &cfg, ctx),
        _ => McpDispatchResult {
            response: Some(jsonrpc_err(id, -32601, format!("Method not found: {method}"))),
            mutated_sync_at: None,
            audit_entry: None,
        },
    }
}

fn handle_tool_call(
    id: Value,
    params: &Value,
    cfg: &McpConfig,
    ctx: &McpContext,
) -> McpDispatchResult {
    let started = Instant::now();
    let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
    let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

    if let Err((code, msg)) = check_access_gate(cfg, ctx) {
        let entry = build_audit_entry(
            ctx.transport,
            cfg.tier,
            tool_name,
            format!("访问被门禁拦截：{tool_name}"),
            false,
            false,
            None,
            Some(msg.clone()),
            started.elapsed().as_millis() as u64,
        );
        if let Ok(_guard) = ctx.io_lock.lock() {
            let _ = append_audit_entry(&ctx.data_dir, &entry);
        }
        return McpDispatchResult {
            response: Some(jsonrpc_err(id, code, msg)),
            mutated_sync_at: None,
            audit_entry: Some(entry),
        };
    }

    if !is_default_tool(tool_name) && !is_advanced_tool(tool_name) && !is_extended_tool(tool_name) {
        return McpDispatchResult {
            response: Some(jsonrpc_err(id, -32602, format!("未知工具: {tool_name}"))),
            mutated_sync_at: None,
            audit_entry: None,
        };
    }

    let _guard = ctx.io_lock.lock().ok();
    let env = read_sync_envelope(&ctx.data_dir);
    let original_payload = env.payload.clone();
    let mut working_payload = env.payload;

    if let Err(err_msg) = check_tool_permission(tool_name, cfg, &working_payload) {
        let entry = build_audit_entry(
            ctx.transport,
            cfg.tier,
            tool_name,
            format!("权限策略拦截：{tool_name}"),
            false,
            false,
            None,
            Some(err_msg.clone()),
            started.elapsed().as_millis() as u64,
        );
        let _ = append_audit_entry(&ctx.data_dir, &entry);
        return McpDispatchResult {
            response: Some(jsonrpc_ok(
                id,
                json!({
                    "isError": true,
                    "content": [{ "type": "text", "text": err_msg }]
                }),
            )),
            mutated_sync_at: None,
            audit_entry: Some(entry),
        };
    }

    let eff_modules = effective_enabled_modules(&cfg.enabled_modules, &working_payload);
    let policy = McpToolPolicy {
        strict_zero_pii: cfg.privacy_protection,
        allow_sensitive_pii: cfg.allow_sensitive_pii,
        allow_write: cfg.allow_write,
        allow_delete: cfg.allow_delete,
        eff_modules: &eff_modules,
    };

    let outcome_res = if is_default_tool(tool_name) {
        execute_default_tool(
            tool_name,
            &args,
            &mut working_payload,
            &ctx.data_dir,
            &ctx.archive_dir,
            policy,
        )
    } else if is_extended_tool(tool_name) {
        execute_extended_tool(tool_name, &args, &mut working_payload, policy)
    } else {
        execute_advanced_tool(
            tool_name,
            &args,
            &mut working_payload,
            &ctx.data_dir,
            &ctx.archive_dir,
            policy,
        )
    };

    match outcome_res {
        Ok(outcome) => {
            let mut snapshot_key: Option<String> = None;
            let mut mutated_at: Option<u64> = None;
            let mut zero_pii_names = Vec::new();
            let mut zero_pii_sids = Vec::new();
            if cfg.privacy_protection {
                zero_pii_names.extend(extract_member_names(&original_payload));
                zero_pii_names.extend(extract_member_names(&working_payload));
                zero_pii_sids.extend(extract_member_student_ids(&original_payload));
                zero_pii_sids.extend(extract_member_student_ids(&working_payload));
            }
            if outcome.mutated {
                // 所有涉及数据变更/删除的写操作，先自动留底一份可一键回滚的本地快照
                if let Some(ref snap_label) = outcome.snapshot_label {
                    if original_payload.is_object() {
                        if let Ok(key) = create_pre_mutation_snapshot(&ctx.data_dir, snap_label, &original_payload) {
                            snapshot_key = Some(key);
                        }
                    }
                }
                match write_sync_envelope(&ctx.data_dir, working_payload) {
                    Ok(ts) => mutated_at = Some(ts),
                    Err(e) => {
                        let entry = build_audit_entry(
                            ctx.transport,
                            cfg.tier,
                            tool_name,
                            format!("写入 sync-data.json 失败：{tool_name}"),
                            false,
                            false,
                            snapshot_key,
                            Some(e.clone()),
                            started.elapsed().as_millis() as u64,
                        );
                        let _ = append_audit_entry(&ctx.data_dir, &entry);
                        return McpDispatchResult {
                            response: Some(jsonrpc_ok(
                                id,
                                json!({
                                    "isError": true,
                                    "content": [{ "type": "text", "text": format!("保存数据失败: {e}") }]
                                }),
                            )),
                            mutated_sync_at: None,
                            audit_entry: Some(entry),
                        };
                    }
                }
            }

            let entry = build_audit_entry(
                ctx.transport,
                cfg.tier,
                tool_name,
                outcome.summary.clone(),
                true,
                outcome.mutated,
                snapshot_key.clone(),
                None,
                started.elapsed().as_millis() as u64,
            );
            let _ = append_audit_entry(&ctx.data_dir, &entry);

            // 中心后置隐私防线：无论哪个工具输出，均强制满足当前隐私档位与敏感证件号保护承诺
            let mut final_data = if cfg.privacy_protection {
                scrub_json_zero_pii_with_ids(&outcome.data, &zero_pii_names, &zero_pii_sids)
            } else if !cfg.allow_sensitive_pii {
                scrub_json_sensitive_numbers(&outcome.data)
            } else {
                outcome.data
            };
            if let Some(ref sk) = snapshot_key {
                if let Some(obj) = final_data.as_object_mut() {
                    obj.insert("_auto_snapshot_key".to_string(), Value::String(sk.clone()));
                }
            }
            let text_out = serde_json::to_string_pretty(&final_data).unwrap_or_else(|_| final_data.to_string());

            McpDispatchResult {
                response: Some(jsonrpc_ok(
                    id,
                    json!({
                        "content": [{ "type": "text", "text": text_out }],
                        "structuredContent": final_data,
                        "isError": false
                    }),
                )),
                mutated_sync_at: mutated_at,
                audit_entry: Some(entry),
            }
        }
        Err(err_msg) => {
            let entry = build_audit_entry(
                ctx.transport,
                cfg.tier,
                tool_name,
                format!("调用失败：{tool_name}"),
                false,
                false,
                None,
                Some(err_msg.clone()),
                started.elapsed().as_millis() as u64,
            );
            let _ = append_audit_entry(&ctx.data_dir, &entry);
            McpDispatchResult {
                response: Some(jsonrpc_ok(
                    id,
                    json!({
                        "isError": true,
                        "content": [{ "type": "text", "text": err_msg }]
                    }),
                )),
                mutated_sync_at: None,
                audit_entry: Some(entry),
            }
        }
    }
}

fn list_mcp_resources(cfg: &McpConfig, payload: &Value) -> Vec<Value> {
    let eff = effective_enabled_modules(&cfg.enabled_modules, payload);
    let mut list = vec![json!({
        "uri": "sanchitai://guide/workflow",
        "name": "三尺台工作台与 MCP 权限说明",
        "description": "介绍三尺台 6 大模块能力、隐私保护规则与常用党务工作流建议",
        "mimeType": "text/markdown"
    })];
    if eff.is_scope_enabled("ledger.development") || eff.is_scope_enabled("structure") {
        list.push(json!({
            "uri": "sanchitai://knowledge/dev-nodes",
            "name": "党员发展五阶段 25 步标准节点与材料清单",
            "description": "依据《中国共产党发展党员工作细则》整理的 25 步标准流程、必交材料与硬性时限",
            "mimeType": "application/json"
        }));
    }
    if eff.is_scope_enabled("library.policy") {
        list.push(json!({
            "uri": "sanchitai://knowledge/policies",
            "name": "党务权威政策法规要点卡",
            "description": "三会一课、发展党员、党费收缴、组织生活会、谈心谈话、组织关系转接核心条文要点",
            "mimeType": "application/json"
        }));
    }
    if eff.is_scope_enabled("ledger.points") {
        list.push(json!({
            "uri": "sanchitai://knowledge/point-rules",
            "name": "本支部 60+40 年度党员积分考核细则",
            "description": "基础分 60 分扣分项 + 履职分 ≤40 分加分项 + 附加分/减扣分细则",
            "mimeType": "application/json"
        }));
    }
    if eff.is_scope_enabled("library.docs") {
        list.push(json!({
            "uri": "sanchitai://knowledge/doc-templates",
            "name": "党支部 14 套公文模板清单",
            "description": "支持 GB/T 9704-2012 国标 .docx 导出的公文模板名称、分类与占位符",
            "mimeType": "application/json"
        }));
    }
    list
}

fn read_mcp_resource(uri: &str, cfg: &McpConfig, ctx: &McpContext) -> Result<Vec<Value>, String> {
    let _guard = ctx.io_lock.lock().ok();
    let env = read_sync_envelope(&ctx.data_dir);
    let payload = &env.payload;
    let eff = effective_enabled_modules(&cfg.enabled_modules, payload);

    let strict_zero_pii = cfg.privacy_protection;
    let member_names = if strict_zero_pii {
        extract_member_names(payload)
    } else {
        Vec::new()
    };
    let student_ids = if strict_zero_pii {
        extract_member_student_ids(payload)
    } else {
        Vec::new()
    };

    let scrub_val = |v: Value| -> Value {
        if strict_zero_pii {
            scrub_json_zero_pii_with_ids(&v, &member_names, &student_ids)
        } else if !cfg.allow_sensitive_pii {
            scrub_json_sensitive_numbers(&v)
        } else {
            v
        }
    };

    let (mime, text) = match uri {
        "sanchitai://guide/workflow" => (
            "text/markdown",
            format!(
                "# 三尺台（SanChiTai v{APP_VERSION_STR}）MCP 工作指引\n\n- 隐私保护：**{}**\n- 完整身份证与手机号：**{}**\n- 允许写入数据：**{}**\n- 允许删除数据：**{}**\n- 当前生效接口：**{} 项**\n\n## 覆盖 6 大功能区\n1. 台历：日程查建改、本月必办进度与模板、整学期三会一课排期\n2. 统计总览：概览、月度合规体检、多维看板分析、脱敏导出与快照\n3. 党务台账：花名册、三会一课考勤、党员发展 25 步、党费、谈心谈话、党员积分、志愿服务、组织关系转接\n4. 党务资源：知识库笔记、政策法规要点、14 套公文模板与历史公文（支持导出国标 .docx）、政治生日\n5. 档案柜：目录树、归档缺口巡检、新建目录/保存文本、读文档与安全回收站\n6. 组织与流程：党小组、支委会岗位、会议座位图与 25 步学院流程图\n\n## 安全保障\n- 所有写入/删除操作自动在操作前创建可一键回滚的本地快照。\n- 每个接口都附带标准 MCP 风险标注（只读 / 写入 / 删除确认），支持外部 AI 客户端在非全自动模式下弹窗由人工确认。\n",
                if cfg.privacy_protection { "已开启（隐藏个人身份与私密正文）" } else { "已关闭（开放成员级协作）" },
                if cfg.allow_sensitive_pii { "已放行" } else { "已脱敏保护" },
                if cfg.allow_write { "允许" } else { "仅只读" },
                if cfg.allow_write && cfg.allow_delete { "允许" } else { "禁止" },
                count_active_tools(cfg, payload),
            ),
        ),
        "sanchitai://knowledge/dev-nodes" => {
            if !eff.is_scope_enabled("ledger.development") && !eff.is_scope_enabled("structure") {
                return Err("模块未开放：需开启「党员发展」或「组织与流程」模块才可读取发展流程节点。".to_string());
            }
            (
                "application/json",
                serde_json::to_string_pretty(&dev_nodes_json()).unwrap_or_default(),
            )
        }
        "sanchitai://knowledge/policies" => {
            if !eff.is_scope_enabled("library.policy") {
                return Err("模块未开放：「党务资源 · 政策文件」当前已关闭。".to_string());
            }
            let cards: Vec<Value> = payload
                .get("policy_cards")
                .and_then(|v| v.as_array())
                .cloned()
                .filter(|a| !a.is_empty())
                .map(|a| a.into_iter().map(scrub_val).collect())
                .unwrap_or_else(builtin_policy_cards);
            (
                "application/json",
                serde_json::to_string_pretty(&cards).unwrap_or_default(),
            )
        }
        "sanchitai://knowledge/point-rules" => {
            if !eff.is_scope_enabled("ledger.points") {
                return Err("模块未开放：「党务台账 · 党员积分」当前已关闭。".to_string());
            }
            let rules: Vec<Value> = payload
                .get("point_rules")
                .and_then(|v| v.as_array())
                .cloned()
                .filter(|a| !a.is_empty())
                .map(|a| a.into_iter().map(scrub_val).collect())
                .unwrap_or_else(default_point_rules);
            (
                "application/json",
                serde_json::to_string_pretty(&rules).unwrap_or_default(),
            )
        }
        "sanchitai://knowledge/doc-templates" => {
            if !eff.is_scope_enabled("library.docs") {
                return Err("模块未开放：「党务资源 · 公文与材料」当前已关闭。".to_string());
            }
            let tpls: Vec<Value> = payload
                .get("doc_templates")
                .and_then(|v| v.as_array())
                .cloned()
                .filter(|a| !a.is_empty())
                .map(|a| a.into_iter().map(scrub_val).collect())
                .unwrap_or_else(builtin_doc_templates);
            let meta: Vec<Value> = tpls
                .iter()
                .map(|t| {
                    json!({
                        "id": t.get("id"),
                        "name": t.get("name"),
                        "category": t.get("category"),
                        "placeholders": t.get("placeholders")
                    })
                })
                .collect();
            (
                "application/json",
                serde_json::to_string_pretty(&meta).unwrap_or_default(),
            )
        }
        _ => return Err(format!("未找到 MCP Resource: {uri}")),
    };

    Ok(vec![json!({
        "uri": uri,
        "mimeType": mime,
        "text": text
    })])
}

fn list_mcp_prompts(cfg: &McpConfig, payload: &Value) -> Vec<Value> {
    let eff = effective_enabled_modules(&cfg.enabled_modules, payload);
    let mut prompts = Vec::new();
    if eff.is_scope_enabled("dashboard") {
        prompts.push(json!({
            "name": "monthly_branch_summary",
            "description": "零隐私生成支部月度工作总结与下月工作计划（调用 get_branch_health_report + list_monthly_tasks）",
            "arguments": [
                { "name": "year_month", "description": "统计月份 YYYY-MM", "required": false }
            ]
        }));
    }
    if cfg.allow_write && eff.is_scope_enabled("calendar") && eff.is_scope_enabled("library.docs") {
        prompts.push(json!({
            "name": "notice_to_schedule_and_docx",
            "description": "将上级通知或会议安排一键转为台历事件 + GB/T 9704 标准公文 .docx 并归档进对应月份档案柜",
            "arguments": [
                { "name": "notice_text", "description": "通知原文", "required": true }
            ]
        }));
    }
    if !cfg.privacy_protection
        && cfg.allow_write
        && (eff.is_scope_enabled("ledger.volunteer") || eff.is_scope_enabled("ledger.meetings"))
    {
        prompts.push(json!({
            "name": "wechat_relay_to_ledger",
            "description": "将微信群接龙名单解析并自动落账到志愿时长或会议考勤台账",
            "arguments": [
                { "name": "relay_text", "description": "微信群接龙原文", "required": true }
            ]
        }));
    }
    prompts
}

fn get_mcp_prompt(name: &str, args: &Value) -> Result<Value, String> {
    match name {
        "monthly_branch_summary" => {
            let ym = args.get("year_month").and_then(|v| v.as_str()).unwrap_or("本月");
            Ok(json!({
                "description": "生成支部月度总结与下月工作计划",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("请调用 get_branch_health_report 与 list_monthly_tasks 获取 {ym} 的零隐私支部体检数据，然后帮我撰写一份结构规范、数据详实的支部月度工作总结与下月整改/工作计划。")
                    }
                }]
            }))
        }
        "notice_to_schedule_and_docx" => {
            let notice = args.get("notice_text").and_then(|v| v.as_str()).unwrap_or("");
            Ok(json!({
                "description": "通知转台历 + 公文 + 归档",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("请解析以下通知：\n{notice}\n\n请依次：1) 调用 create_calendar_event 在台历中新建对应事项；2) 调用 create_and_export_official_doc 起草规范的支部通知并导出 GB/T 9704 标准 .docx 存入对应月份档案柜；3) 汇报生成结果与路径。")
                    }
                }]
            }))
        }
        "wechat_relay_to_ledger" => {
            let relay = args.get("relay_text").and_then(|v| v.as_str()).unwrap_or("");
            Ok(json!({
                "description": "微信群接龙自动落账",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("请将以下微信群接龙名单调用 record_volunteer_activity 或 record_meeting_attendance 自动匹配花名册并落账，同时把未能匹配的姓名单独列出来提醒我核对：\n{relay}")
                    }
                }]
            }))
        }
        _ => Err(format!("未找到 Prompt: {name}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::config::{apply_mcp_config_patch, McpConfigPatch};

    fn setup_test_env() -> (PathBuf, PathBuf, McpContext) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static TEST_SEQ: AtomicU64 = AtomicU64::new(1);
        let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
        let base = std::env::temp_dir().join(format!("sct-mcp-e2e-{}-{seq}", now_millis()));
        let _ = fs::remove_dir_all(&base);
        let archive = base.join("archives");
        fs::create_dir_all(&archive).unwrap();

        let seed = json!({
            "schemaVersion": 8,
            "app_version": "0.2.10",
            "branch_name": "计算机研一党支部",
            "members": [
                {
                    "id": "M001",
                    "code": "JSJ001",
                    "name": "林知行",
                    "type": "正式党员",
                    "lifecycle_status": "在册正常",
                    "group": "第一党小组",
                    "id_card": "310101199908081234",
                    "phone": "13912345678",
                    "join_date": "2023-06-01",
                    "full_date": "2024-06-01",
                    "fee_monthly": 0.2
                }
            ],
            "cal_events": [
                {
                    "id": "ev-seed-1",
                    "title": "支委会（联系林知行 13912345678）",
                    "date": "2026-12-10",
                    "start_time": "14:00",
                    "end_time": "16:00",
                    "category": "组织生活",
                    "kind": "支委会",
                    "status": "已完成",
                    "owner": "林知行",
                    "note": "证件310101199908081234"
                }
            ],
            "dev_stages": [],
            "fee_records": [],
            "talks": [],
            "doc_templates": [],
            "docs": [],
            "attendance": [],
            "point_records": [],
            "point_vetoes": [],
            "transfer_records": [],
            "volunteer_activities": []
        });
        write_sync_envelope(&base, seed).unwrap();

        let ctx = McpContext {
            data_dir: base.clone(),
            archive_dir: archive.clone(),
            transport: "test",
            io_lock: Arc::new(Mutex::new(())),
            is_app_locked_now: false,
            is_offline_stdio: false,
        };
        (base, archive, ctx)
    }

    #[test]
    fn default_tier_blocks_advanced_tools_and_scrubs_pii() {
        let (base, _archive, ctx) = setup_test_env();

        // 1. 未开启时拒绝 initialize
        let init_denied = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":1,"method":"initialize"}), &ctx);
        assert!(init_denied.response.unwrap().get("error").is_some());

        // 2. 开启服务（默认开启隐私保护）
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // tools/list 含零隐私/双模式工具，不含强依赖姓名的 query_members，且全部带标准 annotations
        let list_res = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}), &ctx)
            .response
            .unwrap();
        let tools = list_res["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "get_branch_health_report"));
        assert!(tools.iter().any(|t| t["name"] == "get_development_progress"));
        assert!(tools.iter().any(|t| t["name"] == "get_dashboard_analytics"));
        assert!(tools.iter().any(|t| t["name"] == "get_organization_structure"));
        assert!(!tools.iter().any(|t| t["name"] == "query_members"));
        for t in tools {
            let ann = t.get("annotations").expect("every tool must carry MCP annotations");
            assert_eq!(ann["openWorldHint"], false);
            assert!(ann["readOnlyHint"].is_boolean());
            assert!(ann["destructiveHint"].is_boolean());
        }

        // 默认档查台历：严禁暴露林知行 / 手机号 / 身份证号
        let cal_res = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":3,"method":"tools/call",
                "params": { "name": "list_calendar_events", "arguments": { "start_date": "2026-12-01", "end_date": "2026-12-31" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let cal_text = cal_res["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!cal_text.contains("林知行"));
        assert!(!cal_text.contains("13912345678"));
        assert!(!cal_text.contains("310101199908081234"));

        // 默认档调用高级工具被拦
        let blocked = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":4,"method":"tools/call",
                "params": { "name": "query_members", "arguments": {} }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(blocked["result"]["isError"], true);

        // 默认档新建公文并导出 GB/T 9704 .docx 到档案柜
        let docx_res = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":5,"method":"tools/call",
                "params": {
                    "name": "create_and_export_official_doc",
                    "arguments": {
                        "title": "关于召开12月支委会的通知",
                        "body": "全体支委：\n一、会议时间\n2026年12月20日。\n\n计算机研一党支部\n2026年12月18日",
                        "event_date": "2026-12-20"
                    }
                }
            }),
            &ctx,
        );
        assert!(docx_res.mutated_sync_at.is_some());
        let rel = docx_res.response.unwrap()["result"]["structuredContent"]["exported_file"]["rel_path"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(rel.ends_with(".docx"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn advanced_tier_supports_tiered_pii_wechat_and_safe_delete_snapshot() {
        let (base, _archive, ctx) = setup_test_env();
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(false),
                allow_sensitive_pii: Some(false),
                ..Default::default()
            },
        )
        .unwrap();

        // 高级档默认仍脱敏身份证与手机
        let qm = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":10,"method":"tools/call",
                "params": { "name": "query_members", "arguments": { "keyword": "林知行" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let member = &qm["result"]["structuredContent"]["members"][0];
        assert_eq!(member["name"], "林知行");
        assert_eq!(member["phone"], "139****5678");
        assert_eq!(member["id_card"], "3101**********1234");

        // 微信接龙录志愿时长
        let vol = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":11,"method":"tools/call",
                "params": {
                    "name": "record_volunteer_activity",
                    "arguments": {
                        "title": "校园迎新志愿服务",
                        "date": "2026-12-18",
                        "default_hours": 2.0,
                        "wechat_text": "1. 林知行 3.5h（引导）\n2. 未知同学 2h"
                    }
                }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(vol["result"]["structuredContent"]["matched_participants"], 1);
        assert_eq!(vol["result"]["structuredContent"]["activity"]["participants"][0]["hours"], 3.5);

        // 默认 allow_delete = false 时，delete_record_safe 被拦截
        let blocked_del = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":120,"method":"tools/call",
                "params": { "name": "delete_record_safe", "arguments": { "entity_type": "calendar_event", "id": "ev-seed-1", "reason": "未开删除权限测试" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(blocked_del["result"]["isError"], true);

        // 开启 allow_delete 后再验证永久红线与受控安全删除
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                allow_delete: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // 永久红线：禁止硬删成员
        let bad_del = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":12,"method":"tools/call",
                "params": { "name": "delete_record_safe", "arguments": { "entity_type": "member", "id": "M001" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(bad_del["result"]["isError"], true);

        // 受控安全删除单条日程：自动生成快照 key
        let ok_del = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":13,"method":"tools/call",
                "params": { "name": "delete_record_safe", "arguments": { "entity_type": "calendar_event", "id": "ev-seed-1", "reason": "测试删除" } }
            }),
            &ctx,
        );
        let snap_key = ok_del.audit_entry.unwrap().snapshot_key;
        assert!(snap_key.is_some());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn default_tier_zero_pii_on_update_archive_search_and_malformed_dates() {
        let (base, archive, ctx) = setup_test_env();
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // 1. update_calendar_event 必须严格脱敏返回，严禁回吐原事件的 owner/note/姓名/电话/身份证
        let upd = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":20,"method":"tools/call",
                "params": { "name": "update_calendar_event", "arguments": { "id": "ev-seed-1", "status": "已完成" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let upd_text = upd["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!upd_text.contains("林知行"));
        assert!(!upd_text.contains("13912345678"));
        assert!(!upd_text.contains("310101199908081234"));

        // 2. 档案柜文件名含人名/手机号时，默认档 list & search 均须脱敏且无侧信道
        fs::write(archive.join("林知行_13912345678_思想汇报.md"), "test").unwrap();
        let list_ar = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":21,"method":"tools/call",
                "params": { "name": "list_archive_tree", "arguments": { "mode": "list" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let list_txt = list_ar["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!list_txt.contains("林知行"));
        assert!(!list_txt.contains("13912345678"));
        assert!(list_txt.contains("思想汇报.md"));

        // 搜真实人名必须 0 命中（防搜索侧信道）
        let search_pii = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":22,"method":"tools/call",
                "params": { "name": "list_archive_tree", "arguments": { "mode": "search", "query": "林知行" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(search_pii["result"]["structuredContent"]["count"], 0);

        // 搜非敏感关键字仍可命中（返回已脱敏文件名）
        let search_ok = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":23,"method":"tools/call",
                "params": { "name": "list_archive_tree", "arguments": { "mode": "search", "query": "思想汇报" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(search_ok["result"]["structuredContent"]["count"], 1);
        assert!(!search_ok["result"]["content"][0]["text"].as_str().unwrap().contains("林知行"));

        // 3. 畸形年月/UTF-8 非法切片不得 panic，须安全返回 isError
        for bad_ym in ["2026-99", "中文a", "2026-00", "2026/12"] {
            let res = handle_mcp_jsonrpc(
                &json!({
                    "jsonrpc":"2.0","id":24,"method":"tools/call",
                    "params": { "name": "get_branch_health_report", "arguments": { "year_month": bad_ym } }
                }),
                &ctx,
            )
            .response
            .unwrap();
            assert_eq!(res["result"]["isError"], true, "bad year_month {bad_ym} should error");
        }

        // 4. 学期排期跨度超 24 个月拒绝
        let long_span = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":25,"method":"tools/call",
                "params": {
                    "name": "generate_semester_schedule",
                    "arguments": { "semester_label": "超长", "start_date": "2026-01-01", "end_date": "2030-01-01" }
                }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(long_span["result"]["isError"], true);

        // 5. prompts/get 默认档禁止获取高级档 Prompt（wechat_relay_to_ledger）
        let blocked_prompt = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":26,"method":"prompts/get",
                "params": { "name": "wechat_relay_to_ledger", "arguments": { "raw_text": "1. 林知行" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert!(blocked_prompt.get("error").is_some());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn advanced_tier_points_60_40_three_source_sync_and_bucket_caps() {
        let (base, _archive, ctx) = setup_test_env();
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(false),
                allow_sensitive_pii: Some(false),
                ..Default::default()
            },
        )
        .unwrap();

        // 写入一次缺席考勤、一次欠缴党费与 40 小时志愿服务
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":30,"method":"tools/call",
                "params": {
                    "name": "record_meeting_attendance",
                    "arguments": { "event_id": "ev-seed-1", "absent_names": ["林知行"] }
                }
            }),
            &ctx,
        );
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":31,"method":"tools/call",
                "params": {
                    "name": "record_party_fees",
                    "arguments": { "action": "mark_members", "year_month": "2026-12", "status": "欠缴", "member_names": ["林知行"] }
                }
            }),
            &ctx,
        );
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":32,"method":"tools/call",
                "params": {
                    "name": "record_volunteer_activity",
                    "arguments": {
                        "title": "社区共建",
                        "date": "2026-12-18",
                        "default_hours": 40.0,
                        "wechat_text": "1. 林知行 40h（摄影、引导）"
                    }
                }
            }),
            &ctx,
        );

        // 一键同步三源积分草稿（考勤 -1、党费 -3、志愿 40h => 2.0 分）
        let sync1 = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":33,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "sync_drafts", "year": 2026 } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let sc = &sync1["result"]["structuredContent"];
        assert_eq!(sc["drafts_created"], 3);
        assert_eq!(sc["breakdown"]["attendance"], 1);
        assert_eq!(sc["breakdown"]["fee"], 1);
        assert_eq!(sc["breakdown"]["volunteer"], 1);

        // 校验志愿草稿按 20h = 1 分折算（40h => 2.0 分，不是 15 分）且使用前端同款 source_ref
        let env = read_sync_envelope(&base);
        let pts = env.payload["point_records"].as_array().unwrap();
        let vol_pt = pts
            .iter()
            .find(|r| r["sub_category"] == "duty_volunteer")
            .expect("volunteer draft should exist");
        assert_eq!(vol_pt["score"].as_f64().unwrap(), 2.0);
        assert!(vol_pt["source_ref"].as_str().unwrap().starts_with("sync:vol:2026:M001:"));

        // 再次同步幂等：新增 0 条
        let sync2 = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":34,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "sync_drafts", "year": 2026 } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(sync2["result"]["structuredContent"]["drafts_created"], 0);

        // 验证 60+40 分桶上限：duty_practice 记 25 分须封顶 10 分；base_discipline_meeting 扣 99 分仅扣清该 15 分桶（基础分剩 45）
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":35,"method":"tools/call",
                "params": {
                    "name": "manage_party_points",
                    "arguments": {
                        "action": "add_record", "year": 2026, "member_name": "林知行",
                        "category": "duty", "sub_category": "duty_practice", "score": 25.0, "status": "已认定"
                    }
                }
            }),
            &ctx,
        );
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":36,"method":"tools/call",
                "params": {
                    "name": "manage_party_points",
                    "arguments": {
                        "action": "add_record", "year": 2026, "member_name": "林知行",
                        "category": "base", "sub_category": "base_discipline_meeting", "score": -99.0, "status": "已认定"
                    }
                }
            }),
            &ctx,
        );
        let q = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":37,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "query", "year": 2026, "member_name": "林知行" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let row = &q["result"]["structuredContent"]["summaries"][0];
        assert_eq!(row["base_score"].as_f64().unwrap(), 45.0);
        assert_eq!(row["duty_practice_score"].as_f64().unwrap(), 10.0);
        assert_eq!(row["total_score"].as_f64().unwrap(), 55.0);

        // 查询不存在的 member_name 必须报错，不得静默退回全支部
        let missing_q = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":38,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "query", "year": 2026, "member_name": "不存在的同志" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(missing_q["result"]["isError"], true);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn advanced_tier_archive_link_sync_member_code_and_transfer_cleanup() {
        let (base, archive, ctx) = setup_test_env();
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(false),
                allow_sensitive_pii: Some(false),
                ..Default::default()
            },
        )
        .unwrap();

        // 1. upsert_member 自动沿用本支部前缀 JSJ002，且入党 31 日转正日期保留 31 日（不截断为 28 日）
        let up = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":40,"method":"tools/call",
                "params": {
                    "name": "upsert_member",
                    "arguments": { "name": "陈星河", "join_date": "2026-07-31", "group": "第一党小组" }
                }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let m2 = &up["result"]["structuredContent"]["member"];
        assert_eq!(m2["code"], "JSJ002");
        assert_eq!(m2["full_date"], "2027-07-31");

        // 2. 档案柜重命名/移动/移入回收站同步更新 archive_links 与 pinnedFolders
        fs::create_dir_all(archive.join("归档目录A")).unwrap();
        fs::create_dir_all(archive.join("归档目录B")).unwrap();
        fs::write(archive.join("归档目录A/会议纪要.md"), "测试文本 13912345678").unwrap();
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":41,"method":"tools/call",
                "params": {
                    "name": "organize_archive_items",
                    "arguments": { "action": "link", "rel_path": "归档目录A/会议纪要.md", "source_module": "meetings", "source_id": "ev-seed-1" }
                }
            }),
            &ctx,
        );
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":42,"method":"tools/call",
                "params": {
                    "name": "organize_archive_items",
                    "arguments": { "action": "rename", "rel_path": "归档目录A/会议纪要.md", "new_name": "支委会纪要.md" }
                }
            }),
            &ctx,
        );
        let env_after_rename = read_sync_envelope(&base);
        assert_eq!(env_after_rename.payload["archive_links"][0]["relPath"], "归档目录A/支委会纪要.md");

        // 读取档案柜文本自动脱敏手机号
        let read_ar = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":43,"method":"tools/call",
                "params": { "name": "read_archive_file", "arguments": { "rel_path": "归档目录A/支委会纪要.md" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let content = read_ar["result"]["structuredContent"]["content"].as_str().unwrap();
        assert!(!content.contains("13912345678"));
        assert!(content.contains("139****5678"));

        // 移入回收站需要 allow_delete = true，先验证默认拦截，再开启后清理 archive_links
        let trash_blocked = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":440,"method":"tools/call",
                "params": { "name": "delete_record_safe", "arguments": { "entity_type": "archive_trash", "id": "归档目录A/支委会纪要.md" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(trash_blocked["result"]["isError"], true);

        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                allow_delete: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":44,"method":"tools/call",
                "params": { "name": "delete_record_safe", "arguments": { "entity_type": "archive_trash", "id": "归档目录A/支委会纪要.md" } }
            }),
            &ctx,
        );
        let env_after_trash = read_sync_envelope(&base);
        assert!(env_after_trash.payload["archive_links"].as_array().unwrap().is_empty());

        // 3. 办结转出自动释放 committee_slots 岗位占位
        let mut env = read_sync_envelope(&base);
        env.payload["committee_slots"] = json!([{ "id": "s1", "title": "支部书记", "member_id": "M001" }]);
        write_sync_envelope(&base, env.payload).unwrap();

        let init_tf = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":45,"method":"tools/call",
                "params": {
                    "name": "manage_transfers",
                    "arguments": { "action": "initiate_out", "member_names": ["林知行"], "target_branch": "校友党支部" }
                }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let tid = init_tf["result"]["structuredContent"]["created_transfer_ids"][0]
            .as_str()
            .unwrap()
            .to_string();
        handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":46,"method":"tools/call",
                "params": { "name": "manage_transfers", "arguments": { "action": "complete_out", "transfer_id": tid } }
            }),
            &ctx,
        );
        let env_after_tf = read_sync_envelope(&base);
        assert!(env_after_tf.payload["committee_slots"][0]["member_id"].is_null());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn applock_and_schema_guard_protect_mcp_writes() {
        let (base, archive, _) = setup_test_env();
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                app_lock_enabled: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // 在线锁定态拒绝工具调用 (-32002)
        let locked_ctx = McpContext {
            data_dir: base.clone(),
            archive_dir: archive.clone(),
            transport: "http",
            io_lock: Arc::new(Mutex::new(())),
            is_app_locked_now: true,
            is_offline_stdio: false,
        };
        let locked_res = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":50,"method":"tools/list"}), &locked_ctx)
            .response
            .unwrap();
        assert_eq!(locked_res["error"]["code"], -32002);

        // 离线 Stdio 开启应用锁时拒绝 (-32002)
        let offline_ctx = McpContext {
            data_dir: base.clone(),
            archive_dir: archive.clone(),
            transport: "stdio-offline",
            io_lock: Arc::new(Mutex::new(())),
            is_app_locked_now: false,
            is_offline_stdio: true,
        };
        let offline_res = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":51,"method":"initialize"}), &offline_ctx)
            .response
            .unwrap();
        assert_eq!(offline_res["error"]["code"], -32002);

        // 磁盘存在更高 schema_version 时，write_sync_envelope 拒绝覆盖
        let newer = json!({
            "updated_at": 12345,
            "schema_version": 99,
            "app_version": "9.9.9",
            "payload": { "schemaVersion": 99, "members": [] }
        });
        fs::write(base.join("sync-data.json"), serde_json::to_vec(&newer).unwrap()).unwrap();
        let err = write_sync_envelope(&base, json!({ "schemaVersion": 8, "members": [] })).unwrap_err();
        assert!(err.contains("disk_newer_schema"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn custom_modules_readonly_mode_and_privacy_safe_development_progress() {
        use crate::mcp::config::McpEnabledModulesPatch;

        let (base, _archive, ctx) = setup_test_env();
        // 加入一名积极分子的发展记录，验证隐私保护下查党员发展不泄人名但有完整阶段统计
        let mut env = read_sync_envelope(&base);
        env.payload["members"].as_array_mut().unwrap().push(json!({
            "id": "M002",
            "code": "JSJ002",
            "name": "陆明远",
            "type": "入党积极分子",
            "lifecycle_status": "在册正常",
            "group": "第一党小组"
        }));
        env.payload["dev_stages"] = json!([
            {
                "member_id": "M002",
                "stage": "入党积极分子",
                "materials": [],
                "key_dates": { "activist_date": "2026-03-01" }
            }
        ]);
        write_sync_envelope(&base, env.payload).unwrap();

        // 1. 隐私保护开启 + 只读模式（allow_write = false）
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                allow_write: Some(false),
                ..Default::default()
            },
        )
        .unwrap();

        // 隐私保护下调用 get_development_progress：返回 5 阶段汇总，不含姓名
        let dev_res = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":60,"method":"tools/call",
                "params": { "name": "get_development_progress", "arguments": {} }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(dev_res["result"]["isError"], false);
        let dev_text = dev_res["result"]["content"][0]["text"].as_str().unwrap();
        assert!(!dev_text.contains("陆明远"));
        assert!(!dev_text.contains("林知行"));
        assert_eq!(dev_res["result"]["structuredContent"]["privacy_protected"], true);
        let activist_bucket = dev_res["result"]["structuredContent"]["stages_summary"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["stage"] == "入党积极分子")
            .unwrap();
        assert_eq!(activist_bucket["member_count"], 1);

        // 只读模式下 WriteOnly 工具被隐藏并拦截
        let list_ro = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":61,"method":"tools/list"}), &ctx)
            .response
            .unwrap();
        let ro_tools = list_ro["result"]["tools"].as_array().unwrap();
        assert!(!ro_tools.iter().any(|t| t["name"] == "create_calendar_event"));
        assert!(ro_tools.iter().any(|t| t["name"] == "manage_knowledge_notes"));
        let kn_tool = ro_tools.iter().find(|t| t["name"] == "manage_knowledge_notes").unwrap();
        assert_eq!(kn_tool["annotations"]["readOnlyHint"], true);

        // Hybrid 工具只读模式允许 list，但拦截 upsert
        let kn_list = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":62,"method":"tools/call",
                "params": { "name": "manage_knowledge_notes", "arguments": { "action": "list" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(kn_list["result"]["isError"], false);

        let kn_write = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":63,"method":"tools/call",
                "params": { "name": "manage_knowledge_notes", "arguments": { "action": "upsert", "title": "测试笔记", "content": "正文" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(kn_write["result"]["isError"], true);

        // 2. 单独关闭「党员发展」子模块：get_development_progress 立刻被隐藏并拦截
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled_modules: Some(McpEnabledModulesPatch {
                    ledger_development: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let dev_blocked = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":64,"method":"tools/call",
                "params": { "name": "get_development_progress", "arguments": {} }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(dev_blocked["result"]["isError"], true);

        // 3. 放开写入 + 关闭隐私保护，验证统计总览看板、政治生日、组织结构与安全归档
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                privacy_protection: Some(false),
                allow_write: Some(true),
                enabled_modules: Some(McpEnabledModulesPatch {
                    ledger_development: Some(true),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();

        let analytics = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":65,"method":"tools/call",
                "params": { "name": "get_dashboard_analytics", "arguments": { "year": 2026 } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(analytics["result"]["isError"], false);
        assert_eq!(analytics["result"]["structuredContent"]["active_member_count"], 2);

        let bday = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":66,"method":"tools/call",
                "params": { "name": "query_political_birthdays", "arguments": { "within_days": 366 } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(bday["result"]["isError"], false);
        assert_eq!(bday["result"]["structuredContent"]["count"], 1);

        let org_add = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":67,"method":"tools/call",
                "params": { "name": "manage_organization_structure", "arguments": { "action": "add_group", "group_name": "第二党小组" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(org_add["result"]["isError"], false);

        let org_get = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":68,"method":"tools/call",
                "params": { "name": "get_organization_structure", "arguments": {} }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(org_get["result"]["isError"], false);
        assert!(org_get["result"]["content"][0]["text"].as_str().unwrap().contains("第二党小组"));

        let arch = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":69,"method":"tools/call",
                "params": { "name": "archive_or_restore_member", "arguments": { "member_name": "陆明远", "action": "archive", "lifecycle_status": "已转出" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(arch["result"]["isError"], false);
        assert_eq!(arch["result"]["structuredContent"]["member"]["lifecycle_status"], "已转出");

        // 4. 工具注册表完整性校验：全部 42 个工具均与 TOOL_CATALOG 1:1 对齐
        let mut all_names: std::collections::HashSet<String> = std::collections::HashSet::new();
        for def in default_tool_definitions()
            .into_iter()
            .chain(advanced_tool_definitions())
            .chain(extended_tool_definitions())
        {
            let n = def["name"].as_str().unwrap().to_string();
            assert!(find_tool_meta(&n).is_some(), "tool {n} missing from TOOL_CATALOG");
            assert!(all_names.insert(n.clone()), "duplicate tool definition: {n}");
        }
        assert_eq!(all_names.len(), crate::mcp::catalog::TOOL_CATALOG.len());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn workspace_disabled_modules_hide_and_block_corresponding_mcp_tools() {
        let (base, _archive, ctx) = setup_test_env();
        let mut env = read_sync_envelope(&base);
        env.payload["seat_maps"] = json!([{ "id": "sm-1", "name": "支委会会议室", "seats": [] }]);
        env.payload["workspace_config"] = json!({
            "enabledModules": {
                "calendar": false,
                "development": false,
                "archive": false,
                "seatmap": false,
                "birthday": false
            }
        });
        write_sync_envelope(&base, env.payload).unwrap();

        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(false),
                allow_write: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // tools/list 自动隐藏在「模块管理」中关闭的模块对应接口
        let list_res = handle_mcp_jsonrpc(&json!({"jsonrpc":"2.0","id":80,"method":"tools/list"}), &ctx)
            .response
            .unwrap();
        let tools = list_res["result"]["tools"].as_array().unwrap();
        assert!(!tools.iter().any(|t| t["name"] == "list_calendar_events"));
        assert!(!tools.iter().any(|t| t["name"] == "get_development_progress"));
        assert!(!tools.iter().any(|t| t["name"] == "list_archive_tree"));
        assert!(!tools.iter().any(|t| t["name"] == "query_political_birthdays"));
        // 未关闭的模块接口正常开放
        assert!(tools.iter().any(|t| t["name"] == "get_workspace_overview"));
        assert!(tools.iter().any(|t| t["name"] == "query_members"));
        assert!(tools.iter().any(|t| t["name"] == "get_organization_structure"));

        // 直接调用被工作台关闭的模块工具必须拦截
        let blk_dev = handle_mcp_jsonrpc(
            &json!({"jsonrpc":"2.0","id":81,"method":"tools/call","params":{"name":"get_development_progress","arguments":{}}}),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(blk_dev["result"]["isError"], true);
        assert!(blk_dev["result"]["content"][0]["text"].as_str().unwrap().contains("模块管理"));

        // 安全删除也联动拦截工作台已关闭的实体模块（calendar_event）
        let blk_del = handle_mcp_jsonrpc(
            &json!({"jsonrpc":"2.0","id":82,"method":"tools/call","params":{"name":"delete_record_safe","arguments":{"entity_type":"calendar_event","id":"ev-seed-1"}}}),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(blk_del["result"]["isError"], true);

        // 座位图子模块关闭时，get_organization_structure 不返回 seat_maps
        let org_res = handle_mcp_jsonrpc(
            &json!({"jsonrpc":"2.0","id":83,"method":"tools/call","params":{"name":"get_organization_structure","arguments":{"include_seat_maps":true}}}),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(org_res["result"]["isError"], false);
        assert!(org_res["result"]["structuredContent"].get("seat_maps").is_none());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn privacy_protection_blocks_write_echo_and_scrubs_free_text_and_formatted_phones() {
        let (base, archive, ctx) = setup_test_env();
        let mut env = read_sync_envelope(&base);
        env.payload["branch_name"] = json!("林知行负责支部");
        env.payload["party_groups"] = json!(["林知行党小组"]);
        env.payload["members"][0]["student_id"] = json!("20249988");
        env.payload["members"][0]["note"] = json!("联系 +86 138-1234-5678 / 138 1234 5678");
        env.payload["members"][0]["custom_fields"] = json!({ "emergency": "310101199908081234" });
        env.payload["knowledge_custom_items"] = json!([{
            "id": "kn-secret",
            "title": "林知行笔记",
            "category": "综合",
            "content": "秘密内容 20249988 +86 138-1234-5678",
            "imageDataUrl": "data:image/png;base64,AAAA"
        }]);
        env.payload["transfer_records"] = json!([{
            "id": "tf-1",
            "member_id": "M001",
            "direction": "in",
            "status": "核查中",
            "source_org": "外校支部",
            "audit_notes": {
                "intro_letter": "核实人电话 138-1234-5678 身份证 310101199908081234"
            }
        }]);
        write_sync_envelope(&base, env.payload).unwrap();
        fs::create_dir_all(archive.join("林知行目录")).unwrap();

        // 1. 隐私保护开启：写操作不得通过空更新/更新回吐明文，只读工具也不得漏脱敏
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                allow_write: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        let kn_upsert = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":201,"method":"tools/call",
                "params": { "name": "manage_knowledge_notes", "arguments": { "action": "upsert", "id": "kn-secret", "title": "林知行笔记", "content": "林知行 20249988" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let kn_txt = serde_json::to_string(&kn_upsert).unwrap();
        assert!(!kn_txt.contains("林知行"));
        assert!(!kn_txt.contains("20249988"));
        assert!(!kn_txt.contains("data:image/png"));

        let org_read = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":202,"method":"tools/call",
                "params": { "name": "get_organization_structure", "arguments": {} }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let org_txt = serde_json::to_string(&org_read).unwrap();
        assert!(!org_txt.contains("林知行"));

        // 隐私模式下传含已知姓名的 rel_path 不得泄露目录存在性
        let probe_ar = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":203,"method":"tools/call",
                "params": { "name": "list_archive_tree", "arguments": { "mode": "list", "rel_path": "林知行目录" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(probe_ar["result"]["isError"], true);

        // 2. 关闭隐私保护但未放行敏感号：格式化手机号与 transfer_records.audit_notes 均须脱敏
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                privacy_protection: Some(false),
                allow_sensitive_pii: Some(false),
                ..Default::default()
            },
        )
        .unwrap();

        let qm = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":204,"method":"tools/call",
                "params": { "name": "query_members", "arguments": { "keyword": "林知行" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let qm_txt = serde_json::to_string(&qm).unwrap();
        assert!(!qm_txt.contains("138-1234-5678"));
        assert!(!qm_txt.contains("138 1234 5678"));
        assert!(!qm_txt.contains("310101199908081234"));

        let tf = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":205,"method":"tools/call",
                "params": { "name": "manage_transfers", "arguments": { "action": "query" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let tf_txt = serde_json::to_string(&tf).unwrap();
        assert!(!tf_txt.contains("138-1234-5678"));
        assert!(!tf_txt.contains("310101199908081234"));

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn schema_parity_vetoes_points_policy_committee_seatmaps_keydates_and_transfers() {
        let (base, _archive, ctx) = setup_test_env();
        let mut env = read_sync_envelope(&base);
        // 放入一条历史反转主键的一票否决僵尸行，验证设置/取消时自动统一为 {mid}::{year} 并清理旧行
        env.payload["point_vetoes"] = json!([{ "id": "2026::M001", "member_id": "M001", "year": 2026, "active": true }]);
        env.payload["seat_maps"] = json!([{
            "map_id": "sm-grid",
            "name": "党员活动室",
            "grid": { "rows": 3, "cols": 4 }
        }]);
        env.payload["members"][0]["seat"] = json!({ "map_id": "sm-grid", "x": 1, "y": 2 });
        env.payload["members"][0]["key_dates"] = Value::Null;
        env.payload["policy_files"] = json!({
            "policy-file-pf1": { "meta": { "id": "pf1", "name": "发展细则.pdf", "mime": "application/pdf", "size": 1024, "added_at": "2026-12-01" }, "data": "base64..." }
        });
        write_sync_envelope(&base, env.payload).unwrap();

        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(false),
                allow_write: Some(true),
                allow_delete: Some(false),
                ..Default::default()
            },
        )
        .unwrap();

        // 1. point_vetoes 写入使用 M001::2026，取消时直接删除不留僵尸行
        let set_v = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":210,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "set_veto", "year": 2026, "member_name": "林知行", "veto_active": true, "veto_reason": "测试否决" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(set_v["result"]["isError"], false);
        let env1 = read_sync_envelope(&base);
        let vetoes1 = env1.payload["point_vetoes"].as_array().unwrap();
        assert_eq!(vetoes1.len(), 1);
        assert_eq!(vetoes1[0]["id"], "M001::2026");

        let clr_v = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":211,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "set_veto", "year": 2026, "member_name": "林知行", "veto_active": false } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(clr_v["result"]["isError"], false);
        let env2 = read_sync_envelope(&base);
        assert!(env2.payload["point_vetoes"].as_array().unwrap().is_empty());

        // 2. point_records penalty 省略 sub_category 时自动默认 penalty 且分数归一为负值
        let add_pen = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":212,"method":"tools/call",
                "params": { "name": "manage_party_points", "arguments": { "action": "add_record", "year": 2026, "member_name": "林知行", "category": "penalty", "score": 5.0, "status": "已认定" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(add_pen["result"]["isError"], false);
        let env3 = read_sync_envelope(&base);
        let pen_rec = &env3.payload["point_records"][0];
        assert_eq!(pen_rec["sub_category"], "penalty");
        assert_eq!(pen_rec["score"].as_f64().unwrap(), -5.0);

        // 3. policy_cards 首次写入保留全部 10 张内置制度卡 + policy_files 正确解包 .meta
        let add_pol = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":213,"method":"tools/call",
                "params": { "name": "manage_policy_cards", "arguments": { "action": "upsert", "title": "学院补充规定", "category": "组织生活", "points": ["补充要求"] } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(add_pol["result"]["isError"], false);
        let env4 = read_sync_envelope(&base);
        assert_eq!(env4.payload["policy_cards"].as_array().unwrap().len(), 11);
        assert!(env4.payload["policy_cards"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["id"] == "p10" && c["docNo"].is_string()));

        let list_pol = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":214,"method":"tools/call",
                "params": { "name": "manage_policy_cards", "arguments": { "action": "list" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(list_pol["result"]["structuredContent"]["local_policy_files"][0]["name"], "发展细则.pdf");

        // 4. committee_slots 首次写入保留 5 个默认席位 + seat_maps 读取 grid.{rows,cols} & members[].seat
        let add_slot = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":215,"method":"tools/call",
                "params": { "name": "manage_organization_structure", "arguments": { "action": "upsert_slot", "title": "青年委员", "duty": "联系团支部" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(add_slot["result"]["isError"], false);
        let env5 = read_sync_envelope(&base);
        assert_eq!(env5.payload["committee_slots"].as_array().unwrap().len(), 6);

        let org_info = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":216,"method":"tools/call",
                "params": { "name": "get_organization_structure", "arguments": { "include_seat_maps": true } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        let sm = &org_info["result"]["structuredContent"]["seat_maps"][0];
        assert_eq!(sm["rows"], 3);
        assert_eq!(sm["cols"], 4);
        assert_eq!(sm["assigned_seats"], 1);

        // remove_group 在 allow_delete=false 时拦截，开启后同步清空 members[].group
        let rm_blk = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":217,"method":"tools/call",
                "params": { "name": "manage_organization_structure", "arguments": { "action": "remove_group", "group_name": "第一党小组" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(rm_blk["result"]["isError"], true);

        apply_mcp_config_patch(&base, McpConfigPatch { allow_delete: Some(true), ..Default::default() }).unwrap();
        let rm_ok = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":218,"method":"tools/call",
                "params": { "name": "manage_organization_structure", "arguments": { "action": "remove_group", "group_name": "第一党小组" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(rm_ok["result"]["isError"], false);
        let env6 = read_sync_envelope(&base);
        assert_eq!(env6.payload["members"][0]["group"], "");

        // 5. key_dates 写入 members[].key_dates 且兼容 null 与别名键
        let kd_res = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":219,"method":"tools/call",
                "params": {
                    "name": "update_development_stage",
                    "arguments": {
                        "action": "update_key_dates",
                        "member_name": "林知行",
                        "key_dates": { "application_date": "2023-09-01", "accepted_at": "2025-06-01" }
                    }
                }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(kd_res["result"]["isError"], false);
        let env7 = read_sync_envelope(&base);
        assert_eq!(env7.payload["members"][0]["key_dates"]["applied_at"], "2023-09-01");
        assert_eq!(env7.payload["members"][0]["key_dates"]["accepted_at"], "2025-06-01");

        // 6. transfer_records initiate_in 写入 source_org + 自动建 dev_stages，且 patch_in_audit 校验键名
        let tin = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":220,"method":"tools/call",
                "params": {
                    "name": "manage_transfers",
                    "arguments": { "action": "initiate_in", "member_names": ["周子涵"], "source_org": "外校信息学院党支部" }
                }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(tin["result"]["isError"], false);
        let tid = tin["result"]["structuredContent"]["created_transfer_ids"][0]
            .as_str()
            .unwrap()
            .to_string();
        let env8 = read_sync_envelope(&base);
        let tr = env8.payload["transfer_records"].as_array().unwrap().iter().find(|r| r["id"] == tid).unwrap();
        let mid = tr["member_id"].as_str().unwrap().to_string();
        assert_eq!(tr["source_org"], "外校信息学院党支部");
        assert!(env8.payload["dev_stages"].as_array().unwrap().iter().any(|d| d["member_id"] == mid));

        let bad_audit = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":221,"method":"tools/call",
                "params": { "name": "manage_transfers", "arguments": { "action": "patch_in_audit", "transfer_id": tid, "audit_key": "nonexistent_key", "audit_passed": true } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(bad_audit["result"]["isError"], true);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn archive_null_config_no_panic_unknown_actions_rejected_and_orphan_attendance_cleaned() {
        let (base, archive, ctx) = setup_test_env();
        let mut env = read_sync_envelope(&base);
        env.payload["archive_template_config"] = Value::Null;
        env.payload["attendance"] = json!([{ "id": "att-1", "event_id": "ev-seed-1", "member_id": "M001", "status": "出席" }]);
        write_sync_envelope(&base, env.payload).unwrap();
        fs::create_dir_all(archive.join("2026秋季")).unwrap();

        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(false),
                allow_write: Some(true),
                allow_delete: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // 1. archive_template_config = null 时 pin 不得 panic
        let pin_res = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":230,"method":"tools/call",
                "params": { "name": "organize_archive_items", "arguments": { "action": "pin", "rel_path": "2026秋季" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(pin_res["result"]["isError"], false);

        // 2. 未知 action / mode / 越界参数安全报错
        for (tool, args) in [
            ("update_development_stage", json!({ "action": "bogus", "member_name": "林知行" })),
            ("manage_talks", json!({ "action": "bogus" })),
            ("init_archive_folders", json!({ "mode": "bogus" })),
            ("query_political_birthdays", json!({ "month": 13 })),
            ("record_meeting_attendance", json!({ "event_id": "missing-ev", "present_names": ["林知行"] })),
        ] {
            let res = handle_mcp_jsonrpc(
                &json!({ "jsonrpc":"2.0","id":231,"method":"tools/call","params":{ "name": tool, "arguments": args } }),
                &ctx,
            )
            .response
            .unwrap();
            assert_eq!(res["result"]["isError"], true, "{tool} should reject invalid args");
        }

        // 2b. 日历展开遇到 20 年超长跨度每日重复事件时须封顶至 3 年以内防 DoS
        let daily_ev = vec![json!({
            "id": "ev-daily",
            "title": "每日学习提醒",
            "date": "2020-01-01",
            "recurrence": { "freq": "daily", "range": { "start": "2020-01-01", "end": "2040-01-01" } }
        })];
        let expanded = crate::mcp::tools_default::expand_calendar_events(&daily_ev, "2020-01-01", "2040-01-01");
        assert!(expanded.len() <= 1100 && expanded.len() >= 365);

        // 3. 删除 calendar_event 时连带清理孤立 attendance 记录
        let del_ev = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":232,"method":"tools/call",
                "params": { "name": "delete_record_safe", "arguments": { "entity_type": "calendar_event", "id": "ev-seed-1" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(del_ev["result"]["isError"], false);
        let env_after = read_sync_envelope(&base);
        assert!(env_after.payload["attendance"].as_array().unwrap().is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn strict_module_isolation_for_exports_resources_prompts_and_allow_delete_coupling() {
        let (base, archive, ctx) = setup_test_env();
        let mut env = read_sync_envelope(&base);
        env.payload["workspace_config"] = json!({
            "enabledModules": {
                "archive": false,
                "meetings": false,
                "fees": false,
                "volunteer": false,
                "policy": false
            }
        });
        write_sync_envelope(&base, env.payload).unwrap();

        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                allow_write: Some(true),
                allow_delete: Some(true),
                ..Default::default()
            },
        )
        .unwrap();

        // 1. archive 关闭时，即使传 target_mode="archive"，export_masked_report 也自动降级至 mcp-exports/，不碰 archive_dir 与 archive_links
        let exp = handle_mcp_jsonrpc(
            &json!({
                "jsonrpc":"2.0","id":240,"method":"tools/call",
                "params": { "name": "export_masked_report", "arguments": { "report_type": "branch_summary", "format": "md", "target_mode": "archive" } }
            }),
            &ctx,
        )
        .response
        .unwrap();
        assert_eq!(exp["result"]["isError"], false);
        assert_eq!(exp["result"]["structuredContent"]["fallback_to_mcp_exports"], true);
        assert!(fs::read_dir(&archive).unwrap().next().is_none());
        let env_exp = read_sync_envelope(&base);
        assert_eq!(
            env_exp
                .payload
                .get("archive_links")
                .and_then(|v| v.as_array())
                .map_or(0, Vec::len),
            0
        );

        // 2. dashboard 关闭时，prompts/get("monthly_branch_summary") 与 sanchitai://workspace/overview 被拦截
        apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                enabled_modules: Some(crate::mcp::config::McpEnabledModulesPatch {
                    dashboard: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        let p_blk = handle_mcp_jsonrpc(
            &json!({ "jsonrpc":"2.0","id":241,"method":"prompts/get","params":{ "name": "monthly_branch_summary", "arguments": {} } }),
            &ctx,
        )
        .response
        .unwrap();
        assert!(p_blk.get("error").is_some());

        let r_blk = handle_mcp_jsonrpc(
            &json!({ "jsonrpc":"2.0","id":242,"method":"resources/read","params":{ "uri": "sanchitai://workspace/overview" } }),
            &ctx,
        )
        .response
        .unwrap();
        assert!(r_blk.get("error").is_some());

        // 3. 关闭 allow_write 时自动联动关闭 allow_delete
        let after_ro = apply_mcp_config_patch(
            &base,
            McpConfigPatch {
                allow_write: Some(false),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!after_ro.allow_write);
        assert!(!after_ro.allow_delete);

        // 4. 目录分组：统计总览精确为 5/5，通用安全删除为独立 systemControlled 分组
        let catalog_val = crate::mcp::catalog::build_module_catalog_json(&after_ro, &env_exp.payload);
        let catalog = catalog_val.as_array().unwrap();
        let dash = catalog.iter().find(|n| n["key"] == "dashboard").unwrap();
        assert_eq!(dash["totalTools"], 5);
        let safety = catalog.iter().find(|n| n["key"] == "safety").unwrap();
        assert_eq!(safety["systemControlled"], true);
        assert_eq!(safety["totalTools"], 1);

        let _ = fs::remove_dir_all(&base);
    }
}
