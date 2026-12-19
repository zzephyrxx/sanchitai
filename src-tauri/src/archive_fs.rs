use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::Command;
#[cfg(target_os = "macos")]
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::local_server::{
    atomic_write_file, copy_dir_recursive, decode_base64, open_path_in_os, strip_windows_verbatim,
};

const TRASH_DIR_NAME: &str = ".sct-trash";
const TRASH_INDEX_NAME: &str = "index.json";
const DEFAULT_PREVIEW_MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_TEXT_PREVIEW_BYTES: u64 = 2 * 1024 * 1024;
const MAX_WRITE_BYTES: usize = 64 * 1024 * 1024;
const MAX_SCAN_VISITS: usize = 5000;
const MAX_SEARCH_DEPTH: usize = 10;

static TRASH_SEQ: AtomicU64 = AtomicU64::new(1);
static TRASH_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn trash_mutex() -> &'static Mutex<()> {
    TRASH_LOCK.get_or_init(|| Mutex::new(()))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub ext: String,
    pub mime: String,
    pub modified_at: u64,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child_count: Option<usize>,
    #[serde(default)]
    pub is_hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveTreeNode {
    pub name: String,
    pub rel_path: String,
    pub has_children: bool,
    pub children: Vec<ArchiveTreeNode>,
    #[serde(default)]
    pub is_hidden: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashEntry {
    pub id: String,
    pub name: String,
    pub original_rel_path: String,
    pub is_dir: bool,
    pub size: u64,
    pub deleted_at: u64,
    pub trash_entry_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveOutcome {
    pub from: String,
    pub to: String,
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn sys_time_to_millis(t: std::io::Result<SystemTime>) -> u64 {
    t.ok()
        .and_then(|st| st.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn is_always_hidden(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower == TRASH_DIR_NAME || lower.starts_with(".sct-")
}

fn is_user_hidden(name: &str) -> bool {
    name.starts_with('.') || matches!(name, "Thumbs.db" | "desktop.ini" | "Desktop.ini")
}

fn is_entry_hidden(name: &str, path: &Path) -> bool {
    if is_user_hidden(name) {
        return true;
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        if let Ok(meta) = fs::symlink_metadata(path) {
            const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
            return (meta.file_attributes() & FILE_ATTRIBUTE_HIDDEN) != 0;
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = path;
    false
}

fn should_skip_entry(name: &str, path: &Path, show_hidden: bool) -> bool {
    is_always_hidden(name) || (!show_hidden && is_entry_hidden(name, path))
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
    matches!(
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
    )
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = u32::from(chunk[0]);
        let b1 = if chunk.len() > 1 { u32::from(chunk[1]) } else { 0 };
        let b2 = if chunk.len() > 2 { u32::from(chunk[2]) } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn validate_segment(seg: &str) -> Result<String, String> {
    let trimmed = seg.trim();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return Err("名称不能为空或为保留目录名".to_string());
    }
    if is_always_hidden(trimmed) {
        return Err("不能使用系统保留名称".to_string());
    }
    if trimmed.chars().any(|c| {
        (c as u32) < 32
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return Err("名称不能包含 / \\ : * ? \" < > | 或控制字符".to_string());
    }
    let clean = trimmed.trim_end_matches(['.', ' ']);
    if clean.is_empty() {
        return Err("名称不能仅由点号或空格组成".to_string());
    }
    if is_always_hidden(clean) {
        return Err("不能使用系统保留名称".to_string());
    }
    if is_windows_reserved_name(clean) {
        return Err("名称不能使用 Windows 系统保留设备名 (CON/PRN/AUX/NUL/COM/LPT)".to_string());
    }
    Ok(clean.to_string())
}

/// 查找既有磁盘条目时的路径段校验：不静默裁切首尾空格/尾点，同时严格禁止越界、控制字符与 `.sct-*` 系统目录
fn validate_lookup_segment(seg: &str) -> Result<String, String> {
    if seg.is_empty() || seg == "." || seg == ".." || seg.trim().is_empty() {
        return Err("名称不能为空或为保留目录名".to_string());
    }
    if is_always_hidden(seg) || is_always_hidden(seg.trim()) {
        return Err("不能访问系统保留目录或文件".to_string());
    }
    if seg.chars().any(|c| {
        (c as u32) < 32
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
    }) {
        return Err("路径包含非法字符".to_string());
    }
    let clean = seg.trim().trim_end_matches(['.', ' ']);
    if clean.is_empty() || is_windows_reserved_name(clean) {
        return Err("路径包含非法或系统保留名称".to_string());
    }
    Ok(seg.to_string())
}

fn sanitize_filename_segment(raw: &str) -> String {
    let filtered: String = raw
        .chars()
        .filter(|c| (*c as u32) >= 32)
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '·'
            } else {
                c
            }
        })
        .collect();
    let trimmed = filtered.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        "未命名".to_string()
    } else if is_windows_reserved_name(trimmed) || is_always_hidden(trimmed) {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

fn truncate_utf8_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = max_bytes;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn path_has_reserved_sct_component(root_canon: &Path, candidate: &Path) -> bool {
    let rel = candidate.strip_prefix(root_canon).unwrap_or(candidate);
    rel.components().any(|c| match c {
        Component::Normal(os) => is_always_hidden(&os.to_string_lossy()),
        _ => false,
    })
}

/// 解析并校验相对路径（用于查找既有路径：严格限定在 root 目录内，禁止路径穿越与 `.sct-*`）
pub fn parse_rel_segments(rel_path: &str) -> Result<Vec<String>, String> {
    let normalized = rel_path.replace('\\', "/");
    let trimmed_outer = normalized.trim();
    if trimmed_outer.is_empty() || trimmed_outer == "/" {
        return Ok(Vec::new());
    }
    if normalized.starts_with('/') {
        return Err("不允许绝对路径".to_string());
    }
    let mut segments = Vec::new();
    for raw_seg in normalized.split('/') {
        if raw_seg.is_empty() {
            continue;
        }
        let valid = validate_lookup_segment(raw_seg)?;
        segments.push(valid);
    }
    Ok(segments)
}

/// 解析新建/写入相对路径（对每段执行新建文件名规则清洗与校验）
fn parse_new_rel_segments(rel_path: &str) -> Result<Vec<String>, String> {
    let normalized = rel_path.trim().replace('\\', "/");
    if normalized.is_empty() || normalized == "/" {
        return Ok(Vec::new());
    }
    if normalized.starts_with('/') {
        return Err("不允许绝对路径".to_string());
    }
    let mut segments = Vec::new();
    for raw_seg in normalized.split('/') {
        if raw_seg.is_empty() {
            continue;
        }
        let valid = validate_segment(raw_seg)?;
        segments.push(valid);
    }
    Ok(segments)
}

fn segments_to_rel(segments: &[String]) -> String {
    segments.join("/")
}

fn path_to_rel(root: &Path, target: &Path) -> String {
    let stripped = target.strip_prefix(root).unwrap_or(target);
    stripped
        .components()
        .filter_map(|c| match c {
            Component::Normal(os) => Some(os.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn ensure_root_canon(root: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|e| format!("无法初始化档案根目录: {e}"))?;
    fs::canonicalize(root).map_err(|e| format!("无法解析档案根目录: {e}"))
}

fn resolve_existing_safe(root: &Path, rel_path: &str) -> Result<(PathBuf, PathBuf), String> {
    let root_canon = ensure_root_canon(root)?;
    let segments = parse_rel_segments(rel_path)?;
    let mut full = root_canon.clone();
    for seg in &segments {
        full.push(seg);
    }
    if !full.exists() {
        return Err(format!("路径不存在: {rel_path}"));
    }
    let target_canon = fs::canonicalize(&full).map_err(|e| format!("无法访问目标路径: {e}"))?;
    if !target_canon.starts_with(&root_canon) || path_has_reserved_sct_component(&root_canon, &target_canon) {
        return Err("安全拦截：目标路径超出档案根目录范围".to_string());
    }
    Ok((root_canon, target_canon))
}

/// 保留末尾符号链接本身（不解引用最终条目），供重命名/移动/移入回收站安全操作
fn resolve_link_safe(root: &Path, rel_path: &str) -> Result<(PathBuf, PathBuf), String> {
    let root_canon = ensure_root_canon(root)?;
    let segments = parse_rel_segments(rel_path)?;
    if segments.is_empty() {
        return Ok((root_canon.clone(), root_canon));
    }
    let mut parent = root_canon.clone();
    for seg in &segments[..segments.len() - 1] {
        parent.push(seg);
    }
    let parent_canon = fs::canonicalize(&parent).map_err(|_| format!("路径不存在: {rel_path}"))?;
    if !parent_canon.starts_with(&root_canon) || path_has_reserved_sct_component(&root_canon, &parent_canon) {
        return Err("安全拦截：目标路径超出档案根目录范围".to_string());
    }
    let last_seg = &segments[segments.len() - 1];
    let target = parent_canon.join(last_seg);
    let meta = fs::symlink_metadata(&target).map_err(|_| format!("路径不存在: {rel_path}"))?;
    if !meta.file_type().is_symlink() {
        let canon = fs::canonicalize(&target).map_err(|e| format!("无法访问目标路径: {e}"))?;
        if !canon.starts_with(&root_canon) || path_has_reserved_sct_component(&root_canon, &canon) {
            return Err("安全拦截：目标路径超出档案根目录范围".to_string());
        }
        return Ok((root_canon, canon));
    }
    Ok((root_canon, target))
}

fn resolve_target_safe(root: &Path, rel_path: &str) -> Result<(PathBuf, PathBuf), String> {
    let root_canon = ensure_root_canon(root)?;
    let segments = parse_new_rel_segments(rel_path)?;
    let mut current = root_canon.clone();
    for seg in &segments {
        current.push(seg);
        if fs::symlink_metadata(&current).is_ok() {
            let canon = fs::canonicalize(&current).map_err(|e| format!("无法校验路径: {e}"))?;
            if !canon.starts_with(&root_canon) || path_has_reserved_sct_component(&root_canon, &canon) {
                return Err("安全拦截：路径超出档案根目录范围".to_string());
            }
        }
    }
    Ok((root_canon, current))
}

pub fn infer_mime(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "pdf" => "application/pdf",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "doc" => "application/msword",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "ppt" => "application/vnd.ms-powerpoint",
        "csv" => "text/csv; charset=utf-8",
        "md" | "markdown" => "text/markdown; charset=utf-8",
        "txt" | "log" => "text/plain; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "xml" => "application/xml; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "zip" => "application/zip",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

fn is_text_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "txt" | "csv" | "json" | "log" | "xml" | "html" | "htm" | "yaml" | "yml"
    )
}

fn count_visible_children(dir: &Path, show_hidden: bool) -> usize {
    fs::read_dir(dir)
        .ok()
        .map(|rd| {
            rd.flatten()
                .filter(|entry| {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    !should_skip_entry(&name, &entry.path(), show_hidden)
                })
                .count()
        })
        .unwrap_or(0)
}

fn build_entry(
    root_canon: &Path,
    path: &Path,
    include_child_count: bool,
    show_hidden: bool,
) -> Result<ArchiveEntry, String> {
    let meta = fs::metadata(path).map_err(|e| format!("读取文件属性失败: {e}"))?;
    let is_dir = meta.is_dir();
    let name = path
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let is_hidden = is_entry_hidden(&name, path);
    let rel_path = path_to_rel(root_canon, path);
    let ext = if is_dir {
        String::new()
    } else {
        path.extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
    };
    let mime = if is_dir {
        "inode/directory".to_string()
    } else {
        infer_mime(&ext).to_string()
    };
    let child_count = if is_dir && include_child_count {
        Some(count_visible_children(path, show_hidden))
    } else {
        None
    };

    Ok(ArchiveEntry {
        name,
        rel_path,
        is_dir,
        size: if is_dir { 0 } else { meta.len() },
        ext,
        mime,
        modified_at: sys_time_to_millis(meta.modified()),
        created_at: sys_time_to_millis(meta.created()),
        child_count,
        is_hidden,
    })
}

fn find_unique_path(parent: &Path, file_name: &str, is_dir: bool) -> PathBuf {
    let candidate = parent.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = if is_dir {
        (file_name.to_string(), String::new())
    } else {
        let p = Path::new(file_name);
        let s = p
            .file_stem()
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_else(|| file_name.to_string());
        let e = p
            .extension()
            .map(|v| format!(".{}", v.to_string_lossy()))
            .unwrap_or_default();
        (s, e)
    };

    for idx in 1..10000 {
        let next = parent.join(format!("{stem} ({idx}){ext}"));
        if !next.exists() {
            return next;
        }
    }
    parent.join(format!("{stem}_{}{ext}", now_millis()))
}

fn dir_size_bounded(path: &Path, remaining: &mut usize) -> u64 {
    if *remaining == 0 {
        return 0;
    }
    *remaining -= 1;
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    let Ok(rd) = fs::read_dir(path) else {
        return 0;
    };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        if *remaining == 0 {
            break;
        }
        if entry.file_type().map(|ft| ft.is_symlink()).unwrap_or(true) {
            continue;
        }
        sum = sum.saturating_add(dir_size_bounded(&entry.path(), remaining));
    }
    sum
}

fn is_cross_device_error(err: &std::io::Error) -> bool {
    if err.kind() == std::io::ErrorKind::CrossesDevices {
        return true;
    }
    match err.raw_os_error() {
        #[cfg(unix)]
        Some(18) => true, // EXDEV
        #[cfg(target_os = "windows")]
        Some(17) => true, // ERROR_NOT_SAME_DEVICE
        _ => false,
    }
}

fn move_path_safely(src: &Path, dst: &Path) -> Result<(), String> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建目标父目录失败: {e}"))?;
    }
    match fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(rename_err) => {
            if !is_cross_device_error(&rename_err) {
                return Err(format!("移动失败（请确认文件未被其他程序占用）: {rename_err}"));
            }
            let meta = fs::symlink_metadata(src).map_err(|e| format!("读取源文件状态失败: {e}"))?;
            if meta.file_type().is_symlink() {
                return Err(format!("跨卷移动不支持符号链接: {rename_err}"));
            }
            if meta.is_dir() {
                if let Err(e) = copy_dir_recursive(src, dst) {
                    let _ = fs::remove_dir_all(dst);
                    return Err(e);
                }
                if let Err(e) = fs::remove_dir_all(src) {
                    let _ = fs::remove_dir_all(dst);
                    return Err(format!("清理原目录失败: {e}"));
                }
                Ok(())
            } else if meta.is_file() {
                fs::copy(src, dst).map_err(|e| format!("移动文件失败: {e} ({rename_err})"))?;
                if let Err(e) = fs::remove_file(src) {
                    let _ = fs::remove_file(dst);
                    return Err(format!("清理原文件失败: {e}"));
                }
                Ok(())
            } else {
                Err(format!("移动失败: {rename_err}"))
            }
        }
    }
}

// ---------------- Trash Helpers ----------------

fn trash_dir(root_canon: &Path) -> PathBuf {
    root_canon.join(TRASH_DIR_NAME)
}

fn trash_index_path(root_canon: &Path) -> PathBuf {
    trash_dir(root_canon).join(TRASH_INDEX_NAME)
}

fn read_trash_index_strict(root_canon: &Path) -> Result<Vec<TrashEntry>, String> {
    let path = trash_index_path(root_canon);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(&path).map_err(|e| format!("读取回收站索引失败: {e}"))?;
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    match serde_json::from_str::<Vec<TrashEntry>>(&text) {
        Ok(items) => Ok(items),
        Err(err) => {
            let backup = trash_dir(root_canon).join(format!("index.json.corrupt-{}", now_millis()));
            let _ = fs::copy(&path, &backup);
            Err(format!("回收站索引文件已损坏（已备份原索引）: {err}"))
        }
    }
}

fn read_trash_index_lossy(root_canon: &Path) -> Vec<TrashEntry> {
    read_trash_index_strict(root_canon).unwrap_or_default()
}

fn write_trash_index(root_canon: &Path, items: &[TrashEntry]) -> Result<(), String> {
    let dir = trash_dir(root_canon);
    fs::create_dir_all(&dir).map_err(|e| format!("创建回收站目录失败: {e}"))?;
    let bytes = serde_json::to_vec_pretty(items).map_err(|e| e.to_string())?;
    let tmp_name = format!(
        "index-{}-{}.tmp",
        now_millis(),
        TRASH_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    atomic_write_file(&dir, &trash_index_path(root_canon), &tmp_name, &bytes)
}

/// 严格校验 `.sct-trash/index.json` 中的 `trashEntryName`：
/// 必须是单段普通文件名、不能含路径分隔符/盘符/`..`，且解析后严格位于 `t_dir` 直接子级且非符号链接
fn resolve_trash_entry_safe(t_dir: &Path, trash_entry_name: &str) -> Result<PathBuf, String> {
    if trash_entry_name.is_empty()
        || trash_entry_name == "."
        || trash_entry_name == ".."
        || trash_entry_name.contains('/')
        || trash_entry_name.contains('\\')
        || trash_entry_name.chars().any(|c| (c as u32) < 32)
    {
        return Err("安全拦截：回收站条目名称非法".to_string());
    }
    let mut comps = Path::new(trash_entry_name).components();
    match (comps.next(), comps.next()) {
        (Some(Component::Normal(_)), None) => {}
        _ => return Err("安全拦截：回收站条目路径非法".to_string()),
    }
    let t_dir_canon = fs::canonicalize(t_dir).unwrap_or_else(|_| t_dir.to_path_buf());
    let candidate = t_dir_canon.join(trash_entry_name);
    if let Ok(meta) = fs::symlink_metadata(&candidate) {
        if meta.file_type().is_symlink() {
            return Err("安全拦截：回收站条目不允许为符号链接".to_string());
        }
        if let Ok(cand_canon) = fs::canonicalize(&candidate) {
            if !cand_canon.starts_with(&t_dir_canon) || cand_canon == t_dir_canon {
                return Err("安全拦截：回收站条目超出回收站目录范围".to_string());
            }
        }
    }
    Ok(candidate)
}

/// 去除被父目录已包含的子路径，避免批量移动/移入回收站时父移走后子路径报错
fn prune_nested_rel_paths(rel_paths: &[String]) -> Result<Vec<String>, String> {
    let mut normalized: Vec<String> = Vec::with_capacity(rel_paths.len());
    for raw in rel_paths {
        let segs = parse_rel_segments(raw)?;
        normalized.push(segments_to_rel(&segs));
    }
    normalized.sort_by_key(|p| (p.matches('/').count(), p.len()));
    let mut kept: Vec<String> = Vec::new();
    for p in normalized {
        if p.is_empty() {
            kept.push(p);
            continue;
        }
        let covered = kept.iter().any(|anc| {
            !anc.is_empty() && (p == *anc || p.starts_with(&format!("{anc}/")))
        });
        if !covered {
            kept.push(p);
        }
    }
    Ok(kept)
}

// ---------------- Public Archive Operations ----------------

pub fn get_archive_info(root: &Path, default_root: &Path, is_custom: bool) -> serde_json::Value {
    let exists = root.exists();
    let mut total_files: usize = 0;
    let mut total_dirs: usize = 0;
    let mut trash_count: usize = 0;

    if let Ok(root_canon) = ensure_root_canon(root) {
        let trash = {
            let _lock = trash_mutex().lock();
            read_trash_index_lossy(&root_canon)
        };
        trash_count = trash.len();
        let mut visits = 0usize;
        let mut stack: Vec<(PathBuf, usize)> = vec![(root_canon, 0)];
        while let Some((dir, depth)) = stack.pop() {
            if visits >= MAX_SCAN_VISITS {
                break;
            }
            if depth > MAX_SEARCH_DEPTH {
                continue;
            }
            let Ok(rd) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in rd.flatten() {
                if visits >= MAX_SCAN_VISITS {
                    break;
                }
                visits += 1;
                let Ok(ft) = entry.file_type() else {
                    continue;
                };
                if ft.is_symlink() {
                    continue;
                }
                let name = entry.file_name().to_string_lossy().into_owned();
                let p = entry.path();
                if should_skip_entry(&name, &p, false) {
                    continue;
                }
                if ft.is_dir() {
                    total_dirs += 1;
                    if depth < MAX_SEARCH_DEPTH {
                        stack.push((p, depth + 1));
                    }
                } else if ft.is_file() {
                    total_files += 1;
                }
            }
        }
    }

    serde_json::json!({
        "ok": true,
        "rootDir": root.to_string_lossy().to_string(),
        "defaultDir": default_root.to_string_lossy().to_string(),
        "isCustom": is_custom,
        "exists": exists || root.exists(),
        "trashCount": trash_count,
        "totalFiles": total_files,
        "totalDirs": total_dirs
    })
}

pub fn list_dir(root: &Path, rel_path: &str, show_hidden: bool) -> Result<Vec<ArchiveEntry>, String> {
    let (root_canon, dir_path) = resolve_existing_safe(root, rel_path)?;
    if !dir_path.is_dir() {
        return Err("目标不是文件夹".to_string());
    }
    let mut entries = Vec::new();
    let rd = fs::read_dir(&dir_path).map_err(|e| format!("读取目录失败: {e}"))?;
    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let p = entry.path();
        if should_skip_entry(&name, &p, show_hidden) {
            continue;
        }
        if ft.is_symlink() {
            let Ok(canon) = fs::canonicalize(&p) else {
                continue;
            };
            if !canon.starts_with(&root_canon) || path_has_reserved_sct_component(&root_canon, &canon) {
                continue;
            }
        }
        if let Ok(item) = build_entry(&root_canon, &p, true, show_hidden) {
            entries.push(item);
        }
    }
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(entries)
}

fn build_tree_recursive(
    root_canon: &Path,
    dir: &Path,
    depth: usize,
    max_depth: usize,
    show_hidden: bool,
    visits: &mut usize,
) -> Vec<ArchiveTreeNode> {
    if depth >= max_depth || *visits >= MAX_SCAN_VISITS {
        return Vec::new();
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut nodes = Vec::new();
    for entry in rd.flatten() {
        if *visits >= MAX_SCAN_VISITS {
            break;
        }
        *visits += 1;
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() || !ft.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let p = entry.path();
        if should_skip_entry(&name, &p, show_hidden) {
            continue;
        }
        let is_hidden = is_entry_hidden(&name, &p);
        let rel_path = path_to_rel(root_canon, &p);
        let children = if depth + 1 < max_depth {
            build_tree_recursive(root_canon, &p, depth + 1, max_depth, show_hidden, visits)
        } else {
            Vec::new()
        };
        let has_children = if !children.is_empty() {
            true
        } else if depth + 1 >= max_depth {
            fs::read_dir(&p).ok().is_some_and(|mut sub| {
                sub.any(|e| {
                    e.ok().is_some_and(|de| {
                        let Ok(sft) = de.file_type() else {
                            return false;
                        };
                        if sft.is_symlink() || !sft.is_dir() {
                            return false;
                        }
                        let n = de.file_name().to_string_lossy().into_owned();
                        let dp = de.path();
                        !should_skip_entry(&n, &dp, show_hidden)
                    })
                })
            })
        } else {
            false
        };
        nodes.push(ArchiveTreeNode {
            name,
            rel_path,
            has_children,
            children,
            is_hidden,
        });
    }
    nodes.sort_by_key(|a| a.name.to_lowercase());
    nodes
}

pub fn get_tree(
    root: &Path,
    rel_path: &str,
    max_depth: usize,
    show_hidden: bool,
) -> Result<Vec<ArchiveTreeNode>, String> {
    let (root_canon, start_dir) = resolve_existing_safe(root, rel_path)?;
    if !start_dir.is_dir() {
        return Err("目标不是文件夹".to_string());
    }
    let capped = max_depth.clamp(1, 6);
    let mut visits = 0usize;
    Ok(build_tree_recursive(
        &root_canon,
        &start_dir,
        0,
        capped,
        show_hidden,
        &mut visits,
    ))
}

pub fn search_entries(
    root: &Path,
    query: &str,
    scope_rel_path: &str,
    limit: usize,
    show_hidden: bool,
) -> Result<Vec<ArchiveEntry>, String> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    search_entries_matching(root, scope_rel_path, limit, show_hidden, |name| {
        name.to_lowercase().contains(&needle)
    })
}

/// 按自定义谓词在安全作用域内检索档案柜条目（供 MCP 默认档在脱敏后匹配，避免人名搜索侧信道）
pub fn search_entries_matching<F>(
    root: &Path,
    scope_rel_path: &str,
    limit: usize,
    show_hidden: bool,
    mut predicate: F,
) -> Result<Vec<ArchiveEntry>, String>
where
    F: FnMut(&str) -> bool,
{
    let (root_canon, start_dir) = resolve_existing_safe(root, scope_rel_path)?;
    let max_results = limit.clamp(1, 200);
    let mut results = Vec::new();
    let mut visits = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = vec![(start_dir, 0)];

    while let Some((dir, depth)) = stack.pop() {
        if visits >= MAX_SCAN_VISITS || results.len() >= max_results {
            break;
        }
        if depth > MAX_SEARCH_DEPTH {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if visits >= MAX_SCAN_VISITS || results.len() >= max_results {
                break;
            }
            visits += 1;
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let p = entry.path();
            if should_skip_entry(&name, &p, show_hidden) {
                continue;
            }
            if predicate(&name) {
                if let Ok(item) = build_entry(&root_canon, &p, false, show_hidden) {
                    results.push(item);
                }
            }
            if ft.is_dir() && depth < MAX_SEARCH_DEPTH {
                stack.push((p, depth + 1));
            }
        }
    }

    results.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| b.modified_at.cmp(&a.modified_at))
    });
    Ok(results)
}

pub fn list_recent_files(root: &Path, limit: usize, show_hidden: bool) -> Result<Vec<ArchiveEntry>, String> {
    let root_canon = ensure_root_canon(root)?;
    let cap = limit.clamp(1, 100);
    let mut files = Vec::new();
    let mut visits = 0usize;
    let mut stack: Vec<(PathBuf, usize)> = vec![(root_canon.clone(), 0)];

    while let Some((dir, depth)) = stack.pop() {
        if visits >= MAX_SCAN_VISITS {
            break;
        }
        if depth > 8 {
            continue;
        }
        let Ok(rd) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.flatten() {
            if visits >= MAX_SCAN_VISITS {
                break;
            }
            visits += 1;
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            let p = entry.path();
            if should_skip_entry(&name, &p, show_hidden) {
                continue;
            }
            if ft.is_dir() {
                if depth < 8 {
                    stack.push((p, depth + 1));
                }
            } else if ft.is_file() {
                if let Ok(item) = build_entry(&root_canon, &p, false, show_hidden) {
                    files.push(item);
                }
            }
        }
    }

    files.sort_by_key(|a| std::cmp::Reverse(a.modified_at));
    files.truncate(cap);
    Ok(files)
}

pub fn create_dir(root: &Path, rel_path: &str) -> Result<ArchiveEntry, String> {
    let segments = parse_new_rel_segments(rel_path)?;
    if segments.is_empty() {
        return Err("目录路径不能为空".to_string());
    }
    let (root_canon, target) = resolve_target_safe(root, &segments_to_rel(&segments))?;
    if target.is_file() {
        return Err("同名文件已存在，无法创建文件夹".to_string());
    }
    fs::create_dir_all(&target).map_err(|e| format!("创建文件夹失败: {e}"))?;
    let canon = fs::canonicalize(&target).map_err(|e| e.to_string())?;
    build_entry(&root_canon, &canon, true, false)
}

pub fn write_file_base64(
    root: &Path,
    rel_path: &str,
    base64_data: &str,
    conflict_mode: &str,
) -> Result<ArchiveEntry, String> {
    let segments = parse_new_rel_segments(rel_path)?;
    if segments.is_empty() {
        return Err("文件路径不能为空".to_string());
    }
    if base64_data.len() > (MAX_WRITE_BYTES / 3 + 2) * 4 {
        return Err("写入文件过大（单次上限 64 MB）".to_string());
    }
    let bytes = decode_base64(base64_data)?;
    if bytes.len() > MAX_WRITE_BYTES {
        return Err("写入文件过大（单次上限 64 MB）".to_string());
    }
    let (root_canon, desired_target) = resolve_target_safe(root, &segments_to_rel(&segments))?;
    let parent = desired_target
        .parent()
        .ok_or_else(|| "无效的文件路径".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("创建上级目录失败: {e}"))?;

    let parent_canon = fs::canonicalize(parent).map_err(|e| format!("校验目录失败: {e}"))?;
    if !parent_canon.starts_with(&root_canon) || path_has_reserved_sct_component(&root_canon, &parent_canon) {
        return Err("安全拦截：目标目录超出档案根目录".to_string());
    }

    let file_name = segments
        .last()
        .cloned()
        .ok_or_else(|| "文件名不能为空".to_string())?;
    let final_target = if desired_target.exists() {
        match conflict_mode {
            "overwrite" => {
                if desired_target.is_dir() {
                    return Err("同名文件夹已存在，无法覆盖为文件".to_string());
                }
                desired_target
            }
            "error" => return Err(format!("文件「{file_name}」已存在")),
            _ => find_unique_path(&parent_canon, &file_name, false),
        }
    } else {
        parent_canon.join(&file_name)
    };

    let tmp_name = format!(
        ".sct-write-{}-{}.tmp",
        now_millis(),
        TRASH_SEQ.fetch_add(1, Ordering::Relaxed)
    );
    atomic_write_file(&parent_canon, &final_target, &tmp_name, &bytes)?;
    let canon = fs::canonicalize(&final_target).map_err(|e| e.to_string())?;
    build_entry(&root_canon, &canon, false, false)
}

pub fn read_file_preview(root: &Path, rel_path: &str, max_bytes: Option<u64>) -> Result<serde_json::Value, String> {
    let (root_canon, target) = resolve_existing_safe(root, rel_path)?;
    if !target.is_file() {
        return Err("只能预览文件，不能预览文件夹".to_string());
    }
    let entry = build_entry(&root_canon, &target, false, false)?;
    let is_text = is_text_ext(&entry.ext);
    let requested_limit = max_bytes.unwrap_or(DEFAULT_PREVIEW_MAX_BYTES).min(45 * 1024 * 1024);
    let effective_limit = if is_text {
        requested_limit.min(MAX_TEXT_PREVIEW_BYTES)
    } else {
        requested_limit
    };
    if entry.size > effective_limit {
        return Ok(serde_json::json!({
            "ok": true,
            "tooLarge": true,
            "entry": entry,
            "maxBytes": effective_limit
        }));
    }

    let file = fs::File::open(&target).map_err(|e| format!("读取文件失败: {e}"))?;
    let mut raw = Vec::new();
    file.take(effective_limit.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取文件失败: {e}"))?;
    if (raw.len() as u64) > effective_limit {
        return Ok(serde_json::json!({
            "ok": true,
            "tooLarge": true,
            "entry": entry,
            "maxBytes": effective_limit
        }));
    }

    let text = if is_text {
        Some(String::from_utf8_lossy(&raw).into_owned())
    } else {
        None
    };
    let base64 = if text.is_some() {
        None
    } else {
        Some(encode_base64(&raw))
    };

    Ok(serde_json::json!({
        "ok": true,
        "tooLarge": false,
        "entry": entry,
        "text": text,
        "base64": base64
    }))
}

/// 供 MCP 引擎安全读取允许的文本 / DOCX / PDF 字节（避免 TOCTOU 二次读盘与无效二进制 Base64 编码）
pub fn read_file_bytes_for_mcp(
    root: &Path,
    rel_path: &str,
    max_text_bytes: u64,
    max_doc_bytes: u64,
) -> Result<(ArchiveEntry, Vec<u8>, bool), String> {
    let (root_canon, target) = resolve_existing_safe(root, rel_path)?;
    if !target.is_file() {
        return Err("只能读取文件，不能读取文件夹".to_string());
    }
    let entry = build_entry(&root_canon, &target, false, false)?;
    let ext = entry.ext.to_ascii_lowercase();
    let is_text = is_text_ext(&ext);
    let is_extractable_doc = ext == "docx" || ext == "pdf";
    if !is_text && !is_extractable_doc {
        return Err(format!(
            "出于隐私与安全策略，暂不支持读取 .{ext} 二进制/图片文件，仅支持纯文本（md/txt/csv/json/xml/yaml/log）及 .docx/.pdf 纯文本提取"
        ));
    }
    let limit = if is_text { max_text_bytes } else { max_doc_bytes };
    if entry.size > limit {
        let mb = (limit as f64) / (1024.0 * 1024.0);
        return Err(format!(
            "文件体积超过安全阅读上限（{mb:.1} MB），已拒绝读取以保护上下文"
        ));
    }
    let file = fs::File::open(&target).map_err(|e| format!("读取文件失败: {e}"))?;
    let mut raw = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut raw)
        .map_err(|e| format!("读取文件失败: {e}"))?;
    if (raw.len() as u64) > limit {
        let mb = (limit as f64) / (1024.0 * 1024.0);
        return Err(format!(
            "文件体积超过安全阅读上限（{mb:.1} MB），已拒绝读取以保护上下文"
        ));
    }
    Ok((entry, raw, is_text))
}

/// 校验并规范化档案柜内已存在条目的相对路径（供 MCP 建立 archive_links 前使用）
pub fn validate_existing_rel_path(root: &Path, rel_path: &str) -> Result<String, String> {
    let (root_canon, target) = resolve_existing_safe(root, rel_path)?;
    if target == root_canon {
        return Err("不能将档案柜根目录作为业务关联目标".to_string());
    }
    Ok(path_to_rel(&root_canon, &target))
}

pub fn rename_item(root: &Path, rel_path: &str, new_name: &str) -> Result<serde_json::Value, String> {
    let clean_new = validate_segment(new_name)?;
    let (root_canon, src) = resolve_link_safe(root, rel_path)?;
    if src == root_canon {
        return Err("不能重命名档案根目录".to_string());
    }
    let old_rel = path_to_rel(&root_canon, &src);
    let old_name = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if old_name == clean_new {
        let entry = build_entry(&root_canon, &src, true, false)?;
        return Ok(serde_json::json!({
            "ok": true,
            "oldRelPath": old_rel,
            "newRelPath": old_rel,
            "entry": entry
        }));
    }

    let parent = src.parent().ok_or_else(|| "无法获取上级目录".to_string())?;
    let dst = parent.join(&clean_new);
    let case_only_change = old_name.to_lowercase() == clean_new.to_lowercase();
    let dst_exists = fs::symlink_metadata(&dst).is_ok();
    let dst_is_same_entry = dst_exists
        && case_only_change
        && fs::canonicalize(&dst).ok().is_some()
        && fs::canonicalize(&dst).ok() == fs::canonicalize(&src).ok();
    if dst_exists && !dst_is_same_entry {
        return Err(format!("目标名称「{clean_new}」已存在"));
    }

    if dst_is_same_entry {
        let tmp = parent.join(format!(
            ".sct-ren-{}-{}",
            now_millis(),
            TRASH_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::rename(&src, &tmp).map_err(|e| format!("重命名失败: {e}"))?;
        if let Err(e) = fs::rename(&tmp, &dst) {
            let _ = fs::rename(&tmp, &src);
            return Err(format!("重命名失败: {e}"));
        }
    } else {
        fs::rename(&src, &dst).map_err(|e| format!("重命名失败: {e}"))?;
    }

    let dst_meta = fs::symlink_metadata(&dst).map_err(|e| e.to_string())?;
    let dst_resolved = if dst_meta.file_type().is_symlink() {
        dst
    } else {
        fs::canonicalize(&dst).unwrap_or(dst)
    };
    let new_rel = path_to_rel(&root_canon, &dst_resolved);
    let entry = build_entry(&root_canon, &dst_resolved, true, false)?;
    Ok(serde_json::json!({
        "ok": true,
        "oldRelPath": old_rel,
        "newRelPath": new_rel,
        "entry": entry
    }))
}

pub fn move_items(
    root: &Path,
    src_rel_paths: &[String],
    dest_dir_rel_path: &str,
) -> Result<Vec<MoveOutcome>, String> {
    let (root_canon, dest_dir) = resolve_existing_safe(root, dest_dir_rel_path)?;
    if !dest_dir.is_dir() {
        return Err("移动目标必须是文件夹".to_string());
    }
    let pruned = prune_nested_rel_paths(src_rel_paths)?;
    let mut validated: Vec<(PathBuf, String, bool)> = Vec::with_capacity(pruned.len());
    for raw_src in &pruned {
        let (_, src) = resolve_link_safe(root, raw_src)?;
        if src == root_canon {
            return Err("不能移动档案根目录".to_string());
        }
        let meta = fs::symlink_metadata(&src).map_err(|e| format!("读取源路径状态失败: {e}"))?;
        let is_dir = !meta.file_type().is_symlink() && meta.is_dir();
        if is_dir && (dest_dir == src || dest_dir.starts_with(&src)) {
            return Err("不能将文件夹移动到自身或其子文件夹中".to_string());
        }
        let src_parent = src.parent().unwrap_or(&root_canon);
        if src_parent == dest_dir {
            continue;
        }
        let old_rel = path_to_rel(&root_canon, &src);
        validated.push((src, old_rel, is_dir));
    }

    let mut outcomes = Vec::with_capacity(validated.len());
    for (src, old_rel, is_dir) in validated {
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .ok_or_else(|| "无法解析源文件名".to_string())?;
        let target = find_unique_path(&dest_dir, &name, is_dir);
        move_path_safely(&src, &target)?;
        let target_resolved = if fs::symlink_metadata(&target)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
        {
            target
        } else {
            fs::canonicalize(&target).unwrap_or(target)
        };
        let new_rel = path_to_rel(&root_canon, &target_resolved);
        outcomes.push(MoveOutcome {
            from: old_rel,
            to: new_rel,
        });
    }
    Ok(outcomes)
}

pub fn trash_items(root: &Path, rel_paths: &[String]) -> Result<Vec<TrashEntry>, String> {
    let _lock = trash_mutex()
        .lock()
        .map_err(|_| "回收站锁异常".to_string())?;
    let root_canon = ensure_root_canon(root)?;
    let t_dir = trash_dir(&root_canon);
    fs::create_dir_all(&t_dir).map_err(|e| format!("初始化回收站失败: {e}"))?;

    let pruned = prune_nested_rel_paths(rel_paths)?;
    let mut validated: Vec<(PathBuf, String, String, bool)> = Vec::with_capacity(pruned.len());
    for raw in &pruned {
        let (_, src) = resolve_link_safe(root, raw)?;
        if src == root_canon {
            return Err("不能删除档案根目录".to_string());
        }
        let original_rel = path_to_rel(&root_canon, &src);
        let name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未命名".to_string());
        let meta = fs::symlink_metadata(&src).map_err(|e| format!("读取文件状态失败: {e}"))?;
        let is_dir = !meta.file_type().is_symlink() && meta.is_dir();
        validated.push((src, original_rel, name, is_dir));
    }

    let mut index = read_trash_index_strict(&root_canon)?;
    let mut added = Vec::new();
    let mut first_err: Option<String> = None;

    for (src, original_rel, name, is_dir) in validated {
        let mut budget = 1000usize;
        let size = if is_dir {
            dir_size_bounded(&src, &mut budget)
        } else {
            fs::symlink_metadata(&src).map(|m| m.len()).unwrap_or(0)
        };
        let ts = now_millis();
        let seq = TRASH_SEQ.fetch_add(1, Ordering::Relaxed);
        let id = format!("tr-{ts}-{seq}");
        let sanitized = sanitize_filename_segment(&name);
        let short_suffix = truncate_utf8_bytes(&sanitized, 80);
        let trash_entry_name = if short_suffix.is_empty() {
            id.clone()
        } else {
            format!("{id}_{short_suffix}")
        };
        let dst = t_dir.join(&trash_entry_name);
        if let Err(e) = move_path_safely(&src, &dst) {
            first_err = Some(e);
            break;
        }

        let record = TrashEntry {
            id,
            name,
            original_rel_path: original_rel,
            is_dir,
            size,
            deleted_at: ts,
            trash_entry_name,
        };
        added.push(record.clone());
        index.push(record);
    }

    if !added.is_empty() {
        write_trash_index(&root_canon, &index)?;
    }
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(added)
}

pub fn list_trash(root: &Path) -> Result<Vec<TrashEntry>, String> {
    let _lock = trash_mutex()
        .lock()
        .map_err(|_| "回收站锁异常".to_string())?;
    let root_canon = ensure_root_canon(root)?;
    let t_dir = trash_dir(&root_canon);
    let mut items: Vec<TrashEntry> = read_trash_index_lossy(&root_canon)
        .into_iter()
        .filter(|entry| {
            resolve_trash_entry_safe(&t_dir, &entry.trash_entry_name)
                .ok()
                .is_some_and(|p| fs::symlink_metadata(&p).is_ok())
        })
        .collect();
    items.sort_by_key(|a| std::cmp::Reverse(a.deleted_at));
    Ok(items)
}

pub fn restore_trash_items(root: &Path, ids: &[String]) -> Result<Vec<MoveOutcome>, String> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let _lock = trash_mutex()
        .lock()
        .map_err(|_| "回收站锁异常".to_string())?;
    let root_canon = ensure_root_canon(root)?;
    let t_dir = trash_dir(&root_canon);
    let index = read_trash_index_strict(&root_canon)?;
    let id_set: std::collections::HashSet<&str> = ids.iter().map(|s| s.as_str()).collect();
    let mut remaining = Vec::new();
    let mut restored = Vec::new();
    let mut first_err: Option<String> = None;

    for entry in index {
        if first_err.is_some() || !id_set.contains(entry.id.as_str()) {
            remaining.push(entry);
            continue;
        }
        let src = match resolve_trash_entry_safe(&t_dir, &entry.trash_entry_name) {
            Ok(p) => p,
            Err(e) => {
                remaining.push(entry);
                first_err = Some(e);
                continue;
            }
        };
        if fs::symlink_metadata(&src).is_err() {
            continue;
        }
        let safe_name = validate_segment(&entry.name)
            .unwrap_or_else(|_| sanitize_filename_segment(&entry.name));
        let desired = match resolve_target_safe(root, &entry.original_rel_path) {
            Ok((_, p)) => p,
            Err(e) => {
                remaining.push(entry);
                first_err = Some(e);
                continue;
            }
        };
        let parent = desired.parent().unwrap_or(&root_canon);
        if let Err(e) = fs::create_dir_all(parent) {
            remaining.push(entry);
            first_err = Some(format!("重建原目录失败: {e}"));
            continue;
        }
        let parent_canon = match fs::canonicalize(parent) {
            Ok(p) if p.starts_with(&root_canon) && !path_has_reserved_sct_component(&root_canon, &p) => p,
            _ => {
                remaining.push(entry);
                first_err = Some("安全拦截：还原目标目录超出档案根目录".to_string());
                continue;
            }
        };
        let final_target = find_unique_path(&parent_canon, &safe_name, entry.is_dir);
        if let Err(e) = move_path_safely(&src, &final_target) {
            remaining.push(entry);
            first_err = Some(e);
            continue;
        }
        let canon = fs::canonicalize(&final_target).unwrap_or(final_target);
        restored.push(MoveOutcome {
            from: entry.original_rel_path,
            to: path_to_rel(&root_canon, &canon),
        });
    }

    write_trash_index(&root_canon, &remaining)?;
    if let Some(err) = first_err {
        return Err(err);
    }
    Ok(restored)
}

pub fn empty_trash(root: &Path, ids: Option<&[String]>) -> Result<usize, String> {
    if let Some(slice) = ids {
        if slice.is_empty() {
            return Ok(0);
        }
    }
    let _lock = trash_mutex()
        .lock()
        .map_err(|_| "回收站锁异常".to_string())?;
    let root_canon = ensure_root_canon(root)?;
    let t_dir = trash_dir(&root_canon);
    let index = read_trash_index_strict(&root_canon)?;
    let remove_all = ids.is_none();
    let id_set: std::collections::HashSet<&str> = ids
        .unwrap_or(&[])
        .iter()
        .map(|s| s.as_str())
        .collect();

    let mut remaining = Vec::new();
    let mut removed_count = 0usize;

    for entry in index {
        let should_remove = remove_all || id_set.contains(entry.id.as_str());
        if !should_remove {
            remaining.push(entry);
            continue;
        }
        let Ok(target) = resolve_trash_entry_safe(&t_dir, &entry.trash_entry_name) else {
            // 丢弃畸形/越界索引条目但不碰磁盘任何外部路径
            continue;
        };
        if let Ok(meta) = fs::symlink_metadata(&target) {
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                let _ = fs::remove_dir_all(&target);
            } else {
                let _ = fs::remove_file(&target);
            }
        }
        removed_count += 1;
    }

    write_trash_index(&root_canon, &remaining)?;
    Ok(removed_count)
}

pub fn open_or_reveal_in_os(root: &Path, rel_path: &str, reveal: bool) -> Result<(), String> {
    let (_, target) = resolve_existing_safe(root, rel_path)?;
    let display_target = strip_windows_verbatim(&target);
    if !reveal {
        return open_path_in_os(&display_target);
    }

    #[cfg(target_os = "macos")]
    {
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
            display_target.parent().unwrap_or(root)
        };
        open_path_in_os(dir)
    }
}

