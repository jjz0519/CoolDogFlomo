pub mod firestore;
pub mod firestore_value;
pub mod memory;

use std::collections::HashMap;

use async_trait::async_trait;
use chrono_tz::Tz;
use core_rs::time::{
    compare_utc_iso, deterministic_ulid, format_local_datetime, next_ulid, normalize_utc_iso,
    now_utc_iso, parse_utc_iso, utc_to_local_date, utc_to_local_year_month_str, validate_safe_id,
};
use core_rs::{
    content_hash, parse_content, FlagUpdatedAt, MemoSource, PushItemResult, PushItemStatus,
    PushMutation, RemoteAttachment, RemoteMemo, RemoteSetting, RemoteTag, SyncCursor,
    WebhookMemoRequest, WebhookMemoResponse,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{ServerError, ServerResult};

/// Full server-side memo record (includes server-only fields `is_active` and `embedding_pending`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudMemo {
    #[serde(flatten)]
    pub remote: RemoteMemo,
    pub is_active: bool,
    pub embedding_pending: bool,
    /// Consecutive permanent embedding failures for the current `content_hash`; once it reaches
    /// the flush retry cap the memo leaves the pending queue until its content changes.
    #[serde(default)]
    pub embedding_attempts: u32,
}

impl CloudMemo {
    pub fn recompute_derived(&mut self) {
        self.is_active = self.remote.deleted_at.is_none() && self.remote.purged_at.is_none();
    }
}

