use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use core_rs::time::{
    compare_utc_iso, format_utc_iso, normalize_utc_iso, validate_safe_setting_key, BUCKET_TIMEZONE,
};
use core_rs::{
    tag_doc_id, PushItemResult, PushItemStatus, PushMutation, RemoteAttachment, RemoteMemo,
    RemoteSetting, RemoteTag, SyncCursor, WebhookMemoRequest, WebhookMemoResponse,
};
use serde_json::Value;
use tokio::sync::RwLock;

use crate::error::ServerResult;
use crate::repository::{
    build_webhook_memo, compute_memo_transition, is_newer_ts, memo_year_month, CloudAttachment,
    CloudMemo, CloudRepository, DriveMonthState, EntityPushOutcome, InlineEmbeddingCandidate,
    MemoPushOutcome, PullPage, SystemState,
};
pub use crate::service::backup::is_backup_due;

#[derive(Default)]
struct MemoryState {
    memos: HashMap<String, CloudMemo>,
    attachments: HashMap<String, CloudAttachment>,
    /// Keyed by `tag_doc_id(path)` (matching Firestore document ID ordering!).
    tags: HashMap<String, RemoteTag>,
    settings: HashMap<String, RemoteSetting>,
    drive_months: HashMap<String, DriveMonthState>,
    drive_folders: HashMap<String, String>,
    /// Keyed by sha256(idempotency_key) -> (memo_id, created_at)
    idempotency_keys: HashMap<String, (String, String)>,
    system_state: SystemState,
    last_commit_ms: i64,
}

impl MemoryState {
    /// Generate a strictly monotonically non-decreasing server commit timestamp (like Firestore commitTime).
    fn next_server_ts(&mut self) -> String {
        let now_ms = Utc::now().timestamp_millis();
        let ts_ms = if now_ms <= self.last_commit_ms {
            self.last_commit_ms + 1
        } else {
            now_ms
        };
        self.last_commit_ms = ts_ms;
        let dt = chrono::DateTime::<Utc>::from_timestamp_millis(ts_ms).unwrap_or_else(Utc::now);
        format_utc_iso(dt)
    }

    fn mark_month_dirty_inner(&mut self, month: &str, now_iso: &str) {
        let entry = self
            .drive_months
            .entry(month.to_string())
            .or_insert_with(|| DriveMonthState {
                month: month.to_string(),
                drive_file_id: None,
                dirty: true,
                dirty_since: Some(now_iso.to_string()),
            });
        entry.dirty = true;
        entry.dirty_since = Some(now_iso.to_string());
    }
}

/// Full in-memory implementation of `CloudRepository` with identical conflict/LWW/tombstone/cursor
/// semantics to Firestore. Used for local dev (`STORAGE_BACKEND=memory`) and integration tests.
#[derive(Clone, Default)]
pub struct MemoryRepository {
    state: Arc<RwLock<MemoryState>>,
}

impl MemoryRepository {
    pub fn new() -> Self {
        Self::default()
    }

    /// Inspection helper for tests: check whether a memo is flagged `embedding_pending`.
    pub async fn get_cloud_memo(&self, id: &str) -> Option<CloudMemo> {
        self.state.read().await.memos.get(id).cloned()
    }

    /// Inspection helper for tests: check current `drive_months` map.
    pub async fn get_drive_months(&self) -> HashMap<String, DriveMonthState> {
        self.state.read().await.drive_months.clone()
    }

    /// Test helper: override `deleted_at` of a memo to simulate 30-day expired trash.
    pub async fn set_memo_deleted_at_for_test(&self, id: &str, deleted_at: &str) {
        let mut guard = self.state.write().await;
        if let Some(m) = guard.memos.get_mut(id) {
            m.remote.deleted_at = Some(deleted_at.to_string());
            m.recompute_derived();
        }
    }

    /// Test helper: override `last_backup_at` in `system_state`.
    pub async fn set_last_backup_at_for_test(&self, ts: Option<&str>) {
        let mut guard = self.state.write().await;
        guard.system_state.last_backup_at = ts.map(String::from);
    }
}

