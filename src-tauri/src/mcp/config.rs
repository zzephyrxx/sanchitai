use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(unix)]
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

static CFG_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

use crate::local_server::atomic_write_file;

pub const MCP_PROTOCOL_VERSION: &str = "2025-03-26";
pub const MCP_SERVER_NAME: &str = "sanchitai";
pub const MCP_CONFIG_FILENAME: &str = "mcp-config.json";
pub const MCP_RUNTIME_FILENAME: &str = "mcp-runtime.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum McpTier {
    #[default]
    Default,
    Advanced,
}

impl McpTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::Advanced => "advanced",
        }
    }

    pub fn from_str_lossy(raw: &str) -> Self {
        if raw.trim().eq_ignore_ascii_case("advanced") {
            Self::Advanced
        } else {
            Self::Default
        }
    }
}

fn default_true() -> bool {
    true
}

/// 6 大菜单模块及子菜单的 MCP 开放开关（默认全开，用户可在 设置 → MCP 中自由勾选）
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpEnabledModules {
    #[serde(default = "default_true")]
    pub calendar: bool,
    #[serde(default = "default_true")]
    pub dashboard: bool,
    #[serde(default = "default_true")]
    pub ledger: bool,
    #[serde(default = "default_true")]
    pub ledger_members: bool,
    #[serde(default = "default_true")]
    pub ledger_meetings: bool,
    #[serde(default = "default_true")]
    pub ledger_development: bool,
    #[serde(default = "default_true")]
    pub ledger_fees: bool,
    #[serde(default = "default_true")]
    pub ledger_talks: bool,
    #[serde(default = "default_true")]
    pub ledger_points: bool,
    #[serde(default = "default_true")]
    pub ledger_volunteer: bool,
    #[serde(default = "default_true")]
    pub ledger_transfers: bool,
    #[serde(default = "default_true")]
    pub library: bool,
    #[serde(default = "default_true")]
    pub library_knowledge: bool,
    #[serde(default = "default_true")]
    pub library_policy: bool,
    #[serde(default = "default_true")]
    pub library_docs: bool,
    #[serde(default = "default_true")]
    pub library_birthday: bool,
    #[serde(default = "default_true")]
    pub archive: bool,
    #[serde(default = "default_true")]
    pub structure: bool,
}

impl Default for McpEnabledModules {
    fn default() -> Self {
        Self {
            calendar: true,
            dashboard: true,
            ledger: true,
            ledger_members: true,
            ledger_meetings: true,
            ledger_development: true,
            ledger_fees: true,
            ledger_talks: true,
            ledger_points: true,
            ledger_volunteer: true,
            ledger_transfers: true,
            library: true,
            library_knowledge: true,
            library_policy: true,
            library_docs: true,
            library_birthday: true,
            archive: true,
            structure: true,
        }
    }
}

impl McpEnabledModules {
    pub fn is_scope_enabled(&self, scope: &str) -> bool {
        match scope {
            "calendar" => self.calendar,
            "dashboard" => self.dashboard,
            "ledger" => self.ledger,
            "ledger.members" => self.ledger && self.ledger_members,
            "ledger.meetings" => self.ledger && self.ledger_meetings,
            "ledger.development" => self.ledger && self.ledger_development,
            "ledger.fees" => self.ledger && self.ledger_fees,
            "ledger.talks" => self.ledger && self.ledger_talks,
            "ledger.points" => self.ledger && self.ledger_points,
            "ledger.volunteer" => self.ledger && self.ledger_volunteer,
            "ledger.transfers" => self.ledger && self.ledger_transfers,
            "library" => self.library,
            "library.knowledge" => self.library && self.library_knowledge,
            "library.policy" => self.library && self.library_policy,
            "library.docs" => self.library && self.library_docs,
            "library.birthday" => self.library && self.library_birthday,
            "archive" => self.archive,
            "structure" => self.structure,
            "safety" | "any_deletable" => {
                self.calendar
                    || (self.ledger && (self.ledger_talks || self.ledger_volunteer || self.ledger_points))
                    || (self.library && self.library_docs)
                    || self.archive
            }
            _ => true,
        }
    }

