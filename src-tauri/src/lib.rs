mod archive_fs;
mod local_server;
pub mod mcp;
mod updater;

use local_server::{
    focus_main_window, hide_or_minimize_main_window, inspect_data_dir, minimize_main_window,
    open_path_in_os, open_system_browser, pick_folder_native, pick_folder_native_in_dir,
    pick_folder_native_with_prompt, pick_save_file_native, start_local_server,
    strip_windows_verbatim, ExportFileFilter, LocalServerState, PrefsPatch, SyncEnvelope,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};

struct ExitFlag(AtomicBool);

#[tauri::command]
fn get_local_bridge_info(state: State<'_, LocalServerState>) -> serde_json::Value {
    state.build_info_json()
}

#[tauri::command]
fn pull_sync_data(state: State<'_, LocalServerState>) -> SyncEnvelope {
    state.read_sync_data()
}

#[tauri::command]
fn push_sync_data(state: State<'_, LocalServerState>, payload: serde_json::Value) -> Result<u64, String> {
    state.write_sync_data(payload)
}

#[tauri::command]
fn open_in_browser(
    app: AppHandle,
    state: State<'_, LocalServerState>,
    browser_id: Option<String>,
) -> Result<String, String> {
    let target = browser_id.unwrap_or_else(|| state.read_prefs().preferred_browser);
    let url = state.bridge_url();
    open_system_browser(&url, &target)?;
    minimize_main_window(&app);
    Ok(url)
}

#[tauri::command]
fn set_launch_prefs(
    state: State<'_, LocalServerState>,
    default_open_mode: Option<String>,
    preferred_browser: Option<String>,
    close_behavior: Option<String>,
) -> Result<serde_json::Value, String> {
    let saved = state.update_prefs(PrefsPatch {
        default_open_mode,
        preferred_browser,
        close_behavior,
    })?;
    Ok(serde_json::json!({
        "ok": true,
        "defaultOpenMode": saved.default_open_mode,
        "preferredBrowser": saved.preferred_browser,
        "closeBehavior": saved.close_behavior
    }))
}

#[tauri::command]
fn apply_close_action(
    app: AppHandle,
    state: State<'_, LocalServerState>,
    exit_flag: State<'_, ExitFlag>,
    action: String,
    remember: bool,
) -> Result<(), String> {
    let normalized = if action == "exit" { "exit" } else { "minimize" };
    if remember {
        let _ = state.update_prefs(PrefsPatch {
            default_open_mode: None,
            preferred_browser: None,
            close_behavior: Some(normalized.to_string()),
        });
    }
    if normalized == "exit" {
        mcp::config::remove_runtime_beacon(&state.default_data_dir);
        exit_flag.0.store(true, Ordering::SeqCst);
        app.exit(0);
    } else {
        hide_or_minimize_main_window(&app);
    }
    Ok(())
}

#[tauri::command]
fn get_data_dir_info(state: State<'_, LocalServerState>) -> serde_json::Value {
    state.get_data_dir_info()
}

