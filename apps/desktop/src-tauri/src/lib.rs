mod credentials;
mod desktop_prefs;
mod sync_manager;

use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use base64::Engine;
use core_rs::{
    Attachment, CalendarStatsBundle, CoolDogStore, CreateMemoInput,
    DailyReviewResult, HeatmapDay, ListMemosQuery, MemoDetail, MonthStats, OverviewStats,
    ReviewRule, SyncClient, SyncClientConfig, SyncReport, TagTreeNode, UpdateMemoInput,
};
use desktop_prefs::{
    default_device_name, is_auto_launch_enabled, is_launched_from_autostart, set_auto_launch,
    DesktopPrefs,
};
use serde::Serialize;
use sync_manager::{SyncManager, SyncRuntimeConfig, SyncStatusSnapshot};
use tauri::{
    http::Response,
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};

const TRAY_ID: &str = "cooldog-main-tray";

struct AppState {
    store: Arc<Mutex<CoolDogStore>>,
    sync: Arc<SyncManager>,
    data_dir: PathBuf,
    minimize_to_tray: AtomicBool,
    is_quitting: AtomicBool,
}

#[derive(Debug, Serialize)]
struct SettingsBundle {
    review_rule: ReviewRule,
    auto_launch: bool,
    minimize_to_tray: bool,
    sync_enabled: bool,
    server_url: String,
    device_name: String,
    has_sync_token: bool,
}

fn show_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn sync_tray_icon(app: &AppHandle, enabled: bool) -> Result<(), String> {
    if !enabled {
        if let Some(tray) = app.remove_tray_by_id(TRAY_ID) {
            let _ = tray.set_visible(false);
        }
        return Ok(());
    }

    if let Some(tray) = app.tray_by_id(TRAY_ID) {
        let _ = tray.set_visible(true);
        return Ok(());
    }

    let show_item = MenuItem::with_id(app, "tray_show", "显示主窗口", true, None::<&str>)
        .map_err(map_err)?;
    let separator = PredefinedMenuItem::separator(app).map_err(map_err)?;
    let quit_item = MenuItem::with_id(app, "tray_quit", "退出 CoolDogFlomo", true, None::<&str>)
        .map_err(map_err)?;
    let menu = Menu::with_items(app, &[&show_item, &separator, &quit_item]).map_err(map_err)?;

    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("CoolDogFlomo")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "tray_show" => show_main_window(app),
            "tray_quit" => {
                if let Some(state) = app.try_state::<AppState>() {
                    state.is_quitting.store(true, Ordering::SeqCst);
                }
                app.exit(0);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
            | TrayIconEvent::DoubleClick {
                button: MouseButton::Left,
                ..
            } = event
            {
                show_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    builder.build(app).map_err(map_err)?;
    Ok(())
}

fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn normalize_server_url(url: &str) -> String {
    url.trim().trim_end_matches('/').to_string()
}

fn lock_store<'a>(
    state: &'a State<'a, AppState>,
) -> Result<std::sync::MutexGuard<'a, CoolDogStore>, String> {
    state
        .store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())
}

#[tauri::command(async)]
fn create_memo(state: State<'_, AppState>, input: CreateMemoInput) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?.create_memo(input).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn update_memo(
    state: State<'_, AppState>,
    id: String,
    input: UpdateMemoInput,
) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?.update_memo(&id, input).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn get_memo(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    lock_store(&state)?.get_memo(&id).map_err(map_err)
}

#[tauri::command(async)]
fn list_memos(state: State<'_, AppState>, query: ListMemosQuery) -> Result<Vec<MemoDetail>, String> {
    lock_store(&state)?.list_memos(&query).map_err(map_err)
}