/// 跨平台系统原生多文件选择弹窗（直接磁盘拷贝入档，避免大文件经 WebView 内存编解码）
pub fn pick_files_native() -> Result<Vec<PathBuf>, String> {
    #[cfg(target_os = "macos")]
    {
        let script = r#"
set chosenFiles to choose file with prompt "选择要导入档案柜的文件" with multiple selections allowed
set outText to ""
repeat with f in chosenFiles
  set outText to outText & (POSIX path of f) & linefeed
end repeat
return outText
"#;
        let out = Command::new("/usr/bin/osascript")
            .args(["-e", script])
            .output()
            .map_err(|e| format!("无法打开文件选择器: {e}"))?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect())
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
$dlg = New-Object System.Windows.Forms.OpenFileDialog
$dlg.Title = $env:SCT_PICK_TITLE
$dlg.Multiselect = $true
$dlg.RestoreDirectory = $true
if ($dlg.ShowDialog($owner) -eq [System.Windows.Forms.DialogResult]::OK) {
  foreach ($f in $dlg.FileNames) { Write-Output $f }
}
$owner.Dispose()
"#;
        let out = Command::new("powershell")
            .args(["-NoProfile", "-STA", "-Command", script])
            .env("SCT_PICK_TITLE", "选择要导入档案柜的文件")
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("无法打开文件选择器: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(if stderr.is_empty() {
                "无法打开文件选择器".to_string()
            } else {
                format!("文件选择器异常退出: {stderr}")
            });
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text
            .lines()
            .map(|line| line.trim_start_matches('\u{feff}').trim())
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect())
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let out = Command::new("zenity")
            .args(["--file-selection", "--multiple", "--separator=\n", "--title=选择要导入档案柜的文件"])
            .output()
            .map_err(|e| format!("无法打开文件选择器: {e}"))?;
        if !out.status.success() {
            return Ok(Vec::new());
        }
        let text = String::from_utf8_lossy(&out.stdout);
        Ok(text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(PathBuf::from)
            .collect())
    }
}