#[async_trait]
impl CloudRepository for MemoryRepository {
    async fn apply_memo_mutation(
        &self,
        device_name: &str,
        mutation: &PushMutation,
    ) -> ServerResult<MemoPushOutcome> {
        let mut guard = self.state.write().await;
        let tz = BUCKET_TIMEZONE;
        let server_ts = guard.next_server_ts();
        let existing = guard.memos.get(&mutation.entity_id).cloned();

        let transition = compute_memo_transition(
            existing.as_ref(),
            device_name,
            mutation,
            &server_ts,
            tz,
        )?;

        let server_memo = if transition.updated_memo.is_none() {
            existing.as_ref().map(|m| m.remote.clone())
        } else {
            None
        };

        let mut embedding_candidates = Vec::new();
        if let Some(mut updated) = transition.updated_memo {
            updated.remote.server_updated_at = server_ts.clone();
            if transition.mark_primary_month_dirty {
                if let Some(ym) = memo_year_month(&updated.remote.created_at, tz) {
                    guard.mark_month_dirty_inner(&ym, &server_ts);
                }
            }
            if updated.is_active
                && updated.embedding_pending
                && !updated.remote.content.trim().is_empty()
            {
                embedding_candidates.push(InlineEmbeddingCandidate {
                    memo_id: updated.remote.id.clone(),
                    content_hash: updated.remote.content_hash.clone(),
                    content: updated.remote.content.clone(),
                });
            }
            guard.memos.insert(updated.remote.id.clone(), updated);
        }

        let mut conflict_copy_remote = None;
        if let Some(mut copy) = transition.conflict_copy {
            copy.remote.server_updated_at = server_ts.clone();
            if let Some(ym) = memo_year_month(&copy.remote.created_at, tz) {
                guard.mark_month_dirty_inner(&ym, &server_ts);
            }
            if copy.is_active && copy.embedding_pending && !copy.remote.content.trim().is_empty() {
                embedding_candidates.push(InlineEmbeddingCandidate {
                    memo_id: copy.remote.id.clone(),
                    content_hash: copy.remote.content_hash.clone(),
                    content: copy.remote.content.clone(),
                });
            }
            conflict_copy_remote = Some(copy.remote.clone());
            guard.memos.insert(copy.remote.id.clone(), copy);
        }

        for att_id in transition.attachments_to_soft_delete {
            if let Some(att) = guard.attachments.get_mut(&att_id) {
                if att.remote.memo_id == mutation.entity_id {
                    att.remote.deleted_at = Some(server_ts.clone());
                    att.remote.updated_at = server_ts.clone();
                    att.remote.server_updated_at = server_ts.clone();
                }
            }
        }

        let result_ts = if matches!(transition.status, PushItemStatus::IgnoredTombstone) {
            existing.map(|m| m.remote.server_updated_at)
        } else {
            Some(server_ts)
        };

        Ok(MemoPushOutcome {
            result: PushItemResult {
                local_seq: mutation.local_seq,
                entity_type: "memos".into(),
                entity_id: mutation.entity_id.clone(),
                status: transition.status,
                server_updated_at: result_ts,
                conflict_copy_id: conflict_copy_remote.as_ref().map(|c| c.id.clone()),
            },
            conflict_copy: conflict_copy_remote,
            server_memo,
            embedding_candidates,
        })
    }

    async fn upsert_tag(
        &self,
        mutation: &PushMutation,
    ) -> ServerResult<EntityPushOutcome<RemoteTag>> {
        let mut guard = self.state.write().await;
        let path = mutation
            .payload
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or(&mutation.entity_id)
            .to_string();
        let doc_id = tag_doc_id(&path);
        let server_ts = guard.next_server_ts();
        let incoming_updated = match mutation.payload.get("updated_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => "1970-01-01T00:00:00.000Z".to_string(),
        };

        if let Some(ext) = guard.tags.get(&doc_id) {
            if !is_newer_ts(Some(&incoming_updated), Some(&ext.updated_at)) {
                return Ok(EntityPushOutcome {
                    result: PushItemResult {
                        local_seq: mutation.local_seq,
                        entity_type: "tags".into(),
                        entity_id: path,
                        status: PushItemStatus::SkippedStale,
                        server_updated_at: Some(ext.server_updated_at.clone()),
                        conflict_copy_id: None,
                    },
                    server_record: Some(ext.clone()),
                });
            }
        }

        let is_pinned = mutation
            .payload
            .get("is_pinned")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| guard.tags.get(&doc_id).map(|t| t.is_pinned).unwrap_or(false));
        let deleted_at = if mutation.payload.get("deleted_at").is_some() {
            match mutation.payload.get("deleted_at").and_then(|v| v.as_str()) {
                Some(ts) => Some(normalize_utc_iso(ts)?),
                None => None,
            }
        } else {
            guard
                .tags
                .get(&doc_id)
                .and_then(|t| t.deleted_at.clone())
        };