    pub fn apply_patch(&mut self, patch: &McpEnabledModulesPatch) {
        if let Some(v) = patch.calendar { self.calendar = v; }
        if let Some(v) = patch.dashboard { self.dashboard = v; }
        if let Some(v) = patch.ledger { self.ledger = v; }
        if let Some(v) = patch.ledger_members { self.ledger_members = v; }
        if let Some(v) = patch.ledger_meetings { self.ledger_meetings = v; }
        if let Some(v) = patch.ledger_development { self.ledger_development = v; }
        if let Some(v) = patch.ledger_fees { self.ledger_fees = v; }
        if let Some(v) = patch.ledger_talks { self.ledger_talks = v; }
        if let Some(v) = patch.ledger_points { self.ledger_points = v; }
        if let Some(v) = patch.ledger_volunteer { self.ledger_volunteer = v; }
        if let Some(v) = patch.ledger_transfers { self.ledger_transfers = v; }
        if let Some(v) = patch.library { self.library = v; }
        if let Some(v) = patch.library_knowledge { self.library_knowledge = v; }
        if let Some(v) = patch.library_policy { self.library_policy = v; }
        if let Some(v) = patch.library_docs { self.library_docs = v; }
        if let Some(v) = patch.library_birthday { self.library_birthday = v; }
        if let Some(v) = patch.archive { self.archive = v; }
        if let Some(v) = patch.structure { self.structure = v; }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpEnabledModulesPatch {
    pub calendar: Option<bool>,
    pub dashboard: Option<bool>,
    pub ledger: Option<bool>,
    pub ledger_members: Option<bool>,
    pub ledger_meetings: Option<bool>,
    pub ledger_development: Option<bool>,
    pub ledger_fees: Option<bool>,
    pub ledger_talks: Option<bool>,
    pub ledger_points: Option<bool>,
    pub ledger_volunteer: Option<bool>,
    pub ledger_transfers: Option<bool>,
    pub library: Option<bool>,
    pub library_knowledge: Option<bool>,
    pub library_policy: Option<bool>,
    pub library_docs: Option<bool>,
    pub library_birthday: Option<bool>,
    pub archive: Option<bool>,
    pub structure: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfig {
    /// 总开关：默认关闭，需用户在设置页主动开启
    #[serde(default)]
    pub enabled: bool,
    /// 隐私保护总开关（默认 true：隐藏姓名/证件/电话/谈话正文与个人档案正文；关闭后开放成员级台账工作流）
    #[serde(default = "default_true")]
    pub privacy_protection: bool,
    /// 向后兼容派生字段：default = privacy_protection 开启，advanced = privacy_protection 关闭
    #[serde(default)]
    pub tier: McpTier,
    /// 关闭隐私保护后的细粒度子开关：是否同时放行完整身份证号与手机号（默认 false，仍打码保护）
    #[serde(default)]
    pub allow_sensitive_pii: bool,
    /// 是否允许 AI 修改/写入数据（默认 true；关闭即纯只读模式，所有写入与删除接口自动隐藏并拦截）
    #[serde(default = "default_true")]
    pub allow_write: bool,
    /// 是否允许 AI 删除数据（默认 false；需同时开启 allow_write 才生效，控制安全删除工具及各模块删除子操作）
    #[serde(default)]
    pub allow_delete: bool,
    /// 6 大菜单模块及子菜单的自由勾选开关
    #[serde(default)]
    pub enabled_modules: McpEnabledModules,
    /// 持久化 Bearer Token（用于 Streamable HTTP 鉴权与本地 stdio 转发校验，支持一键重置）
    #[serde(default = "generate_mcp_token")]
    pub token: String,
    /// 由前端应用锁同步落盘的开关状态：开启应用锁时，离线 stdio 将要求先启动并解锁桌面端
    #[serde(default)]
    pub app_lock_enabled: bool,
    /// 最近一次配置更新时间（Unix ms）
    #[serde(default)]
    pub updated_at: u64,
}

impl Default for McpConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            privacy_protection: true,
            tier: McpTier::Default,
            allow_sensitive_pii: false,
            allow_write: true,
            allow_delete: false,
            enabled_modules: McpEnabledModules::default(),
            token: generate_mcp_token(),
            app_lock_enabled: false,
            updated_at: now_millis(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpConfigPatch {
    pub enabled: Option<bool>,
    pub privacy_protection: Option<bool>,
    pub tier: Option<String>,
    pub allow_sensitive_pii: Option<bool>,
    pub allow_write: Option<bool>,
    pub allow_delete: Option<bool>,
    pub enabled_modules: Option<McpEnabledModulesPatch>,
    pub app_lock_enabled: Option<bool>,
}

/// 桌面端运行时发现文件（存于 default_data_dir/mcp-runtime.json，供 --mcp-stdio 探测在线实例）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpRuntimeBeacon {
    pub pid: u32,
    pub port: u16,
    pub data_dir: String,
    pub archive_dir: String,
    pub updated_at: u64,
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn generate_mcp_token() -> String {
    let mut bytes = [0u8; 24];
    #[cfg(unix)]
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    #[cfg(not(unix))]
    let filled = false;
    if !filled {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher, Hasher};
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u64;
        for (idx, chunk) in bytes.chunks_mut(8).enumerate() {
            let mut h = RandomState::new().build_hasher();
            h.write_u128(now);
            h.write_u64(pid);
            h.write_usize(idx);
            let v = h.finish().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
    }
    let mut hex = String::with_capacity(52);
    hex.push_str("sct_");
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn read_mcp_config(data_dir: &Path) -> McpConfig {
    let path = data_dir.join(MCP_CONFIG_FILENAME);
    if let Ok(text) = fs::read_to_string(&path) {
        if let Ok(raw_val) = serde_json::from_str::<serde_json::Value>(&text) {
            if let Ok(mut cfg) = serde_json::from_value::<McpConfig>(raw_val.clone()) {
                // 兼容旧版仅存 tier 未存 privacyProtection 的配置文件
                if raw_val.get("privacyProtection").is_none() {
                    cfg.privacy_protection = cfg.tier != McpTier::Advanced;
                }
                cfg.tier = if cfg.privacy_protection {
                    McpTier::Default
                } else {
                    McpTier::Advanced
                };
                if cfg.privacy_protection {
                    cfg.allow_sensitive_pii = false;
                }
                if !cfg.allow_write {
                    cfg.allow_delete = false;
                }
                if cfg.token.trim().is_empty() {
                    cfg.token = generate_mcp_token();
                    let _ = write_mcp_config(data_dir, &cfg);
                }
                return cfg;
            }
        }
    }
    let cfg = McpConfig::default();
    let _ = write_mcp_config(data_dir, &cfg);
    cfg
}

pub fn write_mcp_config(data_dir: &Path, cfg: &McpConfig) -> Result<(), String> {
    let mut normalized = cfg.clone();
    if normalized.token.trim().is_empty() {
        normalized.token = generate_mcp_token();
    }
    normalized.tier = if normalized.privacy_protection {
        McpTier::Default
    } else {
        McpTier::Advanced
    };
    if normalized.privacy_protection {
        normalized.allow_sensitive_pii = false;
    }
    if !normalized.allow_write {
        normalized.allow_delete = false;
    }
    normalized.updated_at = now_millis();
    let target = data_dir.join(MCP_CONFIG_FILENAME);
    let bytes = serde_json::to_vec_pretty(&normalized).map_err(|e| e.to_string())?;
    let tmp_name = format!(
        "mcp-config.{}.{}.tmp",
        std::process::id(),
        CFG_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    atomic_write_file(data_dir, &target, &tmp_name, &bytes)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn apply_mcp_config_patch(data_dir: &Path, patch: McpConfigPatch) -> Result<McpConfig, String> {
    let mut cfg = read_mcp_config(data_dir);
    if let Some(enabled) = patch.enabled {
        cfg.enabled = enabled;
    }
    if let Some(pp) = patch.privacy_protection {
        cfg.privacy_protection = pp;
    } else if let Some(ref tier_str) = patch.tier {
        cfg.privacy_protection = McpTier::from_str_lossy(tier_str) != McpTier::Advanced;
    }
    cfg.tier = if cfg.privacy_protection {
        McpTier::Default
    } else {
        McpTier::Advanced
    };
    if cfg.privacy_protection {
        cfg.allow_sensitive_pii = false;
    } else if let Some(allow_pii) = patch.allow_sensitive_pii {
        cfg.allow_sensitive_pii = allow_pii;
    }
    if let Some(allow_write) = patch.allow_write {
        cfg.allow_write = allow_write;
    }
    if !cfg.allow_write {
        cfg.allow_delete = false;
    } else if let Some(allow_delete) = patch.allow_delete {
        cfg.allow_delete = allow_delete;
    }
    if let Some(ref mod_patch) = patch.enabled_modules {
        cfg.enabled_modules.apply_patch(mod_patch);
    }
    if let Some(app_lock_enabled) = patch.app_lock_enabled {
        cfg.app_lock_enabled = app_lock_enabled;
    }
    cfg.updated_at = now_millis();
    write_mcp_config(data_dir, &cfg)?;
    Ok(cfg)
}

pub fn rotate_mcp_token(data_dir: &Path) -> Result<McpConfig, String> {
    let mut cfg = read_mcp_config(data_dir);
    cfg.token = generate_mcp_token();
    cfg.updated_at = now_millis();
    write_mcp_config(data_dir, &cfg)?;
    Ok(cfg)
}

pub fn write_runtime_beacon(
    default_data_dir: &Path,
    port: u16,
    data_dir: &Path,
    archive_dir: &Path,
) -> Result<(), String> {
    let beacon = McpRuntimeBeacon {
        pid: std::process::id(),
        port,
        data_dir: data_dir.to_string_lossy().to_string(),
        archive_dir: archive_dir.to_string_lossy().to_string(),
        updated_at: now_millis(),
    };
    let bytes = serde_json::to_vec_pretty(&beacon).map_err(|e| e.to_string())?;
    let tmp_name = format!(
        "mcp-runtime.{}.{}.tmp",
        std::process::id(),
        CFG_TMP_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    atomic_write_file(
        default_data_dir,
        &default_data_dir.join(MCP_RUNTIME_FILENAME),
        &tmp_name,
        &bytes,
    )
}

pub fn read_runtime_beacon(default_data_dir: &Path) -> Option<McpRuntimeBeacon> {
    let path = default_data_dir.join(MCP_RUNTIME_FILENAME);
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str::<McpRuntimeBeacon>(&text).ok()
}

pub fn remove_runtime_beacon(default_data_dir: &Path) {
    let path = default_data_dir.join(MCP_RUNTIME_FILENAME);
    if path.exists() {
        let _ = fs::remove_file(path);
    }
}

/// 独立解析 Tauri app_data_dir（与 tauri.conf.json identifier = "cn.sanchitai.app" 一致），
/// 供离线 --mcp-stdio 模式下无需启动 Tauri GUI 即可精准找到数据目录与档案柜目录。
pub fn resolve_default_app_data_dir() -> PathBuf {
    if let Ok(override_dir) = std::env::var("SANCHITAI_DATA_DIR") {
        let trimmed = override_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("cn.sanchitai.app");
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata).join("cn.sanchitai.app");
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("cn.sanchitai.app");
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("cn.sanchitai.app");
        }
    }

    PathBuf::from(".sanchitai-data")
}

#[derive(Debug, Deserialize)]
struct DirPointer {
    custom_dir: String,
}

pub fn resolve_active_dirs_from_default(default_data_dir: &Path) -> (PathBuf, PathBuf) {
    let data_dir = fs::read_to_string(default_data_dir.join("data-dir.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<DirPointer>(&s).ok())
        .map(|p| PathBuf::from(p.custom_dir))
        .filter(|p| p.exists())
        .unwrap_or_else(|| default_data_dir.to_path_buf());

    let archive_dir = fs::read_to_string(default_data_dir.join("archive-dir.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<DirPointer>(&s).ok())
        .map(|p| PathBuf::from(p.custom_dir))
        .filter(|p| p.exists())
        .unwrap_or_else(|| data_dir.join("archives"));

    (data_dir, archive_dir)
}

pub fn current_executable_path_string() -> String {
    std::env::current_exe()
        .ok()
        .map(|p| crate::local_server::strip_windows_verbatim(&p).to_string_lossy().to_string())
        .unwrap_or_else(|| "sanchitai".to_string())
}

/// 按 MCP 协议规范生成「一键发给 AI 自动配置」提示词 + Streamable HTTP / Stdio 手动配置片段
pub fn build_client_snippets(port: u16, token: &str) -> serde_json::Value {
    let endpoint = format!("http://127.0.0.1:{port}/mcp");
    let exe_path = current_executable_path_string();

    let streamable_http_json = serde_json::json!({
        "mcpServers": {
            "sanchitai": {
                "url": endpoint,
                "transport": "http",
                "headers": {
                    "Authorization": format!("Bearer {token}")
                }
            }
        }
    });

    let stdio_json = serde_json::json!({
        "mcpServers": {
            "sanchitai": {
                "command": exe_path,
                "args": ["--mcp-stdio"]
            }
        }
    });

    let streamable_http_cli = format!(
        r#"claude mcp add --transport http sanchitai "{endpoint}" --header "Authorization: Bearer {token}""#
    );
    let stdio_cli = format!(
        r#"claude mcp add sanchitai -- "{exe_path}" --mcp-stdio"#
    );

    let ai_setup_prompt = format!(
        "请帮我把本地软件「三尺台 (SanChiTai)」接入你当前环境的 MCP 工具列表（服务名建议填 sanchitai）。\n\
\n\
三尺台同时支持以下两种标准 MCP 接入方式，请你优先根据你所在客户端最稳定的方式自动写入配置（支持 Streamable HTTP 时优先选方式一；仅支持本地命令行或希望桌面端未打开也能使用时选方式二）：\n\
\n\
【方式一：Streamable HTTP（推荐，实时联动桌面界面）】\n\
- 协议类型：Streamable HTTP（部分客户端标注为 http / streamableHttp）\n\
- 端点地址：{endpoint}\n\
- 请求头：Authorization: Bearer {token}\n\
- 通用 JSON 示例：\n\
```json\n\
{}\n\
```\n\
\n\
【方式二：Stdio 本地命令行（桌面端未启动也可直接访问本地数据）】\n\
- 启动命令：{exe_path}\n\
- 启动参数：[\"--mcp-stdio\"]\n\
- 通用 JSON 示例：\n\
```json\n\
{}\n\
```\n\
\n\
配置完成后，请帮我调用一次 `get_workspace_overview`（或列出可用工具）验证连通性，并告诉我你当前看到了哪些可用功能。",
        serde_json::to_string_pretty(&streamable_http_json).unwrap_or_default(),
        serde_json::to_string_pretty(&stdio_json).unwrap_or_default()
    );

    serde_json::json!({
        "httpUrl": endpoint,
        "executablePath": exe_path,
        "stdioArgs": ["--mcp-stdio"],
        "aiSetupPrompt": ai_setup_prompt,
        "streamableHttpJson": serde_json::to_string_pretty(&streamable_http_json).unwrap_or_default(),
        "streamableHttpCli": streamable_http_cli,
        "stdioJson": serde_json::to_string_pretty(&stdio_json).unwrap_or_default(),
        "stdioCli": stdio_cli
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_roundtrip_and_pii_guard() {
        let dir = std::env::temp_dir().join(format!("sct-mcp-cfg-{}", now_millis()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();

        let initial = read_mcp_config(&dir);
        assert!(!initial.enabled);
        assert!(initial.privacy_protection);
        assert!(initial.allow_write);
        assert!(!initial.allow_sensitive_pii);
        assert!(initial.enabled_modules.ledger_development);
        assert!(initial.enabled_modules.structure);
        assert!(initial.token.starts_with("sct_"));

        // 隐私保护开启时不能开启 allow_sensitive_pii
        let patched = apply_mcp_config_patch(
            &dir,
            McpConfigPatch {
                enabled: Some(true),
                privacy_protection: Some(true),
                allow_sensitive_pii: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(patched.enabled);
        assert!(patched.privacy_protection);
        assert!(!patched.allow_sensitive_pii);

        // 关闭隐私保护后允许开启敏感 PII 子开关，并测试子模块勾选与只读切换
        let open = apply_mcp_config_patch(
            &dir,
            McpConfigPatch {
                privacy_protection: Some(false),
                allow_sensitive_pii: Some(true),
                allow_write: Some(false),
                enabled_modules: Some(McpEnabledModulesPatch {
                    archive: Some(false),
                    ledger_fees: Some(false),
                    ..Default::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(!open.privacy_protection);
        assert_eq!(open.tier, McpTier::Advanced);
        assert!(open.allow_sensitive_pii);
        assert!(!open.allow_write);
        assert!(!open.enabled_modules.archive);
        assert!(!open.enabled_modules.is_scope_enabled("ledger.fees"));
        assert!(open.enabled_modules.is_scope_enabled("ledger.development"));

        // 重新打开隐私保护时自动关闭敏感 PII 子开关
        let back = apply_mcp_config_patch(
            &dir,
            McpConfigPatch {
                privacy_protection: Some(true),
                ..Default::default()
            },
        )
        .unwrap();
        assert!(back.privacy_protection);
        assert!(!back.allow_sensitive_pii);

        let rotated = rotate_mcp_token(&dir).unwrap();
        assert_ne!(rotated.token, initial.token);

        let _ = fs::remove_dir_all(&dir);
    }
}