#[tauri::command(async)]
fn toggle_pin(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?.toggle_pin(&id).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn toggle_star(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?.toggle_star(&id).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn set_review_excluded(
    state: State<'_, AppState>,
    id: String,
    excluded: bool,
) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?
        .set_review_excluded(&id, excluded)
        .map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn mark_reviewed(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?.mark_reviewed(&id).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn soft_delete_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lock_store(&state)?.soft_delete_memo(&id).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(())
}

#[tauri::command(async)]
fn restore_memo(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let res = lock_store(&state)?.restore_memo(&id).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn purge_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lock_store(&state)?.purge_memo(&id).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(())
}

#[tauri::command(async)]
fn empty_trash(state: State<'_, AppState>) -> Result<u32, String> {
    let count = lock_store(&state)?.empty_trash().map_err(map_err)?;
    if count > 0 {
        state.sync.notify_local_write();
    }
    Ok(count)
}

#[tauri::command(async)]
fn stage_attachment_bytes(state: State<'_, AppState>, bytes: Vec<u8>) -> Result<Attachment, String> {
    lock_store(&state)?.stage_attachment(&bytes).map_err(map_err)
}

#[tauri::command(async)]
fn stage_attachment_file(state: State<'_, AppState>, path: String) -> Result<Attachment, String> {
    let bytes = std::fs::read(&path).map_err(map_err)?;
    lock_store(&state)?.stage_attachment(&bytes).map_err(map_err)
}

#[tauri::command(async)]
fn cancel_staged_attachment(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lock_store(&state)?
        .cancel_staged_attachment(&id)
        .map_err(map_err)
}

#[tauri::command]
async fn get_attachment_data_url(
    state: State<'_, AppState>,
    id: String,
    thumb: bool,
) -> Result<String, String> {
    let sync = Arc::clone(&state.sync);
    let (mime, bytes) = tauri::async_runtime::spawn_blocking(move || {
        sync.get_or_fetch_attachment_bytes(&id, thumb)
    })
    .await
    .map_err(map_err)??;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{b64}"))
}

#[tauri::command(async)]
fn get_tag_tree(state: State<'_, AppState>) -> Result<Vec<TagTreeNode>, String> {
    lock_store(&state)?.get_tag_tree().map_err(map_err)
}

#[tauri::command(async)]
fn suggest_tags(
    state: State<'_, AppState>,
    prefix: String,
    limit: Option<usize>,
) -> Result<Vec<String>, String> {
    lock_store(&state)?
        .suggest_tags(&prefix, limit.unwrap_or(15))
        .map_err(map_err)
}

#[tauri::command(async)]
fn toggle_tag_pin(state: State<'_, AppState>, path: String) -> Result<bool, String> {
    let res = lock_store(&state)?.toggle_tag_pin(&path).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn rename_tag(
    state: State<'_, AppState>,
    old_path: String,
    new_path: String,
) -> Result<u32, String> {
    let res = lock_store(&state)?
        .rename_tag(&old_path, &new_path)
        .map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command(async)]
fn clean_empty_tags(state: State<'_, AppState>) -> Result<u32, String> {
    let res = lock_store(&state)?.clean_empty_tags().map_err(map_err)?;
    if res > 0 {
        state.sync.notify_local_write();
    }
    Ok(res)
}

#[tauri::command(async)]
fn get_overview_stats(state: State<'_, AppState>) -> Result<OverviewStats, String> {
    lock_store(&state)?.get_overview_stats().map_err(map_err)
}

#[tauri::command(async)]
fn get_heatmap(state: State<'_, AppState>, days: Option<u32>) -> Result<Vec<HeatmapDay>, String> {
    lock_store(&state)?
        .get_heatmap(days.unwrap_or(91))
        .map_err(map_err)
}

#[tauri::command(async)]
fn get_current_month_heatmap(state: State<'_, AppState>) -> Result<MonthStats, String> {
    lock_store(&state)?
        .get_current_month_heatmap()
        .map_err(map_err)
}

#[tauri::command(async)]
fn get_calendar_stats(state: State<'_, AppState>) -> Result<CalendarStatsBundle, String> {
    lock_store(&state)?.get_calendar_stats().map_err(map_err)
}

#[tauri::command(async)]
fn get_daily_review(state: State<'_, AppState>) -> Result<DailyReviewResult, String> {
    lock_store(&state)?.get_daily_review().map_err(map_err)
}

#[tauri::command(async)]
fn random_walk_next(
    state: State<'_, AppState>,
    visited_ids: Vec<String>,
    current_id: Option<String>,
) -> Result<Option<MemoDetail>, String> {
    lock_store(&state)?
        .random_walk_next(&visited_ids, current_id.as_deref())
        .map_err(map_err)
}

#[tauri::command(async)]
fn get_settings_bundle(state: State<'_, AppState>) -> Result<SettingsBundle, String> {
    let store = lock_store(&state)?;
    let review_rule = store.get_review_rule().map_err(map_err)?;
    let auto_launch = is_auto_launch_enabled().unwrap_or(false);
    let minimize_to_tray = state.minimize_to_tray.load(Ordering::Relaxed);
    let prefs = DesktopPrefs::load(&state.data_dir);
    let has_sync_token = credentials::load_master_token()
        .ok()
        .flatten()
        .is_some();
    let device_name = if prefs.device_name.trim().is_empty() {
        default_device_name()
    } else {
        prefs.device_name
    };
    Ok(SettingsBundle {
        review_rule,
        auto_launch,
        minimize_to_tray,
        sync_enabled: prefs.sync_enabled,
        server_url: prefs.server_url,
        device_name,
        has_sync_token,
    })
}

#[tauri::command(async)]
fn set_review_rule(state: State<'_, AppState>, rule: ReviewRule) -> Result<(), String> {
    lock_store(&state)?.set_review_rule(&rule).map_err(map_err)?;
    state.sync.notify_local_write();
    Ok(())
}

#[tauri::command(async)]
fn set_auto_launch_enabled(enabled: bool) -> Result<bool, String> {
    set_auto_launch(enabled)?;
    is_auto_launch_enabled()
}

#[tauri::command]
fn set_minimize_to_tray(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    let previous = state.minimize_to_tray.load(Ordering::Relaxed);
    sync_tray_icon(&app, enabled)?;
    let mut prefs = DesktopPrefs::load(&state.data_dir);
    prefs.minimize_to_tray = enabled;
    if let Err(err) = prefs.save(&state.data_dir) {
        let _ = sync_tray_icon(&app, previous);
        return Err(err);
    }
    state.minimize_to_tray.store(enabled, Ordering::SeqCst);
    Ok(enabled)
}

// -----------------------------------------------------------------------------
// Phase 2 Cloud Sync Commands
// -----------------------------------------------------------------------------

#[tauri::command(async)]
fn get_sync_status(state: State<'_, AppState>) -> SyncStatusSnapshot {
    state.sync.status_snapshot()
}

#[tauri::command(async)]
fn save_sync_config(
    state: State<'_, AppState>,
    sync_enabled: bool,
    server_url: String,
    device_name: String,
    master_token: Option<String>,
) -> Result<SyncStatusSnapshot, String> {
    let clean_url = normalize_server_url(&server_url);
    let clean_device = if device_name.trim().is_empty() {
        default_device_name()
    } else {
        device_name.trim().to_string()
    };

    let mut prefs = DesktopPrefs::load(&state.data_dir);
    let url_changed = prefs.server_url != clean_url && !clean_url.is_empty();
    let new_token = master_token
        .as_deref()
        .map(str::trim)
        .filter(|t| !t.is_empty());

    // Same rule as `test_sync_connection`: the stored token is never reused for a different host,
    // otherwise saving an attacker-chosen URL would make the next sync send it there.
    if url_changed && new_token.is_none() {
        return Err("更换服务器地址时请重新输入 MASTER_API_TOKEN".to_string());
    }
    if let Some(tok) = new_token {
        credentials::save_master_token(tok)?;
    }

    prefs.sync_enabled = sync_enabled;
    prefs.server_url = clean_url.clone();
    prefs.device_name = clean_device.clone();
    prefs.save(&state.data_dir)?;

    if url_changed {
        // A different server knows nothing about this library: push everything again.
        lock_store(&state)?.prepare_full_resync().map_err(map_err)?;
    }

    let effective_token = credentials::load_master_token()?;
    let snap = state.sync.update_config(SyncRuntimeConfig {
        enabled: sync_enabled,
        server_url: clean_url,
        device_name: clean_device,
        master_token: effective_token,
    });
    Ok(snap)
}

#[tauri::command(async)]
fn clear_sync_token(state: State<'_, AppState>) -> Result<SyncStatusSnapshot, String> {
    credentials::delete_master_token()?;
    let mut prefs = DesktopPrefs::load(&state.data_dir);
    prefs.sync_enabled = false;
    prefs.save(&state.data_dir)?;

    let snap = state.sync.update_config(SyncRuntimeConfig {
        enabled: false,
        server_url: prefs.server_url,
        device_name: prefs.device_name,
        master_token: None,
    });
    Ok(snap)
}

#[tauri::command]
async fn test_sync_connection(
    state: State<'_, AppState>,
    server_url: String,
    master_token: Option<String>,
    device_name: Option<String>,
) -> Result<(), String> {
    let token = match master_token.filter(|s| !s.trim().is_empty()) {
        Some(t) => t,
        None => {
            // The stored token may only ever be sent to the server it was saved for; otherwise any
            // script running in the webview could exfiltrate it to a URL of its choosing.
            let saved_url = DesktopPrefs::load(&state.data_dir).server_url;
            if saved_url.is_empty() || normalize_server_url(&server_url) != saved_url {
                return Err("测试新的服务器地址时请重新输入 MASTER_API_TOKEN".to_string());
            }
            credentials::load_master_token()?
                .ok_or_else(|| "请先输入 MASTER_API_TOKEN".to_string())?
        }
    };
    let client = SyncClient::new(SyncClientConfig {
        server_url,
        master_token: token,
        device_name: device_name.unwrap_or_else(default_device_name),
    })
    .map_err(map_err)?;
    client.test_connection().await.map_err(map_err)
}

#[tauri::command]
async fn trigger_sync_now(state: State<'_, AppState>) -> Result<SyncReport, String> {
    state.sync.sync_now().await
}

#[tauri::command]
fn trigger_focus_sync(state: State<'_, AppState>) {
    state.sync.request_focus_sync();
}

#[tauri::command(async)]
fn reset_sync_cursors(state: State<'_, AppState>) -> Result<(), String> {
    lock_store(&state)?.reset_sync_cursors().map_err(map_err)?;
    state.sync.request_focus_sync();
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // Asynchronous: a cache miss downloads from Cloud Run, which must never block the UI thread.
        .register_asynchronous_uri_scheme_protocol("cooldog-media", |ctx, request, responder| {
            let not_found = || Response::builder().status(404).body(Vec::new()).unwrap();
            let Some(state) = ctx.app_handle().try_state::<AppState>() else {
                responder.respond(not_found());
                return;
            };
            let sync = Arc::clone(&state.sync);
            let uri = request.uri();
            let id = uri.path().trim_start_matches('/').to_string();
            let thumb = uri
                .query()
                .map(|q| q.contains("thumb=1") || q.contains("thumb=true"))
                .unwrap_or(false);

            tauri::async_runtime::spawn_blocking(move || {
                let response = match sync.get_or_fetch_attachment_bytes(&id, thumb) {
                    Ok((mime, bytes)) => Response::builder()
                        .status(200)
                        .header("Content-Type", mime)
                        .header("Cache-Control", "public, max-age=31536000")
                        .body(bytes)
                        .unwrap(),
                    Err(_) => not_found(),
                };
                responder.respond(response);
            });
        })
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");
            let store = CoolDogStore::open(&data_dir).expect("failed to open CoolDogStore");
            // Auto-purge trash items older than 30 days on startup
            let _ = store.purge_expired_trash(30);
            let desktop_prefs = DesktopPrefs::load(&data_dir);
            let minimize_to_tray = desktop_prefs.minimize_to_tray;
            let stored_token = credentials::load_master_token().ok().flatten();
            let device_name = if desktop_prefs.device_name.trim().is_empty() {
                default_device_name()
            } else {
                desktop_prefs.device_name.clone()
            };

            let store_arc = Arc::new(Mutex::new(store));
            let sync_mgr = SyncManager::start(
                app.handle().clone(),
                Arc::clone(&store_arc),
                SyncRuntimeConfig {
                    enabled: desktop_prefs.sync_enabled,
                    server_url: desktop_prefs.server_url.clone(),
                    device_name,
                    master_token: stored_token,
                },
            );

            app.manage(AppState {
                store: store_arc,
                sync: sync_mgr,
                data_dir,
                minimize_to_tray: AtomicBool::new(minimize_to_tray),
                is_quitting: AtomicBool::new(false),
            });

            if minimize_to_tray {
                if let Err(err) = sync_tray_icon(app.handle(), true) {
                    eprintln!("failed to initialize system tray: {err}");
                } else if is_launched_from_autostart() {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.hide();
                    }
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            match event {
                WindowEvent::CloseRequested { api, .. } => {
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        let keep_in_tray = state.minimize_to_tray.load(Ordering::Relaxed);
                        let quitting = state.is_quitting.load(Ordering::Relaxed);
                        if keep_in_tray && !quitting {
                            api.prevent_close();
                            let _ = window.hide();
                        }
                    }
                }
                WindowEvent::Focused(true) => {
                    if let Some(state) = window.app_handle().try_state::<AppState>() {
                        state.sync.request_focus_sync();
                    }
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            create_memo,
            update_memo,
            get_memo,
            list_memos,
            toggle_pin,
            toggle_star,
            set_review_excluded,
            mark_reviewed,
            soft_delete_memo,
            restore_memo,
            purge_memo,
            empty_trash,
            stage_attachment_bytes,
            stage_attachment_file,
            cancel_staged_attachment,
            get_attachment_data_url,
            get_tag_tree,
            suggest_tags,
            toggle_tag_pin,
            rename_tag,
            clean_empty_tags,
            get_overview_stats,
            get_heatmap,
            get_current_month_heatmap,
            get_calendar_stats,
            get_daily_review,
            random_walk_next,
            get_settings_bundle,
            set_review_rule,
            set_auto_launch_enabled,
            set_minimize_to_tray,
            get_sync_status,
            save_sync_config,
            clear_sync_token,
            test_sync_connection,
            trigger_sync_now,
            trigger_focus_sync,
            reset_sync_cursors,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CoolDogFlomo desktop");
}