#[tauri::command]
async fn pick_data_dir() -> Result<serde_json::Value, String> {
    tauri::async_runtime::spawn_blocking(|| match pick_folder_native()? {
        Some(path_str) => {
            let inspected = inspect_data_dir(Path::new(&path_str));
            Ok(serde_json::json!({ "ok": true, "cancelled": false, "info": inspected }))
        }
        None => Ok(serde_json::json!({ "ok": true, "cancelled": true })),
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn change_data_dir(
    state: State<'_, LocalServerState>,
    target_dir: Option<String>,
    mode: String,
) -> Result<serde_json::Value, String> {
    let target = if mode == "reset_default" {
        state.default_data_dir.clone()
    } else {
        let p = target_dir.unwrap_or_default();
        if p.trim().is_empty() {
            return Err("目标路径不能为空".to_string());
        }
        PathBuf::from(p.trim())
    };
    let effective_mode = if mode == "load_existing" {
        "load_existing"
    } else {
        "migrate"
    };
    state.change_data_dir(target, effective_mode)
}

#[tauri::command]
fn open_data_dir(state: State<'_, LocalServerState>) -> Result<(), String> {
    open_path_in_os(&state.current_data_dir())
}

#[tauri::command]
fn pull_personal_prefs(state: State<'_, LocalServerState>) -> serde_json::Value {
    state.read_personal_prefs()
}

#[tauri::command]
fn push_personal_prefs(
    state: State<'_, LocalServerState>,
    prefs: serde_json::Value,
) -> Result<u64, String> {
    state.write_personal_prefs(prefs)
}

#[tauri::command]
fn write_disk_snapshot(
    state: State<'_, LocalServerState>,
    kind: String,
    key: String,
    shape: serde_json::Value,
) -> Result<(), String> {
    state.write_disk_snapshot(&kind, &key, shape)
}

#[tauri::command]
fn delete_disk_snapshot(
    state: State<'_, LocalServerState>,
    kind: String,
    key: String,
) -> Result<(), String> {
    state.delete_disk_snapshot(&kind, &key)
}

#[tauri::command]
fn list_disk_snapshots(state: State<'_, LocalServerState>) -> Vec<serde_json::Value> {
    state.list_disk_snapshots()
}

#[tauri::command]
fn save_protected_snapshot(
    state: State<'_, LocalServerState>,
    filename: String,
    base64: String,
) -> Result<String, String> {
    state.save_protected_snapshot(&filename, &base64)
}

#[tauri::command]
async fn check_github_update(
    current_version: String,
    use_mirror: Option<bool>,
) -> Result<updater::UpdateCheckResult, String> {
    let mirror = use_mirror.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || updater::check_github_update(&current_version, mirror))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn download_update_asset(
    app: AppHandle,
    download_url: String,
    asset_name: String,
    expected_size: u64,
    use_mirror: Option<bool>,
) -> Result<String, String> {
    let mirror = use_mirror.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || {
        updater::download_update_asset(&app, &download_url, &asset_name, expected_size, mirror)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn open_downloaded_installer(file_path: String) -> Result<(), String> {
    updater::open_downloaded_installer(&file_path)
}

// ---------------- Native Export Save Dialog & Reveal Commands ----------------

#[tauri::command]
async fn pick_export_save_path(
    state: State<'_, LocalServerState>,
    suggested_name: String,
    filters: Option<Vec<ExportFileFilter>>,
    prompt: Option<String>,
) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    let Some(_picker_guard) = st.try_acquire_picker() else {
        return Ok(serde_json::json!({
            "ok": false,
            "busy": true,
            "error": "系统文件保存窗口已打开，请先完成或取消当前选择"
        }));
    };
    let filter_list = filters.unwrap_or_default();
    let default_dir = st.last_export_dir_if_exists();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = _picker_guard;
        match pick_save_file_native(
            &suggested_name,
            &filter_list,
            prompt.as_deref(),
            default_dir.as_deref(),
        ) {
            Ok(Some(path)) => {
                let clean = strip_windows_verbatim(&path);
                let file_name = clean
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| suggested_name.clone());
                let path_str = clean.to_string_lossy().to_string();
                let token = st.register_export_save_path(clean);
                Ok(serde_json::json!({
                    "ok": true,
                    "cancelled": false,
                    "token": token,
                    "path": path_str,
                    "fileName": file_name
                }))
            }
            Ok(None) => Ok(serde_json::json!({ "ok": true, "cancelled": true })),
            Err(e) => Ok(serde_json::json!({ "ok": false, "error": e })),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn write_exported_file(
    state: State<'_, LocalServerState>,
    token: String,
    base64: String,
) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    let (path, file_name) =
        tauri::async_runtime::spawn_blocking(move || st.write_approved_export_file(&token, &base64))
            .await
            .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({
        "ok": true,
        "path": path.to_string_lossy().to_string(),
        "fileName": file_name
    }))
}

#[tauri::command]
async fn pick_export_dir(
    state: State<'_, LocalServerState>,
    prompt: Option<String>,
) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    let Some(_picker_guard) = st.try_acquire_picker() else {
        return Ok(serde_json::json!({
            "ok": false,
            "busy": true,
            "error": "系统文件夹选择窗口已打开，请先完成或取消当前选择"
        }));
    };
    let prompt_text = prompt.unwrap_or_else(|| "选择导出保存文件夹".to_string());
    let default_dir = st.last_export_dir_if_exists();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = _picker_guard;
        match pick_folder_native_in_dir(&prompt_text, default_dir.as_deref()) {
            Ok(Some(dir_str)) => {
                let dir_path = PathBuf::from(&dir_str);
                let dir_name = dir_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| dir_str.clone());
                let token = st.register_export_dir(dir_path);
                Ok(serde_json::json!({
                    "ok": true,
                    "cancelled": false,
                    "token": token,
                    "dirPath": dir_str,
                    "dirName": dir_name
                }))
            }
            Ok(None) => Ok(serde_json::json!({ "ok": true, "cancelled": true })),
            Err(e) => Ok(serde_json::json!({ "ok": false, "error": e })),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn write_exported_file_in_dir(
    state: State<'_, LocalServerState>,
    token: String,
    file_name: String,
    base64: String,
) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    let (path, saved_name) = tauri::async_runtime::spawn_blocking(move || {
        st.write_approved_export_file_in_dir(&token, &file_name, &base64)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({
        "ok": true,
        "path": path.to_string_lossy().to_string(),
        "fileName": saved_name
    }))
}

#[tauri::command]
fn release_export_dir(state: State<'_, LocalServerState>, token: String) {
    state.release_export_dir(&token);
}

#[tauri::command]
async fn reveal_exported_path(state: State<'_, LocalServerState>, path: String) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || st.reveal_exported_path(&path))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true }))
}

// ---------------- Archive Cabinet Tauri IPC Commands ----------------

#[tauri::command]
async fn archive_get_info(state: State<'_, LocalServerState>) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || st.get_archive_info())
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn archive_pick_root(state: State<'_, LocalServerState>) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    let Some(_picker_guard) = st.try_acquire_picker() else {
        return Err("系统文件夹选择窗口已打开，请先完成或取消当前选择".to_string());
    };
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = _picker_guard;
        match pick_folder_native_with_prompt("选择三尺台档案柜存储目录")? {
            Some(path_str) => {
                st.approve_picked_dir(std::path::Path::new(&path_str));
                Ok(serde_json::json!({ "ok": true, "cancelled": false, "path": path_str }))
            }
            None => Ok(serde_json::json!({ "ok": true, "cancelled": true })),
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn archive_set_root(
    state: State<'_, LocalServerState>,
    target_dir: Option<String>,
    mode: String,
    migrate: Option<bool>,
) -> Result<serde_json::Value, String> {
    let st = state.inner().clone();
    let target = target_dir
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);
    let do_migrate = migrate.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || st.set_archive_root(target, &mode, do_migrate))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn archive_list_dir(
    state: State<'_, LocalServerState>,
    rel_path: Option<String>,
    show_hidden: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let rel = rel_path.unwrap_or_default();
    let hidden = show_hidden.unwrap_or(false);
    let entries = tauri::async_runtime::spawn_blocking(move || archive_fs::list_dir(&root, &rel, hidden))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "entries": entries }))
}

#[tauri::command]
async fn archive_tree(
    state: State<'_, LocalServerState>,
    rel_path: Option<String>,
    max_depth: Option<usize>,
    show_hidden: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let rel = rel_path.unwrap_or_default();
    let depth = max_depth.unwrap_or(4);
    let hidden = show_hidden.unwrap_or(false);
    let nodes = tauri::async_runtime::spawn_blocking(move || archive_fs::get_tree(&root, &rel, depth, hidden))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "nodes": nodes }))
}

