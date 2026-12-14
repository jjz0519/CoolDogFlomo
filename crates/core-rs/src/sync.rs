use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::models::{sha256_hex, FlagUpdatedAt, MemoSource};

/// Maximum mutations sent in a single `/api/v1/sync/push` batch (stays well under Firestore's 500 writes/tx limit).
pub const SYNC_PUSH_BATCH_SIZE: usize = 50;

/// Default page size for `/api/v1/sync/pull` per collection.
pub const SYNC_PULL_PAGE_LIMIT: u32 = 500;

/// Cursor rewind window (seconds) at the start of a pull session to cover Firestore commit visibility skew.
pub const SYNC_CURSOR_REWIND_SECS: i64 = 5;

/// Deterministic Firestore document ID for a tag path (Firestore doc IDs cannot contain `/`).
pub fn tag_doc_id(path: &str) -> String {
    sha256_hex(path.as_bytes())
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCursor {
    #[serde(default)]
    pub server_updated_at: Option<String>,
    #[serde(default)]
    pub last_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncCursors {
    #[serde(default)]
    pub memos: SyncCursor,
    #[serde(default)]
    pub attachments: SyncCursor,
    #[serde(default)]
    pub tags: SyncCursor,
    #[serde(default)]
    pub settings: SyncCursor,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushMutation {
    pub local_seq: i64,
    /// `"memos"` | `"tags"` | `"settings"`
    pub entity_type: String,
    pub entity_id: String,
    pub op_type: String,
    pub payload: Value,
    #[serde(default)]
    pub base_content_hash: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncPushRequest {
    pub device_name: String,
    pub mutations: Vec<PushMutation>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PushItemStatus {
    Applied,
    ConflictCopyCreated,
    IgnoredTombstone,
    SkippedStale,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PushItemResult {
    pub local_seq: i64,
    pub entity_type: String,
    pub entity_id: String,
    pub status: PushItemStatus,
    #[serde(default)]
    pub server_updated_at: Option<String>,
    #[serde(default)]
    pub conflict_copy_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineEmbeddingAck {
    pub memo_id: String,
    pub content_hash: String,
    pub embedding_i8: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncPushResponse {
    pub results: Vec<PushItemResult>,
    #[serde(default)]
    pub conflict_copies: Vec<RemoteMemo>,
    /// Current server records for pushed entities the server left untouched
    /// (`IgnoredTombstone`, tombstone conflicts, `SkippedStale`). The client applies them directly,
    /// because its pull cursor may already have moved past them while the push was pending.
    #[serde(default)]
    pub server_memos: Vec<RemoteMemo>,
    #[serde(default)]
    pub server_tags: Vec<RemoteTag>,
    #[serde(default)]
    pub server_settings: Vec<RemoteSetting>,
    /// Quantized 256-byte embeddings generated inline during push so clients persist them immediately.
    #[serde(default)]
    pub inline_embeddings: Vec<InlineEmbeddingAck>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedQueryRequest {
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EmbedQueryResponse {
    pub dim: usize,
    pub embedding_i8: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncPullRequest {
    #[serde(default)]
    pub cursors: SyncCursors,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Wire representation of a Memo exchanged between client and Cloud Run (excludes server-only `embedding`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteMemo {
    pub id: String,
    pub content: String,
    pub content_hash: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub referenced_ids: Vec<String>,
    #[serde(default)]
    pub annotation_of: Option<String>,
    #[serde(default)]
    pub attachment_ids: Vec<String>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_starred: bool,
    #[serde(default)]
    pub review_excluded: bool,
    #[serde(default)]
    pub flag_updated_at: FlagUpdatedAt,
    #[serde(default)]
    pub last_reviewed_at: Option<String>,
    #[serde(default)]
    pub prev_reviewed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub server_updated_at: String,
    #[serde(default)]
    pub deleted_at: Option<String>,
    #[serde(default)]
    pub purged_at: Option<String>,
    #[serde(default)]
    pub source: MemoSource,
    #[serde(default)]
    pub embedding_i8: Option<String>,
    #[serde(default)]
    pub embedding_content_hash: Option<String>,
}

/// Wire representation of an Attachment metadata record (excludes local paths and server-only `drive_deleted_at`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteAttachment {
    pub id: String,
    pub memo_id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub sha256: String,
    #[serde(default)]
    pub drive_file_id: Option<String>,
    #[serde(default)]
    pub thumb_drive_file_id: Option<String>,
    pub drive_rel_path: String,
    pub updated_at: String,
    pub server_updated_at: String,
    #[serde(default)]
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTag {
    pub path: String,
    pub is_pinned: bool,
    pub updated_at: String,
    pub server_updated_at: String,
    #[serde(default)]
    pub deleted_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSetting {
    pub key: String,
    pub value: Value,
    pub updated_at: String,
    pub server_updated_at: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncPullResponse {
    #[serde(default)]
    pub memos: Vec<RemoteMemo>,
    #[serde(default)]
    pub attachments: Vec<RemoteAttachment>,
    #[serde(default)]
    pub tags: Vec<RemoteTag>,
    #[serde(default)]
    pub settings: Vec<RemoteSetting>,
    #[serde(default)]
    pub next_cursors: SyncCursors,
    #[serde(default)]
    pub has_more: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentUploadMetadata {
    pub id: String,
    pub memo_id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub sha256: String,
    pub drive_rel_path: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookMemoRequest {
    pub content: String,
    #[serde(default)]
    pub annotation_of: Option<String>,
    #[serde(default)]
    pub is_pinned: Option<bool>,
    #[serde(default)]
    pub is_starred: Option<bool>,
    #[serde(default)]
    pub source: Option<MemoSource>,
    #[serde(default)]
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookMemoResponse {
    pub memo: RemoteMemo,
    pub idempotent_replay: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FlushSummary {
    pub purged_trash: u32,
    pub deleted_drive_attachments: u32,
    pub rendered_months: Vec<String>,
    pub backup_created: Option<String>,
    pub pruned_backups: u32,
    pub cleaned_idempotency_keys: u32,
    #[serde(default)]
    pub embeddings_generated: u32,
    #[serde(default)]
    pub embedding_quota_reached: bool,
    #[serde(default)]
    pub errors: Vec<String>,
}

/// Record format for weekly streaming JSONL.gz full backups (strictly excludes `embedding`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BackupLine {
    Meta {
        version: u32,
        exported_at: String,
        timezone: String,
    },
    Memo(RemoteMemo),
    Attachment(RemoteAttachment),
    Tag(RemoteTag),
    Setting(RemoteSetting),
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PushAckStats {
    pub conflict_copies: usize,
    pub server_records_applied: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PullApplyStats {
    pub memos_applied: usize,
    pub attachments_applied: usize,
    pub tags_applied: usize,
    pub settings_applied: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncReport {
    pub pushed_mutations: usize,
    pub uploaded_attachments: usize,
    /// Attachments whose upload failed this cycle (text sync still completed).
    #[serde(default)]
    pub failed_uploads: usize,
    #[serde(default)]
    pub upload_error: Option<String>,
    pub pulled_memos: usize,
    pub pulled_attachments: usize,
    pub pulled_tags: usize,
    pub pulled_settings: usize,
    pub conflict_copies_created: usize,
    /// Server records applied from the push response (see `SyncPushResponse::server_memos`).
    #[serde(default)]
    pub server_records_applied: usize,
    /// True if a push/pull loop reached its per-cycle safety cap with more data remaining.
    #[serde(default)]
    pub incomplete: bool,
}

impl SyncReport {
    pub fn has_remote_changes(&self) -> bool {
        self.pulled_memos > 0
            || self.pulled_attachments > 0
            || self.pulled_tags > 0
            || self.pulled_settings > 0
            || self.conflict_copies_created > 0
            || self.server_records_applied > 0
    }
}