        guard.tags.insert(
            doc_id,
            RemoteTag {
                path: path.clone(),
                is_pinned,
                updated_at: incoming_updated,
                server_updated_at: server_ts.clone(),
                deleted_at,
            },
        );

        Ok(EntityPushOutcome {
            result: PushItemResult {
                local_seq: mutation.local_seq,
                entity_type: "tags".into(),
                entity_id: path,
                status: PushItemStatus::Applied,
                server_updated_at: Some(server_ts),
                conflict_copy_id: None,
            },
            server_record: None,
        })
    }

    async fn upsert_setting(
        &self,
        mutation: &PushMutation,
    ) -> ServerResult<EntityPushOutcome<RemoteSetting>> {
        let mut guard = self.state.write().await;
        let key = mutation
            .payload
            .get("key")
            .and_then(|v| v.as_str())
            .unwrap_or(&mutation.entity_id)
            .to_string();
        validate_safe_setting_key(&key)?;
        let value = mutation
            .payload
            .get("value")
            .cloned()
            .unwrap_or(Value::Null);
        let server_ts = guard.next_server_ts();
        let incoming_updated = match mutation.payload.get("updated_at").and_then(|v| v.as_str()) {
            Some(ts) => normalize_utc_iso(ts)?,
            None => "1970-01-01T00:00:00.000Z".to_string(),
        };

        if let Some(ext) = guard.settings.get(&key) {
            if !is_newer_ts(Some(&incoming_updated), Some(&ext.updated_at)) {
                return Ok(EntityPushOutcome {
                    result: PushItemResult {
                        local_seq: mutation.local_seq,
                        entity_type: "settings".into(),
                        entity_id: key,
                        status: PushItemStatus::SkippedStale,
                        server_updated_at: Some(ext.server_updated_at.clone()),
                        conflict_copy_id: None,
                    },
                    server_record: Some(ext.clone()),
                });
            }
        }

        guard.settings.insert(
            key.clone(),
            RemoteSetting {
                key: key.clone(),
                value,
                updated_at: incoming_updated,
                server_updated_at: server_ts.clone(),
            },
        );

        Ok(EntityPushOutcome {
            result: PushItemResult {
                local_seq: mutation.local_seq,
                entity_type: "settings".into(),
                entity_id: key,
                status: PushItemStatus::Applied,
                server_updated_at: Some(server_ts),
                conflict_copy_id: None,
            },
            server_record: None,
        })
    }

    async fn get_memo(&self, id: &str) -> ServerResult<Option<CloudMemo>> {
        Ok(self.state.read().await.memos.get(id).cloned())
    }

    async fn pull_memos(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteMemo>> {
        let guard = self.state.read().await;
        let rows: Vec<(String, String, RemoteMemo)> = guard
            .memos
            .values()
            .map(|m| {
                (
                    m.remote.server_updated_at.clone(),
                    m.remote.id.clone(),
                    m.remote.clone(),
                )
            })
            .collect();
        Ok(paginate_sorted(rows, cursor, limit))
    }

    async fn pull_attachments(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteAttachment>> {
        let guard = self.state.read().await;
        let rows: Vec<(String, String, RemoteAttachment)> = guard
            .attachments
            .values()
            .map(|a| {
                (
                    a.remote.server_updated_at.clone(),
                    a.remote.id.clone(),
                    a.remote.clone(),
                )
            })
            .collect();
        Ok(paginate_sorted(rows, cursor, limit))
    }

    async fn pull_tags(&self, cursor: &SyncCursor, limit: u32) -> ServerResult<PullPage<RemoteTag>> {
        let guard = self.state.read().await;
        let rows: Vec<(String, String, RemoteTag)> = guard
            .tags
            .iter()
            .map(|(doc_id, t)| (t.server_updated_at.clone(), doc_id.clone(), t.clone()))
            .collect();
        Ok(paginate_sorted(rows, cursor, limit))
    }

    async fn pull_settings(
        &self,
        cursor: &SyncCursor,
        limit: u32,
    ) -> ServerResult<PullPage<RemoteSetting>> {
        let guard = self.state.read().await;
        let rows: Vec<(String, String, RemoteSetting)> = guard
            .settings
            .values()
            .map(|s| (s.server_updated_at.clone(), s.key.clone(), s.clone()))
            .collect();
        Ok(paginate_sorted(rows, cursor, limit))
    }

    async fn get_attachment(&self, id: &str) -> ServerResult<Option<CloudAttachment>> {
        Ok(self.state.read().await.attachments.get(id).cloned())
    }

    async fn save_attachment(
        &self,
        mut att: CloudAttachment,
        mark_memo_month_dirty: bool,
    ) -> ServerResult<CloudAttachment> {
        let mut guard = self.state.write().await;
        let server_ts = guard.next_server_ts();
        att.remote.server_updated_at = server_ts.clone();
        let memo_id = att.remote.memo_id.clone();

        // Guard against TOCTOU race during Drive upload: if the parent memo was purged or removed
        // this attachment while uploading, persist as deleted (`drive_deleted_at: None`) so flush
        // cleans up the Drive files instead of orphaning them.
        if mark_memo_month_dirty && att.remote.deleted_at.is_none() && !memo_id.is_empty() {
            let still_attached = guard
                .memos
                .get(&memo_id)
                .is_some_and(|m| {
                    m.remote.purged_at.is_none() && m.remote.attachment_ids.contains(&att.remote.id)
                });
            if !still_attached {
                att.remote.deleted_at = Some(server_ts.clone());
                att.remote.updated_at = server_ts.clone();
                att.drive_deleted_at = None;
            }
        }

        guard
            .attachments
            .insert(att.remote.id.clone(), att.clone());

        if mark_memo_month_dirty && att.remote.deleted_at.is_none() && !memo_id.is_empty() {
            if let Some(created_at) = guard.memos.get(&memo_id).map(|m| m.remote.created_at.clone())
            {
                if let Some(ym) = memo_year_month(&created_at, BUCKET_TIMEZONE) {
                    guard.mark_month_dirty_inner(&ym, &server_ts);
                }
            }
        }
        Ok(att)
    }

    async fn create_webhook_memo(
        &self,
        idempotency_key: Option<&str>,
        req: &WebhookMemoRequest,
    ) -> ServerResult<WebhookMemoResponse> {
        let mut guard = self.state.write().await;
        if let Some(key) = idempotency_key.filter(|k| !k.trim().is_empty()) {
            let key_hash = core_rs::sha256_hex(key.trim().as_bytes());
            if let Some((memo_id, _)) = guard.idempotency_keys.get(&key_hash) {
                if let Some(existing) = guard.memos.get(memo_id) {
                    return Ok(WebhookMemoResponse {
                        memo: existing.remote.clone(),
                        idempotent_replay: true,
                    });
                }
            }
            let mut memo = build_webhook_memo(req)?;
            let server_ts = guard.next_server_ts();
            memo.remote.server_updated_at = server_ts.clone();
            if let Some(ym) = memo_year_month(&memo.remote.created_at, BUCKET_TIMEZONE) {
                guard.mark_month_dirty_inner(&ym, &server_ts);
            }
            guard
                .idempotency_keys
                .insert(key_hash, (memo.remote.id.clone(), server_ts));
            let remote = memo.remote.clone();
            guard.memos.insert(memo.remote.id.clone(), memo);
            return Ok(WebhookMemoResponse {
                memo: remote,
                idempotent_replay: false,
            });
        }

        let mut memo = build_webhook_memo(req)?;
        let server_ts = guard.next_server_ts();
        memo.remote.server_updated_at = server_ts.clone();
        if let Some(ym) = memo_year_month(&memo.remote.created_at, BUCKET_TIMEZONE) {
            guard.mark_month_dirty_inner(&ym, &server_ts);
        }
        let remote = memo.remote.clone();
        guard.memos.insert(memo.remote.id.clone(), memo);
        Ok(WebhookMemoResponse {
            memo: remote,
            idempotent_replay: false,
        })
    }

    async fn list_expired_trash(&self, cutoff_iso: &str, limit: u32) -> ServerResult<Vec<String>> {
        let guard = self.state.read().await;
        let mut ids: Vec<String> = guard
            .memos
            .values()
            .filter(|m| {
                m.remote.purged_at.is_none()
                    && m.remote
                        .deleted_at
                        .as_deref()
                        .is_some_and(|d| d <= cutoff_iso)
            })
            .map(|m| m.remote.id.clone())
            .collect();
        ids.sort();
        ids.truncate(limit as usize);
        Ok(ids)
    }

    async fn purge_memo_server(&self, memo_id: &str, now_iso: &str) -> ServerResult<()> {
        let mutation = PushMutation {
            local_seq: 0,
            entity_type: "memos".into(),
            entity_id: memo_id.to_string(),
            op_type: "purge".into(),
            payload: serde_json::json!({ "purged_at": now_iso }),
            base_content_hash: None,
        };
        let _ = self.apply_memo_mutation("server-flush", &mutation).await?;
        Ok(())
    }

    async fn list_pending_drive_attachment_deletions(
        &self,
        limit: u32,
    ) -> ServerResult<Vec<CloudAttachment>> {
        let guard = self.state.read().await;
        let mut out: Vec<CloudAttachment> = guard
            .attachments
            .values()
            .filter(|a| a.remote.deleted_at.is_some() && a.drive_deleted_at.is_none())
            .cloned()
            .collect();
        out.sort_by(|a, b| a.remote.id.cmp(&b.remote.id));
        out.truncate(limit as usize);
        Ok(out)
    }

    async fn mark_attachment_drive_deleted(&self, id: &str, now_iso: &str) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        if let Some(att) = guard.attachments.get_mut(id) {
            att.drive_deleted_at = Some(now_iso.to_string());
        }
        Ok(())
    }

    async fn list_dirty_months(&self) -> ServerResult<Vec<DriveMonthState>> {
        let guard = self.state.read().await;
        let mut out: Vec<DriveMonthState> = guard
            .drive_months
            .values()
            .filter(|m| m.dirty)
            .cloned()
            .collect();
        out.sort_by(|a, b| a.month.cmp(&b.month));
        Ok(out)
    }

    async fn mark_month_dirty(&self, year_month: &str, now_iso: &str) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        guard.mark_month_dirty_inner(year_month, now_iso);
        Ok(())
    }

    async fn mark_all_months_dirty(&self, now_iso: &str) -> ServerResult<usize> {
        let mut guard = self.state.write().await;
        let mut months: HashSet<String> = guard.drive_months.keys().cloned().collect();
        for m in guard.memos.values() {
            if let Some(ym) = memo_year_month(&m.remote.created_at, BUCKET_TIMEZONE) {
                months.insert(ym);
            }
        }
        let count = months.len();
        for ym in months {
            guard.mark_month_dirty_inner(&ym, now_iso);
        }
        Ok(count)
    }

    async fn clear_month_dirty(
        &self,
        year_month: &str,
        expected_dirty_since: Option<&str>,
        drive_file_id: &str,
    ) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        let entry = guard
            .drive_months
            .entry(year_month.to_string())
            .or_insert_with(|| DriveMonthState {
                month: year_month.to_string(),
                drive_file_id: None,
                dirty: false,
                dirty_since: None,
            });
        entry.drive_file_id = Some(drive_file_id.to_string());
        let keep_dirty = match (expected_dirty_since, entry.dirty_since.as_deref()) {
            (Some(exp), Some(cur)) => cur != exp,
            (None, Some(_)) => true,
            _ => false,
        };
        entry.dirty = keep_dirty;
        Ok(())
    }

    async fn list_active_memos_in_range(
        &self,
        start_utc: &str,
        end_utc: &str,
    ) -> ServerResult<Vec<RemoteMemo>> {
        let guard = self.state.read().await;
        let mut out: Vec<RemoteMemo> = guard
            .memos
            .values()
            .filter(|m| {
                m.is_active
                    && m.remote.created_at.as_str() >= start_utc
                    && m.remote.created_at.as_str() < end_utc
            })
            .map(|m| m.remote.clone())
            .collect();
        out.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| b.id.cmp(&a.id))
        });
        Ok(out)
    }

    async fn get_attachments_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, RemoteAttachment>> {
        let guard = self.state.read().await;
        let mut out = HashMap::new();
        for id in ids {
            if let Some(att) = guard.attachments.get(id) {
                out.insert(id.clone(), att.remote.clone());
            }
        }
        Ok(out)
    }

    async fn get_memo_previews_by_ids(
        &self,
        ids: &[String],
    ) -> ServerResult<HashMap<String, String>> {
        let guard = self.state.read().await;
        let mut out = HashMap::new();
        for id in ids {
            if let Some(m) = guard.memos.get(id) {
                if m.is_active {
                    out.insert(id.clone(), m.remote.content.clone());
                }
            }
        }
        Ok(out)
    }

    async fn get_drive_folder_id(&self, path: &str) -> ServerResult<Option<String>> {
        Ok(self.state.read().await.drive_folders.get(path).cloned())
    }

    async fn set_drive_folder_id(&self, path: &str, drive_file_id: &str) -> ServerResult<()> {
        self.state
            .write()
            .await
            .drive_folders
            .insert(path.to_string(), drive_file_id.to_string());
        Ok(())
    }

    async fn get_system_state(&self) -> ServerResult<SystemState> {
        Ok(self.state.read().await.system_state.clone())
    }

    async fn set_last_backup_at(&self, now_iso: &str) -> ServerResult<()> {
        self.state.write().await.system_state.last_backup_at = Some(now_iso.to_string());
        Ok(())
    }

    async fn restore_memo(&self, mut memo: RemoteMemo) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        let server_ts = guard.next_server_ts();
        memo.server_updated_at = server_ts;
        let is_active = memo.deleted_at.is_none() && memo.purged_at.is_none();
        let embedding_pending = is_active && !memo.content.trim().is_empty();
        let id = memo.id.clone();
        guard.memos.insert(
            id,
            CloudMemo {
                remote: memo,
                is_active,
                embedding_pending,
                embedding_attempts: 0,
            },
        );
        Ok(())
    }

    async fn restore_attachment(&self, mut att: RemoteAttachment) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        let server_ts = guard.next_server_ts();
        att.server_updated_at = server_ts;
        let drive_deleted_at = att.deleted_at.clone();
        let id = att.id.clone();
        guard.attachments.insert(
            id,
            CloudAttachment {
                remote: att,
                drive_deleted_at,
            },
        );
        Ok(())
    }

    async fn restore_tag(&self, mut tag: RemoteTag) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        let server_ts = guard.next_server_ts();
        tag.server_updated_at = server_ts;
        let doc_id = tag_doc_id(&tag.path);
        guard.tags.insert(doc_id, tag);
        Ok(())
    }

    async fn restore_setting(&self, mut setting: RemoteSetting) -> ServerResult<()> {
        let mut guard = self.state.write().await;
        let server_ts = guard.next_server_ts();
        setting.server_updated_at = server_ts;
        let key = setting.key.clone();
        guard.settings.insert(key, setting);
        Ok(())
    }

    async fn cleanup_expired_idempotency_keys(&self, cutoff_iso: &str) -> ServerResult<u32> {
        let mut guard = self.state.write().await;
        let before = guard.idempotency_keys.len();
        guard
            .idempotency_keys
            .retain(|_, (_, created_at)| created_at.as_str() > cutoff_iso);
        Ok((before - guard.idempotency_keys.len()) as u32)
    }

    async fn list_embedding_pending_memos(&self, limit: u32) -> ServerResult<Vec<CloudMemo>> {
        let guard = self.state.read().await;
        let mut out: Vec<CloudMemo> = guard
            .memos
            .values()
            .filter(|m| m.is_active && m.embedding_pending && !m.remote.content.trim().is_empty())
            .cloned()
            .collect();
        out.sort_by(|a, b| a.remote.id.cmp(&b.remote.id));
        out.truncate(limit as usize);
        Ok(out)
    }

    async fn save_memo_embedding_if_hash_matches(
        &self,
        memo_id: &str,
        expected_hash: &str,
        embedding_i8_b64: &str,
    ) -> ServerResult<bool> {
        let mut guard = self.state.write().await;
        let matches = guard.memos.get(memo_id).is_some_and(|m| {
            m.is_active
                && m.remote.purged_at.is_none()
                && m.remote.deleted_at.is_none()
                && m.remote.content_hash == expected_hash
        });
        if !matches {
            return Ok(false);
        }
        let server_ts = guard.next_server_ts();
        if let Some(m) = guard.memos.get_mut(memo_id) {
            m.remote.embedding_i8 = Some(embedding_i8_b64.to_string());
            m.remote.embedding_content_hash = Some(expected_hash.to_string());
            m.remote.server_updated_at = server_ts;
            m.embedding_pending = false;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    async fn record_embedding_failure(
        &self,
        memo_id: &str,
        expected_hash: &str,
        max_attempts: u32,
    ) -> ServerResult<bool> {
        let mut guard = self.state.write().await;
        let Some(m) = guard.memos.get_mut(memo_id) else {
            return Ok(false);
        };
        if !m.is_active || !m.embedding_pending || m.remote.content_hash != expected_hash {
            return Ok(false);
        }
        m.embedding_attempts = m.embedding_attempts.saturating_add(1);
        let give_up = m.embedding_attempts >= max_attempts;
        if give_up {
            m.embedding_pending = false;
        }
        Ok(give_up)
    }

    async fn try_consume_embedding_quota(
        &self,
        today_nz: &str,
        count: u64,
        daily_limit: u64,
    ) -> ServerResult<bool> {
        if count == 0 {
            return Ok(true);
        }
        if daily_limit == 0 {
            return Ok(false);
        }
        let mut guard = self.state.write().await;
        let current = if guard.system_state.daily_embedding_date.as_deref() == Some(today_nz) {
            guard.system_state.daily_embedding_count
        } else {
            0
        };
        if current.saturating_add(count) > daily_limit {
            return Ok(false);
        }
        guard.system_state.daily_embedding_date = Some(today_nz.to_string());
        guard.system_state.daily_embedding_count = current + count;
        Ok(true)
    }
}

fn paginate_sorted<T>(
    mut rows: Vec<(String, String, T)>,
    cursor: &SyncCursor,
    limit: u32,
) -> PullPage<T> {
    rows.sort_by(|a, b| compare_utc_iso(&a.0, &b.0).then_with(|| a.1.cmp(&b.1)));

    let filtered: Vec<(String, String, T)> = rows
        .into_iter()
        .filter(|(ts, id, _)| match (&cursor.server_updated_at, &cursor.last_id) {
            (None, _) => true,
            (Some(c_ts), None) => !compare_utc_iso(ts, c_ts).is_lt(),
            (Some(c_ts), Some(c_id)) => {
                compare_utc_iso(ts, c_ts)
                    .then_with(|| id.as_str().cmp(c_id.as_str()))
                    .is_gt()
            }
        })
        .collect();

    let limit_usize = limit.max(1) as usize;
    let has_more = filtered.len() > limit_usize;
    let page_rows: Vec<(String, String, T)> = filtered.into_iter().take(limit_usize).collect();

    let next_cursor = page_rows
        .last()
        .map(|(ts, id, _)| SyncCursor {
            server_updated_at: Some(ts.clone()),
            last_id: Some(id.clone()),
        })
        .unwrap_or_else(|| cursor.clone());

    let items = page_rows.into_iter().map(|(_, _, item)| item).collect();
    PullPage {
        items,
        next_cursor,
        has_more,
    }
}
