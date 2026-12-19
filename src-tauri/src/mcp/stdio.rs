//! 双态无缝 MCP Stdio 运行器（`sanchitai --mcp-stdio`）
//!
//! 1. 优先探测 `{default_data_dir}/mcp-runtime.json`，若三尺台桌面端正在运行，则把 JSON-RPC
//!    通过环回 TCP 转发至 `http://127.0.0.1:<port>/mcp`（附带持久化 Bearer Token），实现实时联动界面、
//!    实时审计日志与应用锁状态同步。
//! 2. 若三尺台桌面端未启动，则自动降级为离线直连模式：读取已保存的 `mcp-config.json`，严格尊重
//!    开关、档位与应用锁保护策略（启用应用锁时拒绝离线访问），并直接读写本地数据目录与档案柜。

use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use crate::mcp::config::{
    read_mcp_config, read_runtime_beacon, resolve_active_dirs_from_default,
    resolve_default_app_data_dir,
};
use crate::mcp::{handle_mcp_jsonrpc, McpContext};

fn try_forward_to_running_desktop(
    default_data_dir: &Path,
    token: &str,
    raw_line: &str,
) -> Option<Option<String>> {
    let beacon = read_runtime_beacon(default_data_dir)?;
    let addr: SocketAddr = format!("127.0.0.1:{}", beacon.port).parse().ok()?;
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_millis(450)).ok()?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let body = raw_line.as_bytes();
    let req = format!(
        "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nAuthorization: Bearer {token}\r\nX-Sct-Transport: stdio-proxy\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        beacon.port,
        body.len()
    );
    stream.write_all(req.as_bytes()).ok()?;
    stream.write_all(body).ok()?;
    stream.flush().ok()?;

    let mut raw_resp = Vec::new();
    stream.read_to_end(&mut raw_resp).ok()?;
    let resp_str = String::from_utf8_lossy(&raw_resp);
    let (head, resp_body) = resp_str.split_once("\r\n\r\n")?;
    // 必须校验响应头含 MCP-Protocol-Version，避免旧 beacon 端口被其他无关服务复用时误转发非 MCP 响应
    let has_mcp_header = head
        .lines()
        .skip(1)
        .any(|line| line.to_ascii_lowercase().starts_with("mcp-protocol-version:"));
    if !has_mcp_header {
        return None;
    }
    let status_line = head.lines().next().unwrap_or("");
    let trimmed_body = resp_body.trim();
    if status_line.contains(" 202 ") || trimmed_body.is_empty() {
        return Some(None);
    }
    if (status_line.contains(" 200 ")
        || status_line.contains(" 400 ")
        || status_line.contains(" 401 ")
        || status_line.contains(" 403 ")
        || status_line.contains(" 423 "))
        && (trimmed_body.starts_with('{') || trimmed_body.starts_with('['))
    {
        return Some(Some(trimmed_body.to_string()));
    }
    None
}

/// 离线 stdio 模式下的轻量跨进程文件互斥锁（防止多路离线进程并发读写 sync-data.json 产生覆盖竞态）
struct OfflineFileLock {
    path: PathBuf,
}

impl OfflineFileLock {
    fn acquire(data_dir: &Path) -> Option<Self> {
        let _ = fs::create_dir_all(data_dir);
        let lock_path = data_dir.join(".mcp-offline.lock");
        for attempt in 0..50 {
            match OpenOptions::new().write(true).create_new(true).open(&lock_path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "pid={}", std::process::id());
                    return Some(Self { path: lock_path });
                }
                Err(_) => {
                    // 超过 30 秒的陈旧锁视作异常退出残留并清理
                    if let Ok(meta) = fs::metadata(&lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if SystemTime::now()
                                .duration_since(modified)
                                .is_ok_and(|d| d > Duration::from_secs(30))
                            {
                                let _ = fs::remove_file(&lock_path);
                                continue;
                            }
                        }
                    }
                    if attempt < 49 {
                        std::thread::sleep(Duration::from_millis(60));
                    }
                }
            }
        }
        None
    }
}

impl Drop for OfflineFileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn run_mcp_stdio() {
    let default_data_dir = resolve_default_app_data_dir();
    let io_lock = Arc::new(Mutex::new(()));

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let Ok(line) = line_res else {
            break;
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let (data_dir, archive_dir) = resolve_active_dirs_from_default(&default_data_dir);
        let cfg = read_mcp_config(&data_dir);

        // 1. 优先尝试转发到正在运行的桌面端进程
        if let Some(proxied) = try_forward_to_running_desktop(&default_data_dir, &cfg.token, trimmed) {
            if let Some(resp_json) = proxied {
                let _ = writeln!(stdout, "{resp_json}");
                let _ = stdout.flush();
            }
            continue;
        }

        // 2. 桌面端未启动：回退到本地离线引擎（仍严格遵守 mcp-config.json 与应用锁门禁）
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32700, "message": format!("Invalid JSON: {e}") }
                });
                let _ = writeln!(stdout, "{err}");
                let _ = stdout.flush();
                continue;
            }
        };

        let _proc_lock = OfflineFileLock::acquire(&data_dir);
        let ctx = McpContext {
            data_dir,
            archive_dir,
            transport: "stdio-offline",
            io_lock: Arc::clone(&io_lock),
            is_app_locked_now: cfg.app_lock_enabled,
            is_offline_stdio: true,
        };

        // 兼容 JSON-RPC 2.0 批处理数组请求
        if let Some(batch) = parsed.as_array() {
            if batch.is_empty() {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32600, "message": "Invalid Request: empty batch" }
                });
                let _ = writeln!(stdout, "{err}");
                let _ = stdout.flush();
                continue;
            }
            if batch.len() > 32 {
                let err = json!({
                    "jsonrpc": "2.0",
                    "id": null,
                    "error": { "code": -32600, "message": "Batch size exceeds safety limit (32)" }
                });
                let _ = writeln!(stdout, "{err}");
                let _ = stdout.flush();
                continue;
            }
            let mut responses = Vec::new();
            for item in batch {
                let dispatch = handle_mcp_jsonrpc(item, &ctx);
                if let Some(resp) = dispatch.response {
                    responses.push(resp);
                }
            }
            if !responses.is_empty() {
                if let Ok(serialized) = serde_json::to_string(&Value::Array(responses)) {
                    let _ = writeln!(stdout, "{serialized}");
                    let _ = stdout.flush();
                }
            }
            continue;
        }

        let dispatch = handle_mcp_jsonrpc(&parsed, &ctx);
        if let Some(resp) = dispatch.response {
            if let Ok(serialized) = serde_json::to_string(&resp) {
                let _ = writeln!(stdout, "{serialized}");
                let _ = stdout.flush();
            }
        }
    }
}
