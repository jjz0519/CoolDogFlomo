use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use core_rs::embedding::{encode_embedding_b64, EMBEDDING_DIM};
use core_rs::time::{
    now_utc_iso, today_in_tz, utc_to_local_year_month, validate_safe_id,
    validate_safe_setting_key, BUCKET_TIMEZONE,
};
use core_rs::{
    extension_for_mime, is_allowed_image_mime, sanitize_image_mime, sha256_hex,
    AttachmentUploadMetadata, EmbedQueryRequest, EmbedQueryResponse, InlineEmbeddingAck,
    RemoteAttachment, SyncCursors, SyncPullRequest, SyncPullResponse, SyncPushRequest,
    SyncPushResponse, WebhookMemoRequest, SYNC_PULL_PAGE_LIMIT,
};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tower_http::trace::TraceLayer;

use crate::auth::{MasterAuth, OidcVerifier, WebhookAuth};
use crate::config::ServerConfig;
use crate::drive::DriveStorage;
use crate::embedding::{EmbeddingClient, EmbeddingTaskType};
use crate::error::{ServerError, ServerResult};
use crate::repository::{CloudAttachment, CloudRepository, InlineEmbeddingCandidate};
use crate::service::flush::run_flush;

const INLINE_PUSH_EMBED_MAX_ITEMS: usize = 5;
const INLINE_PUSH_EMBED_CONCURRENCY: usize = 3;
const INLINE_PUSH_EMBED_BUDGET: Duration = Duration::from_secs(4);
const INLINE_WEBHOOK_EMBED_BUDGET: Duration = Duration::from_secs(3);

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<ServerConfig>,
    pub repo: Arc<dyn CloudRepository>,
    pub drive: Arc<dyn DriveStorage>,
    pub embedding: Arc<dyn EmbeddingClient>,
    pub oidc: OidcVerifier,
}

pub fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(healthz))
        .route("/api/v1/health", get(healthz))
        .route("/api/v1/sync/push", post(sync_push))
        .route("/api/v1/sync/pull", post(sync_pull))
        .route("/api/v1/embed/query", post(embed_query))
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
    _auth: MasterAuth,
    State(state): State<AppState>,
    Json(req): Json<SyncPushRequest>,
) -> ServerResult<Json<SyncPushResponse>> {
    if req.mutations.len() > 200 {
        return Err(ServerError::BadRequest(
            "push batch exceeds maximum size of 200 mutations".into(),
        ));
    }

    // Pre-validate every mutation BEFORE applying any, preventing partial commits on invalid batches.
    for mutation in &req.mutations {
        match mutation.entity_type.as_str() {
            "memos" => {
                validate_safe_id(&mutation.entity_id, "memo entity_id")?;
            }
            "tags" => {
                let path = mutation
                    .payload
                    .get("path")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&mutation.entity_id);
                if path.trim().is_empty() {
                    return Err(ServerError::BadRequest("tag path cannot be empty".into()));
                }
            }
            "settings" => {
                let key = mutation
                    .payload
                    .get("key")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&mutation.entity_id);
                validate_safe_setting_key(key)?;
            }
            other => {
                return Err(ServerError::BadRequest(format!(
                    "unsupported entity_type '{other}'"
                )));
            }
        }
    }

    let mut resp = SyncPushResponse {
        results: Vec::with_capacity(req.mutations.len()),
        ..Default::default()
    };

    // Deduplicate inline embedding candidates by memo_id (keeping the latest mutation's content)
    // and preserve insertion order for the first 5 candidates.
    let mut cand_order: Vec<String> = Vec::new();
    let mut cand_map: HashMap<String, InlineEmbeddingCandidate> = HashMap::new();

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
                for cand in outcome.embedding_candidates {
                    if !cand_map.contains_key(&cand.memo_id) {
                        cand_order.push(cand.memo_id.clone());
                    }
                    cand_map.insert(cand.memo_id.clone(), cand);
                }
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
            _ => unreachable!("entity_type pre-validated above"),
        }
    }

    // Best-effort inline embedding generation for up to 5 active memos (budget 4s, concurrency 3).
    // Any timeout, quota cap, or upstream error leaves `embedding_pending = true` for `/internal/flush`.
    if state.embedding.is_enabled() && !cand_order.is_empty() {
        let candidates: Vec<InlineEmbeddingCandidate> = cand_order
            .into_iter()
            .filter_map(|id| cand_map.remove(&id))
            .take(INLINE_PUSH_EMBED_MAX_ITEMS)
            .collect();
        resp.inline_embeddings = generate_inline_embeddings(&state, candidates).await;
    }

    Ok(Json(resp))
}

