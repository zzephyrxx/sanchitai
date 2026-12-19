//! MCP Streamable HTTP 传输层（/mcp）+ 实时 SSE 通知中心
//!
//! - 支持 POST /mcp（JSON-RPC 2.0 单请求与批处理）、GET /mcp（SSE 服务端通知流）、DELETE /mcp（会话关闭）
//! - 严格 Bearer Token 常量时间校验 + Host/Origin 本地白名单防护（防 DNS Rebinding 与跨站 CSRF）
//! - 档位变更或开关变更时主动向活跃 SSE 会话广播 `notifications/tools/list_changed`

use serde_json::{json, Value};
use std::io::Write;
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

use crate::local_server::LocalServerState;
use crate::mcp::audit::read_audit_entries;
use crate::mcp::config::{
    build_client_snippets, constant_time_eq, now_millis, read_mcp_config, MCP_PROTOCOL_VERSION,
};
use crate::mcp::{handle_mcp_jsonrpc, McpContext};

#[derive(Clone, Default)]
pub struct McpSseHub {
    clients: Arc<Mutex<Vec<TcpStream>>>,
}

impl McpSseHub {
    pub fn register(&self, stream: TcpStream) {
        if let Ok(mut list) = self.clients.lock() {
            // 最多保留 16 个活跃 SSE 客户端，避免泄露
            if list.len() >= 16 {
                list.remove(0);
            }
            list.push(stream);
        }
    }

    pub fn active_count(&self) -> usize {
        self.clients.lock().map(|l| l.len()).unwrap_or(0)
    }

    pub fn broadcast_tools_list_changed(&self) {
        let notif = json!({
            "jsonrpc": "2.0",
            "method": "notifications/tools/list_changed"
        });
        let frame = format!("event: message\ndata: {}\n\n", notif);
        if let Ok(mut list) = self.clients.lock() {
            list.retain_mut(|stream| stream.write_all(frame.as_bytes()).and_then(|_| stream.flush()).is_ok());
        }
    }

    pub fn disconnect_all(&self) {
        if let Ok(mut list) = self.clients.lock() {
            for stream in list.drain(..) {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }
}

fn is_valid_loopback_authority(rest: &str) -> bool {
    if rest == "127.0.0.1" || rest == "localhost" {
        return true;
    }
    for prefix in ["127.0.0.1:", "localhost:"] {
        if let Some(port_part) = rest.strip_prefix(prefix) {
            return !port_part.is_empty()
                && port_part.len() <= 5
                && port_part.bytes().all(|b| b.is_ascii_digit())
                && port_part.parse::<u16>().is_ok_and(|p| p > 0);
        }
    }
    false
}

/// 严格校验 Origin 权威域，拒绝 `http://localhost.evil.com` 等前缀伪造
pub fn is_safe_mcp_origin(origin: Option<&str>) -> bool {
    let Some(o) = origin else {
        // 原生桌面客户端 / CLI / Cursor / Claude Code 不发送 Origin 头
        return true;
    };
    let lower = o.trim().to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "tauri://localhost" | "http://tauri.localhost" | "https://tauri.localhost"
    ) {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("http://").or_else(|| lower.strip_prefix("https://")) {
        return is_valid_loopback_authority(rest);
    }
    false
}

fn sanitize_session_id(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    if s.is_empty() || s.len() > 64 {
        return None;
    }
    if s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_') {
        Some(s.to_string())
    } else {
        None
    }
}

fn write_mcp_http_json(
    stream: &mut TcpStream,
    status: &str,
    body: &[u8],
    session_id: Option<&str>,
    cors_origin: Option<&str>,
) {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nMCP-Protocol-Version: {MCP_PROTOCOL_VERSION}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(sid) = session_id {
        header.push_str(&format!("Mcp-Session-Id: {sid}\r\n"));
    }
    if let Some(origin) = cors_origin {
        if is_safe_mcp_origin(Some(origin)) {
            header.push_str(&format!(
                "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Methods: GET, POST, DELETE, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, Authorization, Accept, Mcp-Session-Id, MCP-Protocol-Version, X-Sct-Transport\r\nAccess-Control-Expose-Headers: Mcp-Session-Id, MCP-Protocol-Version\r\nVary: Origin\r\n"
            ));
        }
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body);
    let _ = stream.flush();
}

pub struct McpHttpRequest<'a> {
    pub method: &'a str,
    pub origin: Option<&'a str>,
    pub authorization: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub transport: Option<&'a str>,
    pub body: &'a [u8],
}