pub fn import_native_files(root: &Path, dest_dir_rel_path: &str) -> Result<Vec<ArchiveEntry>, String> {
    let (root_canon, dest_dir) = if dest_dir_rel_path.trim().is_empty() {
        let rc = ensure_root_canon(root)?;
        (rc.clone(), rc)
    } else {
        let (rc, target) = resolve_target_safe(root, dest_dir_rel_path)?;
        fs::create_dir_all(&target).map_err(|e| format!("创建目标目录失败: {e}"))?;
        let canon = fs::canonicalize(&target).map_err(|e| e.to_string())?;
        (rc, canon)
    };
    if !dest_dir.is_dir() {
        return Err("目标路径不是文件夹".to_string());
    }

    let picked = pick_files_native()?;
    if picked.is_empty() {
        return Ok(Vec::new());
    }

    let mut imported = Vec::new();
    for src in picked {
        if !src.is_file() {
            continue;
        }
        let raw_name = src
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "导入文件".to_string());
        let safe_name = sanitize_filename_segment(&raw_name);
        let target = find_unique_path(&dest_dir, &safe_name, false);
        fs::copy(&src, &target).map_err(|e| format!("复制文件「{safe_name}」失败: {e}"))?;
        if let Ok(canon) = fs::canonicalize(&target) {
            if let Ok(entry) = build_entry(&root_canon, &canon, false, false) {
                imported.push(entry);
            }
        }
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sct-archive-test-{tag}-{}", now_millis()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    #[test]
    fn rejects_path_traversal_and_reserved_names() {
        let root = temp_root("sec");
        assert!(parse_rel_segments("../outside").is_err());
        assert!(parse_rel_segments("a/../../etc").is_err());
        assert!(parse_rel_segments("/abs/path").is_err());
        assert!(parse_rel_segments(".sct-trash/item").is_err());
        assert!(parse_rel_segments("CON").is_err());
        assert!(parse_rel_segments("a/nul.txt").is_err());
        assert!(parse_rel_segments("COM1").is_err());
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\C:\Users\test\archives")),
            PathBuf::from(r"C:\Users\test\archives")
        );
        assert_eq!(
            strip_windows_verbatim(Path::new(r"\\?\UNC\server\share\doc.pdf")),
            PathBuf::from(r"\\server\share\doc.pdf")
        );
        assert!(create_dir(&root, "2026年秋季学期/..").is_err());
        assert!(write_file_base64(&root, "bad:name.txt", "aGVsbG8=", "rename").is_err());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn full_lifecycle_create_write_rename_move_trash_restore() {
        let root = temp_root("lifecycle");
        let dir = create_dir(&root, "2026年秋季学期/2026年12月工作").expect("mkdir");
        assert!(dir.is_dir);
        assert_eq!(dir.rel_path, "2026年秋季学期/2026年12月工作");

        // Write file + conflict rename
        let f1 = write_file_base64(
            &root,
            "2026年秋季学期/2026年12月工作/纪要.md",
            &encode_base64(b"# Hello Archive"),
            "rename",
        )
        .expect("write 1");
        assert_eq!(f1.name, "纪要.md");

        let f2 = write_file_base64(
            &root,
            "2026年秋季学期/2026年12月工作/纪要.md",
            &encode_base64(b"# Second"),
            "rename",
        )
        .expect("write 2");
        assert_eq!(f2.name, "纪要 (1).md");

        // Preview text read
        let preview = read_file_preview(&root, &f1.rel_path, None).expect("read preview");
        assert_eq!(preview["text"].as_str(), Some("# Hello Archive"));

        // Rename
        let ren = rename_item(&root, &f2.rel_path, "纪要_终稿.md").expect("rename");
        let renamed_path = ren["newRelPath"].as_str().expect("new rel path").to_string();
        assert!(renamed_path.ends_with("纪要_终稿.md"));

        // Move into subfolder
        create_dir(&root, "2026年秋季学期/2026年12月工作/支委会").expect("mkdir sub");
        let moved = move_items(
            &root,
            std::slice::from_ref(&renamed_path),
            "2026年秋季学期/2026年12月工作/支委会",
        )
        .expect("move");
        assert_eq!(moved.len(), 1);
        assert_eq!(moved[0].to, "2026年秋季学期/2026年12月工作/支委会/纪要_终稿.md");

        // Prevent moving folder into itself
        assert!(move_items(
            &root,
            &["2026年秋季学期".to_string()],
            "2026年秋季学期/2026年12月工作"
        )
        .is_err());

        // Search
        let hits = search_entries(&root, "终稿", "", 20, false).expect("search");
        assert_eq!(hits.len(), 1);

        // Trash + list + restore
        let trashed = trash_items(&root, &[moved[0].to.clone()]).expect("trash");
        assert_eq!(trashed.len(), 1);
        assert_eq!(list_trash(&root).expect("list trash").len(), 1);

        let restored = restore_trash_items(&root, &[trashed[0].id.clone()]).expect("restore");
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].to, "2026年秋季学期/2026年12月工作/支委会/纪要_终稿.md");
        assert_eq!(list_trash(&root).expect("list trash empty").len(), 0);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn hidden_files_filter_and_protect_sct_trash() {
        let root = temp_root("hidden");
        fs::write(root.join("visible.txt"), b"ok").expect("write visible");
        fs::write(root.join(".DS_Store"), b"mac").expect("write ds_store");
        fs::write(root.join(".gitignore"), b"*.tmp").expect("write gitignore");
        fs::create_dir_all(root.join(".hidden-dir")).expect("mkdir hidden");
        fs::create_dir_all(root.join(".sct-trash")).expect("mkdir trash");
        fs::write(root.join(".sct-write-123.tmp"), b"tmp").expect("write tmp");

        let default_list = list_dir(&root, "", false).expect("list default");
        assert_eq!(default_list.len(), 1);
        assert_eq!(default_list[0].name, "visible.txt");
        assert!(!default_list[0].is_hidden);

        let with_hidden = list_dir(&root, "", true).expect("list hidden");
        let names: Vec<&str> = with_hidden.iter().map(|e| e.name.as_str()).collect();
        assert!(names.contains(&"visible.txt"));
        assert!(names.contains(&".DS_Store"));
        assert!(names.contains(&".gitignore"));
        assert!(names.contains(&".hidden-dir"));
        assert!(!names.contains(&".sct-trash"));
        assert!(!names.contains(&".sct-write-123.tmp"));
        assert!(with_hidden.iter().find(|e| e.name == ".gitignore").unwrap().is_hidden);

        let tree_default = get_tree(&root, "", 2, false).expect("tree default");
        assert!(tree_default.is_empty());
        let tree_hidden = get_tree(&root, "", 2, true).expect("tree hidden");
        assert_eq!(tree_hidden.len(), 1);
        assert_eq!(tree_hidden[0].name, ".hidden-dir");
        assert!(tree_hidden[0].is_hidden);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn blocks_case_insensitive_sct_bypass_and_malicious_trash_index() {
        let root = temp_root("sct_case");
        assert!(parse_rel_segments(".SCT-TRASH/index.json").is_err());
        assert!(parse_rel_segments(".Sct-Write-1.tmp").is_err());
        assert!(write_file_base64(&root, ".SCT-TRASH/index.json", "W10=", "overwrite").is_err());
        assert!(sanitize_filename_segment(".SCT-TRASH").starts_with('_'));

        // Craft adversarial index.json pointing outside root
        let outside = temp_root("outside_victim");
        let victim_file = outside.join("precious.txt");
        fs::write(&victim_file, b"keep-me").expect("write victim");

        let t_dir = root.join(TRASH_DIR_NAME);
        fs::create_dir_all(&t_dir).unwrap();
        let bad_index = vec![TrashEntry {
            id: "tr-evil-1".to_string(),
            name: "precious.txt".to_string(),
            original_rel_path: "precious.txt".to_string(),
            is_dir: false,
            size: 7,
            deleted_at: 1,
            trash_entry_name: victim_file.to_string_lossy().into_owned(),
        }];
        fs::write(
            t_dir.join(TRASH_INDEX_NAME),
            serde_json::to_vec(&bad_index).unwrap(),
        )
        .unwrap();

        // restore must reject and NOT touch victim_file
        assert!(restore_trash_items(&root, &["tr-evil-1".to_string()]).is_err());
        assert!(victim_file.exists());

        // empty_trash with empty slice must return 0 (no wipe)
        assert_eq!(empty_trash(&root, Some(&[])).expect("empty slice"), 0);

        // empty_trash(None) drops malformed entry without deleting external file
        let _ = empty_trash(&root, None).expect("empty all");
        assert!(victim_file.exists());
        assert_eq!(fs::read(&victim_file).unwrap(), b"keep-me");

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn deep_branch_does_not_abort_sibling_search_or_recent() {
        let root = temp_root("deep_dfs");
        // Create deep branch A/d1/d2/.../d12
        let mut deep = root.join("A_deep");
        for i in 1..=12 {
            deep = deep.join(format!("d{i}"));
        }
        fs::create_dir_all(&deep).unwrap();
        // Create shallow sibling B_sibling/target_report.md
        let sib = root.join("B_sibling");
        fs::create_dir_all(&sib).unwrap();
        fs::write(sib.join("target_report.md"), b"hello").unwrap();

        let hits = search_entries(&root, "target_report", "", 50, false).expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "target_report.md");

        let recent = list_recent_files(&root, 20, false).expect("recent");
        assert!(recent.iter().any(|e| e.name == "target_report.md"));

        let info = get_archive_info(&root, &root, false);
        assert!(info["totalFiles"].as_u64().unwrap_or(0) >= 1);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn batch_trash_prunes_nested_paths_and_handles_long_cjk_name() {
        let root = temp_root("nested_long");
        create_dir(&root, "folderA").unwrap();
        let long_name = format!("{}.md", "支部党员大会会议纪要归档材料".repeat(6)); // > 240 UTF-8 bytes
        let f = write_file_base64(
            &root,
            &format!("folderA/{long_name}"),
            &encode_base64(b"content"),
            "rename",
        )
        .expect("write long");

        // Passing both folderA and child inside it must succeed without orphaning
        let trashed = trash_items(&root, &["folderA".to_string(), f.rel_path.clone()]).expect("trash nested");
        assert_eq!(trashed.len(), 1);
        assert_eq!(trashed[0].original_rel_path, "folderA");
        assert_eq!(list_trash(&root).expect("list").len(), 1);

        // Restore and trash just the long-named file
        restore_trash_items(&root, &[trashed[0].id.clone()]).expect("restore folderA");
        let trashed_file = trash_items(&root, &[f.rel_path]).expect("trash long cjk file");
        assert_eq!(trashed_file.len(), 1);
        assert!(trashed_file[0].trash_entry_name.len() < 160);

        let _ = fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn symlink_cycles_and_internal_symlink_trash_are_safe() {
        use std::os::unix::fs::symlink;
        let root = temp_root("symlink");
        fs::create_dir_all(root.join("dir1")).unwrap();
        fs::write(root.join("dir1/real.txt"), b"real").unwrap();
        // Cycle symlink
        symlink(root.join("dir1"), root.join("dir1/loop")).unwrap();
        // Internal file symlink
        symlink(root.join("dir1/real.txt"), root.join("link.txt")).unwrap();

        // Walkers must not hang or crash
        let _ = get_tree(&root, "", 4, false).expect("tree");
        let _ = search_entries(&root, "real", "", 20, false).expect("search");
        let _ = list_recent_files(&root, 20, false).expect("recent");

        // Trashing link.txt must NOT delete dir1/real.txt
        let trashed = trash_items(&root, &["link.txt".to_string()]).expect("trash link");
        assert_eq!(trashed.len(), 1);
        assert!(root.join("dir1/real.txt").exists());
        assert!(fs::symlink_metadata(root.join("link.txt")).is_err());

        let _ = fs::remove_dir_all(&root);
    }
}
