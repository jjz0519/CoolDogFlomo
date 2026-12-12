use std::sync::{Arc, Mutex};

use base64::Engine;
use core_rs::{
    detect_system_timezone, Attachment, CalendarStatsBundle, CoolDogStore, CreateMemoInput,
    DailyReviewResult, HeatmapDay, ListMemosQuery, MemoDetail, MonthStats, OverviewStats,
    ReviewRule, TagTreeNode, UpdateMemoInput,
};
use serde::Serialize;
use tauri::{http::Response, Manager, State};

struct AppState {
    store: Arc<Mutex<CoolDogStore>>,
}

#[derive(Debug, Serialize)]
struct SettingsBundle {
    timezone: String,
    system_timezone: String,
    using_system_timezone: bool,
    review_rule: ReviewRule,
}

fn map_err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn lock_store<'a>(state: &'a State<'a, AppState>) -> Result<std::sync::MutexGuard<'a, CoolDogStore>, String> {
    state
        .store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())
}

#[tauri::command]
fn create_memo(state: State<'_, AppState>, input: CreateMemoInput) -> Result<MemoDetail, String> {
    lock_store(&state)?.create_memo(input).map_err(map_err)
}

#[tauri::command]
fn update_memo(
    state: State<'_, AppState>,
    id: String,
    input: UpdateMemoInput,
) -> Result<MemoDetail, String> {
    lock_store(&state)?.update_memo(&id, input).map_err(map_err)
}

#[tauri::command]
fn get_memo(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    lock_store(&state)?.get_memo(&id).map_err(map_err)
}

#[tauri::command]
fn list_memos(state: State<'_, AppState>, query: ListMemosQuery) -> Result<Vec<MemoDetail>, String> {
    lock_store(&state)?.list_memos(&query).map_err(map_err)
}

#[tauri::command]
fn toggle_pin(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    lock_store(&state)?.toggle_pin(&id).map_err(map_err)
}

#[tauri::command]
fn toggle_star(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    lock_store(&state)?.toggle_star(&id).map_err(map_err)
}

#[tauri::command]
fn set_review_excluded(
    state: State<'_, AppState>,
    id: String,
    excluded: bool,
) -> Result<MemoDetail, String> {
    lock_store(&state)?
        .set_review_excluded(&id, excluded)
        .map_err(map_err)
}

#[tauri::command]
fn mark_reviewed(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    lock_store(&state)?.mark_reviewed(&id).map_err(map_err)
}

#[tauri::command]
fn soft_delete_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lock_store(&state)?.soft_delete_memo(&id).map_err(map_err)
}

#[tauri::command]
fn restore_memo(state: State<'_, AppState>, id: String) -> Result<MemoDetail, String> {
    lock_store(&state)?.restore_memo(&id).map_err(map_err)
}

#[tauri::command]
fn purge_memo(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lock_store(&state)?.purge_memo(&id).map_err(map_err)
}

#[tauri::command]
fn empty_trash(state: State<'_, AppState>) -> Result<u32, String> {
    lock_store(&state)?.empty_trash().map_err(map_err)
}

#[tauri::command]
fn stage_attachment_bytes(state: State<'_, AppState>, bytes: Vec<u8>) -> Result<Attachment, String> {
    lock_store(&state)?.stage_attachment(&bytes).map_err(map_err)
}

#[tauri::command]
fn stage_attachment_file(state: State<'_, AppState>, path: String) -> Result<Attachment, String> {
    let bytes = std::fs::read(&path).map_err(map_err)?;
    lock_store(&state)?.stage_attachment(&bytes).map_err(map_err)
}

#[tauri::command]
fn cancel_staged_attachment(state: State<'_, AppState>, id: String) -> Result<(), String> {
    lock_store(&state)?
        .cancel_staged_attachment(&id)
        .map_err(map_err)
}

#[tauri::command]
fn get_attachment_data_url(
    state: State<'_, AppState>,
    id: String,
    thumb: bool,
) -> Result<String, String> {
    let (mime, bytes) = lock_store(&state)?
        .read_attachment_bytes(&id, thumb)
        .map_err(map_err)?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{mime};base64,{b64}"))
}

#[tauri::command]
fn get_tag_tree(state: State<'_, AppState>) -> Result<Vec<TagTreeNode>, String> {
    lock_store(&state)?.get_tag_tree().map_err(map_err)
}

