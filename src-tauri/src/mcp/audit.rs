use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::local_server::{atomic_write_file, SyncEnvelope};
use crate::mcp::config::{now_millis, McpTier};

const AUDIT_FILENAME: &str = "mcp-audit.jsonl";
const MAX_AUDIT_ENTRIES: usize = 300;
const MAX_MCP_AUTO_SNAPSHOTS: usize = 10;

static AUDIT_SEQ: AtomicU64 = AtomicU64::new(1);
static SNAP_SEQ: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpAuditEntry {
    pub id: String,
    pub timestamp: u64,
    pub iso_time: String,
    pub transport: String,
    pub tier: String,
    pub tool_name: String,
    pub summary: String,
    pub ok: bool,
    #[serde(default)]
    pub mutated: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub duration_ms: u64,
}

#[allow(clippy::too_many_arguments)]
pub fn build_audit_entry(
    transport: &str,
    tier: McpTier,
    tool_name: &str,
    summary: String,
    ok: bool,
    mutated: bool,
    snapshot_key: Option<String>,
    error: Option<String>,
    duration_ms: u64,
) -> McpAuditEntry {
    let ts = now_millis();
    let seq = AUDIT_SEQ.fetch_add(1, Ordering::Relaxed);
    let iso = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    McpAuditEntry {
        id: format!("aud-{ts}-{}-{seq}", std::process::id()),
        timestamp: ts,
        iso_time: iso,
        transport: transport.to_string(),
        tier: tier.as_str().to_string(),
        tool_name: tool_name.to_string(),
        summary,
        ok,
        mutated,
        snapshot_key,
        error,
        duration_ms,
    }
}

pub fn append_audit_entry(data_dir: &Path, entry: &McpAuditEntry) -> Result<(), String> {
    let path = data_dir.join(AUDIT_FILENAME);
    let mut rows = read_audit_entries(data_dir, MAX_AUDIT_ENTRIES + 50);
    // read_audit_entries returns newest-first; keep chronological order in file
    rows.reverse();
    rows.push(entry.clone());
    if rows.len() > MAX_AUDIT_ENTRIES {
        let start = rows.len() - MAX_AUDIT_ENTRIES;
        rows = rows.split_off(start);
    }

    let mut buf = String::new();
    for item in &rows {
        if let Ok(line) = serde_json::to_string(item) {
            buf.push_str(&line);
            buf.push('\n');
        }
    }
    let tmp_name = format!(
        "mcp-audit.{}.{}.tmp",
        std::process::id(),
        AUDIT_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    atomic_write_file(data_dir, &path, &tmp_name, buf.as_bytes())
}

/// 读取最近 N 条审计日志（按最新 → 最旧排序）
pub fn read_audit_entries(data_dir: &Path, limit: usize) -> Vec<McpAuditEntry> {
    let path = data_dir.join(AUDIT_FILENAME);
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let mut entries: Vec<McpAuditEntry> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str::<McpAuditEntry>(l).ok())
        .collect();
    entries.reverse();
    if limit > 0 && entries.len() > limit {
        entries.truncate(limit);
    }
    entries
}

pub fn clear_audit_entries(data_dir: &Path) -> Result<(), String> {
    let path = data_dir.join(AUDIT_FILENAME);
    if path.exists() {
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// 在 MCP 写入或删除数据前自动创建可回滚快照（存入 snapshots/auto/，自动保留最近 10 份 MCP 快照）
pub fn create_pre_mutation_snapshot(
    data_dir: &Path,
    label: &str,
    payload: &serde_json::Value,
) -> Result<String, String> {
    if !payload.is_object() {
        return Err("当前数据为空，跳过快照".to_string());
    }
    let ts = now_millis();
    let seq = SNAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let key = format!("backup-auto-mcp-{ts}-{seq:04}");
    let mut shape = payload.clone();
    if let Some(obj) = shape.as_object_mut() {
        obj.insert(
            "exported_at".to_string(),
            serde_json::Value::String(chrono::Utc::now().to_rfc3339()),
        );
        obj.insert(
            "snapshot_label".to_string(),
            serde_json::Value::String(format!("MCP 自动留底 · {label}")),
        );
    }
    let snap_dir = data_dir.join("snapshots").join("auto");
    let target = snap_dir.join(format!("{key}.json"));
    let bytes = serde_json::to_vec(&shape).map_err(|e| e.to_string())?;
    atomic_write_file(&snap_dir, &target, &format!("{key}.json.tmp"), &bytes)?;

    prune_old_mcp_snapshots(&snap_dir, MAX_MCP_AUTO_SNAPSHOTS);
    Ok(key)
}

/// 手动触发标准快照（存入 snapshots/manual/）
pub fn create_manual_snapshot(
    data_dir: &Path,
    label: &str,
    payload: &serde_json::Value,
) -> Result<String, String> {
    if !payload.is_object() {
        return Err("当前工作台尚无业务数据可快照".to_string());
    }
    let ts = now_millis();
    let seq = SNAP_SEQ.fetch_add(1, Ordering::Relaxed);
    let key = format!("backup-manual-mcp-{ts}-{seq:04}");
    let mut shape = payload.clone();
    if let Some(obj) = shape.as_object_mut() {
        obj.insert(
            "exported_at".to_string(),
            serde_json::Value::String(chrono::Utc::now().to_rfc3339()),
        );
        obj.insert(
            "snapshot_label".to_string(),
            serde_json::Value::String(if label.trim().is_empty() {
                "MCP 手动保护快照".to_string()
            } else {
                label.trim().to_string()
            }),
        );
    }
    let snap_dir = data_dir.join("snapshots").join("manual");
    let target = snap_dir.join(format!("{key}.json"));
    let bytes = serde_json::to_vec(&shape).map_err(|e| e.to_string())?;
    atomic_write_file(&snap_dir, &target, &format!("{key}.json.tmp"), &bytes)?;
    prune_old_mcp_snapshots(&snap_dir, MAX_MCP_AUTO_SNAPSHOTS);
    Ok(key)
}

fn prune_old_mcp_snapshots(snap_dir: &Path, keep: usize) {
    let Ok(rd) = fs::read_dir(snap_dir) else {
        return;
    };
    let mut files: Vec<(String, std::path::PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?.to_string();
            if (name.starts_with("backup-auto-mcp-") || name.starts_with("backup-manual-mcp-"))
                && name.ends_with(".json")
            {
                Some((name, p))
            } else {
                None
            }
        })
        .collect();
    if files.len() <= keep {
        return;
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));
    let remove_count = files.len() - keep;
    for (_, p) in files.into_iter().take(remove_count) {
        let _ = fs::remove_file(p);
    }
}