#[tauri::command]
async fn archive_search(
    state: State<'_, LocalServerState>,
    query: String,
    scope_rel_path: Option<String>,
    limit: Option<usize>,
    show_hidden: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let scope = scope_rel_path.unwrap_or_default();
    let lim = limit.unwrap_or(100);
    let hidden = show_hidden.unwrap_or(false);
    let entries =
        tauri::async_runtime::spawn_blocking(move || archive_fs::search_entries(&root, &query, &scope, lim, hidden))
            .await
            .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "entries": entries }))
}

#[tauri::command]
async fn archive_recent(
    state: State<'_, LocalServerState>,
    limit: Option<usize>,
    show_hidden: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let lim = limit.unwrap_or(30);
    let hidden = show_hidden.unwrap_or(false);
    let entries = tauri::async_runtime::spawn_blocking(move || archive_fs::list_recent_files(&root, lim, hidden))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "entries": entries }))
}

#[tauri::command]
async fn archive_mkdir(state: State<'_, LocalServerState>, rel_path: String) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let entry = tauri::async_runtime::spawn_blocking(move || archive_fs::create_dir(&root, &rel_path))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "entry": entry }))
}

#[tauri::command]
async fn archive_write_file(
    state: State<'_, LocalServerState>,
    rel_path: String,
    base64: String,
    conflict_mode: Option<String>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let mode = conflict_mode.unwrap_or_else(|| "rename".to_string());
    let entry = tauri::async_runtime::spawn_blocking(move || {
        archive_fs::write_file_base64(&root, &rel_path, &base64, &mode)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "entry": entry }))
}