async fn generate_inline_embeddings(
    state: &AppState,
    candidates: Vec<InlineEmbeddingCandidate>,
) -> Vec<InlineEmbeddingAck> {
    let today_nz = today_in_tz(BUCKET_TIMEZONE).format("%Y-%m-%d").to_string();
    let daily_limit = state.config.daily_embedding_limit;
    // Reserve quota once upfront for this small batch to avoid concurrent Firestore contention on system_state/global.
    let desired = candidates.len();
    let allowed_count = match state
        .repo
        .try_consume_embedding_quota(&today_nz, desired as u64, daily_limit)
        .await
    {
        Ok(true) => desired,
        Ok(false) => {
            let mut grabbed = 0usize;
            for _ in 0..desired {
                match state
                    .repo
                    .try_consume_embedding_quota(&today_nz, 1, daily_limit)
                    .await
                {
                    Ok(true) => grabbed += 1,
                    Ok(false) => break,
                    Err(e) => {
                        tracing::warn!(error = %e, "inline push quota check failed");
                        break;
                    }
                }
            }
            if grabbed == 0 {
                tracing::info!("inline push embedding skipped: daily quota reached");
            }
            grabbed
        }
        Err(e) => {
            tracing::warn!(error = %e, "inline push quota check failed");
            return Vec::new();
        }
    };
    if allowed_count == 0 {
        return Vec::new();
    }

    let sem = Arc::new(Semaphore::new(INLINE_PUSH_EMBED_CONCURRENCY));
    let mut set: JoinSet<Option<InlineEmbeddingAck>> = JoinSet::new();

    for cand in candidates.into_iter().take(allowed_count) {
        let repo = Arc::clone(&state.repo);
        let embedding = Arc::clone(&state.embedding);
        let sem = Arc::clone(&sem);
        set.spawn(async move {
            let _permit = sem.acquire().await.ok()?;

            let vec_bytes = match embedding
                .embed_one(&cand.content, EmbeddingTaskType::RetrievalDocument)
                .await
            {
                Ok(v) => v,
                Err(e) => {
                    tracing::warn!(memo_id = %cand.memo_id, error = %e, "inline push embedding failed");
                    return None;
                }
            };
            let b64 = encode_embedding_b64(&vec_bytes);
            match repo
                .save_memo_embedding_if_hash_matches(&cand.memo_id, &cand.content_hash, &b64)
                .await
            {
                Ok(true) => Some(InlineEmbeddingAck {
                    memo_id: cand.memo_id,
                    content_hash: cand.content_hash,
                    embedding_i8: b64,
                }),
                Ok(false) => None,
                Err(e) => {
                    tracing::warn!(memo_id = %cand.memo_id, error = %e, "inline push save embedding failed");
                    None
                }
            }
        });
    }

    let mut out = Vec::new();
    let collect = async {
        while let Some(res) = set.join_next().await {
            if let Ok(Some(ack)) = res {
                out.push(ack);
            }
        }
    };
    if tokio::time::timeout(INLINE_PUSH_EMBED_BUDGET, collect)
        .await
        .is_err()
    {
        tracing::info!(
            completed = out.len(),
            "inline push embedding hit 4s time budget; remaining memos deferred to flush"
        );
        set.abort_all();
    }
    out
}

async fn embed_query(
    _auth: MasterAuth,
    State(state): State<AppState>,
    Json(req): Json<EmbedQueryRequest>,
) -> ServerResult<Json<EmbedQueryResponse>> {
    let trimmed = req.query.trim();
    let char_len = trimmed.chars().count();
    if char_len == 0 || char_len > 500 {
        return Err(ServerError::BadRequest(
            "query length must be between 1 and 500 characters".into(),
        ));
    }
    if !state.embedding.is_enabled() {
        return Err(ServerError::ServiceUnavailable(
            "embedding backend is disabled".into(),
        ));
    }

    let today_nz = today_in_tz(BUCKET_TIMEZONE).format("%Y-%m-%d").to_string();
    let allowed = state
        .repo
        .try_consume_embedding_quota(&today_nz, 1, state.config.daily_embedding_limit)
        .await?;
    if !allowed {
        return Err(ServerError::TooManyRequests(
            "daily embedding quota limit reached".into(),
        ));
    }

    let vec_bytes = state
        .embedding
        .embed_one(trimmed, EmbeddingTaskType::RetrievalQuery)
        .await?;
    Ok(Json(EmbedQueryResponse {
        dim: EMBEDDING_DIM,
        embedding_i8: encode_embedding_b64(&vec_bytes),
    }))
}

