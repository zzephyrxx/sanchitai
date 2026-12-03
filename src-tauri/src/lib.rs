mod archive_fs;
mod local_server;
mod updater;

use local_server::{
    focus_main_window, hide_or_minimize_main_window, inspect_data_dir, minimize_main_window,
    open_path_in_os, open_system_browser, pick_folder_native, pick_folder_native_with_prompt,
    start_local_server, LocalServerState, PrefsPatch, SyncEnvelope,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Manager, State, WindowEvent};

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
fn focus_desktop_window(app: AppHandle) {
    focus_main_window(&app);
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
            focus_desktop_window,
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
            archive_import_native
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