#[tauri::command]
async fn archive_read_file(
    state: State<'_, LocalServerState>,
    rel_path: String,
    max_bytes: Option<u64>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    tauri::async_runtime::spawn_blocking(move || archive_fs::read_file_preview(&root, &rel_path, max_bytes))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn archive_rename(
    state: State<'_, LocalServerState>,
    rel_path: String,
    new_name: String,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    tauri::async_runtime::spawn_blocking(move || archive_fs::rename_item(&root, &rel_path, &new_name))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn archive_move(
    state: State<'_, LocalServerState>,
    src_rel_paths: Vec<String>,
    dest_dir_rel_path: String,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let moved =
        tauri::async_runtime::spawn_blocking(move || archive_fs::move_items(&root, &src_rel_paths, &dest_dir_rel_path))
            .await
            .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "moved": moved }))
}

#[tauri::command]
async fn archive_trash(state: State<'_, LocalServerState>, rel_paths: Vec<String>) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let items = tauri::async_runtime::spawn_blocking(move || archive_fs::trash_items(&root, &rel_paths))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "items": items }))
}

#[tauri::command]
async fn archive_list_trash(state: State<'_, LocalServerState>) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let items = tauri::async_runtime::spawn_blocking(move || archive_fs::list_trash(&root))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "items": items }))
}

#[tauri::command]
async fn archive_restore_trash(state: State<'_, LocalServerState>, ids: Vec<String>) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let restored = tauri::async_runtime::spawn_blocking(move || archive_fs::restore_trash_items(&root, &ids))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "restored": restored }))
}

#[tauri::command]
async fn archive_empty_trash(
    state: State<'_, LocalServerState>,
    ids: Option<Vec<String>>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let removed = tauri::async_runtime::spawn_blocking(move || archive_fs::empty_trash(&root, ids.as_deref()))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "removed": removed }))
}

#[tauri::command]
async fn archive_open_in_os(
    state: State<'_, LocalServerState>,
    rel_path: Option<String>,
    reveal: Option<bool>,
) -> Result<serde_json::Value, String> {
    let (root, _) = state.current_archive_dir();
    let rel = rel_path.unwrap_or_default();
    let rev = reveal.unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || archive_fs::open_or_reveal_in_os(&root, &rel, rev))
        .await
        .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true }))
}

