use std::sync::Arc;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use core_rs::time::{now_utc_iso, utc_to_local_year_month, BUCKET_TIMEZONE};
use core_rs::{
    AttachmentUploadMetadata, RemoteAttachment, SyncCursors, SyncPullRequest, SyncPullResponse,
    SyncPushRequest, SyncPushResponse, WebhookMemoRequest, SYNC_PULL_PAGE_LIMIT,
};
use serde::Deserialize;
use serde_json::json;
use tower_http::trace::TraceLayer;

use crate::auth::{verify_master_token, verify_webhook_token, OidcVerifier};
use crate::config::ServerConfig;
use crate::drive::DriveStorage;
use crate::error::{ServerError, ServerResult};
use crate::repository::{CloudAttachment, CloudRepository};
use crate::service::flush::run_flush;

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub repo: Arc<dyn CloudRepository>,
    pub drive: Arc<dyn DriveStorage>,
    pub oidc: OidcVerifier,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/v1/sync/push", post(sync_push))
        .route("/api/v1/sync/pull", post(sync_pull))
        .route(
            "/api/v1/sync/attachments/upload",
            post(upload_attachment).layer(DefaultBodyLimit::max(25 * 1024 * 1024)),
        )
        .route("/api/v1/sync/attachments/{id}", get(download_attachment))
        .route("/api/v1/webhook/memo", post(webhook_create_memo))
        .route("/internal/flush", post(internal_flush))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn healthz() -> impl IntoResponse {
    Json(json!({
        "status": "ok",
        "service": "cooldog-server",
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

async fn sync_push(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SyncPushRequest>,
) -> ServerResult<Json<SyncPushResponse>> {
    verify_master_token(&headers, &state.config)?;

    if req.mutations.len() > 200 {
        return Err(ServerError::BadRequest(
            "push batch exceeds maximum size of 200 mutations".into(),
        ));
    }

    let mut resp = SyncPushResponse {
        results: Vec::with_capacity(req.mutations.len()),
        ..Default::default()
    };

    for mutation in &req.mutations {
        match mutation.entity_type.as_str() {
            "memos" => {
                let outcome = state
                    .repo
                    .apply_memo_mutation(&req.device_name, mutation)
                    .await?;
                resp.results.push(outcome.result);
                resp.conflict_copies.extend(outcome.conflict_copy);
                resp.server_memos.extend(outcome.server_memo);
            }
            "tags" => {
                let outcome = state.repo.upsert_tag(mutation).await?;
                resp.results.push(outcome.result);
                resp.server_tags.extend(outcome.server_record);
            }
            "settings" => {
                let outcome = state.repo.upsert_setting(mutation).await?;
                resp.results.push(outcome.result);
                resp.server_settings.extend(outcome.server_record);
            }
            other => {
                return Err(ServerError::BadRequest(format!(
                    "unsupported entity_type '{other}'"
                )));
            }
        }
    }

    Ok(Json(resp))
}

async fn sync_pull(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<SyncPullRequest>,
) -> ServerResult<Json<SyncPullResponse>> {
    verify_master_token(&headers, &state.config)?;

    let limit = req
        .limit
        .unwrap_or(SYNC_PULL_PAGE_LIMIT)
        .clamp(1, SYNC_PULL_PAGE_LIMIT);

    let (memos_res, atts_res, tags_res, settings_res) = tokio::join!(
        state.repo.pull_memos(&req.cursors.memos, limit),
        state.repo.pull_attachments(&req.cursors.attachments, limit),
        state.repo.pull_tags(&req.cursors.tags, limit),
        state.repo.pull_settings(&req.cursors.settings, limit),
    );

    let memos_page = memos_res?;
    let atts_page = atts_res?;
    let tags_page = tags_res?;
    let settings_page = settings_res?;

    let has_more =
        memos_page.has_more || atts_page.has_more || tags_page.has_more || settings_page.has_more;

    Ok(Json(SyncPullResponse {
        memos: memos_page.items,
        attachments: atts_page.items,
        tags: tags_page.items,
        settings: settings_page.items,
        next_cursors: SyncCursors {
            memos: memos_page.next_cursor,
            attachments: atts_page.next_cursor,
            tags: tags_page.next_cursor,
            settings: settings_page.next_cursor,
        },
        has_more,
    }))
}

async fn upload_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    mut multipart: Multipart,
) -> ServerResult<Json<RemoteAttachment>> {
    verify_master_token(&headers, &state.config)?;

    let mut meta: Option<AttachmentUploadMetadata> = None;
    let mut file_bytes: Option<Vec<u8>> = None;
    let mut thumb_bytes: Option<Vec<u8>> = None;

    while let Some(field) = multipart
        .next_field()
        .await
        .map_err(|e| ServerError::BadRequest(format!("invalid multipart payload: {e}")))?
    {
        let name = field.name().unwrap_or("").to_string();
        match name.as_str() {
            "metadata" => {
                let text = field
                    .text()
                    .await
                    .map_err(|e| ServerError::BadRequest(format!("failed reading metadata: {e}")))?;
                meta = Some(serde_json::from_str(&text)?);
            }
            "file" => {
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| ServerError::BadRequest(format!("failed reading file bytes: {e}")))?;
                file_bytes = Some(data.to_vec());
            }
            "thumb" => {
                let data = field
                    .bytes()
                    .await
                    .map_err(|e| ServerError::BadRequest(format!("failed reading thumb bytes: {e}")))?;
                thumb_bytes = Some(data.to_vec());
            }
            _ => {}
        }
    }

    let meta = meta.ok_or_else(|| ServerError::BadRequest("missing 'metadata' field".into()))?;
    let file_bytes =
        file_bytes.ok_or_else(|| ServerError::BadRequest("missing 'file' field".into()))?;
    let thumb_bytes = thumb_bytes.unwrap_or_else(|| file_bytes.clone());

    if meta.id.trim().is_empty() {
        return Err(ServerError::BadRequest("attachment id cannot be empty".into()));
    }

    if let Some(existing) = state.repo.get_attachment(&meta.id).await? {
        // Never resurrect an attachment the server already deleted; the client picks up the
        // deleted record on its next pull and drops its local copy.
        if existing.remote.deleted_at.is_some() {
            return Ok(Json(existing.remote));
        }
        // Idempotent retry: this attachment ID with matching sha256 already has Drive IDs.
        if existing.remote.sha256 == meta.sha256
            && existing.remote.drive_file_id.is_some()
            && existing.remote.thumb_drive_file_id.is_some()
        {
            return Ok(Json(existing.remote));
        }
    }

    // Only store images that still belong to their memo. An image whose memo was purged, or that
    // another device removed before this upload arrived, is recorded as deleted without touching
    // Drive (clients push the memo change before uploading, so a live image is always listed).
    if let Some(memo) = state.repo.get_memo(&meta.memo_id).await? {
        if memo.remote.purged_at.is_some() || !memo.remote.attachment_ids.contains(&meta.id) {
            let now = now_utc_iso();
            let rejected = CloudAttachment {
                remote: RemoteAttachment {
                    id: meta.id,
                    memo_id: meta.memo_id,
                    mime_type: meta.mime_type,
                    width: meta.width,
                    height: meta.height,
                    size_bytes: meta.size_bytes,
                    sha256: meta.sha256,
                    drive_file_id: None,
                    thumb_drive_file_id: None,
                    drive_rel_path: meta.drive_rel_path,
                    updated_at: now.clone(),
                    server_updated_at: String::new(),
                    deleted_at: Some(now.clone()),
                },
                drive_deleted_at: Some(now),
            };
            let saved = state.repo.save_attachment(rejected, false).await?;
            return Ok(Json(saved.remote));
        }
    }

    let (year, month) = parse_rel_year_month(&meta.drive_rel_path);
    let folder_id = state
        .drive
        .ensure_folder_path(
            state.repo.as_ref(),
            &[&state.config.drive_root_folder, "Attachments", &year, &month],
        )
        .await?;

    let main_name = format!("{}.webp", meta.id);
    let thumb_name = format!("{}_thumb.webp", meta.id);

    // Reuse files left by an earlier attempt that failed midway, instead of creating duplicates.
    let existing_main = state.drive.find_file_in_folder(&folder_id, &main_name).await?;
    let drive_file_id = state
        .drive
        .upload_or_update_file(
            &folder_id,
            &main_name,
            existing_main.as_deref(),
            &meta.mime_type,
            file_bytes,
        )
        .await?;
    let existing_thumb = state.drive.find_file_in_folder(&folder_id, &thumb_name).await?;
    let thumb_drive_file_id = state
        .drive
        .upload_or_update_file(
            &folder_id,
            &thumb_name,
            existing_thumb.as_deref(),
            &meta.mime_type,
            thumb_bytes,
        )
        .await?;

    let cloud_att = CloudAttachment {
        remote: RemoteAttachment {
            id: meta.id,
            memo_id: meta.memo_id,
            mime_type: meta.mime_type,
            width: meta.width,
            height: meta.height,
            size_bytes: meta.size_bytes,
            sha256: meta.sha256,
            drive_file_id: Some(drive_file_id),
            thumb_drive_file_id: Some(thumb_drive_file_id),
            drive_rel_path: meta.drive_rel_path,
            updated_at: meta.updated_at,
            server_updated_at: String::new(),
            deleted_at: None,
        },
        drive_deleted_at: None,
    };

    // Section 3.3.3: uploading an attachment marks its parent memo's month dirty.
    let saved = state.repo.save_attachment(cloud_att, true).await?;
    Ok(Json(saved.remote))
}

#[derive(Deserialize)]
struct AttachmentQuery {
    #[serde(default)]
    thumb: Option<String>,
}

async fn download_attachment(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(q): Query<AttachmentQuery>,
) -> ServerResult<Response> {
    verify_master_token(&headers, &state.config)?;

    let want_thumb = matches!(
        q.thumb.as_deref().map(|s| s.to_ascii_lowercase()).as_deref(),
        Some("1" | "true" | "yes")
    );

    let att = state
        .repo
        .get_attachment(&id)
        .await?
        .ok_or_else(|| ServerError::NotFound(format!("attachment {id} not found")))?;

    if att.remote.deleted_at.is_some() {
        return Err(ServerError::NotFound(format!(
            "attachment {id} has been deleted"
        )));
    }

    let drive_id = if want_thumb {
        att.remote
            .thumb_drive_file_id
            .as_deref()
            .or(att.remote.drive_file_id.as_deref())
    } else {
        att.remote
            .drive_file_id
            .as_deref()
            .or(att.remote.thumb_drive_file_id.as_deref())
    }
    .ok_or_else(|| ServerError::NotFound(format!("attachment {id} not uploaded to Drive yet")))?;

    let (mime, bytes) = state.drive.download_file(drive_id).await?;
    let content_type = if att.remote.mime_type.is_empty() {
        mime
    } else {
        att.remote.mime_type
    };

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::CACHE_CONTROL, "private, max-age=31536000, immutable")
        .body(Body::from(bytes))
        .map_err(|e| ServerError::Internal(format!("failed building response: {e}")))
}

async fn webhook_create_memo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<WebhookMemoRequest>,
) -> ServerResult<impl IntoResponse> {
    verify_webhook_token(&headers, &state.config)?;

    let idem_key = headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let resp = state.repo.create_webhook_memo(idem_key, &req).await?;
    let status = if resp.idempotent_replay {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    Ok((status, Json(resp)))
}

#[derive(Deserialize)]
struct FlushQuery {
    #[serde(default)]
    force_backup: Option<String>,
}

async fn internal_flush(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(q): Query<FlushQuery>,
) -> ServerResult<impl IntoResponse> {
    state
        .oidc
        .verify_scheduler_request(&headers, &state.config)
        .await?;

    let force_backup = matches!(
        q.force_backup
            .as_deref()
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("1" | "true" | "yes")
    );

    let summary = run_flush(
        state.repo.as_ref(),
        state.drive.as_ref(),
        &state.config,
        force_backup,
    )
    .await?;

    // Return 500 when sub-tasks recorded errors so Cloud Monitoring / Scheduler raises an alert (Section 6.3).
    let status = if summary.errors.is_empty() {
        StatusCode::OK
    } else {
        StatusCode::INTERNAL_SERVER_ERROR
    };
    Ok((status, Json(summary)))
}

fn parse_rel_year_month(rel_path: &str) -> (String, String) {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() >= 3 && parts[0] == "Attachments" {
        return (parts[1].to_string(), parts[2].to_string());
    }
    // Same bucket timezone as every other date-based folder.
    let (year, month) = utc_to_local_year_month(&now_utc_iso(), BUCKET_TIMEZONE)
        .unwrap_or((1970, 1));
    (format!("{year:04}"), format!("{month:02}"))
}