/// Full server-side attachment record (includes server-only `drive_deleted_at`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudAttachment {
    #[serde(flatten)]
    pub remote: RemoteAttachment,
    #[serde(default)]
    pub drive_deleted_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveMonthState {
    pub month: String,
    #[serde(default)]
    pub drive_file_id: Option<String>,
    pub dirty: bool,
    #[serde(default)]
    pub dirty_since: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SystemState {
    #[serde(default)]
    pub last_backup_at: Option<String>,
    #[serde(default)]
    pub daily_embedding_date: Option<String>,
    #[serde(default)]
    pub daily_embedding_count: u64,
}

#[derive(Debug, Clone)]
pub struct PullPage<T> {
    pub items: Vec<T>,
    pub next_cursor: SyncCursor,
    pub has_more: bool,
}

#[derive(Debug, Clone)]
pub struct InlineEmbeddingCandidate {
    pub memo_id: String,
    pub content_hash: String,
    pub content: String,
}

#[derive(Debug, Clone)]
pub struct MemoPushOutcome {
    pub result: PushItemResult,
    pub conflict_copy: Option<RemoteMemo>,
    /// The server's current record when the mutation left the memo untouched
    /// (tombstone protection), so the client can converge even if its pull skipped it.
    pub server_memo: Option<RemoteMemo>,
    /// Active non-empty memos created/updated by this mutation that now need an embedding.
    pub embedding_candidates: Vec<InlineEmbeddingCandidate>,
}

/// Result of a tag/setting push; `server_record` is set when the server kept its newer value.
#[derive(Debug, Clone)]
pub struct EntityPushOutcome<T> {
    pub result: PushItemResult,
    pub server_record: Option<T>,
}

#[async_trait]
pub trait CloudRepository: Send + Sync {
    async fn apply_memo_mutation(
        &self,
        device_name: &str,
        mutation: &PushMutation,
    ) -> ServerResult<MemoPushOutcome>;

    async fn upsert_tag(&self, mutation: &PushMutation)
        -> ServerResult<EntityPushOutcome<RemoteTag>>;

    async fn upsert_setting(
        &self,
        mutation: &PushMutation,
    ) -> ServerResult<EntityPushOutcome<RemoteSetting>>;

    async fn get_memo(&self, id: &str) -> ServerResult<Option<CloudMemo>>;

    async fn pull_memos(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteMemo>>;

    async fn pull_attachments(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteAttachment>>;

    async fn pull_tags(&self, cursor: &SyncCursor, limit: u32)
        -> ServerResult<PullPage<RemoteTag>>;

    async fn pull_settings(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteSetting>>;

    async fn get_attachment(&self, id: &str) -> ServerResult<Option<CloudAttachment>>;

    async fn save_attachment(
        &self,
        att: CloudAttachment,
        mark_memo_month_dirty: bool,
    ) -> ServerResult<CloudAttachment>;

    async fn create_webhook_memo(
        &self,
        idempotency_key: Option<&str>,
        req: &WebhookMemoRequest,
    ) -> ServerResult<WebhookMemoResponse>;

    async fn list_expired_trash(&self, cutoff_iso: &str, limit: u32) -> ServerResult<Vec<String>>;

    async fn purge_memo_server(&self, memo_id: &str, now_iso: &str) -> ServerResult<()>;

    async fn list_pending_drive_attachment_deletions(
        &self,
        limit: u32,
    ) -> ServerResult<Vec<CloudAttachment>>;

    async fn mark_attachment_drive_deleted(&self, id: &str, now_iso: &str) -> ServerResult<()>;

    async fn list_dirty_months(&self) -> ServerResult<Vec<DriveMonthState>>;

    async fn mark_month_dirty(&self, year_month: &str, now_iso: &str) -> ServerResult<()>;

    async fn mark_all_months_dirty(&self, now_iso: &str) -> ServerResult<usize>;

    async fn clear_month_dirty(
        &self,
        year_month: &str,
        expected_dirty_since: Option<&str>,
        drive_file_id: &str,
    ) -> ServerResult<()>;

    async fn list_active_memos_in_range(
        &self,
        start_utc: &str,
        end_utc: &str,
    ) -> ServerResult<Vec<RemoteMemo>>;

    async fn get_attachments_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, RemoteAttachment>>;

    async fn get_memo_previews_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, String>>;

    async fn get_drive_folder_id(&self, path: &str) -> ServerResult<Option<String>>;

    async fn set_drive_folder_id(&self, path: &str, drive_file_id: &str) -> ServerResult<()>;

    async fn get_system_state(&self) -> ServerResult<SystemState>;

    async fn set_last_backup_at(&self, now_iso: &str) -> ServerResult<()>;

    async fn restore_memo(&self, memo: RemoteMemo) -> ServerResult<()>;

    async fn restore_attachment(&self, att: RemoteAttachment) -> ServerResult<()>;

    async fn restore_tag(&self, tag: RemoteTag) -> ServerResult<()>;

    async fn restore_setting(&self, setting: RemoteSetting) -> ServerResult<()>;

    /// Optional batch-restore hook for high-throughput restores (default falls back to single writes).
    async fn restore_batch(
        &self,
        memos: Vec<RemoteMemo>,
        attachments: Vec<RemoteAttachment>,
        tags: Vec<RemoteTag>,
        settings: Vec<RemoteSetting>,
    ) -> ServerResult<()> {
        for s in settings {
            self.restore_setting(s).await?;
        }
        for t in tags {
            self.restore_tag(t).await?;
        }
        for a in attachments {
            self.restore_attachment(a).await?;
        }
        for m in memos {
            self.restore_memo(m).await?;
        }
        Ok(())
    }

    async fn cleanup_expired_idempotency_keys(&self, cutoff_iso: &str) -> ServerResult<u32>;

    /// List active memos waiting for embedding generation (`is_active == true && embedding_pending == true`).
    async fn list_embedding_pending_memos(&self, limit: u32) -> ServerResult<Vec<CloudMemo>>;

    /// Atomically persist a 256-byte quantized embedding (`embedding_i8`, Base64) ONLY IF the memo
    /// is still active and its `content_hash` still equals `expected_hash`. Updates `server_updated_at`
    /// so clients automatically pull the new embedding on their next incremental sync.
    async fn save_memo_embedding_if_hash_matches(
        &self,
        memo_id: &str,
        expected_hash: &str,
        embedding_i8_b64: &str,
    ) -> ServerResult<bool>;

    /// Atomically check and consume `count` units from the daily Vertex AI embedding quota
    /// bucketed by `today_nz` (`YYYY-MM-DD` in `Pacific/Auckland`). Resets automatically on a new day.
    async fn try_consume_embedding_quota(
        &self,
        today_nz: &str,
        count: u64,
        daily_limit: u64,
    ) -> ServerResult<bool>;

    /// Record a permanent (non-retryable) embedding failure for the memo's current content.
    /// Increments `embedding_attempts` ONLY IF the memo is still active with `content_hash ==
    /// expected_hash`; once it reaches `max_attempts`, clears `embedding_pending` so the memo stops
    /// blocking backfill. Does not touch `server_updated_at` (server-only fields).
    /// Returns `true` when the memo was given up on.
    async fn record_embedding_failure(
        &self,
        memo_id: &str,
        expected_hash: &str,
        max_attempts: u32,
    ) -> ServerResult<bool>;
}

// =============================================================================
// Shared Authoritative Merge Logic (used by BOTH Firestore & Memory backends)
// =============================================================================

#[derive(Debug, Clone)]
pub struct ComputedMemoTransition {
    /// Updated primary memo to persist (None if ignored tombstone with no change).
    pub updated_memo: Option<CloudMemo>,
    /// Optional conflict copy memo to insert as a brand-new active memo.
    pub conflict_copy: Option<CloudMemo>,
    /// Attachment IDs to mark `deleted_at = now` in `attachments` collection.
    pub attachments_to_soft_delete: Vec<String>,
    /// Whether the primary memo's month must be marked `dirty` for Drive `.md` mirror.
    pub mark_primary_month_dirty: bool,
    /// Status returned to client.
    pub status: PushItemStatus,
}

/// Pure, deterministic merge algorithm implementing DESIGN.md Section 5:
/// - Tombstone protection (`purged_at != null`)
/// - Content conflict detection via `base_content_hash` (never `server_updated_at`)
/// - Field-level LWW for `is_pinned`, `is_starred`, `review_excluded`, `deleted_at` via `flag_updated_at`
/// - Max timestamp merge for `last_reviewed_at`
/// - Delta set merge for `attachment_ids` (`add_attachment_ids` / `remove_attachment_ids`)
/// - Dirty-month detection strictly limited to `content`, `attachment_ids`, `deleted_at`, `purged_at`
pub fn compute_memo_transition(
    existing: Option<&CloudMemo>,
    device_name: &str,
    mutation: &PushMutation,
    now_iso: &str,
    tz: Tz,
) -> ServerResult<ComputedMemoTransition> {
    validate_safe_id(&mutation.entity_id, "entity_id")?;
    let payload = &mutation.payload;
    let op = mutation.op_type.as_str();

    // 1. Tombstone protection (Section 5)
    if let Some(srv) = existing {
        if srv.remote.purged_at.is_some() {
            if let Some(client_content) = payload.get("content").and_then(|v| v.as_str()) {
                if !client_content.trim().is_empty() {
                    let copy = build_conflict_copy(
                        device_name,
                        mutation,
                        client_content,
                        "原卡片已彻底删除",
                        now_iso,
                        tz,
                    );
                    return Ok(ComputedMemoTransition {
                        updated_memo: None,
                        conflict_copy: Some(copy),
                        attachments_to_soft_delete: Vec::new(),
                        mark_primary_month_dirty: false,
                        status: PushItemStatus::ConflictCopyCreated,
                    });
                }
            }
            return Ok(ComputedMemoTransition {
                updated_memo: None,
                conflict_copy: None,
                attachments_to_soft_delete: Vec::new(),
                mark_primary_month_dirty: false,
                status: PushItemStatus::IgnoredTombstone,
            });
        }
    }

    // 2. Purge operation (convert to permanent tombstone)
    if op == "purge" {
        let purged_at = match payload.get("purged_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => now_iso.to_string(),
        };

        let (created_at, deleted_at, source, att_ids) = match existing {
            Some(srv) => (
                srv.remote.created_at.clone(),
                srv.remote
                    .deleted_at
                    .clone()
                    .or_else(|| Some(purged_at.clone())),
                srv.remote.source,
                srv.remote.attachment_ids.clone(),
            ),
            None => (
                purged_at.clone(),
                Some(purged_at.clone()),
                MemoSource::Manual,
                Vec::new(),
            ),
        };

        let mut flags = existing
            .map(|s| s.remote.flag_updated_at.clone())
            .unwrap_or_default();
        flags.deleted_at = Some(purged_at.clone());

        let tombstone = CloudMemo {
            remote: RemoteMemo {
                id: mutation.entity_id.clone(),
                content: String::new(),
                content_hash: String::new(),
                tags: Vec::new(),
                referenced_ids: Vec::new(),
                annotation_of: None,
                attachment_ids: Vec::new(),
                is_pinned: false,
                is_starred: false,
                review_excluded: false,
                flag_updated_at: flags,
                last_reviewed_at: existing.and_then(|s| s.remote.last_reviewed_at.clone()),
                prev_reviewed_at: existing.and_then(|s| s.remote.prev_reviewed_at.clone()),
                created_at,
                updated_at: purged_at.clone(),
                server_updated_at: now_iso.to_string(),
                deleted_at,
                purged_at: Some(purged_at),
                source,
                embedding_i8: None,
                embedding_content_hash: None,
            },
            is_active: false,
            embedding_pending: false,
            embedding_attempts: 0,
        };

        return Ok(ComputedMemoTransition {
            updated_memo: Some(tombstone),
            conflict_copy: None,
            attachments_to_soft_delete: att_ids,
            mark_primary_month_dirty: true,
            status: PushItemStatus::Applied,
        });
    }

    // 3. Create new memo (when not yet present on server)
    let Some(srv) = existing else {
        let content_opt = payload.get("content").and_then(|v| v.as_str());
        let mut attachment_ids = extract_string_vec(payload, "add_attachment_ids");
        for att_id in &attachment_ids {
            validate_safe_id(att_id, "add_attachment_ids")?;
        }
        dedup_preserve_order(&mut attachment_ids);

        // Guard against out-of-order flag/review-only mutations creating empty phantom memos.
        if op != "create" && content_opt.is_none() && attachment_ids.is_empty() {
            return Ok(ComputedMemoTransition {
                updated_memo: None,
                conflict_copy: None,
                attachments_to_soft_delete: Vec::new(),
                mark_primary_month_dirty: false,
                status: PushItemStatus::SkippedStale,
            });
        }

        let content = content_opt.unwrap_or("").to_string();
        let hash = content_hash(&content);
        let parsed = parse_content(&content);
        let created_at = match payload.get("created_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => now_iso.to_string(),
        };
        let updated_at = match payload.get("updated_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => created_at.clone(),
        };
        let annotation_of = match payload.get("annotation_of").and_then(|v| v.as_str()) {
            Some(pid) => {
                validate_safe_id(pid, "annotation_of")?;
                Some(pid.to_string())
            }
            None => None,
        };
        let is_pinned = payload
            .get("is_pinned")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let is_starred = payload
            .get("is_starred")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let review_excluded = payload
            .get("review_excluded")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let deleted_at = match payload.get("deleted_at").and_then(|v| v.as_str()) {
            Some(ts) => Some(normalize_utc_iso(ts)?),
            None => None,
        };
        let last_reviewed_at = match payload.get("last_reviewed_at").and_then(|v| v.as_str()) {
            Some(ts) => Some(normalize_utc_iso(ts)?),
            None => None,
        };
        let prev_reviewed_at = match payload.get("prev_reviewed_at").and_then(|v| v.as_str()) {
            Some(ts) => Some(normalize_utc_iso(ts)?),
            None => None,
        };
        let source = payload
            .get("source")
            .and_then(|v| v.as_str())
            .map(MemoSource::from_str_lossy)
            .unwrap_or(MemoSource::Manual);

        let mut flags: FlagUpdatedAt = payload
            .get("flag_updated_at")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        if is_pinned && flags.is_pinned.is_none() {
            flags.is_pinned = Some(created_at.clone());
        }
        if is_starred && flags.is_starred.is_none() {
            flags.is_starred = Some(created_at.clone());
        }
        if review_excluded && flags.review_excluded.is_none() {
            flags.review_excluded = Some(created_at.clone());
        }
        if deleted_at.is_some() && flags.deleted_at.is_none() {
            flags.deleted_at = deleted_at.clone();
        }
        if source != MemoSource::Manual && flags.source.is_none() {
            flags.source = Some(created_at.clone());
        }

        let is_active = deleted_at.is_none();
        let embedding_pending = is_active && !content.trim().is_empty();

        let created = CloudMemo {
            remote: RemoteMemo {
                id: mutation.entity_id.clone(),
                content,
                content_hash: hash,
                tags: parsed.tags,
                referenced_ids: parsed.referenced_ids,
                annotation_of,
                attachment_ids,
                is_pinned,
                is_starred,
                review_excluded,
                flag_updated_at: flags,
                last_reviewed_at,
                prev_reviewed_at,
                created_at,
                updated_at,
                server_updated_at: now_iso.to_string(),
                deleted_at,
                purged_at: None,
                source,
                embedding_i8: None,
                embedding_content_hash: None,
            },
            is_active,
            embedding_pending,
            embedding_attempts: 0,
        };

        return Ok(ComputedMemoTransition {
            updated_memo: Some(created),
            conflict_copy: None,
            attachments_to_soft_delete: Vec::new(),
            mark_primary_month_dirty: true,
            status: PushItemStatus::Applied,
        });
    };

    // 4. Merge into existing non-purged memo
    let mut next = srv.clone();
    let mut conflict_copy: Option<CloudMemo> = None;
    let mut status = PushItemStatus::Applied;
    let mut mark_dirty = false;
    let mut attachments_to_soft_delete: Vec<String> = Vec::new();

    // 4a. Content merge via `base_content_hash`
    if let Some(new_content) = payload.get("content").and_then(|v| v.as_str()) {
        let new_hash = content_hash(new_content);
        let base_matches = match mutation.base_content_hash.as_deref() {
            Some(base) => base == srv.remote.content_hash,
            None => op == "create" && srv.remote.content_hash == new_hash,
        };

        if new_hash == srv.remote.content_hash {
            // Identical content: no conflict, no dirty mark
        } else if base_matches {
            let parsed = parse_content(new_content);
            next.remote.content = new_content.to_string();
            next.remote.content_hash = new_hash;
            next.remote.tags = parsed.tags;
            next.remote.referenced_ids = parsed.referenced_ids;
            next.remote.embedding_i8 = None;
            next.remote.embedding_content_hash = None;
            next.embedding_pending = !new_content.trim().is_empty();
            next.embedding_attempts = 0;
            mark_dirty = true;
        } else {
            // Content conflict! Keep server version, create conflict copy for client version.
            conflict_copy = Some(build_conflict_copy(
                device_name,
                mutation,
                new_content,
                "内容并发冲突",
                now_iso,
                tz,
            ));
            status = PushItemStatus::ConflictCopyCreated;
        }
    }

    // 4b. Attachment delta merge (`add_attachment_ids` / `remove_attachment_ids`)
    let remove_ids = extract_string_vec(payload, "remove_attachment_ids");
    let add_ids = extract_string_vec(payload, "add_attachment_ids");
    for att_id in &remove_ids {
        validate_safe_id(att_id, "remove_attachment_ids")?;
    }
    for att_id in &add_ids {
        validate_safe_id(att_id, "add_attachment_ids")?;
    }

    // Only soft-delete attachments that actually belonged to this memo AND are not being re-added.
    if !remove_ids.is_empty() {
        let mut actually_removed = Vec::new();
        next.remote.attachment_ids.retain(|id| {
            if remove_ids.contains(id) && !add_ids.contains(id) {
                actually_removed.push(id.clone());
                false
            } else {
                true
            }
        });
        if !actually_removed.is_empty() {
            mark_dirty = true;
            attachments_to_soft_delete.extend(actually_removed);
        }
    }
    if !add_ids.is_empty() {
        let before_len = next.remote.attachment_ids.len();
        for att_id in add_ids {
            if !next.remote.attachment_ids.contains(&att_id) {
                next.remote.attachment_ids.push(att_id);
            }
        }
        if next.remote.attachment_ids.len() != before_len {
            mark_dirty = true;
        }
    }

    // 4c. Field-level LWW for flags & soft-delete (`flag_updated_at`)
    let incoming_flags: FlagUpdatedAt = payload
        .get("flag_updated_at")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    if let Some(val) = payload.get("is_pinned").and_then(|v| v.as_bool()) {
        if is_newer_ts(
            incoming_flags.is_pinned.as_deref(),
            next.remote.flag_updated_at.is_pinned.as_deref(),
        ) {
            next.remote.is_pinned = val;
            next.remote.flag_updated_at.is_pinned =
                incoming_flags.is_pinned.clone().or_else(|| Some(now_iso.to_string()));
        }
    }

    if let Some(val) = payload.get("is_starred").and_then(|v| v.as_bool()) {
        if is_newer_ts(
            incoming_flags.is_starred.as_deref(),
            next.remote.flag_updated_at.is_starred.as_deref(),
        ) {
            next.remote.is_starred = val;
            next.remote.flag_updated_at.is_starred =
                incoming_flags.is_starred.clone().or_else(|| Some(now_iso.to_string()));
        }
    }

    if let Some(val) = payload.get("review_excluded").and_then(|v| v.as_bool()) {
        if is_newer_ts(
            incoming_flags.review_excluded.as_deref(),
            next.remote.flag_updated_at.review_excluded.as_deref(),
        ) {
            next.remote.review_excluded = val;
            next.remote.flag_updated_at.review_excluded = incoming_flags
                .review_excluded
                .clone()
                .or_else(|| Some(now_iso.to_string()));
        }
    }

    if payload.get("deleted_at").is_some() {
        let incoming_del = match payload.get("deleted_at").and_then(|v| v.as_str()) {
            Some(ts) => Some(normalize_utc_iso(ts)?),
            None => None,
        };
        if is_newer_ts(
            incoming_flags.deleted_at.as_deref(),
            next.remote.flag_updated_at.deleted_at.as_deref(),
        ) {
            if next.remote.deleted_at != incoming_del {
                mark_dirty = true;
            }
            next.remote.deleted_at = incoming_del;
            next.remote.flag_updated_at.deleted_at =
                incoming_flags.deleted_at.clone().or_else(|| Some(now_iso.to_string()));
        }
    }

    if let Some(raw_source) = payload.get("source").and_then(|v| v.as_str()) {
        let incoming_source = MemoSource::from_str_lossy(raw_source);
        let incoming_ts = incoming_flags
            .source
            .as_deref()
            .or_else(|| payload.get("updated_at").and_then(|v| v.as_str()));
        if is_newer_ts(incoming_ts, next.remote.flag_updated_at.source.as_deref()) {
            next.remote.source = incoming_source;
            next.remote.flag_updated_at.source = incoming_flags
                .source
                .clone()
                .or_else(|| Some(now_iso.to_string()));
        }
    }

    // 4d. `last_reviewed_at` & `prev_reviewed_at`:
    // `last_reviewed_at` takes the maximum timestamp; `prev_reviewed_at` takes the maximum timestamp
    // whose local calendar day in `tz` (Pacific/Auckland) is strictly earlier than `last_reviewed_at`'s day.
    let inc_last_rev = match payload.get("last_reviewed_at").and_then(|v| v.as_str()) {
        Some(raw) => Some(normalize_utc_iso(raw)?),
        None => None,
    };
    let inc_prev_rev = match payload.get("prev_reviewed_at").and_then(|v| v.as_str()) {
        Some(raw) => Some(normalize_utc_iso(raw)?),
        None => None,
    };
    if inc_last_rev.is_some() || inc_prev_rev.is_some() {
        let old_last = next.remote.last_reviewed_at.clone();
        let old_prev = next.remote.prev_reviewed_at.clone();

        let new_last = [old_last.as_ref(), inc_last_rev.as_ref()]
            .into_iter()
            .flatten()
            .max_by(|a, b| compare_utc_iso(a, b))
            .cloned();

        let new_prev = if let Some(ref latest) = new_last {
            if let Ok(latest_day) = utc_to_local_date(latest, tz) {
                [
                    old_last.as_ref(),
                    old_prev.as_ref(),
                    inc_last_rev.as_ref(),
                    inc_prev_rev.as_ref(),
                ]
                .into_iter()
                .flatten()
                .filter(|ts| utc_to_local_date(ts, tz).is_ok_and(|d| d < latest_day))
                .max_by(|a, b| compare_utc_iso(a, b))
                .cloned()
            } else {
                old_prev.or(inc_prev_rev)
            }
        } else {
            None
        };

        next.remote.last_reviewed_at = new_last;
        next.remote.prev_reviewed_at = new_prev;
    }

    if let Some(raw_updated_at) = payload.get("updated_at").and_then(|v| v.as_str()) {
        let client_updated_at = normalize_utc_iso(raw_updated_at)?;
        if compare_utc_iso(&client_updated_at, &next.remote.updated_at).is_gt() {
            next.remote.updated_at = client_updated_at;
        }
    }

    next.remote.server_updated_at = now_iso.to_string();
    next.recompute_derived();

    Ok(ComputedMemoTransition {
        updated_memo: Some(next),
        conflict_copy,
        attachments_to_soft_delete,
        mark_primary_month_dirty: mark_dirty,
        status,
    })
}

/// Build the conflict copy for a client edit that could not be applied.
///
/// The copy's ID and timestamps derive only from the mutation (device, memo, `local_seq`, content,
/// client `updated_at`), so a retried push batch overwrites the same copy instead of adding another.
pub fn build_conflict_copy(
    device_name: &str,
    mutation: &PushMutation,
    client_content: &str,
    reason: &str,
    now_iso: &str,
    tz: Tz,
) -> CloudMemo {
    let edited_at = mutation
        .payload
        .get("updated_at")
        .and_then(|v| v.as_str())
        .and_then(|s| parse_utc_iso(s).ok())
        .or_else(|| parse_utc_iso(now_iso).ok())
        .unwrap_or_else(chrono::Utc::now);
    let edited_iso = core_rs::time::format_utc_iso(edited_at);
    let local_time = format_local_datetime(&edited_iso, tz).unwrap_or_else(|_| edited_iso.clone());
    let dev = if device_name.trim().is_empty() {
        "未知设备"
    } else {
        device_name.trim()
    };
    let header = format!("> ⚠️ 冲突副本（{reason} · 来源：{dev} · {local_time}）");
    let full_content = format!("{header}\n\n{client_content}");
    let hash = content_hash(&full_content);
    let parsed = parse_content(&full_content);
    let seed = format!(
        "{dev}\u{1f}{}\u{1f}{}\u{1f}{}",
        mutation.entity_id,
        mutation.local_seq,
        content_hash(client_content)
    );
    let id = deterministic_ulid(edited_at.timestamp_millis().max(0) as u64, seed.as_bytes());

    CloudMemo {
        remote: RemoteMemo {
            id,
            content: full_content,
            content_hash: hash,
            tags: parsed.tags,
            referenced_ids: parsed.referenced_ids,
            annotation_of: None,
            attachment_ids: Vec::new(),
            is_pinned: false,
            is_starred: false,
            review_excluded: false,
            flag_updated_at: FlagUpdatedAt::default(),
            last_reviewed_at: None,
            prev_reviewed_at: None,
            created_at: edited_iso.clone(),
            updated_at: edited_iso,
            server_updated_at: now_iso.to_string(),
            deleted_at: None,
            purged_at: None,
            source: MemoSource::Manual,
            embedding_i8: None,
            embedding_content_hash: None,
        },
        is_active: true,
        embedding_pending: true,
        embedding_attempts: 0,
    }
}

pub fn build_webhook_memo(req: &WebhookMemoRequest) -> ServerResult<CloudMemo> {
    if req.content.trim().is_empty() {
        return Err(ServerError::BadRequest(
            "webhook memo content cannot be empty".into(),
        ));
    }
    if let Some(ref pid) = req.annotation_of {
        validate_safe_id(pid, "annotation_of")?;
    }
    let now = now_utc_iso();
    let created_at = match &req.created_at {
        Some(ts) => normalize_utc_iso(ts)?,
        None => now.clone(),
    };
    let id = next_ulid();
    let hash = content_hash(&req.content);
    let parsed = parse_content(&req.content);
    let is_pinned = req.is_pinned.unwrap_or(false);
    let is_starred = req.is_starred.unwrap_or(false);
    let mut flags = FlagUpdatedAt::default();
    if is_pinned {
        flags.is_pinned = Some(now.clone());
    }
    if is_starred {
        flags.is_starred = Some(now.clone());
    }

    Ok(CloudMemo {
        remote: RemoteMemo {
            id,
            content: req.content.clone(),
            content_hash: hash,
            tags: parsed.tags,
            referenced_ids: parsed.referenced_ids,
            annotation_of: req.annotation_of.clone(),
            attachment_ids: Vec::new(),
            is_pinned,
            is_starred,
            review_excluded: false,
            flag_updated_at: flags,
            last_reviewed_at: None,
            prev_reviewed_at: None,
            created_at,
            updated_at: now.clone(),
            server_updated_at: now,
            deleted_at: None,
            purged_at: None,
            source: req.source.unwrap_or(MemoSource::Api),
            embedding_i8: None,
            embedding_content_hash: None,
        },
        is_active: true,
        embedding_pending: true,
        embedding_attempts: 0,
    })
}

pub fn memo_year_month(created_at: &str, tz: Tz) -> Option<String> {
    utc_to_local_year_month_str(created_at, tz).ok()
}

pub fn is_newer_ts(incoming: Option<&str>, existing: Option<&str>) -> bool {
    match (incoming, existing) {
        (_, None) => true,
        (None, Some(_)) => false,
        (Some(inc), Some(ext)) => !compare_utc_iso(inc, ext).is_lt(),
    }
}

fn extract_string_vec(payload: &Value, key: &str) -> Vec<String> {
    payload
        .get(key)
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

fn dedup_preserve_order(vec: &mut Vec<String>) {
    let mut seen = std::collections::HashSet::new();
    vec.retain(|x| seen.insert(x.clone()));
}