#[tauri::command]
async fn archive_import_native(
    state: State<'_, LocalServerState>,
    dest_dir_rel_path: Option<String>,
) -> Result<serde_json::Value, String> {
    let Some(_picker_guard) = state.try_acquire_picker() else {
        return Err("系统文件选择窗口已打开，请先完成或取消当前选择".to_string());
    };
    let (root, _) = state.current_archive_dir();
    let dest = dest_dir_rel_path.unwrap_or_default();
    let entries = tauri::async_runtime::spawn_blocking(move || {
        let _guard = _picker_guard;
        archive_fs::import_native_files(&root, &dest)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(serde_json::json!({ "ok": true, "entries": entries }))
}

// ---------------- MCP Management & AppLock Tauri IPC Commands ----------------

#[tauri::command]
fn mcp_get_status(state: State<'_, LocalServerState>) -> serde_json::Value {
    mcp::http::build_mcp_status_json(&state)
}

#[tauri::command]
fn mcp_update_config(
    app: AppHandle,
    state: State<'_, LocalServerState>,
    patch: mcp::config::McpConfigPatch,
) -> Result<serde_json::Value, String> {
    let data_dir = state.current_data_dir();
    let saved = {
        let _guard = state.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        mcp::config::apply_mcp_config_patch(&data_dir, patch)?
    };
    if !saved.enabled {
        state.mcp_sse_hub.disconnect_all();
    } else {
        state.mcp_sse_hub.broadcast_tools_list_changed();
    }
    let status = mcp::http::build_mcp_status_json(&state);
    let _ = app.emit("sct-mcp-event", serde_json::json!({ "kind": "config", "status": status }));
    Ok(status)
}

#[tauri::command]
fn mcp_rotate_token(app: AppHandle, state: State<'_, LocalServerState>) -> Result<serde_json::Value, String> {
    let data_dir = state.current_data_dir();
    {
        let _guard = state.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
        mcp::config::rotate_mcp_token(&data_dir)?;
    }
    state.mcp_sse_hub.disconnect_all();
    let status = mcp::http::build_mcp_status_json(&state);
    let _ = app.emit("sct-mcp-event", serde_json::json!({ "kind": "config", "status": status }));
    Ok(status)
}

#[tauri::command]
fn mcp_list_audit(state: State<'_, LocalServerState>, limit: Option<usize>) -> serde_json::Value {
    let data_dir = state.current_data_dir();
    let entries = mcp::audit::read_audit_entries(&data_dir, limit.unwrap_or(120).clamp(1, 300));
    serde_json::json!({ "ok": true, "entries": entries })
}

#[tauri::command]
fn mcp_clear_audit(state: State<'_, LocalServerState>) -> Result<serde_json::Value, String> {
    let data_dir = state.current_data_dir();
    let _guard = state.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
    mcp::audit::clear_audit_entries(&data_dir)?;
    Ok(serde_json::json!({ "ok": true }))
}

#[tauri::command]
fn mcp_rollback_snapshot(
    app: AppHandle,
    state: State<'_, LocalServerState>,
    snapshot_key: String,
) -> Result<serde_json::Value, String> {
    let data_dir = state.current_data_dir();
    let _guard = state.io_lock.lock().map_err(|_| "lock poisoned".to_string())?;
    let updated_at = mcp::audit::restore_sync_data_from_snapshot(&data_dir, &snapshot_key)?;
    let _ = app.emit(
        "sct-sync-updated",
        serde_json::json!({ "updatedAt": updated_at, "source": "mcp-rollback" }),
    );
    Ok(serde_json::json!({ "ok": true, "updatedAt": updated_at }))
}

#[tauri::command]
fn sync_applock_state(
    app: AppHandle,
    state: State<'_, LocalServerState>,
    enabled: bool,
    locked: bool,
    explicit_disable: Option<bool>,
) -> serde_json::Value {
    let applied = state.set_app_lock_state(enabled, locked, explicit_disable.unwrap_or(false));
    let status = mcp::http::build_mcp_status_json(&state);
    if applied {
        let _ = app.emit("sct-mcp-event", serde_json::json!({ "kind": "config", "status": status }));
    }
    status
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .manage(ExitFlag(AtomicBool::new(false)))
        .setup(|app| {
            let state = start_local_server(app.handle().clone()).map_err(std::io::Error::other)?;
            let prefs = state.read_prefs();
            let launch_url = state.bridge_url();
            app.manage(state);

            if prefs.default_open_mode == "browser" {
                let _ = open_system_browser(&launch_url, &prefs.preferred_browser);
                minimize_main_window(&app.handle().clone());
            } else {
                focus_main_window(&app.handle().clone());
            }

            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let app_handle = window.app_handle();
                if app_handle.state::<ExitFlag>().0.load(Ordering::SeqCst) {
                    return;
                }
                let behavior = app_handle.state::<LocalServerState>().read_prefs().close_behavior;
                match behavior.as_str() {
                    "exit" => {
                        mcp::config::remove_runtime_beacon(&app_handle.state::<LocalServerState>().default_data_dir);
                        app_handle.state::<ExitFlag>().0.store(true, Ordering::SeqCst);
                        app_handle.exit(0);
                    }
                    "minimize" => {
                        api.prevent_close();
                        hide_or_minimize_main_window(app_handle);
                    }
                    _ => {
                        api.prevent_close();
                        if let Some(wv) = app_handle.get_webview_window("main") {
                            let _ = wv.eval("window.dispatchEvent(new CustomEvent('sct-close-requested'))");
                        }
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_local_bridge_info,
            pull_sync_data,
            push_sync_data,
            open_in_browser,
            set_launch_prefs,
            apply_close_action,
            get_data_dir_info,
            pick_data_dir,
            change_data_dir,
            open_data_dir,
            pull_personal_prefs,
            push_personal_prefs,
            write_disk_snapshot,
            delete_disk_snapshot,
            list_disk_snapshots,
            save_protected_snapshot,
            check_github_update,
            download_update_asset,
            open_downloaded_installer,
            pick_export_save_path,
            write_exported_file,
            pick_export_dir,
            write_exported_file_in_dir,
            release_export_dir,
            reveal_exported_path,
            archive_get_info,
            archive_pick_root,
            archive_set_root,
            archive_list_dir,
            archive_tree,
            archive_search,
            archive_recent,
            archive_mkdir,
            archive_write_file,
            archive_read_file,
            archive_rename,
            archive_move,
            archive_trash,
            archive_list_trash,
            archive_restore_trash,
            archive_empty_trash,
            archive_open_in_os,
            archive_import_native,
            mcp_get_status,
            mcp_update_config,
            mcp_rotate_token,
            mcp_list_audit,
            mcp_clear_audit,
            mcp_rollback_snapshot,
            sync_applock_state
        ])
        .build(tauri::generate_context!())
        .expect("error while building 三尺台");

    app.run(|app_handle, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen {
            has_visible_windows,
            ..
        } = event
        {
            if !has_visible_windows {
                focus_main_window(app_handle);
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = (app_handle, event);
        }
    });
}