pub fn handle_mcp_http_request(
    mut stream: TcpStream,
    app: &AppHandle,
    state: &LocalServerState,
    req: McpHttpRequest<'_>,
) {
    let McpHttpRequest {
        method,
        origin,
        authorization,
        session_id: session_id_hdr,
        transport: transport_hdr,
        body,
    } = req;
    if !is_safe_mcp_origin(origin) {
        write_mcp_http_json(
            &mut stream,
            "403 Forbidden",
            br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32000,"message":"Forbidden Origin"}}"#,
            None,
            None,
        );
        return;
    }

    if method == "OPTIONS" {
        write_mcp_http_json(&mut stream, "204 No Content", b"", None, origin);
        return;
    }

    let data_dir = state.current_data_dir();
    let cfg = read_mcp_config(&data_dir);

    // Bearer Token 严格校验
    let bearer = authorization
        .and_then(|h| h.strip_prefix("Bearer ").or_else(|| h.strip_prefix("bearer ")))
        .map(str::trim);
    if !bearer.is_some_and(|t| constant_time_eq(t, &cfg.token)) {
        write_mcp_http_json(
            &mut stream,
            "401 Unauthorized",
            br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32001,"message":"Invalid or missing MCP Bearer token"}}"#,
            None,
            origin,
        );
        return;
    }

    if method == "DELETE" {
        let safe_sid = sanitize_session_id(session_id_hdr);
        write_mcp_http_json(&mut stream, "204 No Content", b"", safe_sid.as_deref(), origin);
        return;
    }

    if method == "GET" {
        if !cfg.enabled {
            write_mcp_http_json(
                &mut stream,
                "403 Forbidden",
                br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32001,"message":"MCP service is disabled"}}"#,
                None,
                origin,
            );
            return;
        }
        if cfg.app_lock_enabled && state.is_app_locked() {
            write_mcp_http_json(
                &mut stream,
                "423 Locked",
                br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32002,"message":"App lock is active"}}"#,
                None,
                origin,
            );
            return;
        }
        // 建立 Streamable HTTP SSE 服务端通知流
        let sid = sanitize_session_id(session_id_hdr)
            .unwrap_or_else(|| format!("sct-sess-{}", now_millis()));
        let sse_header = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream; charset=utf-8\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nMcp-Session-Id: {sid}\r\nMCP-Protocol-Version: {MCP_PROTOCOL_VERSION}\r\n\r\n: sanchitai mcp sse ready\n\n"
        );
        let _ = stream.set_read_timeout(None);
        let _ = stream.set_write_timeout(Some(std::time::Duration::from_secs(5)));
        if stream.write_all(sse_header.as_bytes()).is_ok() && stream.flush().is_ok() {
            state.mcp_sse_hub.register(stream);
        }
        return;
    }

    if method != "POST" {
        write_mcp_http_json(
            &mut stream,
            "405 Method Not Allowed",
            br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Method Not Allowed"}}"#,
            None,
            origin,
        );
        return;
    }

    let parsed: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(e) => {
            let err_body = serde_json::to_vec(&json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32700, "message": format!("Parse error: {e}") }
            }))
            .unwrap_or_default();
            write_mcp_http_json(&mut stream, "400 Bad Request", &err_body, None, origin);
            return;
        }
    };

    let (archive_dir, _) = state.current_archive_dir();
    let transport_label: &'static str = match transport_hdr {
        Some("stdio-proxy") => "stdio",
        _ => "http",
    };

    let ctx = McpContext {
        data_dir,
        archive_dir,
        transport: transport_label,
        io_lock: state.io_lock.clone(),
        is_app_locked_now: state.is_app_locked(),
        is_offline_stdio: false,
    };

    let sid = sanitize_session_id(session_id_hdr)
        .unwrap_or_else(|| format!("sct-sess-{}", now_millis()));

    if let Some(batch) = parsed.as_array() {
        if batch.is_empty() {
            write_mcp_http_json(
                &mut stream,
                "400 Bad Request",
                br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Invalid Request: empty batch"}}"#,
                Some(&sid),
                origin,
            );
            return;
        }
        if batch.len() > 32 {
            write_mcp_http_json(
                &mut stream,
                "400 Bad Request",
                br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32600,"message":"Batch size exceeds safety limit (32)"}}"#,
                Some(&sid),
                origin,
            );
            return;
        }
        let mut responses = Vec::new();
        for item in batch {
            let res = handle_mcp_jsonrpc(item, &ctx);
            emit_live_events(app, &res);
            if let Some(r) = res.response {
                responses.push(r);
            }
        }
        if responses.is_empty() {
            write_mcp_http_json(&mut stream, "202 Accepted", b"", Some(&sid), origin);
        } else {
            let bytes = serde_json::to_vec(&Value::Array(responses)).unwrap_or_default();
            write_mcp_http_json(&mut stream, "200 OK", &bytes, Some(&sid), origin);
        }
        return;
    }

    let dispatch = handle_mcp_jsonrpc(&parsed, &ctx);
    emit_live_events(app, &dispatch);
    match dispatch.response {
        Some(resp) => {
            let bytes = serde_json::to_vec(&resp).unwrap_or_default();
            write_mcp_http_json(&mut stream, "200 OK", &bytes, Some(&sid), origin);
        }
        None => {
            write_mcp_http_json(&mut stream, "202 Accepted", b"", Some(&sid), origin);
        }
    }
}