async fn sync_pull(
    _auth: MasterAuth,
    State(state): State<AppState>,
    Json(req): Json<SyncPullRequest>,
) -> ServerResult<Json<SyncPullResponse>> {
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
    _auth: MasterAuth,
    State(state): State<AppState>,
    mut multipart: Multipart,
) -> ServerResult<Json<RemoteAttachment>> {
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
                meta = Some(
                    serde_json::from_str(&text)
                        .map_err(|e| ServerError::BadRequest(format!("invalid metadata json: {e}")))?,
                );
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
    if file_bytes.is_empty() {
        return Err(ServerError::BadRequest("attachment file cannot be empty".into()));
    }
    let thumb_bytes = thumb_bytes.unwrap_or_else(|| file_bytes.clone());

    validate_safe_id(&meta.id, "attachment.id")?;
    validate_safe_id(&meta.memo_id, "attachment.memo_id")?;

    if !is_allowed_image_mime(&meta.mime_type) {
        return Err(ServerError::BadRequest(format!(
            "unsupported image mime_type '{}'",
            meta.mime_type
        )));
    }
    let safe_mime = sanitize_image_mime(&meta.mime_type);
    let actual_sha256 = sha256_hex(&file_bytes);
    if !meta.sha256.is_empty() && !meta.sha256.eq_ignore_ascii_case(&actual_sha256) {
        return Err(ServerError::BadRequest(
            "uploaded attachment sha256 does not match file bytes".into(),
        ));
    }
    let actual_size = file_bytes.len() as u64;

    if let Some(existing) = state.repo.get_attachment(&meta.id).await? {
        // Never resurrect an attachment the server already deleted; the client picks up the
        // deleted record on its next pull and drops its local copy.
        if existing.remote.deleted_at.is_some() {
            return Ok(Json(existing.remote));
        }
        // Immutable attachment content check: reject conflicting sha256 for the same attachment ID.
        if !existing.remote.sha256.is_empty()
            && !existing.remote.sha256.eq_ignore_ascii_case(&actual_sha256)
        {
            return Err(ServerError::Conflict(format!(
                "attachment {} already exists with different content",
                meta.id
            )));
        }
        // Idempotent retry: this attachment ID with matching sha256 already has Drive IDs.
        if existing.remote.drive_file_id.is_some()
            && existing.remote.thumb_drive_file_id.is_some()
        {
            return Ok(Json(existing.remote));
        }
    }

    // Only store images that still belong to an existing, non-purged memo.
    let memo = state.repo.get_memo(&meta.memo_id).await?;
    match memo {
        None => {
            return Err(ServerError::NotFound(format!(
                "parent memo {} does not exist yet; push memo before uploading attachment",
                meta.memo_id
            )));
        }
        Some(m) if m.remote.purged_at.is_some() || !m.remote.attachment_ids.contains(&meta.id) => {
            let now = now_utc_iso();
            let rejected = CloudAttachment {
                remote: RemoteAttachment {
                    id: meta.id,
                    memo_id: meta.memo_id,
                    mime_type: safe_mime,
                    width: meta.width,
                    height: meta.height,
                    size_bytes: actual_size,
                    sha256: actual_sha256,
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
        Some(_) => {}
    }

    let (year, month) = parse_rel_year_month(&meta.drive_rel_path);
    let ext = extension_for_mime(&safe_mime);
    let canonical_rel_path = format!("Attachments/{year}/{month}/{}.{ext}", meta.id);

    let folder_id = state
        .drive
        .ensure_folder_path(
            state.repo.as_ref(),
            &[&state.config.drive_root_folder, "Attachments", &year, &month],
        )
        .await?;

    let main_name = format!("{}.{ext}", meta.id);
    let thumb_name = format!("{}_thumb.{ext}", meta.id);

    // Reuse files left by an earlier attempt that failed midway, instead of creating duplicates.
    let existing_main = state.drive.find_file_in_folder(&folder_id, &main_name).await?;
    let drive_file_id = state
        .drive
        .upload_or_update_file(
            &folder_id,
            &main_name,
            existing_main.as_deref(),
            &safe_mime,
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
            &safe_mime,
            thumb_bytes,
        )
        .await?;

    let cloud_att = CloudAttachment {
        remote: RemoteAttachment {
            id: meta.id,
            memo_id: meta.memo_id,
            mime_type: safe_mime,
            width: meta.width,
            height: meta.height,
            size_bytes: actual_size,
            sha256: actual_sha256,
            drive_file_id: Some(drive_file_id),
            thumb_drive_file_id: Some(thumb_drive_file_id),
            drive_rel_path: canonical_rel_path,
            updated_at: meta.updated_at,
            server_updated_at: String::new(),
            deleted_at: None,
        },
        drive_deleted_at: None,
    };

    // Section 3.3.3: save transactionally; marks parent memo's month dirty (or marks deleted if
    // parent memo was purged/modified concurrently during Drive upload).
    let saved = state.repo.save_attachment(cloud_att, true).await?;
    Ok(Json(saved.remote))
}

#[derive(Deserialize)]
struct AttachmentQuery {
    #[serde(default)]
    thumb: Option<String>,
}

async fn download_attachment(
    _auth: MasterAuth,
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<AttachmentQuery>,
) -> ServerResult<Response> {
    validate_safe_id(&id, "attachment_id")?;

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
    let raw_ct = if att.remote.mime_type.is_empty() {
        mime.as_str()
    } else {
        att.remote.mime_type.as_str()
    };
    let content_type = sanitize_image_mime(raw_ct);

    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CACHE_CONTROL, "private, max-age=31536000, immutable")
        .body(Body::from(bytes))
        .map_err(|e| ServerError::Internal(format!("failed building response: {e}")))
}

async fn webhook_create_memo(
    _auth: WebhookAuth,
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<WebhookMemoRequest>,
) -> ServerResult<impl IntoResponse> {
    let idem_key = headers
        .get("Idempotency-Key")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut resp = state.repo.create_webhook_memo(idem_key, &req).await?;
    if !resp.idempotent_replay
        && state.embedding.is_enabled()
        && !resp.memo.content.trim().is_empty()
    {
        let today_nz = today_in_tz(BUCKET_TIMEZONE).format("%Y-%m-%d").to_string();
        let memo_id = resp.memo.id.clone();
        let hash = resp.memo.content_hash.clone();
        let content = resp.memo.content.clone();
        let inline_fut = async {
            if state
                .repo
                .try_consume_embedding_quota(&today_nz, 1, state.config.daily_embedding_limit)
                .await
                .unwrap_or(false)
            {
                if let Ok(vec_bytes) = state
                    .embedding
                    .embed_one(&content, EmbeddingTaskType::RetrievalDocument)
                    .await
                {
                    let b64 = encode_embedding_b64(&vec_bytes);
                    if state
                        .repo
                        .save_memo_embedding_if_hash_matches(&memo_id, &hash, &b64)
                        .await
                        .unwrap_or(false)
                    {
                        return Some(b64);
                    }
                }
            }
            None
        };
        if let Ok(Some(b64)) = tokio::time::timeout(INLINE_WEBHOOK_EMBED_BUDGET, inline_fut).await {
            resp.memo.embedding_i8 = Some(b64);
            resp.memo.embedding_content_hash = Some(hash);
        }
    }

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
        state.embedding.as_ref(),
        &state.config,
        force_backup,
    )
    .await?;

    // Return 500 when sub-tasks recorded errors so Cloud Monitoring / Scheduler raises an alert (Section 6.3).
    let status = if summary.errors.is_empty() {
        tracing::info!(
            purged_trash = summary.purged_trash,
            deleted_drive_attachments = summary.deleted_drive_attachments,
            rendered_months = summary.rendered_months.len(),
            embeddings_generated = summary.embeddings_generated,
            embedding_quota_reached = summary.embedding_quota_reached,
            "internal flush completed"
        );
        StatusCode::OK
    } else {
        tracing::error!(
            embeddings_generated = summary.embeddings_generated,
            embedding_quota_reached = summary.embedding_quota_reached,
            errors = ?summary.errors,
            "internal flush completed with errors"
        );
        StatusCode::INTERNAL_SERVER_ERROR
    };
    Ok((status, Json(summary)))
}

fn parse_rel_year_month(rel_path: &str) -> (String, String) {
    let parts: Vec<&str> = rel_path.split('/').collect();
    if parts.len() >= 3 && parts[0] == "Attachments" {
        let y_ok = parts[1].len() == 4
            && parts[1].bytes().all(|b| b.is_ascii_digit())
            && parts[1]
                .parse::<u32>()
                .is_ok_and(|y| (1970..=2100).contains(&y));
        let m_ok = parts[2].len() == 2
            && parts[2].bytes().all(|b| b.is_ascii_digit())
            && parts[2].parse::<u32>().is_ok_and(|m| (1..=12).contains(&m));
        if y_ok && m_ok {
            return (parts[1].to_string(), parts[2].to_string());
        }
    }
    // Same bucket timezone as every other date-based folder.
    let (year, month) = utc_to_local_year_month(&now_utc_iso(), BUCKET_TIMEZONE)
        .unwrap_or((1970, 1));
    (format!("{year:04}"), format!("{month:02}"))
}
