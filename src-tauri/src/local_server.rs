use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::hash::{BuildHasher, Hasher};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::Command;
#[cfg(target_os = "macos")]
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};

const DEFAULT_PORT: u16 = 19527;
const MAX_BODY_BYTES: usize = 64 * 1024 * 1024;
const MAX_HEADERS: usize = 128;
const MAX_HEADER_LINE_BYTES: usize = 65536;
const MAX_CONCURRENT_CONNS: usize = 128;
const MAX_COPY_DEPTH: usize = 64;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BrowserOption {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LaunchPrefs {
    #[serde(rename = "defaultOpenMode", default = "default_open_mode_str")]
    pub default_open_mode: String,
    #[serde(rename = "preferredBrowser", default = "default_browser_str")]
    pub preferred_browser: String,
    #[serde(rename = "closeBehavior", default = "default_close_behavior_str")]
    pub close_behavior: String,
}

fn default_open_mode_str() -> String {
    "desktop".to_string()
}

fn default_browser_str() -> String {
    "system".to_string()
}

fn default_close_behavior_str() -> String {
    "ask".to_string()
}

impl Default for LaunchPrefs {
    fn default() -> Self {
        Self {
            default_open_mode: default_open_mode_str(),
            preferred_browser: default_browser_str(),
            close_behavior: default_close_behavior_str(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct PrefsPatch {
    #[serde(rename = "defaultOpenMode")]
    pub default_open_mode: Option<String>,
    #[serde(rename = "preferredBrowser")]
    pub preferred_browser: Option<String>,
    #[serde(rename = "closeBehavior")]
    pub close_behavior: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct OpenBrowserReq {
    #[serde(rename = "browserId")]
    browser_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncEnvelope {
    pub updated_at: u64,
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub app_version: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DataDirPointer {
    custom_dir: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct ExportFileFilter {
    #[serde(default)]
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub description: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

#[derive(Clone)]
pub struct LocalServerState {
    pub port: u16,
    pub session_token: String,
    pub default_data_dir: PathBuf,
    pub data_dir: Arc<RwLock<PathBuf>>,
    pub archive_dir: Arc<RwLock<Option<PathBuf>>>,
    approved_dirs: Arc<Mutex<HashSet<PathBuf>>>,
    approved_save_files: Arc<Mutex<HashMap<String, PathBuf>>>,
    approved_export_dirs: Arc<Mutex<HashMap<String, PathBuf>>>,
    recent_exported_paths: Arc<Mutex<HashSet<PathBuf>>>,
    last_export_dir: Arc<RwLock<Option<PathBuf>>>,
    picker_busy: Arc<AtomicBool>,
    pub(crate) io_lock: Arc<Mutex<()>>,
    pub mcp_sse_hub: crate::mcp::http::McpSseHub,
    app_lock_locked: Arc<AtomicBool>,
}

pub(crate) struct PickerGuard(Arc<AtomicBool>);
impl Drop for PickerGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn generate_session_token() -> String {
    let mut bytes = [0u8; 32];
    #[cfg(unix)]
    let filled = fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    #[cfg(not(unix))]
    let filled = false;
    if !filled {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u64;
        for (idx, chunk) in bytes.chunks_mut(8).enumerate() {
            let mut h = std::collections::hash_map::RandomState::new().build_hasher();
            h.write_u128(now);
            h.write_u64(pid);
            h.write_usize(idx);
            let v = h.finish().to_le_bytes();
            chunk.copy_from_slice(&v[..chunk.len()]);
        }
    }
    let mut hex = String::with_capacity(64);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn constant_time_eq(a: &str, b: &str) -> bool {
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

fn inject_token_meta(html_bytes: &[u8], token: &str) -> Vec<u8> {
    let html = String::from_utf8_lossy(html_bytes);
    let meta = format!(r#"<meta name="sct-local-token" content="{token}" />"#);
    if let Some(idx) = html.find("</head>") {
        let mut out = String::with_capacity(html.len() + meta.len() + 1);
        out.push_str(&html[..idx]);
        out.push_str(&meta);
        out.push_str(&html[idx..]);
        out.into_bytes()
    } else {
        html_bytes.to_vec()
    }
}

fn sanitize_snapshot_key(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_' || *c == '.')
        .take(96)
        .collect()
}

fn sanitize_snapshot_kind(kind: &str) -> &'static str {
    if kind == "manual" {
        "manual"
    } else {
        "auto"
    }
}

pub(crate) fn decode_base64(input: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return Err("invalid base64 character".to_string()),
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Ok(out)
}

pub(crate) fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    copy_dir_recursive_bounded(src, dst, 0)
}

fn copy_dir_recursive_bounded(src: &Path, dst: &Path, depth: usize) -> Result<(), String> {
    if depth > MAX_COPY_DEPTH {
        return Err("目录层级过深（超过 64 层），已中止复制以防循环".to_string());
    }
    let Ok(src_meta) = fs::symlink_metadata(src) else {
        return Ok(());
    };
    if src_meta.file_type().is_symlink() || !src_meta.is_dir() {
        return Ok(());
    }
    fs::create_dir_all(dst).map_err(|e| e.to_string())?;
    for entry in fs::read_dir(src).map_err(|e| e.to_string())?.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let path = entry.path();
        let target = dst.join(entry.file_name());
        if ft.is_dir() {
            copy_dir_recursive_bounded(&path, &target, depth + 1)?;
        } else if ft.is_file() {
            fs::copy(&path, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

fn count_files_in_dir(dir: &Path) -> usize {
    fs::read_dir(dir)
        .ok()
        .map(|rd| rd.flatten().filter(|e| e.path().is_file()).count())
        .unwrap_or(0)
}

pub fn inspect_data_dir(path: &Path) -> serde_json::Value {
    let sync_path = path.join("sync-data.json");
    let has_sync = sync_path.is_file();
    let mut updated_at: u64 = 0;
    let mut member_count: usize = 0;
    let mut branch_name = String::new();
    let mut schema_version: u32 = 0;

    if has_sync {
        if let Ok(text) = fs::read_to_string(&sync_path) {
            if let Ok(env) = serde_json::from_str::<SyncEnvelope>(&text) {
                updated_at = env.updated_at;
                schema_version = env.schema_version;
                if let Some(arr) = env.payload.get("members").and_then(|v| v.as_array()) {
                    member_count = arr.len();
                }
                if let Some(bn) = env.payload.get("branch_name").and_then(|v| v.as_str()) {
                    branch_name = bn.to_string();
                }
                if schema_version == 0 {
                    schema_version = env
                        .payload
                        .get("schemaVersion")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                }
            }
        }
    }

    serde_json::json!({
        "path": path.to_string_lossy().to_string(),
        "exists": path.exists(),
        "hasSyncData": has_sync,
        "updatedAt": updated_at,
        "memberCount": member_count,
        "branchName": branch_name,
        "schemaVersion": schema_version,
        "autoSnapshotCount": count_files_in_dir(&path.join("snapshots").join("auto")),
        "manualSnapshotCount": count_files_in_dir(&path.join("snapshots").join("manual")),
        "protectedSnapshotCount": count_files_in_dir(&path.join("snapshots").join("protected"))
    })
}

/// 跨平台系统原生目录选择弹窗（无需额外重型 crate）
pub fn pick_folder_native() -> Result<Option<String>, String> {
    pick_folder_native_with_prompt("选择三尺台数据存储目录")
}

pub fn pick_folder_native_with_prompt(prompt: &str) -> Result<Option<String>, String> {
    pick_folder_native_in_dir(prompt, None)
}

pub fn pick_folder_native_in_dir(prompt: &str, default_dir: Option<&Path>) -> Result<Option<String>, String> {
    let safe_prompt = prompt.replace(['\r', '\n'], " ").trim().to_string();
    let prompt_str = if safe_prompt.is_empty() {
        "选择文件夹".to_string()
    } else {
        safe_prompt
    };
    let dir_str = default_dir
        .filter(|d| d.is_dir())
        .map(|d| strip_windows_verbatim(d).to_string_lossy().to_string())
        .unwrap_or_default();

    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set promptText to item 1 of argv",
                "-e",
                "set defaultDir to item 2 of argv",
                "-e",
                "activate",
                "-e",
                "if defaultDir is not \"\" then",
                "-e",
                "  return POSIX path of (choose folder with prompt promptText default location (POSIX file defaultDir))",
                "-e",
                "else",
                "-e",
                "  return POSIX path of (choose folder with prompt promptText)",
                "-e",
                "end if",
                "-e",
                "end run",
                "--",
                &prompt_str,
                &dir_str,
            ])
            .output()
            .map_err(|e| format!("无法打开文件夹选择器: {e}"))?;
        if !out.status.success() {
            // 用户取消选择时 osascript 返回非 0（-128）
            return Ok(None);
        }
        let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if chosen.is_empty() {
            Ok(None)
        } else {
            Ok(Some(chosen.trim_end_matches('/').to_string()))
        }
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let script = r#"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = $utf8NoBom
$OutputEncoding = $utf8NoBom
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true
$dlg = New-Object System.Windows.Forms.FolderBrowserDialog
$dlg.Description = $env:SCT_PICK_PROMPT
$dlg.ShowNewFolderButton = $true
if ($env:SCT_PICK_DIR -and (Test-Path -LiteralPath $env:SCT_PICK_DIR)) {
  $dlg.SelectedPath = $env:SCT_PICK_DIR
}
if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
  Write-Output $dlg.SelectedPath
}
$owner.Dispose()
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .env("SCT_PICK_PROMPT", &prompt_str)
            .env("SCT_PICK_DIR", &dir_str)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法打开文件夹选择器: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "无法打开文件夹选择器".to_string()
            } else {
                format!("文件夹选择器异常退出: {stderr}")
            });
        }
        let chosen = String::from_utf8_lossy(&out.stdout)
            .trim_start_matches('\u{feff}')
            .trim()
            .to_string();
        if chosen.is_empty() {
            Ok(None)
        } else {
            Ok(Some(chosen))
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let title_arg = format!("--title={prompt_str}");
        let mut zenity_args = vec![
            "--file-selection".to_string(),
            "--directory".to_string(),
            title_arg,
        ];
        if !dir_str.is_empty() {
            let dir_with_sep = if dir_str.ends_with('/') {
                dir_str.clone()
            } else {
                format!("{dir_str}/")
            };
            zenity_args.push(format!("--filename={dir_with_sep}"));
        }
        let out = Command::new("zenity")
            .args(&zenity_args)
            .output()
            .or_else(|_| {
                if dir_str.is_empty() {
                    Command::new("kdialog").args(["--getexistingdirectory"]).output()
                } else {
                    Command::new("kdialog")
                        .args(["--getexistingdirectory", &dir_str])
                        .output()
                }
            })
            .map_err(|e| format!("无法打开文件夹选择器: {e}"))?;
        if !out.status.success() {
            return Ok(None);
        }
        let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if chosen.is_empty() {
            Ok(None)
        } else {
            Ok(Some(chosen))
        }
    }
}

fn sanitize_export_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>'))
        .collect();
    let trimmed = cleaned.trim().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return "export".to_string();
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    ) {
        return format!("_{trimmed}");
    }
    trimmed
}

fn normalize_filter_ext(raw: &str) -> Option<String> {
    let trimmed = raw.trim().trim_start_matches('.').to_ascii_lowercase();
    if trimmed.is_empty() || trimmed.len() > 16 || !trimmed.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(trimmed)
}

fn extract_default_ext(suggested_name: &str, filters: &[ExportFileFilter]) -> String {
    for f in filters {
        for ext in &f.extensions {
            if let Some(norm) = normalize_filter_ext(ext) {
                return norm;
            }
        }
    }
    Path::new(suggested_name)
        .extension()
        .and_then(|s| s.to_str())
        .and_then(normalize_filter_ext)
        .unwrap_or_default()
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn build_windows_save_filter(filters: &[ExportFileFilter], default_ext: &str) -> String {
    let mut parts: Vec<String> = Vec::new();
    for f in filters {
        let exts: Vec<String> = f
            .extensions
            .iter()
            .filter_map(|e| normalize_filter_ext(e).map(|n| format!("*.{n}")))
            .collect();
        if exts.is_empty() {
            continue;
        }
        let desc = f
            .description
            .replace(['|', '\r', '\n'], " ")
            .trim()
            .to_string();
        let label = if desc.is_empty() {
            exts.join(", ")
        } else {
            format!("{desc} ({})", exts.join(", "))
        };
        parts.push(format!("{label}|{}", exts.join(";")));
    }
    if parts.is_empty() && !default_ext.is_empty() {
        let pattern = format!("*.{default_ext}");
        parts.push(format!("{} 文件 ({pattern})|{pattern}", default_ext.to_ascii_uppercase()));
    }
    parts.push("所有文件 (*.*)|*.*".to_string());
    parts.join("|")
}

/// 跨平台系统原生「另存为」路径选择弹窗
pub fn pick_save_file_native(
    suggested_name: &str,
    filters: &[ExportFileFilter],
    prompt: Option<&str>,
    default_dir: Option<&Path>,
) -> Result<Option<PathBuf>, String> {
    let safe_name = sanitize_export_filename(suggested_name);
    let default_ext = extract_default_ext(&safe_name, filters);
    let safe_prompt = prompt
        .unwrap_or("选择导出文件保存位置")
        .replace(['\r', '\n'], " ")
        .trim()
        .to_string();
    let prompt_str = if safe_prompt.is_empty() {
        "选择导出文件保存位置".to_string()
    } else {
        safe_prompt
    };
    let dir_str = default_dir
        .filter(|d| d.is_dir())
        .map(|d| strip_windows_verbatim(d).to_string_lossy().to_string())
        .unwrap_or_default();

    #[cfg(target_os = "macos")]
    {
        let out = Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "set promptText to item 1 of argv",
                "-e",
                "set defaultName to item 2 of argv",
                "-e",
                "set defaultDir to item 3 of argv",
                "-e",
                "activate",
                "-e",
                "if defaultDir is not \"\" then",
                "-e",
                "  return POSIX path of (choose file name with prompt promptText default name defaultName default location (POSIX file defaultDir))",
                "-e",
                "else",
                "-e",
                "  return POSIX path of (choose file name with prompt promptText default name defaultName)",
                "-e",
                "end if",
                "-e",
                "end run",
                "--",
                &prompt_str,
                &safe_name,
                &dir_str,
            ])
            .output()
            .map_err(|e| format!("无法打开保存路径选择器: {e}"))?;
        if !out.status.success() {
            return Ok(None);
        }
        let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if chosen.is_empty() {
            return Ok(None);
        }
        let mut path = PathBuf::from(chosen);
        if path.extension().is_none() && !default_ext.is_empty() {
            let with_ext = path.with_extension(&default_ext);
            if !with_ext.exists() {
                path = with_ext;
            }
        }
        Ok(Some(path))
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let filter_str = build_windows_save_filter(filters, &default_ext);
        let script = r#"
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[Console]::OutputEncoding = $utf8NoBom
$OutputEncoding = $utf8NoBom
Add-Type -AssemblyName System.Windows.Forms
[System.Windows.Forms.Application]::EnableVisualStyles()
$owner = New-Object System.Windows.Forms.Form
$owner.TopMost = $true
$dlg = New-Object System.Windows.Forms.SaveFileDialog
$dlg.Title = $env:SCT_SAVE_TITLE
$dlg.FileName = $env:SCT_SAVE_NAME
$dlg.OverwritePrompt = $true
$dlg.AddExtension = $true
$dlg.RestoreDirectory = $true
if ($env:SCT_SAVE_DIR -and (Test-Path -LiteralPath $env:SCT_SAVE_DIR)) {
  $dlg.InitialDirectory = $env:SCT_SAVE_DIR
}
if ($env:SCT_SAVE_EXT) {
  $dlg.DefaultExt = $env:SCT_SAVE_EXT
}
if ($env:SCT_SAVE_FILTER) {
  $dlg.Filter = $env:SCT_SAVE_FILTER
}
if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
  Write-Output $dlg.FileName
}
$owner.Dispose()
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .env("SCT_SAVE_TITLE", &prompt_str)
            .env("SCT_SAVE_NAME", &safe_name)
            .env("SCT_SAVE_DIR", &dir_str)
            .env("SCT_SAVE_EXT", &default_ext)
            .env("SCT_SAVE_FILTER", &filter_str)
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法打开保存路径选择器: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "无法打开保存路径选择器".to_string()
            } else {
                format!("保存路径选择器异常退出: {stderr}")
            });
        }
        let chosen = String::from_utf8_lossy(&out.stdout)
            .trim_start_matches('\u{feff}')
            .trim()
            .to_string();
        if chosen.is_empty() {
            return Ok(None);
        }
        let mut path = PathBuf::from(chosen);
        if path.extension().is_none() && !default_ext.is_empty() {
            let with_ext = path.with_extension(&default_ext);
            if !with_ext.exists() {
                path = with_ext;
            }
        }
        Ok(Some(path))
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let initial_path = if !dir_str.is_empty() {
            Path::new(&dir_str).join(&safe_name).to_string_lossy().to_string()
        } else {
            safe_name.clone()
        };
        let title_arg = format!("--title={prompt_str}");
        let file_arg = format!("--filename={initial_path}");
        let out = Command::new("zenity")
            .args([
                "--file-selection",
                "--save",
                "--confirm-overwrite",
                &title_arg,
                &file_arg,
            ])
            .output()
            .or_else(|_| Command::new("kdialog").args(["--getsavefilename", &initial_path]).output())
            .map_err(|e| format!("无法打开保存路径选择器: {e}"))?;
        if !out.status.success() {
            return Ok(None);
        }
        let chosen = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if chosen.is_empty() {
            return Ok(None);
        }
        let mut path = PathBuf::from(chosen);
        if path.extension().is_none() && !default_ext.is_empty() {
            let with_ext = path.with_extension(&default_ext);
            if !with_ext.exists() {
                path = with_ext;
            }
        }
        Ok(Some(path))
    }
}

/// 在系统文件管理器中定位并高亮显示文件或打开目录
pub fn reveal_path_in_os(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("路径不存在: {}", path.display()));
    }
    let display_target = strip_windows_verbatim(path);
    #[cfg(target_os = "macos")]
    {
        if display_target.is_dir() {
            return open_path_in_os(&display_target);
        }
        Command::new("/usr/bin/open")
            .arg("-R")
            .arg(&display_target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        if display_target.is_file() {
            let escaped = display_target.to_string_lossy().replace('"', "");
            Command::new("explorer")
                .raw_arg(format!("/select,\"{escaped}\""))
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            Command::new("explorer")
                .arg(&display_target)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = if display_target.is_dir() {
            display_target.as_path()
        } else {
            display_target.parent().unwrap_or(display_target.as_path())
        };
        open_path_in_os(dir)
    }
}

/// 剥离 Windows `fs::canonicalize()` 产生的 `\\?\` 逐字长路径前缀，避免 Explorer 与 Start-Process 无法识别
/// 仅剥离 `\\?\UNC\`（忽略大小写）和盘符路径 `\\?\X:\`，保留 `\\?\Volume{...}\` 等设备路径
pub(crate) fn strip_windows_verbatim(path: &Path) -> PathBuf {
    let raw = path.to_string_lossy();
    let bytes = raw.as_bytes();
    if bytes.len() >= 8
        && &bytes[0..4] == br"\\?\"
        && bytes[4..8].eq_ignore_ascii_case(br"UNC\")
    {
        return PathBuf::from(format!(r"\\{}", &raw[8..]));
    }
    if bytes.len() >= 7
        && &bytes[0..4] == br"\\?\"
        && bytes[4].is_ascii_alphabetic()
        && bytes[5] == b':'
        && (bytes[6] == b'\\' || bytes[6] == b'/')
    {
        return PathBuf::from(&raw[4..]);
    }
    path.to_path_buf()
}

/// 在系统文件管理器中打开目录或使用默认程序打开文件
pub fn open_path_in_os(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("路径不存在: {}", path.display()));
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("/usr/bin/open")
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let clean = strip_windows_verbatim(path);
        if clean.is_dir() {
            Command::new("explorer")
                .arg(&clean)
                .spawn()
                .map_err(|e| e.to_string())?;
        } else {
            Command::new("powershell")
                .args([
                    "-NoProfile",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    "Start-Process -LiteralPath $env:SCT_OPEN_PATH",
                ])
                .env("SCT_OPEN_PATH", &clean)
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

/// 跨平台原子写文件（优先原子 rename；Windows 旧文件系统若失败则回退移除后重命名）
pub(crate) fn atomic_write_file(dir: &Path, target: &Path, tmp_name: &str, bytes: &[u8]) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let tmp = dir.join(tmp_name);
    fs::write(&tmp, bytes).map_err(|e| e.to_string())?;
    match fs::rename(&tmp, target) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            #[cfg(target_os = "windows")]
            {
                if target.exists() {
                    let _ = fs::remove_file(target);
                    if fs::rename(&tmp, target).is_ok() {
                        return Ok(());
                    }
                }
            }
            let _ = fs::remove_file(&tmp);
            Err(first_err.to_string())
        }
    }
}

