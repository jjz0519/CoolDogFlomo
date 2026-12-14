mod credentials;
mod desktop_prefs;
mod single_instance;
mod sync_manager;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use base64::Engine;
use core_rs::{
    process_and_save_image, sanitize_image_mime, validate_safe_id, validate_server_url, Attachment,
    CalendarStatsBundle, CoolDogStore, CreateMemoInput, DailyReviewResult, HeatmapDay,
    HybridSearchResponse, ListMemosQuery, MemoDetail, MemoViewFilter, MonthStats, OverviewStats,
    RandomWalkCandidatesResult, ReviewRule, SyncClient, SyncClientConfig, SyncReport, TagTreeNode,
    UpdateMemoInput, BUCKET_TIMEZONE, MAX_INPUT_IMAGE_BYTES,
};
use desktop_prefs::{
    default_device_name, is_auto_launch_enabled, is_launched_from_autostart, set_auto_launch,
    DesktopPrefs,
};
use serde::Serialize;
use single_instance::InstanceGuard;
use sync_manager::{SyncManager, SyncRuntimeConfig, SyncStatusSnapshot};
use tauri::{
    http::{Method, Response},
    ipc::{InvokeBody, Request as IpcRequest},
    menu::{Menu, MenuItem, PredefinedMenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Emitter, Manager, RunEvent, State, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;

const TRAY_ID: &str = "cooldog-main-tray";
const EVENT_EXTERNAL_WRITE: &str = "cooldog://external-write";

struct AppState {
    store: Arc<Mutex<CoolDogStore>>,
    sync: Arc<SyncManager>,
    data_dir: PathBuf,
    attachments_dir: PathBuf,
    prefs_lock: Mutex<()>,
    minimize_to_tray: AtomicBool,
    is_quitting: AtomicBool,
    /// Keeps an exclusive OS-level instance lock and activation listener alive for the process.
    instance_guard: InstanceGuard,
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
        if window.is_minimized().unwrap_or(false) {
            let _ = window.unminimize();
        }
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
                    state.is_quitting.store(true, Ordering::Release);
                    state.instance_guard.shutdown();
                    state.sync.shutdown();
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

fn lock_prefs<'a>(
    state: &'a State<'a, AppState>,
) -> Result<std::sync::MutexGuard<'a, ()>, String> {
    state
        .prefs_lock
        .lock()
        .map_err(|_| "prefs lock poisoned".to_string())
}

fn read_bounded_regular_file(path: &Path) -> Result<Vec<u8>, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("无法读取文件信息: {e}"))?;
    if !meta.is_file() {
        return Err("仅支持选择普通图片文件".to_string());
    }
    if meta.len() as usize > MAX_INPUT_IMAGE_BYTES {
        return Err(format!(
            "图片体积超过上限（最大 {} MiB）",
            MAX_INPUT_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    let file = File::open(path).map_err(|e| format!("打开图片失败: {e}"))?;
    let mut buf = Vec::with_capacity(meta.len().min(MAX_INPUT_IMAGE_BYTES as u64) as usize);
    file.take((MAX_INPUT_IMAGE_BYTES as u64) + 1)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取图片失败: {e}"))?;
    if buf.len() > MAX_INPUT_IMAGE_BYTES {
        return Err(format!(
            "图片体积超过上限（最大 {} MiB）",
            MAX_INPUT_IMAGE_BYTES / (1024 * 1024)
        ));
    }
    Ok(buf)
}

#[tauri::command]
async fn create_memo(state: State<'_, AppState>, input: CreateMemoInput) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .create_memo(input)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn update_memo(
    state: State<'_, AppState>,
    id: String,
    input: UpdateMemoInput,
) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .update_memo(&id, input)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn get_memo(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_memo(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn list_memos(state: State<'_, AppState>, query: ListMemosQuery) -> Result<Vec<MemoDetail>, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .list_memos(&query)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn hybrid_search(
    state: State<'_, AppState>,
    query: ListMemosQuery,
    enable_semantic: bool,
) -> Result<HybridSearchResponse, String> {
    let trimmed_kw = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);

    let mut fallback_reason: Option<String> = None;
    let mut query_vec: Option<Vec<u8>> = None;

    if enable_semantic
        && trimmed_kw.is_some()
        && !matches!(query.view, MemoViewFilter::Trash)
    {
        let store_check = Arc::clone(&state.store);
        let embedded_count = tauri::async_runtime::spawn_blocking(move || {
            store_check
                .lock()
                .ok()
                .and_then(|s| s.count_embedded_active_memos().ok())
                .unwrap_or(0)
        })
        .await
        .unwrap_or(0);

        if embedded_count == 0 {
            fallback_reason = Some("本地暂无卡片向量，等待同步回填".to_string());
        } else if let Some(client) = state.sync.active_client() {
            match client.embed_query(trimmed_kw.as_deref().unwrap()).await {
                Ok(v) => query_vec = Some(v),
                Err(_) => {
                    fallback_reason = Some("离线或云端暂不可用，已降级为本地 FTS5".to_string());
                }
            }
        } else {
            fallback_reason = Some("未启用云端同步，已降级为本地 FTS5".to_string());
        }
    }

    let store = Arc::clone(&state.store);
    let mut resp = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .hybrid_search(&query, query_vec.as_deref())
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;

    if !resp.semantic_used && resp.semantic_fallback_reason.is_none() {
        resp.semantic_fallback_reason = fallback_reason;
    }
    Ok(resp)
}

#[tauri::command]
async fn random_walk_candidates(
    state: State<'_, AppState>,
    visited_ids: Vec<String>,
    exclude_ids: Vec<String>,
    current_id: Option<String>,
    count: Option<u32>,
) -> Result<RandomWalkCandidatesResult, String> {
    let store = Arc::clone(&state.store);
    let target_count = count.unwrap_or(3);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .random_walk_candidates(&visited_ids, &exclude_ids, current_id.as_deref(), target_count)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn toggle_pin(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .toggle_pin(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn toggle_star(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .toggle_star(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn set_review_excluded(
    state: State<'_, AppState>,
    id: String,
    excluded: bool,
) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .set_review_excluded(&id, excluded)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn mark_reviewed(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .mark_reviewed(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn soft_delete_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .soft_delete_memo(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(())
}

#[tauri::command]
async fn restore_memo(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .restore_memo(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn purge_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .purge_memo(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(())
}

#[tauri::command]
async fn empty_trash(state: State<'_, AppState>) -> Result<u32, String> {
    let store = Arc::clone(&state.store);
    let count = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .empty_trash()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    if count > 0 {
        state.sync.notify_local_write();
    }
    Ok(count)
}

/// Stage an image from raw binary IPC payload (or legacy JSON `{ bytes }`), decoding/resizing
/// outside the SQLite mutex to keep the DB responsive.
#[tauri::command]
async fn stage_attachment_bytes(
    state: State<'_, AppState>,
    request: IpcRequest<'_>,
) -> Result<Attachment, String> {
    let bytes: Vec<u8> = match request.body() {
        InvokeBody::Raw(raw) => raw.clone(),
        InvokeBody::Json(val) => {
            #[derive(serde::Deserialize)]
            struct BytesPayload {
                bytes: Vec<u8>,
            }
            let parsed: BytesPayload = serde_json::from_value(val.clone())
                .map_err(|e| format!("无效的图片字节参数: {e}"))?;
            parsed.bytes
        }
    };
    if bytes.is_empty() {
        return Err("图片数据为空".to_string());
    }
    if bytes.len() > MAX_INPUT_IMAGE_BYTES {
        return Err(format!(
            "图片体积超过上限（最大 {} MiB）",
            MAX_INPUT_IMAGE_BYTES / (1024 * 1024)
        ));
    }

    let attachments_dir = state.attachments_dir.clone();
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        // CPU-heavy decode/resize/encode runs strictly outside the SQLite mutex!
        let processed =
            process_and_save_image(&attachments_dir, &bytes, BUCKET_TIMEZONE).map_err(map_err)?;
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .record_staged_attachment(processed)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

/// Open the native OS image file picker directly in Rust so the webview never supplies
/// arbitrary filesystem paths, then decode/resize off the DB lock and stage selected images.
#[tauri::command]
async fn pick_and_stage_attachments(
    app: AppHandle,
    state: State<'_, AppState>,
) -> Result<Vec<Attachment>, String> {
    let attachments_dir = state.attachments_dir.clone();
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app
            .dialog()
            .file()
            .set_title("选择图片")
            .add_filter("图片", &["png", "jpg", "jpeg", "webp", "gif", "bmp"])
            .blocking_pick_files()
        else {
            return Ok(Vec::new());
        };

        let mut staged = Vec::with_capacity(picked.len());
        for file_path in picked {
            let Some(path) = file_path.as_path() else {
                continue;
            };
            let bytes = read_bounded_regular_file(path)?;
            let processed = process_and_save_image(&attachments_dir, &bytes, BUCKET_TIMEZONE)
                .map_err(map_err)?;
            let att = store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?
                .record_staged_attachment(processed)
                .map_err(map_err)?;
            staged.push(att);
        }
        Ok(staged)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn cancel_staged_attachment(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .cancel_staged_attachment(&id)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_staged_attachments(
    state: State<'_, AppState>,
    ids: Vec<String>,
) -> Result<Vec<Attachment>, String> {
    for id in &ids {
        validate_safe_id(id, "attachment_id").map_err(map_err)?;
    }
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_staged_attachments(&ids)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_attachment_data_url(
    state: State<'_, AppState>,
    id: String,
    thumb: bool,
) -> Result<String, String> {
    validate_safe_id(&id, "attachment_id").map_err(map_err)?;
    let (mime, bytes, _is_fallback) = state.sync.get_or_fetch_attachment_bytes(&id, thumb).await?;
    let safe_mime = sanitize_image_mime(&mime);
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{safe_mime};base64,{b64}"))
}

/// Safely open an external http/https/mailto URL in the user's default browser without shell parsing.
#[tauri::command]
async fn open_external_url(url: String) -> Result<(), String> {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err("无效的外部链接".to_string());
    }
    let lower = trimmed.to_ascii_lowercase();
    if !(lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:"))
    {
        return Err("仅允许打开 http / https / mailto 外部链接".to_string());
    }
    let owned = trimmed.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        #[cfg(target_os = "windows")]
        let status = Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", &owned])
            .spawn();
        #[cfg(target_os = "macos")]
        let status = Command::new("open").arg(&owned).spawn();
        #[cfg(target_os = "linux")]
        let status = Command::new("xdg-open").arg(&owned).spawn();
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        let status: std::io::Result<std::process::Child> = Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "unsupported platform",
        ));

        status.map(|_| ()).map_err(|e| format!("无法打开外部链接: {e}"))
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_tag_tree(state: State<'_, AppState>) -> Result<Vec<TagTreeNode>, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_tag_tree()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn suggest_tags(
    state: State<'_, AppState>,
    prefix: String,
    limit: Option<usize>,
) -> Result<Vec<String>, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .suggest_tags(&prefix, limit.unwrap_or(15))
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn toggle_tag_pin(state: State<'_, AppState>, path: String) -> Result<bool, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .toggle_tag_pin(&path)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn rename_tag(
    state: State<'_, AppState>,
    old_path: String,
    new_path: String,
) -> Result<u32, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .rename_tag(&old_path, &new_path)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(res)
}

#[tauri::command]
async fn clean_empty_tags(state: State<'_, AppState>) -> Result<u32, String> {
    let store = Arc::clone(&state.store);
    let res = tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .clean_empty_tags()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    if res > 0 {
        state.sync.notify_local_write();
    }
    Ok(res)
}

#[tauri::command]
async fn get_overview_stats(state: State<'_, AppState>) -> Result<OverviewStats, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_overview_stats()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_heatmap(state: State<'_, AppState>, days: Option<u32>) -> Result<Vec<HeatmapDay>, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_heatmap(days.unwrap_or(91))
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_current_month_heatmap(state: State<'_, AppState>) -> Result<MonthStats, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_current_month_heatmap()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_month_heatmap(
    state: State<'_, AppState>,
    year: i32,
    month: u32,
) -> Result<MonthStats, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_month_heatmap(year, month)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_calendar_stats(state: State<'_, AppState>) -> Result<CalendarStatsBundle, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_calendar_stats()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_daily_review(state: State<'_, AppState>) -> Result<DailyReviewResult, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .get_daily_review()
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn random_walk_next(
    state: State<'_, AppState>,
    visited_ids: Vec<String>,
    current_id: Option<String>,
) -> Result<Option<MemoDetail>, String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .random_walk_next(&visited_ids, current_id.as_deref())
            .map_err(map_err)
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn get_settings_bundle(state: State<'_, AppState>) -> Result<SettingsBundle, String> {
    // Release DB mutex immediately after reading review_rule — never hold it across registry/keyring I/O.
    let review_rule = lock_store(&state)?.get_review_rule().map_err(map_err)?;
    let minimize_to_tray = state.minimize_to_tray.load(Ordering::Acquire);
    let data_dir = state.data_dir.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let auto_launch = is_auto_launch_enabled().unwrap_or(false);
        let prefs = DesktopPrefs::load(&data_dir);
        let has_sync_token = match credentials::load_master_token() {
            Ok(opt) => opt.is_some(),
            Err(e) => {
                eprintln!("warning: failed to inspect OS keyring in get_settings_bundle: {e}");
                false
            }
        };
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
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
async fn set_review_rule(state: State<'_, AppState>, rule: ReviewRule) -> Result<(), String> {
    let store = Arc::clone(&state.store);
    tauri::async_runtime::spawn_blocking(move || {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .set_review_rule(&rule)
            .map_err(map_err)
    })
    .await
    .map_err(map_err)??;
    state.sync.notify_local_write();
    Ok(())
}

#[tauri::command]
async fn set_auto_launch_enabled(enabled: bool) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        set_auto_launch(enabled)?;
        is_auto_launch_enabled()
    })
    .await
    .map_err(map_err)?
}

#[tauri::command]
fn set_minimize_to_tray(
    app: AppHandle,
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<bool, String> {
    let _prefs_guard = lock_prefs(&state)?;
    let previous = state.minimize_to_tray.load(Ordering::Acquire);
    sync_tray_icon(&app, enabled)?;
    let mut prefs = DesktopPrefs::load(&state.data_dir);
    prefs.minimize_to_tray = enabled;
    if let Err(err) = prefs.save(&state.data_dir) {
        let _ = sync_tray_icon(&app, previous);
        return Err(err);
    }
    state.minimize_to_tray.store(enabled, Ordering::Release);
    Ok(enabled)
}

// -----------------------------------------------------------------------------
// Phase 2 Cloud Sync Commands
// -----------------------------------------------------------------------------

#[tauri::command]
async fn get_sync_status(state: State<'_, AppState>) -> Result<SyncStatusSnapshot, String> {
    Ok(state.sync.status_snapshot())
}

#[tauri::command]
async fn save_sync_config(
    state: State<'_, AppState>,
    sync_enabled: bool,
    server_url: String,
    device_name: String,
    master_token: Option<String>,
) -> Result<SyncStatusSnapshot, String> {
    let raw_url = normalize_server_url(&server_url);
    let clean_url = if raw_url.is_empty() {
        String::new()
    } else {
        validate_server_url(&raw_url).map_err(map_err)?
    };
    let clean_device = if device_name.trim().is_empty() {
        default_device_name()
    } else {
        device_name.trim().to_string()
    };

    // Serialize with any in-flight sync cycle so prepare_full_resync / config swap can never
    // interleave with an active push/pull targeting the old server!
    let _sync_guard = state.sync.lock_sync_cycle().await;

    let (url_changed, effective_enabled, effective_token) = {
        let _prefs_guard = lock_prefs(&state)?;
        let mut prefs = DesktopPrefs::load(&state.data_dir);
        let url_changed = prefs.server_url != clean_url && !clean_url.is_empty();
        let new_token = master_token
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty());

        // Never reuse a stored token for a different host (prevents token exfiltration).
        if url_changed && new_token.is_none() {
            return Err("更换服务器地址时请重新输入 MASTER_API_TOKEN".to_string());
        }

        // Persist prefs FIRST, then update OS keyring — rolling back prefs if keyring fails so
        // the keyring token and saved server_url can never desynchronize!
        let previous_prefs = prefs.clone();
        let next_enabled = sync_enabled && !clean_url.is_empty();
        prefs.sync_enabled = next_enabled;
        prefs.server_url = clean_url.clone();
        prefs.device_name = clean_device.clone();
        prefs.save(&state.data_dir)?;

        let cred_res: Result<(), String> = if clean_url.is_empty() && new_token.is_none() {
            credentials::delete_master_token()
        } else if let Some(tok) = new_token {
            credentials::save_master_token(tok)
        } else {
            Ok(())
        };
        if let Err(err) = cred_res {
            let _ = previous_prefs.save(&state.data_dir);
            return Err(err);
        }

        let effective_token = credentials::load_master_token()?;
        (url_changed, next_enabled, effective_token)
    };

    if url_changed {
        // A different server knows nothing about this library: push everything again.
        lock_store(&state)?.prepare_full_resync().map_err(map_err)?;
    }

    let snap = state.sync.update_config(SyncRuntimeConfig {
        enabled: effective_enabled,
        server_url: clean_url,
        device_name: clean_device,
        master_token: effective_token,
    });
    Ok(snap)
}

#[tauri::command]
async fn clear_sync_token(state: State<'_, AppState>) -> Result<SyncStatusSnapshot, String> {
    let _sync_guard = state.sync.lock_sync_cycle().await;
    let (server_url, device_name) = {
        let _prefs_guard = lock_prefs(&state)?;
        credentials::delete_master_token()?;
        let mut prefs = DesktopPrefs::load(&state.data_dir);
        prefs.sync_enabled = false;
        prefs.save(&state.data_dir)?;
        (prefs.server_url, prefs.device_name)
    };

    let snap = state.sync.update_config(SyncRuntimeConfig {
        enabled: false,
        server_url,
        device_name,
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
    let validated_url = validate_server_url(&server_url).map_err(map_err)?;
    let token = match master_token.filter(|s| !s.trim().is_empty()) {
        Some(t) => t,
        None => {
            // The stored token may only ever be sent to the server it was saved for; otherwise any
            // script running in the webview could exfiltrate it to a URL of its choosing.
            let saved_url = {
                let _prefs_guard = lock_prefs(&state)?;
                DesktopPrefs::load(&state.data_dir).server_url
            };
            if saved_url.is_empty() || validated_url != saved_url {
                return Err("测试新的服务器地址时请重新输入 MASTER_API_TOKEN".to_string());
            }
            credentials::load_master_token()?
                .ok_or_else(|| "请先输入 MASTER_API_TOKEN".to_string())?
        }
    };
    let client = SyncClient::new(SyncClientConfig {
        server_url: validated_url,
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

#[tauri::command]
async fn reset_sync_cursors(state: State<'_, AppState>) -> Result<(), String> {
    let _sync_guard = state.sync.lock_sync_cycle().await;
    lock_store(&state)?.reset_sync_cursors().map_err(map_err)?;
    drop(_sync_guard);
    state.sync.request_focus_sync();
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // Asynchronous: a cache miss downloads from Cloud Run, which must never block the UI thread.
        .register_asynchronous_uri_scheme_protocol("cooldog-media", |ctx, request, responder| {
            let build_empty = |status: u16| {
                Response::builder()
                    .status(status)
                    .body(Vec::new())
                    .unwrap_or_default()
            };
            if request.method() != Method::GET && request.method() != Method::HEAD {
                responder.respond(build_empty(405));
                return;
            }
            let Some(state) = ctx.app_handle().try_state::<AppState>() else {
                responder.respond(build_empty(404));
                return;
            };
            let sync = Arc::clone(&state.sync);
            let uri = request.uri();
            let id = uri.path().trim_start_matches('/').to_string();
            if validate_safe_id(&id, "attachment_id").is_err() {
                responder.respond(build_empty(400));
                return;
            }
            let thumb = uri
                .query()
                .map(|q| {
                    q.split('&')
                        .any(|pair| pair == "thumb=1" || pair == "thumb=true")
                })
                .unwrap_or(false);

            tauri::async_runtime::spawn(async move {
                let response = match sync.get_or_fetch_attachment_bytes(&id, thumb).await {
                    Ok((mime, bytes, is_fallback)) => {
                        let safe_mime = sanitize_image_mime(&mime);
                        let cache_control = if is_fallback {
                            "no-store"
                        } else {
                            "private, max-age=31536000, immutable"
                        };
                        Response::builder()
                            .status(200)
                            .header("Content-Type", safe_mime)
                            .header("X-Content-Type-Options", "nosniff")
                            .header("Cache-Control", cache_control)
                            .body(bytes)
                            .unwrap_or_else(|_| build_empty(500))
                    }
                    Err(_) => build_empty(404),
                };
                responder.respond(response);
            });
        })
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");
            let instance_lock = match single_instance::try_acquire(&data_dir) {
                Ok(lock) => lock,
                Err(msg) => {
                    if !is_launched_from_autostart() {
                        single_instance::signal_existing_instance(&data_dir);
                    }
                    eprintln!("{msg}");
                    std::process::exit(0);
                }
            };
            let app_for_activate = app.handle().clone();
            let app_for_ext_write = app.handle().clone();
            let instance_guard = instance_lock.into_guard_with_listeners(
                move || {
                    let app_handle = app_for_activate.clone();
                    let _ = app_for_activate.run_on_main_thread(move || {
                        if let Some(state) = app_handle.try_state::<AppState>() {
                            if state.is_quitting.load(Ordering::Acquire) {
                                return;
                            }
                        }
                        show_main_window(&app_handle);
                    });
                },
                move || {
                    if let Some(state) = app_for_ext_write.try_state::<AppState>() {
                        if state.is_quitting.load(Ordering::Acquire) {
                            return;
                        }
                        state.sync.notify_local_write();
                    }
                    let _ = app_for_ext_write.emit(EVENT_EXTERNAL_WRITE, ());
                },
            );
            let store = CoolDogStore::open(&data_dir).expect("failed to open CoolDogStore");
            let attachments_dir = store.attachments_dir().to_path_buf();
            // Auto-purge trash items older than 30 days on startup
            let _ = store.purge_expired_trash(30);
            let desktop_prefs = DesktopPrefs::load(&data_dir);
            let minimize_to_tray = desktop_prefs.minimize_to_tray;
            let (stored_token, startup_cred_err) = match credentials::load_master_token() {
                Ok(tok) => (tok, None),
                Err(e) => {
                    eprintln!("warning: failed to read OS keyring on startup: {e}");
                    (None, Some(e))
                }
            };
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
                startup_cred_err,
            );

            app.manage(AppState {
                store: store_arc,
                sync: sync_mgr,
                data_dir,
                attachments_dir,
                prefs_lock: Mutex::new(()),
                minimize_to_tray: AtomicBool::new(minimize_to_tray),
                is_quitting: AtomicBool::new(false),
                instance_guard,
            });

            let should_start_hidden = if minimize_to_tray {
                match sync_tray_icon(app.handle(), true) {
                    Ok(()) => is_launched_from_autostart(),
                    Err(err) => {
                        eprintln!("failed to initialize system tray: {err}");
                        if let Some(state) = app.try_state::<AppState>() {
                            state.minimize_to_tray.store(false, Ordering::Release);
                        }
                        false
                    }
                }
            } else {
                false
            };

            if !should_start_hidden {
                show_main_window(app.handle());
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
                        let keep_in_tray = state.minimize_to_tray.load(Ordering::Acquire);
                        let quitting = state.is_quitting.load(Ordering::Acquire);
                        let tray_exists = window.app_handle().tray_by_id(TRAY_ID).is_some();
                        if keep_in_tray && !quitting && tray_exists {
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
            hybrid_search,
            toggle_pin,
            toggle_star,
            set_review_excluded,
            mark_reviewed,
            soft_delete_memo,
            restore_memo,
            purge_memo,
            empty_trash,
            stage_attachment_bytes,
            pick_and_stage_attachments,
            cancel_staged_attachment,
            get_staged_attachments,
            get_attachment_data_url,
            open_external_url,
            get_tag_tree,
            suggest_tags,
            toggle_tag_pin,
            rename_tag,
            clean_empty_tags,
            get_overview_stats,
            get_heatmap,
            get_current_month_heatmap,
            get_month_heatmap,
            get_calendar_stats,
            get_daily_review,
            random_walk_next,
            random_walk_candidates,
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
        .build(tauri::generate_context!())
        .expect("error while building CoolDogFlomo desktop");

    app.run(|app_handle, event| match event {
        RunEvent::ExitRequested { .. } => {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.is_quitting.store(true, Ordering::Release);
                state.instance_guard.shutdown();
                state.sync.shutdown();
            }
        }
        #[cfg(target_os = "macos")]
        RunEvent::Reopen {
            has_visible_windows,
            ..
        } => {
            if !has_visible_windows {
                show_main_window(app_handle);
            }
        }
        _ => {}
    });
}