#[tauri::command]
fn suggest_tags(
    state: State<'_, AppState>,
    prefix: String,
    limit: Option<usize>,
) -> Result<Vec<String>, String> {
    lock_store(&state)?
        .suggest_tags(&prefix, limit.unwrap_or(15))
        .map_err(map_err)
}

#[tauri::command]
fn toggle_tag_pin(state: State<'_, AppState>, path: String) -> Result<bool, String> {
    lock_store(&state)?.toggle_tag_pin(&path).map_err(map_err)
}

#[tauri::command]
fn rename_tag(
    state: State<'_, AppState>,
    old_path: String,
    new_path: String,
) -> Result<u32, String> {
    lock_store(&state)?
        .rename_tag(&old_path, &new_path)
        .map_err(map_err)
}

#[tauri::command]
fn clean_empty_tags(state: State<'_, AppState>) -> Result<u32, String> {
    lock_store(&state)?.clean_empty_tags().map_err(map_err)
}

#[tauri::command]
fn get_overview_stats(state: State<'_, AppState>) -> Result<OverviewStats, String> {
    lock_store(&state)?.get_overview_stats().map_err(map_err)
}

#[tauri::command]
fn get_heatmap(state: State<'_, AppState>, days: Option<u32>) -> Result<Vec<HeatmapDay>, String> {
    lock_store(&state)?
        .get_heatmap(days.unwrap_or(91))
        .map_err(map_err)
}

#[tauri::command]
fn get_current_month_heatmap(state: State<'_, AppState>) -> Result<MonthStats, String> {
    lock_store(&state)?
        .get_current_month_heatmap()
        .map_err(map_err)
}

#[tauri::command]
fn get_calendar_stats(state: State<'_, AppState>) -> Result<CalendarStatsBundle, String> {
    lock_store(&state)?.get_calendar_stats().map_err(map_err)
}

#[tauri::command]
fn get_daily_review(state: State<'_, AppState>) -> Result<DailyReviewResult, String> {
    lock_store(&state)?.get_daily_review().map_err(map_err)
}

#[tauri::command]
fn random_walk_next(
    state: State<'_, AppState>,
    visited_ids: Vec<String>,
    current_id: Option<String>,
) -> Result<Option<MemoDetail>, String> {
    lock_store(&state)?
        .random_walk_next(&visited_ids, current_id.as_deref())
        .map_err(map_err)
}

#[tauri::command]
fn get_settings_bundle(state: State<'_, AppState>) -> Result<SettingsBundle, String> {
    let store = lock_store(&state)?;
    let timezone = store.get_timezone_name().map_err(map_err)?;
    let using_system_timezone = store.is_using_system_timezone().map_err(map_err)?;
    let system_timezone = detect_system_timezone();
    let review_rule = store.get_review_rule().map_err(map_err)?;
    Ok(SettingsBundle {
        timezone,
        system_timezone,
        using_system_timezone,
        review_rule,
    })
}

#[tauri::command]
fn set_timezone(state: State<'_, AppState>, timezone: String) -> Result<(), String> {
    lock_store(&state)?.set_timezone(&timezone).map_err(map_err)
}

#[tauri::command]
fn set_review_rule(state: State<'_, AppState>, rule: ReviewRule) -> Result<(), String> {
    lock_store(&state)?.set_review_rule(&rule).map_err(map_err)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol("cooldog-media", |ctx, request| {
            let app = ctx.app_handle();
            let state = app.state::<AppState>();
            let uri = request.uri();
            let path = uri.path().trim_start_matches('/');
            let thumb = uri
                .query()
                .map(|q| q.contains("thumb=1") || q.contains("thumb=true"))
                .unwrap_or(false);

            let result = state
                .store
                .lock()
                .map_err(|_| "lock".to_string())
                .and_then(|s| s.read_attachment_bytes(path, thumb).map_err(map_err));

            match result {
                Ok((mime, bytes)) => Response::builder()
                    .status(200)
                    .header("Content-Type", mime)
                    .header("Cache-Control", "public, max-age=31536000")
                    .body(bytes)
                    .unwrap(),
                Err(_) => Response::builder()
                    .status(404)
                    .body(Vec::new())
                    .unwrap(),
            }
        })
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("failed to resolve app data dir");
            let store = CoolDogStore::open(&data_dir).expect("failed to open CoolDogStore");
            // Auto-purge trash items older than 30 days on startup
            let _ = store.purge_expired_trash(30);
            app.manage(AppState {
                store: Arc::new(Mutex::new(store)),
            });
            Ok(())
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
            set_timezone,
            set_review_rule,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CoolDogFlomo desktop");
}