fn emit_live_events(app: &AppHandle, res: &crate::mcp::McpDispatchResult) {
    if let Some(ts) = res.mutated_sync_at {
        let tool_name = res
            .audit_entry
            .as_ref()
            .map(|e| e.tool_name.clone())
            .unwrap_or_default();
        let _ = app.emit(
            "sct-sync-updated",
            json!({
                "updatedAt": ts,
                "source": "mcp",
                "toolName": tool_name
            }),
        );
    }
    if let Some(ref entry) = res.audit_entry {
        let _ = app.emit(
            "sct-mcp-event",
            json!({
                "kind": "audit",
                "entry": entry
            }),
        );
    }
}

/// 组装供设置页与顶栏状态胶囊使用的完整 MCP 状态 JSON
pub fn build_mcp_status_json(state: &LocalServerState) -> Value {
    let data_dir = state.current_data_dir();
    let cfg = read_mcp_config(&data_dir);
    let sync_env = state.read_sync_data();
    let recent_audit = read_audit_entries(&data_dir, 5);
    let latest_audit_id = recent_audit.first().map(|e| e.id.clone()).unwrap_or_default();
    let snippets = build_client_snippets(state.port, &cfg.token);

    let total_tools = crate::mcp::catalog::TOOL_CATALOG.len();
    let active_tools = crate::mcp::catalog::count_active_tools(&cfg, &sync_env.payload);
    let privacy_safe_tools = crate::mcp::catalog::TOOL_CATALOG
        .iter()
        .filter(|t| !t.requires_privacy_off)
        .count();
    let module_catalog = crate::mcp::catalog::build_module_catalog_json(&cfg, &sync_env.payload);

    json!({
        "ok": true,
        "enabled": cfg.enabled,
        "privacyProtection": cfg.privacy_protection,
        "tier": cfg.tier.as_str(),
        "allowSensitivePii": cfg.allow_sensitive_pii,
        "allowWrite": cfg.allow_write,
        "allowDelete": cfg.allow_delete,
        "enabledModules": cfg.enabled_modules,
        "token": cfg.token,
        "appLockEnabled": cfg.app_lock_enabled,
        "appLockedNow": state.is_app_locked(),
        "port": state.port,
        "endpoint": format!("http://127.0.0.1:{}/mcp", state.port),
        "protocolVersion": MCP_PROTOCOL_VERSION,
        "activeSseClients": state.mcp_sse_hub.active_count(),
        "toolCounts": {
            "default": privacy_safe_tools,
            "advanced": total_tools,
            "total": total_tools,
            "active": active_tools
        },
        "moduleCatalog": module_catalog,
        "syncUpdatedAt": sync_env.updated_at,
        "latestAuditId": latest_audit_id,
        "recentAudit": recent_audit,
        "snippets": snippets
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_validation_blocks_prefix_spoofing() {
        assert!(is_safe_mcp_origin(None));
        assert!(is_safe_mcp_origin(Some("http://127.0.0.1:19527")));
        assert!(is_safe_mcp_origin(Some("http://localhost:9527")));
        assert!(is_safe_mcp_origin(Some("https://localhost")));
        assert!(is_safe_mcp_origin(Some("tauri://localhost")));
        assert!(!is_safe_mcp_origin(Some("http://localhost.evil.com")));
        assert!(!is_safe_mcp_origin(Some("http://127.0.0.1.evil.com")));
        assert!(!is_safe_mcp_origin(Some("https://localhost:8080/path")));
        assert!(!is_safe_mcp_origin(Some("tauri://evil.example")));
        assert!(!is_safe_mcp_origin(Some("http://localhost:0")));
        assert!(!is_safe_mcp_origin(Some("http://localhost:99999")));
    }

    #[test]
    fn session_id_sanitizer_prevents_crlf_injection() {
        assert_eq!(sanitize_session_id(Some("sct-sess_123")).as_deref(), Some("sct-sess_123"));
        assert!(sanitize_session_id(Some("abc\r\nX-Injected: 1")).is_none());
        assert!(sanitize_session_id(Some("")).is_none());
    }

    #[test]
    fn sse_hub_broadcasts_and_disconnects_on_stop_or_rotate() {
        use std::io::Read;
        use std::net::TcpListener;
        use std::time::Duration;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let mut client = TcpStream::connect(addr).unwrap();
        client.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        let (server_stream, _) = listener.accept().unwrap();

        let hub = McpSseHub::default();
        hub.register(server_stream);
        assert_eq!(hub.active_count(), 1);
        hub.broadcast_tools_list_changed();
        hub.disconnect_all();
        assert_eq!(hub.active_count(), 0);

        let mut received = String::new();
        client.read_to_string(&mut received).unwrap();
        assert!(received.contains("notifications/tools/list_changed"));
    }

    #[test]
    fn write_mcp_http_json_sets_protocol_headers_over_loopback_tcp() {
        use std::io::Read;
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            write_mcp_http_json(
                &mut stream,
                "200 OK",
                br#"{"jsonrpc":"2.0","id":1,"result":{}}"#,
                Some("sess-01"),
                Some("http://127.0.0.1:19527"),
            );
        });
        let mut client = TcpStream::connect(addr).unwrap();
        let mut raw = String::new();
        client.read_to_string(&mut raw).unwrap();
        server.join().unwrap();

        assert!(raw.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(raw.contains(&format!("MCP-Protocol-Version: {MCP_PROTOCOL_VERSION}\r\n")));
        assert!(raw.contains("Mcp-Session-Id: sess-01\r\n"));
        assert!(raw.contains("Access-Control-Allow-Origin: http://127.0.0.1:19527\r\n"));
        assert!(raw.ends_with(r#"{"jsonrpc":"2.0","id":1,"result":{}}"#));
    }
}