/// 供用户在审计抽屉中点击「回滚到此操作前」恢复指定 MCP 自动快照
/// 严格禁止点号与路径分隔符，防止 `..` 目录穿越读取任意 JSON 文件
pub fn load_snapshot_payload(data_dir: &Path, snapshot_key: &str) -> Result<serde_json::Value, String> {
    let trimmed = snapshot_key.trim();
    if trimmed.is_empty()
        || trimmed.len() > 96
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("无效的快照标识（仅允许字母、数字、短横线与下划线）".to_string());
    }
    let clean = trimmed;
    for kind in ["auto", "manual"] {
        let path = data_dir
            .join("snapshots")
            .join(kind)
            .join(format!("{clean}.json"));
        if path.is_file() {
            let text = fs::read_to_string(&path).map_err(|e| format!("读取快照失败: {e}"))?;
            let val = serde_json::from_str::<serde_json::Value>(&text)
                .map_err(|e| format!("解析快照 JSON 失败: {e}"))?;
            return Ok(val);
        }
    }
    Err(format!("未找到快照文件：{clean}（可能已被新快照轮替清理）"))
}

pub fn restore_sync_data_from_snapshot(data_dir: &Path, snapshot_key: &str) -> Result<u64, String> {
    let shape = load_snapshot_payload(data_dir, snapshot_key)?;
    let sync_path = data_dir.join("sync-data.json");
    // 回滚前也保留一份回滚前留底，避免手误回滚
    if let Ok(cur_text) = fs::read_to_string(&sync_path) {
        if let Ok(cur_env) = serde_json::from_str::<SyncEnvelope>(&cur_text) {
            let _ = create_pre_mutation_snapshot(data_dir, "回滚前留底", &cur_env.payload);
        }
    }
    let updated_at = now_millis();
    let schema_version = shape
        .get("schemaVersion")
        .and_then(|v| v.as_u64())
        .unwrap_or(8) as u32;
    let app_version = shape
        .get("app_version")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let env = SyncEnvelope {
        updated_at,
        schema_version,
        app_version,
        payload: shape,
    };
    let bytes = serde_json::to_vec(&env).map_err(|e| e.to_string())?;
    let tmp_name = format!(
        "sync-data.{}.{}.tmp",
        std::process::id(),
        SNAP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    atomic_write_file(data_dir, &sync_path, &tmp_name, &bytes)?;
    Ok(updated_at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audit_and_snapshot_rollback_roundtrip() {
        let dir = std::env::temp_dir().join(format!("sct-mcp-aud-{}", now_millis()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let entry = build_audit_entry(
            "http",
            McpTier::Default,
            "create_calendar_event",
            "新建日程：支委会".to_string(),
            true,
            true,
            Some("backup-auto-mcp-1".to_string()),
            None,
            12,
        );
        append_audit_entry(&dir, &entry).unwrap();
        let rows = read_audit_entries(&dir, 10);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tool_name, "create_calendar_event");

        let payload = serde_json::json!({
            "schemaVersion": 8,
            "branch_name": "测试支部",
            "members": [],
            "cal_events": [{ "id": "e1", "title": "旧日程" }]
        });
        let snap_key = create_pre_mutation_snapshot(&dir, "测试前", &payload).unwrap();
        let updated = restore_sync_data_from_snapshot(&dir, &snap_key).unwrap();
        assert!(updated > 0);

        let restored_text = fs::read_to_string(dir.join("sync-data.json")).unwrap();
        assert!(restored_text.contains("旧日程"));

        // 验证禁止路径穿越读取 mcp-config.json
        assert!(load_snapshot_payload(&dir, "../../mcp-config").is_err());
        assert!(load_snapshot_payload(&dir, "../auto/test").is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