fn sanitize_browser_id(id: &str) -> String {
    match id.trim().to_ascii_lowercase().as_str() {
        "chrome" | "edge" | "safari" | "firefox" | "arc" | "brave" => {
            id.trim().to_ascii_lowercase()
        }
        _ => "system".to_string(),
    }
}

fn sanitize_close_behavior(val: &str) -> String {
    match val.trim().to_ascii_lowercase().as_str() {
        "minimize" | "exit" | "ask" => val.trim().to_ascii_lowercase(),
        _ => "ask".to_string(),
    }
}

/// 探测本机已安装的常见浏览器（始终包含「系统默认浏览器」作为首项）
pub fn detect_installed_browsers() -> Vec<BrowserOption> {
    let mut list = vec![BrowserOption {
        id: "system".to_string(),
        name: "系统默认浏览器".to_string(),
    }];

    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let candidates: &[(&str, &str, &[&str])] = &[
            ("chrome", "Google Chrome", &["/Applications/Google Chrome.app"]),
            ("edge", "Microsoft Edge", &["/Applications/Microsoft Edge.app"]),
            (
                "safari",
                "Safari 浏览器",
                &[
                    "/Applications/Safari.app",
                    "/System/Cryptexes/App/System/Applications/Safari.app",
                ],
            ),
            ("arc", "Arc", &["/Applications/Arc.app"]),
            ("firefox", "Firefox", &["/Applications/Firefox.app"]),
            ("brave", "Brave", &["/Applications/Brave Browser.app"]),
        ];
        for (id, name, paths) in candidates {
            let exists_sys = paths.iter().any(|p| Path::new(p).exists());
            let exists_user = home.as_ref().is_some_and(|h| {
                paths.iter().any(|p| {
                    p.strip_prefix("/Applications/")
                        .is_some_and(|rel| h.join("Applications").join(rel).exists())
                })
            });
            if exists_sys || exists_user {
                list.push(BrowserOption {
                    id: (*id).to_string(),
                    name: (*name).to_string(),
                });
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let candidates: &[(&str, &str)] = &[
            ("edge", "Microsoft Edge"),
            ("chrome", "Google Chrome"),
            ("firefox", "Firefox"),
            ("brave", "Brave"),
        ];
        for (id, name) in candidates {
            if find_windows_browser_exe(id).is_some() {
                list.push(BrowserOption {
                    id: (*id).to_string(),
                    name: (*name).to_string(),
                });
            }
        }
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let candidates: &[(&str, &str, &str)] = &[
            ("chrome", "Google Chrome", "google-chrome"),
            ("edge", "Microsoft Edge", "microsoft-edge"),
            ("firefox", "Firefox", "firefox"),
            ("brave", "Brave", "brave-browser"),
        ];
        for (id, name, bin) in candidates {
            if Command::new("which")
                .arg(bin)
                .output()
                .is_ok_and(|o| o.status.success())
            {
                list.push(BrowserOption {
                    id: (*id).to_string(),
                    name: (*name).to_string(),
                });
            }
        }
    }

    list
}

#[cfg(target_os = "windows")]
fn find_windows_browser_exe(browser_id: &str) -> Option<PathBuf> {
    let rel_paths: &[&str] = match browser_id {
        "chrome" => &[r"Google\Chrome\Application\chrome.exe"],
        "edge" => &[r"Microsoft\Edge\Application\msedge.exe"],
        "firefox" => &[r"Mozilla Firefox\firefox.exe"],
        "brave" => &[r"BraveSoftware\Brave-Browser\Application\brave.exe"],
        _ => return None,
    };
    let roots = [
        std::env::var_os("ProgramFiles"),
        std::env::var_os("ProgramFiles(x86)"),
        std::env::var_os("LocalAppData"),
    ];
    for root in roots.into_iter().flatten() {
        for rel in rel_paths {
            let full = PathBuf::from(&root).join(rel);
            if full.exists() {
                return Some(full);
            }
        }
    }
    None
}

impl LocalServerState {
    pub fn bridge_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn current_data_dir(&self) -> PathBuf {
        self.data_dir
            .read()
            .map(|p| p.clone())
            .unwrap_or_else(|_| self.default_data_dir.clone())
    }

    fn pointer_path(&self) -> PathBuf {
        self.default_data_dir.join("data-dir.json")
    }

    fn prefs_path(&self) -> PathBuf {
        self.current_data_dir().join("launch-prefs.json")
    }

    fn sync_data_path(&self) -> PathBuf {
        self.current_data_dir().join("sync-data.json")
    }

    fn personal_prefs_path(&self) -> PathBuf {
        self.current_data_dir().join("preferences.json")
    }

    pub fn read_prefs(&self) -> LaunchPrefs {
        let _guard = self.io_lock.lock().ok();
        fs::read_to_string(self.prefs_path())
            .ok()
            .and_then(|s| serde_json::from_str::<LaunchPrefs>(&s).ok())
            .map(|mut p| {
                if p.default_open_mode != "browser" {
                    p.default_open_mode = "desktop".to_string();
                }
                p.preferred_browser = sanitize_browser_id(&p.preferred_browser);
                p.close_behavior = sanitize_close_behavior(&p.close_behavior);
                p
            })
            .unwrap_or_default()
    }

    pub fn update_prefs(&self, patch: PrefsPatch) -> Result<LaunchPrefs, String> {
        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let dir = self.current_data_dir();
        let prefs_file = dir.join("launch-prefs.json");
        let mut prefs = fs::read_to_string(&prefs_file)
            .ok()
            .and_then(|s| serde_json::from_str::<LaunchPrefs>(&s).ok())
            .unwrap_or_default();

        if let Some(mode) = patch.default_open_mode {
            prefs.default_open_mode = if mode == "browser" {
                "browser".to_string()
            } else {
                "desktop".to_string()
            };
        }
        if let Some(browser) = patch.preferred_browser {
            prefs.preferred_browser = sanitize_browser_id(&browser);
        }
        if let Some(close_b) = patch.close_behavior {
            prefs.close_behavior = sanitize_close_behavior(&close_b);
        }

        let content = serde_json::to_vec_pretty(&prefs).map_err(|e| e.to_string())?;
        atomic_write_file(&dir, &prefs_file, "launch-prefs.json.tmp", &content)?;
        Ok(prefs)
    }

    pub fn read_sync_data(&self) -> SyncEnvelope {
        let _guard = self.io_lock.lock().ok();
        fs::read_to_string(self.sync_data_path())
            .ok()
            .and_then(|s| serde_json::from_str::<SyncEnvelope>(&s).ok())
            .map(|mut env| {
                if env.schema_version == 0 {
                    env.schema_version = env
                        .payload
                        .get("schemaVersion")
                        .and_then(|v| v.as_u64())
                        .unwrap_or(0) as u32;
                }
                env
            })
            .unwrap_or(SyncEnvelope {
                updated_at: 0,
                schema_version: 0,
                app_version: String::new(),
                payload: serde_json::Value::Null,
            })
    }

    pub fn write_sync_data(&self, payload: serde_json::Value) -> Result<u64, String> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let incoming_schema = payload
            .get("schemaVersion")
            .and_then(|v| v.as_u64())
            .unwrap_or(0) as u32;
        let incoming_app_ver = payload
            .get("app_version")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();

        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let dir = self.current_data_dir();
        let sync_path = dir.join("sync-data.json");

        // 防护层 4：拒绝低版本客户端静默覆盖高版本磁盘数据，同时检测工作台「模块管理」开关变更
        let mut prev_ws_modules: Option<serde_json::Value> = None;
        if let Ok(existing_str) = fs::read_to_string(&sync_path) {
            if let Ok(existing_env) = serde_json::from_str::<SyncEnvelope>(&existing_str) {
                prev_ws_modules = existing_env
                    .payload
                    .get("workspace_config")
                    .and_then(|w| w.get("enabledModules"))
                    .cloned();
                if incoming_schema > 0 {
                    let disk_schema = if existing_env.schema_version > 0 {
                        existing_env.schema_version
                    } else {
                        existing_env
                            .payload
                            .get("schemaVersion")
                            .and_then(|v| v.as_u64())
                            .unwrap_or(0) as u32
                    };
                    if disk_schema > incoming_schema {
                        return Err(format!(
                            "disk_newer_schema:磁盘数据版本 (v{disk_schema}) 高于当前程序支持版本 (v{incoming_schema})，已拒绝覆盖"
                        ));
                    }
                }
            }
        }

        let next_ws_modules = payload
            .get("workspace_config")
            .and_then(|w| w.get("enabledModules"))
            .cloned();
        let ws_modules_changed = prev_ws_modules != next_ws_modules;

        let env = SyncEnvelope {
            updated_at: now_ms,
            schema_version: incoming_schema,
            app_version: incoming_app_ver,
            payload,
        };
        let bytes = serde_json::to_vec(&env).map_err(|e| e.to_string())?;
        atomic_write_file(&dir, &sync_path, "sync-data.json.tmp", &bytes)?;
        if ws_modules_changed {
            self.mcp_sse_hub.broadcast_tools_list_changed();
        }
        Ok(now_ms)
    }

    pub fn read_personal_prefs(&self) -> serde_json::Value {
        let _guard = self.io_lock.lock().ok();
        fs::read_to_string(self.personal_prefs_path())
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .unwrap_or(serde_json::Value::Null)
    }

    pub fn write_personal_prefs(&self, prefs: serde_json::Value) -> Result<u64, String> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let dir = self.current_data_dir();
        let path = dir.join("preferences.json");
        let envelope = serde_json::json!({
            "updated_at": now_ms,
            "preferences": prefs
        });
        let bytes = serde_json::to_vec_pretty(&envelope).map_err(|e| e.to_string())?;
        atomic_write_file(&dir, &path, "preferences.json.tmp", &bytes)?;
        Ok(now_ms)
    }

    pub fn write_disk_snapshot(
        &self,
        kind: &str,
        key: &str,
        shape: serde_json::Value,
    ) -> Result<(), String> {
        let safe_kind = sanitize_snapshot_kind(kind);
        let safe_key = sanitize_snapshot_key(key);
        if safe_key.is_empty() {
            return Err("invalid snapshot key".to_string());
        }
        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let snap_dir = self.current_data_dir().join("snapshots").join(safe_kind);
        let target = snap_dir.join(format!("{safe_key}.json"));
        let bytes = serde_json::to_vec(&shape).map_err(|e| e.to_string())?;
        atomic_write_file(&snap_dir, &target, &format!("{safe_key}.json.tmp"), &bytes)
    }

    pub fn delete_disk_snapshot(&self, kind: &str, key: &str) -> Result<(), String> {
        let safe_kind = sanitize_snapshot_kind(kind);
        let safe_key = sanitize_snapshot_key(key);
        if safe_key.is_empty() {
            return Ok(());
        }
        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let target = self
            .current_data_dir()
            .join("snapshots")
            .join(safe_kind)
            .join(format!("{safe_key}.json"));
        if target.exists() {
            let _ = fs::remove_file(target);
        }
        Ok(())
    }

    pub fn list_disk_snapshots(&self) -> Vec<serde_json::Value> {
        let _guard = self.io_lock.lock().ok();
        let base = self.current_data_dir().join("snapshots");
        let mut results = Vec::new();
        for kind in ["auto", "manual"] {
            let dir = base.join(kind);
            let Ok(rd) = fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                    continue;
                };
                if let Ok(text) = fs::read_to_string(&path) {
                    if let Ok(shape) = serde_json::from_str::<serde_json::Value>(&text) {
                        let ts = shape
                            .get("exported_at")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_string();
                        results.push(serde_json::json!({
                            "key": stem,
                            "kind": kind,
                            "ts": ts,
                            "shape": shape
                        }));
                    }
                }
            }
        }
        results
    }

    pub fn save_protected_snapshot(&self, filename: &str, base64_bytes: &str) -> Result<String, String> {
        let safe_name = sanitize_snapshot_key(filename);
        if safe_name.is_empty() {
            return Err("invalid protected snapshot filename".to_string());
        }
        let raw = decode_base64(base64_bytes)?;
        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let dir = self.current_data_dir().join("snapshots").join("protected");
        let target = dir.join(&safe_name);
        atomic_write_file(&dir, &target, &format!("{safe_name}.tmp"), &raw)?;
        Ok(target.to_string_lossy().to_string())
    }

    pub fn get_data_dir_info(&self) -> serde_json::Value {
        let current = self.current_data_dir();
        let is_custom = current != self.default_data_dir;
        let info = inspect_data_dir(&current);
        serde_json::json!({
            "ok": true,
            "currentDir": current.to_string_lossy().to_string(),
            "defaultDir": self.default_data_dir.to_string_lossy().to_string(),
            "isCustom": is_custom,
            "hasSyncData": info["hasSyncData"],
            "memberCount": info["memberCount"],
            "autoSnapshotCount": info["autoSnapshotCount"],
            "manualSnapshotCount": info["manualSnapshotCount"],
            "protectedSnapshotCount": info["protectedSnapshotCount"]
        })
    }

    pub fn approve_picked_dir(&self, path: &Path) {
        if let Ok(mut set) = self.approved_dirs.lock() {
            set.insert(path.to_path_buf());
            if let Ok(canon) = fs::canonicalize(path) {
                set.insert(canon);
            }
        }
    }

    pub fn is_dir_approved(&self, path: &Path) -> bool {
        let Ok(set) = self.approved_dirs.lock() else {
            return false;
        };
        if set.contains(path) {
            return true;
        }
        if let Ok(canon) = fs::canonicalize(path) {
            if set.contains(&canon) {
                return true;
            }
        }
        false
    }

    pub(crate) fn try_acquire_picker(&self) -> Option<PickerGuard> {
        if self
            .picker_busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            Some(PickerGuard(Arc::clone(&self.picker_busy)))
        } else {
            None
        }
    }

    pub fn last_export_dir_if_exists(&self) -> Option<PathBuf> {
        self.last_export_dir
            .read()
            .ok()
            .and_then(|g| g.clone())
            .filter(|p| p.is_dir())
    }

    fn set_last_export_dir(&self, dir: PathBuf) {
        if dir.is_dir() {
            if let Ok(mut g) = self.last_export_dir.write() {
                *g = Some(dir);
            }
        }
    }

    fn record_exported_path(&self, path: &Path) {
        if let Ok(mut set) = self.recent_exported_paths.lock() {
            if set.len() >= 128 {
                set.clear();
            }
            set.insert(path.to_path_buf());
            if let Ok(canon) = fs::canonicalize(path) {
                set.insert(canon);
            }
        }
    }

    pub fn register_export_save_path(&self, path: PathBuf) -> String {
        let token = format!("exp-file-{}", generate_session_token());
        if let Some(parent) = path.parent() {
            self.set_last_export_dir(parent.to_path_buf());
        }
        if let Ok(mut map) = self.approved_save_files.lock() {
            if map.len() >= 32 {
                map.clear();
            }
            map.insert(token.clone(), path);
        }
        token
    }

    pub fn write_approved_export_file(&self, token: &str, base64_data: &str) -> Result<(PathBuf, String), String> {
        let target = {
            let mut map = self
                .approved_save_files
                .lock()
                .map_err(|_| "lock poisoned".to_string())?;
            map.remove(token)
                .ok_or_else(|| "导出保存令牌无效或已过期，请重新选择保存位置".to_string())?
        };
        if base64_data.len() > (MAX_BODY_BYTES / 3 + 2) * 4 {
            return Err("导出文件体积超过 64MB 限制".to_string());
        }
        let bytes = decode_base64(base64_data)?;
        if bytes.len() > MAX_BODY_BYTES {
            return Err("导出文件体积超过 64MB 限制".to_string());
        }
        let parent = target
            .parent()
            .ok_or_else(|| "无效的目标保存路径".to_string())?;
        fs::create_dir_all(parent).map_err(|e| format!("无法创建目标目录: {e}"))?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let tmp_name = format!(".sct-export-{}-{ts}.tmp", std::process::id());
        if atomic_write_file(parent, &target, &tmp_name, &bytes).is_err() {
            fs::write(&target, &bytes).map_err(|e| format!("写入导出文件失败: {e}"))?;
        }
        let clean = strip_windows_verbatim(&target);
        self.set_last_export_dir(parent.to_path_buf());
        self.record_exported_path(&clean);
        let file_name = clean
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        Ok((clean, file_name))
    }

    pub fn register_export_dir(&self, dir: PathBuf) -> String {
        let token = format!("exp-dir-{}", generate_session_token());
        self.set_last_export_dir(dir.clone());
        self.record_exported_path(&dir);
        if let Ok(mut map) = self.approved_export_dirs.lock() {
            if map.len() >= 16 {
                map.clear();
            }
            map.insert(token.clone(), dir);
        }
        token
    }

    pub fn release_export_dir(&self, token: &str) {
        if let Ok(mut map) = self.approved_export_dirs.lock() {
            map.remove(token);
        }
    }

    pub fn write_approved_export_file_in_dir(
        &self,
        token: &str,
        file_name: &str,
        base64_data: &str,
    ) -> Result<(PathBuf, String), String> {
        let dir = {
            let map = self
                .approved_export_dirs
                .lock()
                .map_err(|_| "lock poisoned".to_string())?;
            map.get(token)
                .cloned()
                .ok_or_else(|| "导出目录令牌无效或已过期，请重新选择保存目录".to_string())?
        };
        let safe_name = sanitize_export_filename(file_name);
        if base64_data.len() > (MAX_BODY_BYTES / 3 + 2) * 4 {
            return Err("导出文件体积超过 64MB 限制".to_string());
        }
        let bytes = decode_base64(base64_data)?;
        if bytes.len() > MAX_BODY_BYTES {
            return Err("导出文件体积超过 64MB 限制".to_string());
        }
        fs::create_dir_all(&dir).map_err(|e| format!("无法访问目标目录: {e}"))?;
        let target = dir.join(&safe_name);
        if target.parent() != Some(dir.as_path()) {
            return Err("非法文件名".to_string());
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0);
        let tmp_name = format!(".sct-export-{}-{ts}.tmp", std::process::id());
        if atomic_write_file(&dir, &target, &tmp_name, &bytes).is_err() {
            fs::write(&target, &bytes).map_err(|e| format!("写入导出文件失败: {e}"))?;
        }
        let clean = strip_windows_verbatim(&target);
        self.record_exported_path(&clean);
        self.record_exported_path(&dir);
        Ok((clean, safe_name))
    }

    pub fn reveal_exported_path(&self, raw_path: &str) -> Result<(), String> {
        let trimmed = raw_path.trim();
        if trimmed.is_empty() {
            return Err("路径不能为空".to_string());
        }
        let target = PathBuf::from(trimmed);
        let allowed = {
            let set = self
                .recent_exported_paths
                .lock()
                .map_err(|_| "lock poisoned".to_string())?;
            let direct = set.contains(&target);
            let canon_match = fs::canonicalize(&target).is_ok_and(|c| set.contains(&c));
            direct || canon_match
        };
        if !allowed {
            return Err("仅允许定位本次会话通过三尺台导出的文件或目录".to_string());
        }
        reveal_path_in_os(&target)
    }

    pub fn change_data_dir(&self, target: PathBuf, mode: &str) -> Result<serde_json::Value, String> {
        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        fs::create_dir_all(&target).map_err(|e| format!("无法创建目标目录: {e}"))?;

        // 可写性探测
        let probe = target.join(".sct-write-probe.tmp");
        fs::write(&probe, b"ok").map_err(|e| format!("目标目录不可写: {e}"))?;
        let _ = fs::remove_file(&probe);

        let old_dir = self.current_data_dir();
        let old_canon = fs::canonicalize(&old_dir).unwrap_or_else(|_| old_dir.clone());
        let target_canon = fs::canonicalize(&target).unwrap_or_else(|_| target.clone());
        let default_canon =
            fs::canonicalize(&self.default_data_dir).unwrap_or_else(|_| self.default_data_dir.clone());

        if old_canon != target_canon && mode == "migrate" {
            if target_canon.starts_with(&old_canon) {
                return Err("不能将新数据目录设在当前数据目录的子文件夹内，请重新选择独立目录".to_string());
            }
            // 若目标目录已有旧 sync-data.json，先做一份保护备份防止误覆盖
            let dst_sync = target_canon.join("sync-data.json");
            if dst_sync.is_file() {
                let ts = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                let protected_dir = target_canon.join("snapshots").join("protected");
                let _ = fs::create_dir_all(&protected_dir);
                let _ = fs::copy(&dst_sync, protected_dir.join(format!("pre-migrate-{ts}.json")));
            }
            for fname in [
                "sync-data.json",
                "launch-prefs.json",
                "preferences.json",
                "mcp-config.json",
                "mcp-audit.jsonl",
            ] {
                let src = old_canon.join(fname);
                if src.is_file() {
                    fs::copy(&src, target_canon.join(fname))
                        .map_err(|e| format!("迁移文件 {fname} 失败: {e}"))?;
                }
            }
            copy_dir_recursive(&old_canon.join("snapshots"), &target_canon.join("snapshots"))?;
            copy_dir_recursive(&old_canon.join("archives"), &target_canon.join("archives"))?;
        }

        let is_custom = target_canon != default_canon;
        // 更新默认目录下的路径指针
        if !is_custom {
            let ptr = self.pointer_path();
            if ptr.exists() {
                let _ = fs::remove_file(ptr);
            }
        } else {
            let ptr = DataDirPointer {
                custom_dir: target_canon.to_string_lossy().to_string(),
            };
            let bytes = serde_json::to_vec_pretty(&ptr).map_err(|e| e.to_string())?;
            atomic_write_file(
                &self.default_data_dir,
                &self.pointer_path(),
                "data-dir.json.tmp",
                &bytes,
            )?;
        }

        let stored_target = if is_custom {
            target_canon.clone()
        } else {
            self.default_data_dir.clone()
        };
        if let Ok(mut w) = self.data_dir.write() {
            *w = stored_target.clone();
        }
        // 切换数据目录后断开旧 SSE 会话、重载新目录的应用锁状态并刷新运行信标
        let next_mcp_cfg = crate::mcp::config::read_mcp_config(&stored_target);
        self.app_lock_locked
            .store(next_mcp_cfg.app_lock_enabled, Ordering::Release);
        self.mcp_sse_hub.disconnect_all();
        self.refresh_runtime_beacon();

        Ok(serde_json::json!({
            "ok": true,
            "currentDir": stored_target.to_string_lossy().to_string(),
            "defaultDir": self.default_data_dir.to_string_lossy().to_string(),
            "isCustom": is_custom,
            "mode": mode
        }))
    }

    pub fn default_archive_dir(&self) -> PathBuf {
        self.current_data_dir().join("archives")
    }

    pub fn current_archive_dir(&self) -> (PathBuf, bool) {
        if let Ok(guard) = self.archive_dir.read() {
            if let Some(ref custom) = *guard {
                return (custom.clone(), true);
            }
        }
        (self.default_archive_dir(), false)
    }

    fn archive_pointer_path(&self) -> PathBuf {
        self.default_data_dir.join("archive-dir.json")
    }

    pub fn get_archive_info(&self) -> serde_json::Value {
        let (root, is_custom) = self.current_archive_dir();
        let default_root = self.default_archive_dir();
        crate::archive_fs::get_archive_info(&root, &default_root, is_custom)
    }

    pub fn set_archive_root(
        &self,
        target: Option<PathBuf>,
        mode: &str,
        migrate: bool,
    ) -> Result<serde_json::Value, String> {
        let (old_root, _) = self.current_archive_dir();
        let default_root = self.default_archive_dir();
        let _ = fs::create_dir_all(&default_root);

        let raw_next = if mode == "reset_default" {
            default_root.clone()
        } else {
            target.ok_or_else(|| "目标目录不能为空".to_string())?
        };

        fs::create_dir_all(&raw_next).map_err(|e| format!("无法创建档案根目录: {e}"))?;
        let probe = raw_next.join(".sct-write-probe.tmp");
        fs::write(&probe, b"ok").map_err(|e| format!("目标目录不可写: {e}"))?;
        let _ = fs::remove_file(&probe);

        let old_canon = fs::canonicalize(&old_root).unwrap_or_else(|_| old_root.clone());
        let next_canon = fs::canonicalize(&raw_next).unwrap_or_else(|_| raw_next.clone());
        let default_canon = fs::canonicalize(&default_root).unwrap_or_else(|_| default_root.clone());
        let is_custom = mode != "reset_default" && next_canon != default_canon;

        // 耗时目录迁移在释放 io_lock 状态下执行，避免阻塞同步/快照写入
        if migrate && old_canon != next_canon && old_canon.exists() {
            if next_canon.starts_with(&old_canon) {
                return Err("不能将新档案目录设在当前档案目录的子文件夹内，请重新选择独立目录".to_string());
            }
            copy_dir_recursive(&old_canon, &next_canon)?;
        }

        let _guard = self.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        let stored_root = if is_custom {
            next_canon.clone()
        } else {
            default_root.clone()
        };

        if !is_custom {
            let ptr = self.archive_pointer_path();
            if ptr.exists() {
                let _ = fs::remove_file(ptr);
            }
            if let Ok(mut w) = self.archive_dir.write() {
                *w = None;
            }
        } else {
            let ptr = DataDirPointer {
                custom_dir: stored_root.to_string_lossy().to_string(),
            };
            let bytes = serde_json::to_vec_pretty(&ptr).map_err(|e| e.to_string())?;
            atomic_write_file(
                &self.default_data_dir,
                &self.archive_pointer_path(),
                "archive-dir.json.tmp",
                &bytes,
            )?;
            if let Ok(mut w) = self.archive_dir.write() {
                *w = Some(stored_root.clone());
            }
        }
        self.refresh_runtime_beacon();

        Ok(crate::archive_fs::get_archive_info(
            &stored_root,
            &default_root,
            is_custom,
        ))
    }

    pub fn build_info_json(&self) -> serde_json::Value {
        let prefs = self.read_prefs();
        let browsers = detect_installed_browsers();
        let current = self.current_data_dir();
        serde_json::json!({
            "ok": true,
            "port": self.port,
            "bridgeUrl": self.bridge_url(),
            "defaultOpenMode": prefs.default_open_mode,
            "preferredBrowser": prefs.preferred_browser,
            "closeBehavior": prefs.close_behavior,
            "browsers": browsers,
            "desktopAvailable": true,
            "dataDir": current.to_string_lossy().to_string(),
            "defaultDataDir": self.default_data_dir.to_string_lossy().to_string(),
            "isCustomDataDir": current != self.default_data_dir
        })
    }

    pub fn is_app_locked(&self) -> bool {
        self.app_lock_locked.load(Ordering::Acquire)
    }

    /// 同步应用锁状态至后端：
    /// 当 explicit_disable == false 且 incoming enabled == false 时，若磁盘已开启应用锁，
    /// 禁止未初始化的另一端（例如不同源的浏览器页面）覆盖清空现有应用锁门禁！
    pub fn set_app_lock_state(&self, enabled: bool, locked: bool, explicit_disable: bool) -> bool {
        let _guard = self.io_lock.lock().ok();
        let dir = self.current_data_dir();
        let existing = crate::mcp::config::read_mcp_config(&dir);
        if !enabled && !explicit_disable && existing.app_lock_enabled {
            return false;
        }
        self.app_lock_locked.store(enabled && locked, Ordering::Release);
        if enabled != existing.app_lock_enabled {
            let _ = crate::mcp::config::apply_mcp_config_patch(
                &dir,
                crate::mcp::config::McpConfigPatch {
                    app_lock_enabled: Some(enabled),
                    ..Default::default()
                },
            );
        }
        if enabled && locked {
            self.mcp_sse_hub.disconnect_all();
        }
        true
    }

    pub fn refresh_runtime_beacon(&self) {
        let data_dir = self.current_data_dir();
        let (archive_dir, _) = self.current_archive_dir();
        let _ = crate::mcp::config::write_runtime_beacon(
            &self.default_data_dir,
            self.port,
            &data_dir,
            &archive_dir,
        );
    }
}

#[cfg(target_os = "macos")]
fn resolve_macos_default_browser() -> Option<&'static str> {
    let out = Command::new("/usr/bin/defaults")
        .args([
            "read",
            "com.apple.LaunchServices/com.apple.launchservices.secure",
            "LSHandlers",
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut block_role: Option<String> = None;
    let mut block_is_https = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line == "{" {
            block_role = None;
            block_is_https = false;
        } else if let Some(rest) = line.strip_prefix("LSHandlerRoleAll = ") {
            let cleaned = rest
                .trim_end_matches(';')
                .trim()
                .trim_matches('"')
                .to_ascii_lowercase();
            block_role = Some(cleaned);
        } else if line == "LSHandlerURLScheme = https;" || line == "LSHandlerURLScheme = \"https\";" {
            block_is_https = true;
        } else if line.starts_with('}') && block_is_https {
            if let Some(ref role) = block_role {
                return match role.as_str() {
                    "com.google.chrome" => Some("chrome"),
                    "com.microsoft.edgemac" => Some("edge"),
                    "com.brave.browser" => Some("brave"),
                    "org.mozilla.firefox" => Some("firefox"),
                    "com.apple.safari" => Some("safari"),
                    "company.thebrowser.browser" => Some("arc"),
                    _ => None,
                };
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn find_macos_browser_bin(browser: &str) -> Option<PathBuf> {
    let rel = match browser {
        "chrome" => "Google Chrome.app/Contents/MacOS/Google Chrome",
        "edge" => "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
        "brave" => "Brave Browser.app/Contents/MacOS/Brave Browser",
        "firefox" => "Firefox.app/Contents/MacOS/firefox",
        _ => return None,
    };
    let sys_path = PathBuf::from("/Applications").join(rel);
    if sys_path.exists() {
        return Some(sys_path);
    }
    if let Some(home) = std::env::var_os("HOME") {
        let user_path = PathBuf::from(home).join("Applications").join(rel);
        if user_path.exists() {
            return Some(user_path);
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn activate_macos_gui_browser(bin_path: &Path) {
    let needle = bin_path.to_string_lossy();
    let Ok(out) = Command::new("/bin/ps").args(["-eo", "pid=,args="]).output() else {
        return;
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let mut target_pid: Option<u32> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let Some((pid_str, args)) = trimmed.split_once(char::is_whitespace) else {
            continue;
        };
        let args = args.trim_start();
        if args.starts_with(needle.as_ref())
            && !args.contains("--type=")
            && !args.contains("--headless")
            && !args.contains("--user-data-dir=")
        {
            if let Ok(pid) = pid_str.parse::<u32>() {
                target_pid = Some(pid);
            }
        }
    }
    if let Some(pid) = target_pid {
        let script = format!(
            "ObjC.import('AppKit'); const a = $.NSRunningApplication.runningApplicationWithProcessIdentifier({pid}); a && a.activateWithOptions(3);"
        );
        let _ = Command::new("/usr/bin/osascript")
            .args(["-l", "JavaScript", "-e", &script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

pub fn open_system_browser(url: &str, browser_id: &str) -> Result<(), String> {
    if !url.starts_with("http://127.0.0.1:") {
        return Err("only loopback URLs are allowed".to_string());
    }
    let normalized_url = if url.ends_with('/') {
        url.to_string()
    } else {
        format!("{url}/")
    };
    let browser = sanitize_browser_id(browser_id);

    #[cfg(target_os = "macos")]
    {
        // macOS 上当系统后台存在第三方工具拉起的 --headless Chrome/Edge 进程时，
        // LaunchServices (`open -b` / `open -a`) 会把 URL 错误派发到无头进程导致“无反应”。
        // 直接拉起浏览器原生可执行文件会通过默认配置目录的 SingletonSocket 精准交给真实 GUI 浏览器。
        let effective = if browser == "system" {
            resolve_macos_default_browser().unwrap_or("system")
        } else {
            browser.as_str()
        };

        if let Some(bin_path) = find_macos_browser_bin(effective) {
            if Command::new(&bin_path)
                .arg(&normalized_url)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .is_ok()
            {
                activate_macos_gui_browser(&bin_path);
                return Ok(());
            }
        }

        let target_meta: Option<(&str, &str)> = match effective {
            "chrome" => Some(("com.google.Chrome", "/Applications/Google Chrome.app")),
            "edge" => Some(("com.microsoft.edgemac", "/Applications/Microsoft Edge.app")),
            "safari" => Some(("com.apple.Safari", "/Applications/Safari.app")),
            "arc" => Some(("company.thebrowser.Browser", "/Applications/Arc.app")),
            "firefox" => Some(("org.mozilla.firefox", "/Applications/Firefox.app")),
            "brave" => Some(("com.brave.Browser", "/Applications/Brave Browser.app")),
            _ => None,
        };
        if let Some((bundle_id, app_path)) = target_meta {
            let by_bundle = Command::new("/usr/bin/open")
                .args(["-b", bundle_id, &normalized_url])
                .status();
            if by_bundle.is_ok_and(|s| s.success()) {
                return Ok(());
            }
            if Path::new(app_path).exists() {
                let by_path = Command::new("/usr/bin/open")
                    .args(["-a", app_path, &normalized_url])
                    .status();
                if by_path.is_ok_and(|s| s.success()) {
                    return Ok(());
                }
            }
        }
        Command::new("/usr/bin/open")
            .arg(&normalized_url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        if browser != "system" {
            if let Some(exe) = find_windows_browser_exe(&browser) {
                if Command::new(exe).arg(&normalized_url).spawn().is_ok() {
                    return Ok(());
                }
            }
        }
        if Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &normalized_url])
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        Command::new("cmd")
            .args(["/C", "start", "", &normalized_url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let bin = match browser.as_str() {
            "chrome" => Some("google-chrome"),
            "edge" => Some("microsoft-edge"),
            "firefox" => Some("firefox"),
            "brave" => Some("brave-browser"),
            _ => None,
        };
        if let Some(b) = bin {
            if Command::new(b).arg(&normalized_url).spawn().is_ok() {
                return Ok(());
            }
        }
        Command::new("xdg-open")
            .arg(&normalized_url)
            .spawn()
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

pub fn focus_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

pub fn minimize_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.minimize();
    }
}

/// 关闭窗口但保留后台运行：macOS 隐藏到程序坞（点程序坞图标恢复），Windows 最小化到任务栏
pub fn hide_or_minimize_main_window(app: &AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        #[cfg(target_os = "macos")]
        {
            let _ = win.hide();
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = win.minimize();
        }
    }
}

fn is_allowed_origin(origin: &str, port: u16) -> bool {
    if origin == format!("http://127.0.0.1:{port}")
        || origin == format!("http://localhost:{port}")
        || origin == "tauri://localhost"
        || origin == "http://tauri.localhost"
        || origin == "https://tauri.localhost"
    {
        return true;
    }
    #[cfg(debug_assertions)]
    {
        if origin.starts_with("http://127.0.0.1:") || origin.starts_with("http://localhost:") {
            return true;
        }
    }
    false
}

fn is_allowed_host(host: &str, port: u16) -> bool {
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

fn write_http_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
    cors_origin: Option<&str>,
    port: u16,
    head_only: bool,
) {
    let mut header = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(origin) = cors_origin {
        if is_allowed_origin(origin, port) {
            header.push_str(&format!(
                "Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Methods: GET, HEAD, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type, X-Sct-Local, X-Sct-Token\r\nVary: Origin\r\n"
            ));
        }
    }
    header.push_str("\r\n");
    let _ = stream.write_all(header.as_bytes());
    if !head_only {
        let _ = stream.write_all(body);
    }
    let _ = stream.flush();
}

struct ConnGuard(Arc<AtomicUsize>);
impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

fn read_header_line_lossy<R: BufRead>(reader: &mut R) -> Option<String> {
    let mut buf = Vec::with_capacity(256);
    let n = reader.read_until(b'\n', &mut buf).ok()?;
    if n == 0 || n > MAX_HEADER_LINE_BYTES {
        return None;
    }
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn handle_client(mut stream: TcpStream, app: AppHandle, state: LocalServerState) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
    let mut reader = match stream.try_clone() {
        Ok(s) => BufReader::new(s),
        Err(_) => return,
    };

    let request_line = match read_header_line_lossy(&mut reader) {
        Some(l) => l,
        None => return,
    };
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0];
    let raw_target = parts[1];
    let path_only = raw_target.split('?').next().unwrap_or("/");

    let mut content_length: usize = 0;
    let mut origin: Option<String> = None;
    let mut host: Option<String> = None;
    let mut has_local_header = false;
    let mut provided_token: Option<String> = None;
    let mut authorization: Option<String> = None;
    let mut mcp_session_id: Option<String> = None;
    let mut mcp_transport: Option<String> = None;

    for _ in 0..MAX_HEADERS {
        let line = match read_header_line_lossy(&mut reader) {
            Some(l) => l,
            None => return,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let key_lower = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key_lower.as_str() {
                "content-length" => content_length = val.parse::<usize>().unwrap_or(0),
                "origin" => origin = Some(val.to_string()),
                "host" => host = Some(val.to_string()),
                "x-sct-local" => has_local_header = val == "1",
                "x-sct-token" => provided_token = Some(val.to_string()),
                "authorization" => authorization = Some(val.to_string()),
                "mcp-session-id" => mcp_session_id = Some(val.to_string()),
                "x-sct-transport" => mcp_transport = Some(val.to_string()),
                _ => {}
            }
        }
    }

    let port = state.port;
    let host_ok = host.as_deref().is_some_and(|h| is_allowed_host(h, port));
    if !host_ok {
        write_http_response(&mut stream, "403 Forbidden", "text/plain", b"Forbidden Host", None, port, false);
        return;
    }

    let cors = origin.as_deref();

    // ---------------- MCP Streamable HTTP Endpoint (/mcp) ----------------
    if path_only == "/mcp" {
        let mut mcp_body = Vec::new();
        if content_length > 0 {
            if content_length > MAX_BODY_BYTES {
                write_http_response(
                    &mut stream,
                    "413 Payload Too Large",
                    "application/json; charset=utf-8",
                    br#"{"jsonrpc":"2.0","id":null,"error":{"code":-32000,"message":"payload too large"}}"#,
                    cors,
                    port,
                    false,
                );
                return;
            }
            mcp_body.resize(content_length, 0);
            if reader.read_exact(&mut mcp_body).is_err() {
                return;
            }
        }
        crate::mcp::http::handle_mcp_http_request(
            stream,
            &app,
            &state,
            crate::mcp::http::McpHttpRequest {
                method,
                origin: cors,
                authorization: authorization.as_deref(),
                session_id: mcp_session_id.as_deref(),
                transport: mcp_transport.as_deref(),
                body: &mcp_body,
            },
        );
        return;
    }

    if method == "OPTIONS" {
        write_http_response(&mut stream, "204 No Content", "text/plain", b"", cors, port, false);
        return;
    }

    if path_only.starts_with("/__sct_api/") {
        let origin_ok = cors.is_none_or(|o| is_allowed_origin(o, port));
        let token_ok = {
            #[cfg(debug_assertions)]
            {
                provided_token
                    .as_deref()
                    .is_none_or(|t| constant_time_eq(t, &state.session_token))
            }
            #[cfg(not(debug_assertions))]
            {
                provided_token
                    .as_deref()
                    .is_some_and(|t| constant_time_eq(t, &state.session_token))
            }
        };
        if !origin_ok || !has_local_header || !token_ok {
            write_http_response(
                &mut stream,
                "403 Forbidden",
                "application/json; charset=utf-8",
                br#"{"ok":false,"error":"forbidden origin or invalid local session token"}"#,
                cors,
                port,
                false,
            );
            return;
        }
    }

    let mut body = Vec::new();
    if content_length > 0 {
        if content_length > MAX_BODY_BYTES {
            write_http_response(
                &mut stream,
                "413 Payload Too Large",
                "application/json; charset=utf-8",
                br#"{"ok":false,"error":"payload too large"}"#,
                cors,
                port,
                false,
            );
            return;
        }
        body.resize(content_length, 0);
        if reader.read_exact(&mut body).is_err() {
            return;
        }
    }

    // ---------------- Local Bridge API ----------------
    if path_only == "/__sct_api/info" && method == "GET" {
        let resp = state.build_info_json();
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/data" && method == "GET" {
        let env = state.read_sync_data();
        let bytes = serde_json::to_vec(&env).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/data" && method == "POST" {
        match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(val) => match state.write_sync_data(val) {
                Ok(updated_at) => {
                    let resp = serde_json::json!({ "ok": true, "updated_at": updated_at });
                    let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                    write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
                }
                Err(e) => {
                    let resp = serde_json::json!({ "ok": false, "error": e });
                    let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                    write_http_response(&mut stream, "500 Internal Server Error", "application/json; charset=utf-8", &bytes, cors, port, false);
                }
            },
            Err(e) => {
                let resp = serde_json::json!({ "ok": false, "error": e.to_string() });
                let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                write_http_response(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &bytes, cors, port, false);
            }
        }
        return;
    }

    if path_only == "/__sct_api/prefs" && method == "POST" {
        match serde_json::from_slice::<PrefsPatch>(&body) {
            Ok(req) => match state.update_prefs(req) {
                Ok(saved) => {
                    let resp = serde_json::json!({
                        "ok": true,
                        "defaultOpenMode": saved.default_open_mode,
                        "preferredBrowser": saved.preferred_browser,
                        "closeBehavior": saved.close_behavior
                    });
                    let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                    write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
                }
                Err(e) => {
                    let resp = serde_json::json!({ "ok": false, "error": e });
                    let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                    write_http_response(&mut stream, "500 Internal Server Error", "application/json; charset=utf-8", &bytes, cors, port, false);
                }
            },
            Err(e) => {
                let resp = serde_json::json!({ "ok": false, "error": e.to_string() });
                let bytes = serde_json::to_vec(&resp).unwrap_or_default();
                write_http_response(&mut stream, "400 Bad Request", "application/json; charset=utf-8", &bytes, cors, port, false);
            }
        }
        return;
    }

    if path_only == "/__sct_api/open-browser" && method == "POST" {
        let req_browser = serde_json::from_slice::<OpenBrowserReq>(&body)
            .ok()
            .and_then(|r| r.browser_id);
        let target_browser = req_browser.unwrap_or_else(|| state.read_prefs().preferred_browser);
        let url = state.bridge_url();
        let res = open_system_browser(&url, &target_browser);
        if res.is_ok() {
            minimize_main_window(&app);
        }
        let resp = match res {
            Ok(_) => serde_json::json!({ "ok": true, "url": url, "browser": target_browser }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/focus-desktop" && method == "POST" {
        focus_main_window(&app);
        write_http_response(
            &mut stream,
            "200 OK",
            "application/json; charset=utf-8",
            br#"{"ok":true}"#,
            cors,
            port,
            false,
        );
        return;
    }

    if path_only == "/__sct_api/data-dir" && method == "GET" {
        let resp = state.get_data_dir_info();
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/data-dir/pick" && method == "POST" {
        let Some(_picker_guard) = state.try_acquire_picker() else {
            let bytes = r#"{"ok":false,"error":"系统文件夹选择窗口已打开，请先完成或取消当前选择"}"#.as_bytes();
            write_http_response(&mut stream, "409 Conflict", "application/json; charset=utf-8", bytes, cors, port, false);
            return;
        };
        let resp = match pick_folder_native() {
            Ok(Some(path_str)) => {
                state.approve_picked_dir(Path::new(&path_str));
                let inspected = inspect_data_dir(Path::new(&path_str));
                serde_json::json!({ "ok": true, "cancelled": false, "info": inspected })
            }
            Ok(None) => serde_json::json!({ "ok": true, "cancelled": true }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/data-dir/change" && method == "POST" {
        let resp = match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(v) => {
                let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("migrate");
                let target = if mode == "reset_default" {
                    state.default_data_dir.clone()
                } else {
                    match v.get("targetDir").and_then(|x| x.as_str()) {
                        Some(p) if !p.trim().is_empty() => {
                            let pb = PathBuf::from(p.trim());
                            if !state.is_dir_approved(&pb) {
                                let bytes = r#"{"ok":false,"error":"请先通过系统文件夹选择框确认目标目录"}"#.as_bytes();
                                write_http_response(&mut stream, "403 Forbidden", "application/json; charset=utf-8", bytes, cors, port, false);
                                return;
                            }
                            pb
                        }
                        _ => {
                            let bytes = br#"{"ok":false,"error":"missing targetDir"}"#;
                            write_http_response(&mut stream, "400 Bad Request", "application/json; charset=utf-8", bytes, cors, port, false);
                            return;
                        }
                    }
                };
                let effective_mode = if mode == "load_existing" { "load_existing" } else { "migrate" };
                match state.change_data_dir(target, effective_mode) {
                    Ok(res) => res,
                    Err(e) => serde_json::json!({ "ok": false, "error": e }),
                }
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/data-dir/open" && method == "POST" {
        let dir = state.current_data_dir();
        let resp = match open_path_in_os(&dir) {
            Ok(_) => serde_json::json!({ "ok": true }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/preferences" && method == "GET" {
        let val = state.read_personal_prefs();
        let bytes = serde_json::to_vec(&val).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/preferences" && method == "POST" {
        let resp = match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(val) => match state.write_personal_prefs(val) {
                Ok(updated_at) => serde_json::json!({ "ok": true, "updated_at": updated_at }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            },
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/snapshots" && method == "GET" {
        let list = state.list_disk_snapshots();
        let bytes = serde_json::to_vec(&serde_json::json!({ "ok": true, "items": list })).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/snapshots" && method == "POST" {
        let resp = match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(v) => {
                let action = v.get("action").and_then(|x| x.as_str()).unwrap_or("write");
                let kind = v.get("kind").and_then(|x| x.as_str()).unwrap_or("auto");
                let key = v.get("key").and_then(|x| x.as_str()).unwrap_or("");
                if action == "delete" {
                    match state.delete_disk_snapshot(kind, key) {
                        Ok(_) => serde_json::json!({ "ok": true }),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }),
                    }
                } else {
                    let shape = v.get("shape").cloned().unwrap_or(serde_json::Value::Null);
                    match state.write_disk_snapshot(kind, key, shape) {
                        Ok(_) => serde_json::json!({ "ok": true }),
                        Err(e) => serde_json::json!({ "ok": false, "error": e }),
                    }
                }
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    if path_only == "/__sct_api/protected-snapshot" && method == "POST" {
        let resp = match serde_json::from_slice::<serde_json::Value>(&body) {
            Ok(v) => {
                let filename = v.get("filename").and_then(|x| x.as_str()).unwrap_or("pre-update.sctpack");
                let base64_bytes = v.get("base64").and_then(|x| x.as_str()).unwrap_or("");
                match state.save_protected_snapshot(filename, base64_bytes) {
                    Ok(saved) => serde_json::json!({ "ok": true, "path": saved }),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }),
                }
            }
            Err(e) => serde_json::json!({ "ok": false, "error": e.to_string() }),
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    // ---------------- MCP Management & AppLock Sync API ----------------
    if path_only.starts_with("/__sct_api/mcp/") || path_only == "/__sct_api/applock" {
        let resp = handle_mcp_manage_http(&app, &state, raw_target, path_only, method, &body);
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    // ---------------- Native Export Save Dialog & Reveal API ----------------
    if path_only.starts_with("/__sct_api/export/") {
        let resp = handle_export_http(&state, path_only, method, &body);
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    // ---------------- Archive Cabinet Filesystem API ----------------
    if path_only.starts_with("/__sct_api/archive/") {
        let resp: serde_json::Value = handle_archive_http(&state, path_only, method, &body);
        let bytes = serde_json::to_vec(&resp).unwrap_or_default();
        write_http_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes, cors, port, false);
        return;
    }

    // ---------------- Static Embedded Frontend Assets ----------------
    if method != "GET" && method != "HEAD" {
        write_http_response(&mut stream, "405 Method Not Allowed", "text/plain", b"Method Not Allowed", cors, port, false);
        return;
    }
    let head_only = method == "HEAD";

    let rel = path_only.trim_start_matches('/');
    if rel.contains("..") {
        write_http_response(&mut stream, "400 Bad Request", "text/plain", b"Invalid Path", cors, port, head_only);
        return;
    }

    let lookup = if rel.is_empty() { "index.html" } else { rel };
    let resolver = app.asset_resolver();
    let asset = resolver
        .get(lookup.to_string())
        .or_else(|| resolver.get("index.html".to_string()));

    if let Some(a) = asset {
        if a.mime_type.starts_with("text/html") {
            let injected = inject_token_meta(&a.bytes, &state.session_token);
            write_http_response(&mut stream, "200 OK", &a.mime_type, &injected, cors, port, head_only);
        } else {
            write_http_response(&mut stream, "200 OK", &a.mime_type, &a.bytes, cors, port, head_only);
        }
    } else {
        let fallback = b"<!doctype html><html><meta charset='utf-8'><body><h3>SanChiTai Local Bridge Ready</h3><p>Dev mode: please open http://localhost:9527/</p></body></html>";
        write_http_response(&mut stream, "200 OK", "text/html; charset=utf-8", fallback, cors, port, head_only);
    }
}

fn handle_export_http(
    state: &LocalServerState,
    path_only: &str,
    method: &str,
    body: &[u8],
) -> serde_json::Value {
    if method != "POST" {
        return serde_json::json!({ "ok": false, "error": "method not allowed" });
    }
    let parsed: serde_json::Value = if body.is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_slice(body) {
            Ok(v) => v,
            Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }),
        }
    };

    if path_only == "/__sct_api/export/pick-file" {
        let Some(_picker_guard) = state.try_acquire_picker() else {
            return serde_json::json!({
                "ok": false,
                "busy": true,
                "error": "系统文件保存窗口已打开，请先完成或取消当前选择"
            });
        };
        let suggested = parsed
            .get("suggestedName")
            .and_then(|v| v.as_str())
            .unwrap_or("export");
        let prompt = parsed.get("prompt").and_then(|v| v.as_str());
        let filters: Vec<ExportFileFilter> = parsed
            .get("filters")
            .cloned()
            .and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default();
        let default_dir = state.last_export_dir_if_exists();
        return match pick_save_file_native(suggested, &filters, prompt, default_dir.as_deref()) {
            Ok(Some(path)) => {
                let clean = strip_windows_verbatim(&path);
                let file_name = clean
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| sanitize_export_filename(suggested));
                let path_str = clean.to_string_lossy().to_string();
                let token = state.register_export_save_path(clean);
                serde_json::json!({
                    "ok": true,
                    "cancelled": false,
                    "token": token,
                    "path": path_str,
                    "fileName": file_name
                })
            }
            Ok(None) => serde_json::json!({ "ok": true, "cancelled": true }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
    }

    if path_only == "/__sct_api/export/write-file" {
        let token = parsed.get("token").and_then(|v| v.as_str()).unwrap_or("");
        let base64 = parsed.get("base64").and_then(|v| v.as_str()).unwrap_or("");
        return match state.write_approved_export_file(token, base64) {
            Ok((path, file_name)) => serde_json::json!({
                "ok": true,
                "path": path.to_string_lossy().to_string(),
                "fileName": file_name
            }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
    }

    if path_only == "/__sct_api/export/pick-dir" {
        let Some(_picker_guard) = state.try_acquire_picker() else {
            return serde_json::json!({
                "ok": false,
                "busy": true,
                "error": "系统文件夹选择窗口已打开，请先完成或取消当前选择"
            });
        };
        let prompt = parsed
            .get("prompt")
            .and_then(|v| v.as_str())
            .unwrap_or("选择导出保存文件夹");
        let default_dir = state.last_export_dir_if_exists();
        return match pick_folder_native_in_dir(prompt, default_dir.as_deref()) {
            Ok(Some(dir_str)) => {
                let dir_path = PathBuf::from(&dir_str);
                let dir_name = dir_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| dir_str.clone());
                let token = state.register_export_dir(dir_path);
                serde_json::json!({
                    "ok": true,
                    "cancelled": false,
                    "token": token,
                    "dirPath": dir_str,
                    "dirName": dir_name
                })
            }
            Ok(None) => serde_json::json!({ "ok": true, "cancelled": true }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
    }

    if path_only == "/__sct_api/export/write-dir-file" {
        let token = parsed.get("token").and_then(|v| v.as_str()).unwrap_or("");
        let file_name = parsed.get("fileName").and_then(|v| v.as_str()).unwrap_or("");
        let base64 = parsed.get("base64").and_then(|v| v.as_str()).unwrap_or("");
        return match state.write_approved_export_file_in_dir(token, file_name, base64) {
            Ok((path, saved_name)) => serde_json::json!({
                "ok": true,
                "path": path.to_string_lossy().to_string(),
                "fileName": saved_name
            }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
    }

    if path_only == "/__sct_api/export/release-dir" {
        let token = parsed.get("token").and_then(|v| v.as_str()).unwrap_or("");
        state.release_export_dir(token);
        return serde_json::json!({ "ok": true });
    }

    if path_only == "/__sct_api/export/reveal" {
        let path = parsed.get("path").and_then(|v| v.as_str()).unwrap_or("");
        return match state.reveal_exported_path(path) {
            Ok(()) => serde_json::json!({ "ok": true }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
    }

    serde_json::json!({ "ok": false, "error": "unknown export endpoint" })
}

fn handle_archive_http(
    state: &LocalServerState,
    path_only: &str,
    method: &str,
    body: &[u8],
) -> serde_json::Value {
    let parse_json = || -> Result<serde_json::Value, String> {
        if body.is_empty() {
            Ok(serde_json::json!({}))
        } else {
            serde_json::from_slice::<serde_json::Value>(body).map_err(|e| e.to_string())
        }
    };

    if path_only == "/__sct_api/archive/info" && method == "GET" {
        return state.get_archive_info();
    }

    if path_only == "/__sct_api/archive/trash" && method == "GET" {
        let (root, _) = state.current_archive_dir();
        return match crate::archive_fs::list_trash(&root) {
            Ok(items) => serde_json::json!({ "ok": true, "items": items }),
            Err(e) => serde_json::json!({ "ok": false, "error": e }),
        };
    }

    if method != "POST" {
        return serde_json::json!({ "ok": false, "error": "method not allowed" });
    }

    let v = match parse_json() {
        Ok(val) => val,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }),
    };

    let (root, _) = state.current_archive_dir();

    match path_only {
        "/__sct_api/archive/pick-root" => {
            let Some(_picker_guard) = state.try_acquire_picker() else {
                return serde_json::json!({ "ok": false, "error": "系统文件夹选择窗口已打开，请先完成或取消当前选择" });
            };
            match pick_folder_native_with_prompt("选择三尺台档案柜存储目录") {
                Ok(Some(path_str)) => {
                    state.approve_picked_dir(Path::new(&path_str));
                    serde_json::json!({ "ok": true, "cancelled": false, "path": path_str })
                }
                Ok(None) => serde_json::json!({ "ok": true, "cancelled": true }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/set-root" => {
            let mode = v.get("mode").and_then(|x| x.as_str()).unwrap_or("set");
            let migrate = v.get("migrate").and_then(|x| x.as_bool()).unwrap_or(false);
            let target = v
                .get("targetDir")
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(PathBuf::from);
            if mode != "reset_default" {
                let Some(ref pb) = target else {
                    return serde_json::json!({ "ok": false, "error": "目标目录不能为空" });
                };
                if !state.is_dir_approved(pb) {
                    return serde_json::json!({ "ok": false, "error": "请先通过系统文件夹选择框确认档案柜目录" });
                }
            }
            match state.set_archive_root(target, mode, migrate) {
                Ok(info) => info,
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/list" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            let show_hidden = v.get("showHidden").and_then(|x| x.as_bool()).unwrap_or(false);
            match crate::archive_fs::list_dir(&root, rel, show_hidden) {
                Ok(entries) => serde_json::json!({ "ok": true, "relPath": rel, "entries": entries }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/tree" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            let max_depth = v.get("maxDepth").and_then(|x| x.as_u64()).unwrap_or(4) as usize;
            let show_hidden = v.get("showHidden").and_then(|x| x.as_bool()).unwrap_or(false);
            match crate::archive_fs::get_tree(&root, rel, max_depth, show_hidden) {
                Ok(nodes) => serde_json::json!({ "ok": true, "nodes": nodes }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/search" => {
            let query = v.get("query").and_then(|x| x.as_str()).unwrap_or("");
            let scope = v.get("scopeRelPath").and_then(|x| x.as_str()).unwrap_or("");
            let limit = v.get("limit").and_then(|x| x.as_u64()).unwrap_or(100) as usize;
            let show_hidden = v.get("showHidden").and_then(|x| x.as_bool()).unwrap_or(false);
            match crate::archive_fs::search_entries(&root, query, scope, limit, show_hidden) {
                Ok(entries) => serde_json::json!({ "ok": true, "entries": entries }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/recent" => {
            let limit = v.get("limit").and_then(|x| x.as_u64()).unwrap_or(30) as usize;
            let show_hidden = v.get("showHidden").and_then(|x| x.as_bool()).unwrap_or(false);
            match crate::archive_fs::list_recent_files(&root, limit, show_hidden) {
                Ok(entries) => serde_json::json!({ "ok": true, "entries": entries }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/mkdir" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            match crate::archive_fs::create_dir(&root, rel) {
                Ok(entry) => serde_json::json!({ "ok": true, "entry": entry }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/write" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            let base64 = v.get("base64").and_then(|x| x.as_str()).unwrap_or("");
            let conflict_mode = v.get("conflictMode").and_then(|x| x.as_str()).unwrap_or("rename");
            match crate::archive_fs::write_file_base64(&root, rel, base64, conflict_mode) {
                Ok(entry) => serde_json::json!({ "ok": true, "entry": entry }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/read" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            let max_bytes = v.get("maxBytes").and_then(|x| x.as_u64());
            match crate::archive_fs::read_file_preview(&root, rel, max_bytes) {
                Ok(res) => res,
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/rename" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            let new_name = v.get("newName").and_then(|x| x.as_str()).unwrap_or("");
            match crate::archive_fs::rename_item(&root, rel, new_name) {
                Ok(res) => res,
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/move" => {
            let src_paths: Vec<String> = v
                .get("srcRelPaths")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| it.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            let dest_dir = v.get("destDirRelPath").and_then(|x| x.as_str()).unwrap_or("");
            match crate::archive_fs::move_items(&root, &src_paths, dest_dir) {
                Ok(moved) => serde_json::json!({ "ok": true, "moved": moved }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/trash" => {
            let rel_paths: Vec<String> = v
                .get("relPaths")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| it.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            match crate::archive_fs::trash_items(&root, &rel_paths) {
                Ok(items) => serde_json::json!({ "ok": true, "items": items }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/trash/restore" => {
            let ids: Vec<String> = v
                .get("ids")
                .and_then(|x| x.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|it| it.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            match crate::archive_fs::restore_trash_items(&root, &ids) {
                Ok(restored) => serde_json::json!({ "ok": true, "restored": restored }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/trash/empty" => {
            let ids: Option<Vec<String>> = v.get("ids").and_then(|x| x.as_array()).map(|arr| {
                arr.iter()
                    .filter_map(|it| it.as_str().map(String::from))
                    .collect()
            });
            match crate::archive_fs::empty_trash(&root, ids.as_deref()) {
                Ok(removed) => serde_json::json!({ "ok": true, "removed": removed }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/open" => {
            let rel = v.get("relPath").and_then(|x| x.as_str()).unwrap_or("");
            let reveal = v.get("reveal").and_then(|x| x.as_bool()).unwrap_or(false);
            match crate::archive_fs::open_or_reveal_in_os(&root, rel, reveal) {
                Ok(()) => serde_json::json!({ "ok": true }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/archive/import-native" => {
            let Some(_picker_guard) = state.try_acquire_picker() else {
                return serde_json::json!({ "ok": false, "error": "系统文件选择窗口已打开，请先完成或取消当前选择" });
            };
            let dest = v.get("destDirRelPath").and_then(|x| x.as_str()).unwrap_or("");
            match crate::archive_fs::import_native_files(&root, dest) {
                Ok(entries) => serde_json::json!({ "ok": true, "entries": entries }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        _ => serde_json::json!({ "ok": false, "error": "unknown archive api endpoint" }),
    }
}

fn parse_query_usize(raw_target: &str, key: &str) -> Option<usize> {
    let query = raw_target.split_once('?')?.1;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return v.parse::<usize>().ok();
            }
        }
    }
    None
}

fn handle_mcp_manage_http(
    app: &AppHandle,
    state: &LocalServerState,
    raw_target: &str,
    path_only: &str,
    method: &str,
    body: &[u8],
) -> serde_json::Value {
    use tauri::Emitter;
    let data_dir = state.current_data_dir();

    if path_only == "/__sct_api/mcp/status" && method == "GET" {
        return crate::mcp::http::build_mcp_status_json(state);
    }

    if path_only == "/__sct_api/mcp/audit" && method == "GET" {
        let limit = parse_query_usize(raw_target, "limit").unwrap_or(120).clamp(1, 300);
        let entries = crate::mcp::audit::read_audit_entries(&data_dir, limit);
        return serde_json::json!({ "ok": true, "entries": entries });
    }

    if method != "POST" {
        return serde_json::json!({ "ok": false, "error": "method not allowed" });
    }

    let v = if body.is_empty() {
        serde_json::json!({})
    } else {
        match serde_json::from_slice::<serde_json::Value>(body) {
            Ok(val) => val,
            Err(e) => return serde_json::json!({ "ok": false, "error": e.to_string() }),
        }
    };

    match path_only {
        "/__sct_api/mcp/config" => {
            let patch = serde_json::from_value::<crate::mcp::config::McpConfigPatch>(v).unwrap_or_default();
            let _guard = state.io_lock.lock().ok();
            match crate::mcp::config::apply_mcp_config_patch(&data_dir, patch) {
                Ok(saved) => {
                    drop(_guard);
                    if !saved.enabled {
                        state.mcp_sse_hub.disconnect_all();
                    } else {
                        state.mcp_sse_hub.broadcast_tools_list_changed();
                    }
                    let status = crate::mcp::http::build_mcp_status_json(state);
                    let _ = app.emit("sct-mcp-event", serde_json::json!({ "kind": "config", "status": status }));
                    status
                }
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/mcp/rotate-token" => {
            let _guard = state.io_lock.lock().ok();
            match crate::mcp::config::rotate_mcp_token(&data_dir) {
                Ok(_) => {
                    drop(_guard);
                    state.mcp_sse_hub.disconnect_all();
                    let status = crate::mcp::http::build_mcp_status_json(state);
                    let _ = app.emit("sct-mcp-event", serde_json::json!({ "kind": "config", "status": status }));
                    status
                }
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/mcp/audit/clear" => {
            let _guard = state.io_lock.lock().ok();
            match crate::mcp::audit::clear_audit_entries(&data_dir) {
                Ok(()) => serde_json::json!({ "ok": true }),
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/mcp/rollback" => {
            let key = v.get("snapshotKey").and_then(|x| x.as_str()).unwrap_or("");
            let _guard = state.io_lock.lock().ok();
            match crate::mcp::audit::restore_sync_data_from_snapshot(&data_dir, key) {
                Ok(updated_at) => {
                    let _ = app.emit(
                        "sct-sync-updated",
                        serde_json::json!({ "updatedAt": updated_at, "source": "mcp-rollback" }),
                    );
                    serde_json::json!({ "ok": true, "updatedAt": updated_at })
                }
                Err(e) => serde_json::json!({ "ok": false, "error": e }),
            }
        }
        "/__sct_api/applock" => {
            let enabled = v.get("enabled").and_then(|x| x.as_bool()).unwrap_or(false);
            let locked = v.get("locked").and_then(|x| x.as_bool()).unwrap_or(false);
            let explicit_disable = v.get("explicitDisable").and_then(|x| x.as_bool()).unwrap_or(false);
            let applied = state.set_app_lock_state(enabled, locked, explicit_disable);
            let status = crate::mcp::http::build_mcp_status_json(state);
            if applied {
                let _ = app.emit("sct-mcp-event", serde_json::json!({ "kind": "config", "status": status }));
            }
            status
        }
        _ => serde_json::json!({ "ok": false, "error": "unknown mcp api endpoint" }),
    }
}

pub fn start_local_server(app: AppHandle) -> Result<LocalServerState, String> {
    let listener = TcpListener::bind(("127.0.0.1", DEFAULT_PORT))
        .or_else(|_| TcpListener::bind(("127.0.0.1", 0)))
        .map_err(|e| format!("failed to bind loopback port: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| e.to_string())?
        .port();

    let default_data_dir = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| PathBuf::from(".sanchitai-data"));
    let _ = fs::create_dir_all(&default_data_dir);

    let active_data_dir = fs::read_to_string(default_data_dir.join("data-dir.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<DataDirPointer>(&s).ok())
        .map(|p| PathBuf::from(p.custom_dir))
        .filter(|p| p.exists() || fs::create_dir_all(p).is_ok())
        .unwrap_or_else(|| default_data_dir.clone());
    let _ = fs::create_dir_all(&active_data_dir);

    let active_archive_dir = fs::read_to_string(default_data_dir.join("archive-dir.json"))
        .ok()
        .and_then(|s| serde_json::from_str::<DataDirPointer>(&s).ok())
        .map(|p| PathBuf::from(p.custom_dir))
        .filter(|p| p.exists() || fs::create_dir_all(p).is_ok());

    let initial_mcp_cfg = crate::mcp::config::read_mcp_config(&active_data_dir);
    let state = LocalServerState {
        port,
        session_token: generate_session_token(),
        default_data_dir,
        data_dir: Arc::new(RwLock::new(active_data_dir)),
        archive_dir: Arc::new(RwLock::new(active_archive_dir)),
        approved_dirs: Arc::new(Mutex::new(HashSet::new())),
        approved_save_files: Arc::new(Mutex::new(HashMap::new())),
        approved_export_dirs: Arc::new(Mutex::new(HashMap::new())),
        recent_exported_paths: Arc::new(Mutex::new(HashSet::new())),
        last_export_dir: Arc::new(RwLock::new(None)),
        picker_busy: Arc::new(AtomicBool::new(false)),
        io_lock: Arc::new(Mutex::new(())),
        mcp_sse_hub: crate::mcp::http::McpSseHub::default(),
        app_lock_locked: Arc::new(AtomicBool::new(initial_mcp_cfg.app_lock_enabled)),
    };
    state.refresh_runtime_beacon();

    let bg_state = state.clone();
    let active_conns = Arc::new(AtomicUsize::new(0));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            if active_conns.load(Ordering::Relaxed) >= MAX_CONCURRENT_CONNS {
                write_http_response(
                    &mut stream,
                    "503 Service Unavailable",
                    "text/plain",
                    b"Busy",
                    None,
                    port,
                    false,
                );
                continue;
            }
            active_conns.fetch_add(1, Ordering::Relaxed);
            let guard = ConnGuard(Arc::clone(&active_conns));
            let app_clone = app.clone();
            let st_clone = bg_state.clone();
            std::thread::spawn(move || {
                let _g = guard;
                handle_client(stream, app_clone, st_clone);
            });
        }
    });

    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_and_origin_validation() {
        assert!(is_allowed_host("127.0.0.1:19527", 19527));
        assert!(is_allowed_host("localhost:19527", 19527));
        assert!(!is_allowed_host("127.0.0.1:8080", 19527));
        assert!(!is_allowed_host("evil.com", 19527));

        assert!(is_allowed_origin("http://127.0.0.1:19527", 19527));
        assert!(is_allowed_origin("http://localhost:19527", 19527));
        assert!(is_allowed_origin("tauri://localhost", 19527));
        assert!(is_allowed_origin("http://tauri.localhost", 19527));
        assert!(is_allowed_origin("https://tauri.localhost", 19527));
        assert!(!is_allowed_origin("https://evil.example", 19527));
        assert!(constant_time_eq("abc123", "abc123"));
        assert!(!constant_time_eq("abc123", "abc124"));
        assert!(!constant_time_eq("abc123", "abc12"));
    }

    #[test]
    fn strip_windows_verbatim_preserves_volume_guid() {
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\C:\Users\test\archives")),
            PathBuf::from(r"C:\Users\test\archives")
        );
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\UNC\server\share\doc.pdf")),
            PathBuf::from(r"\\server\share\doc.pdf")
        );
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\unc\server\share\doc.pdf")),
            PathBuf::from(r"\\server\share\doc.pdf")
        );
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\Volume{1234-5678}\file.pdf")),
            PathBuf::from(r"\\?\Volume{1234-5678}\file.pdf")
        );
    }

    #[test]
    fn inject_token_meta_inserts_before_head_close() {
        let html = b"<html><head><title>SCT</title></head><body></body></html>";
        let out = String::from_utf8(inject_token_meta(html, "tok999")).unwrap();
        assert!(out.contains(r#"<meta name="sct-local-token" content="tok999" /></head>"#));
    }

    #[test]
    fn set_archive_root_same_canonical_path_does_not_truncate() {
        let base = std::env::temp_dir().join(format!(
            "sct-local-server-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&base);
        let arch = base.join("archives");
        fs::create_dir_all(&arch).unwrap();
        let sample = arch.join("important.txt");
        fs::write(&sample, b"do not truncate me").unwrap();

        let state = LocalServerState {
            port: 19527,
            session_token: "test-token".to_string(),
            default_data_dir: base.clone(),
            data_dir: Arc::new(RwLock::new(base.clone())),
            archive_dir: Arc::new(RwLock::new(Some(arch.clone()))),
            approved_dirs: Arc::new(Mutex::new(HashSet::new())),
            approved_save_files: Arc::new(Mutex::new(HashMap::new())),
            approved_export_dirs: Arc::new(Mutex::new(HashMap::new())),
            recent_exported_paths: Arc::new(Mutex::new(HashSet::new())),
            last_export_dir: Arc::new(RwLock::new(None)),
            picker_busy: Arc::new(AtomicBool::new(false)),
            io_lock: Arc::new(Mutex::new(())),
            mcp_sse_hub: crate::mcp::http::McpSseHub::default(),
            app_lock_locked: Arc::new(AtomicBool::new(false)),
        };

        // Pass an equivalent non-canonical path with "./"
        let equiv = arch.join(".");
        state.set_archive_root(Some(equiv), "set", true).expect("set root");
        assert_eq!(fs::read(&sample).unwrap(), b"do not truncate me");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn native_export_tokens_filename_sanitization_and_reveal_whitelist() {
        assert_eq!(sanitize_export_filename("正常文件.xlsx"), "正常文件.xlsx");
        assert_eq!(sanitize_export_filename("../../etc/passwd"), "....etcpasswd");
        assert_eq!(sanitize_export_filename("CON.txt"), "_CON.txt");
        assert_eq!(sanitize_export_filename("   ...  "), "export");

        let filters = vec![ExportFileFilter {
            description: "Excel".to_string(),
            extensions: vec![".XLSX".to_string()],
        }];
        assert_eq!(extract_default_ext("foo.csv", &filters), "xlsx");
        assert_eq!(extract_default_ext("foo.sctpack", &[]), "sctpack");
        assert_eq!(
            build_windows_save_filter(&filters, "xlsx"),
            "Excel (*.xlsx)|*.xlsx|所有文件 (*.*)|*.*"
        );
        assert_eq!(
            build_windows_save_filter(&[], "sctpack"),
            "SCTPACK 文件 (*.sctpack)|*.sctpack|所有文件 (*.*)|*.*"
        );

        let base = std::env::temp_dir().join(format!(
            "sct-export-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();

        let state = LocalServerState {
            port: 19527,
            session_token: "test-token".to_string(),
            default_data_dir: base.clone(),
            data_dir: Arc::new(RwLock::new(base.clone())),
            archive_dir: Arc::new(RwLock::new(None)),
            approved_dirs: Arc::new(Mutex::new(HashSet::new())),
            approved_save_files: Arc::new(Mutex::new(HashMap::new())),
            approved_export_dirs: Arc::new(Mutex::new(HashMap::new())),
            recent_exported_paths: Arc::new(Mutex::new(HashSet::new())),
            last_export_dir: Arc::new(RwLock::new(None)),
            picker_busy: Arc::new(AtomicBool::new(false)),
            io_lock: Arc::new(Mutex::new(())),
            mcp_sse_hub: crate::mcp::http::McpSseHub::default(),
            app_lock_locked: Arc::new(AtomicBool::new(false)),
        };

        // 1. Single-file save token is one-time-use and remembers last_export_dir
        let target_file = base.join("out").join("report.txt");
        let tok = state.register_export_save_path(target_file.clone());
        let b64 = "aGVsbG8="; // "hello"
        let (saved_path, saved_name) = state.write_approved_export_file(&tok, b64).expect("write ok");
        assert_eq!(saved_name, "report.txt");
        assert_eq!(fs::read(&saved_path).unwrap(), b"hello");
        assert_eq!(state.last_export_dir_if_exists(), Some(base.join("out")));
        // Token cannot be reused
        assert!(state.write_approved_export_file(&tok, b64).is_err());

        // 2. Directory export token writes multiple files inside dir and rejects after release
        let batch_dir = base.join("batch");
        fs::create_dir_all(&batch_dir).unwrap();
        let dtok = state.register_export_dir(batch_dir.clone());
        let (p1, n1) = state
            .write_approved_export_file_in_dir(&dtok, "../escape/cover.png", b64)
            .expect("batch write");
        assert_eq!(p1.parent(), Some(batch_dir.as_path()));
        assert_eq!(n1, "..escapecover.png");
        assert_eq!(fs::read(&p1).unwrap(), b"hello");
        state.release_export_dir(&dtok);
        assert!(state.write_approved_export_file_in_dir(&dtok, "inner.png", b64).is_err());

        // 3. Unapproved path cannot be revealed via reveal_exported_path
        let unapproved = base.join("secret.txt");
        fs::write(&unapproved, b"secret").unwrap();
        assert!(state.reveal_exported_path(&unapproved.to_string_lossy()).is_err());

        let _ = fs::remove_dir_all(&base);
    }
}
