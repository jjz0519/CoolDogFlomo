use std::cmp::Ordering;
use std::fs;
use std::path::PathBuf;

use chrono::Duration;
use rusqlite::{params, OptionalExtension};
use serde_json::{json, Value};

use crate::embedding::{decode_embedding_b64, EMBEDDING_DIM};
use crate::error::{CoreError, CoreResult};
use crate::media::{extension_for_mime, sanitize_image_mime};
use crate::models::{Attachment, Memo, MemoSource};
use crate::parser::parse_content;
use crate::schema::begin_write_tx;
use crate::store::{
    bool_to_i32, delete_fts_tx, enqueue_outbox_tx, load_memo_relations, row_to_attachment,
    row_to_memo_base, sync_memo_refs_tx, sync_memo_tags_tx, upsert_fts_tx, CoolDogStore,
    MEMO_COLUMNS,
};
use crate::sync::{
    PullApplyStats, PushAckStats, PushItemStatus, PushMutation, RemoteAttachment, RemoteMemo,
    RemoteSetting, RemoteTag, SyncCursor, SyncCursors, SyncPullResponse, SyncPushRequest,
    SyncPushResponse, SYNC_PUSH_BATCH_SIZE,
};
use crate::time::{
    compare_utc_iso, format_utc_iso, now_utc_iso, parse_utc_iso, utc_to_local_year_month,
    validate_safe_id, validate_safe_setting_key,
};

const SYNC_LOCK_FILENAME: &str = ".cooldog-sync.lock";

/// Guard for the cross-process sync lock; dropping it closes the file and releases the lock.
#[derive(Debug)]
pub struct SyncProcessLock {
    _file: Option<fs::File>,
}

impl CoolDogStore {
    /// Count pending local outbox mutations waiting to be pushed.
    pub fn count_pending_outbox(&self) -> CoreResult<u64> {
        let count: i64 = self
            .conn
            .query_row("SELECT COUNT(*) FROM sync_outbox", [], |r| r.get(0))?;
        Ok(count.max(0) as u64)
    }

    /// Count pending local attachments waiting to be uploaded to Drive.
    pub fn count_pending_attachment_uploads(&self) -> CoreResult<u64> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*)
             FROM attachments a
             JOIN memos m ON m.id = a.memo_id
             WHERE a.memo_id != ''
               AND a.deleted_at IS NULL
               AND m.purged_at IS NULL
               AND (a.drive_file_id IS NULL OR a.thumb_drive_file_id IS NULL)
               AND a.local_path IS NOT NULL",
            [],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    /// Build the next ordered push batch (up to `max_mutations`, default `SYNC_PUSH_BATCH_SIZE = 50`).
    /// Returns `Some((request, highest_local_seq))` or `None` if outbox is empty.
    pub fn build_push_batch(
        &self,
        device_name: &str,
        max_mutations: Option<usize>,
    ) -> CoreResult<Option<(SyncPushRequest, i64)>> {
        let limit = max_mutations.unwrap_or(SYNC_PUSH_BATCH_SIZE).clamp(1, SYNC_PUSH_BATCH_SIZE);
        let entries = self.list_outbox(limit as u32)?;
        if entries.is_empty() {
            return Ok(None);
        }
        let max_seq = entries.last().map(|e| e.local_seq).unwrap_or(0);
        let mut mutations = Vec::with_capacity(entries.len());
        for entry in entries {
            let payload: Value =
                serde_json::from_str(&entry.payload_json).unwrap_or(Value::Null);
            mutations.push(PushMutation {
                local_seq: entry.local_seq,
                entity_type: entry.entity_type,
                entity_id: entry.entity_id,
                op_type: entry.op_type,
                payload,
                base_content_hash: entry.base_content_hash,
            });
        }

        Ok(Some((
            SyncPushRequest {
                device_name: device_name.to_string(),
                mutations,
            },
            max_seq,
        )))
    }

    /// Try to take the cross-process sync lock (`<data_dir>/.cooldog-sync.lock`).
    ///
    /// The desktop app and the `cooldog` CLI share one data directory; running two sync cycles at
    /// once would push the same outbox twice and upload the same attachments twice (leaving
    /// orphan Drive files). Returns `Ok(None)` while another process holds the lock. In-memory
    /// stores (tests) get a no-op guard. The lock is released when the guard is dropped.
    pub fn try_acquire_sync_lock(&self) -> CoreResult<Option<SyncProcessLock>> {
        let Some(ref data_dir) = self.data_dir else {
            return Ok(Some(SyncProcessLock { _file: None }));
        };
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_dir.join(SYNC_LOCK_FILENAME))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(SyncProcessLock { _file: Some(file) })),
            Err(fs::TryLockError::WouldBlock) => Ok(None),
            Err(fs::TryLockError::Error(e)) => Err(e.into()),
        }
    }

    /// Acknowledge a push response using `local_seq` watermark protection:
    /// ONLY deletes outbox rows with `local_seq <= pushed_seq`, so edits made while the push HTTP
    /// request was in flight are preserved for the next batch.
    /// Immediately persists any server-generated conflict copies into local SQLite, and applies the
    /// server's current record for entities the server left untouched (unless edited again meanwhile).
    pub fn ack_push_response(
        &self,
        pushed_seq: i64,
        resp: &SyncPushResponse,
    ) -> CoreResult<PushAckStats> {
        let tx = begin_write_tx(&self.conn)?;

        // Watermark delete: delete only acknowledged local_seq entries (and never entries created
        // after `pushed_seq`). If a caller passes empty `results` (e.g. an empty ack in tests),
        // fall back to deleting <= pushed_seq only when there are no results to verify.
        if !resp.results.is_empty() {
            for item in &resp.results {
                if item.local_seq <= pushed_seq {
                    tx.execute(
                        "DELETE FROM sync_outbox WHERE local_seq = ?1",
                        [item.local_seq],
                    )?;
                }
            }
        } else {
            tx.execute(
                "DELETE FROM sync_outbox WHERE local_seq <= ?1",
                [pushed_seq],
            )?;
        }

        // Record server_updated_at on acknowledged entities ONLY when no newer outbox entries exist.
        for item in &resp.results {
            if let Some(ref ts) = item.server_updated_at {
                match item.status {
                    PushItemStatus::Applied | PushItemStatus::IgnoredTombstone => {
                        if has_pending_outbox_tx(&tx, &item.entity_type, &item.entity_id)? {
                            continue;
                        }
                        match item.entity_type.as_str() {
                            "memos" => {
                                tx.execute(
                                    "UPDATE memos SET server_updated_at = ?1 WHERE id = ?2",
                                    params![ts, item.entity_id],
                                )?;
                            }
                            "tags" => {
                                tx.execute(
                                    "UPDATE tags SET server_updated_at = ?1 WHERE path = ?2",
                                    params![ts, item.entity_id],
                                )?;
                            }
                            "settings" => {
                                tx.execute(
                                    "UPDATE settings SET server_updated_at = ?1 WHERE key = ?2",
                                    params![ts, item.entity_id],
                                )?;
                            }
                            _ => {}
                        }
                    }
                    PushItemStatus::ConflictCopyCreated | PushItemStatus::SkippedStale => {}
                }
            }
        }

        // Persist conflict copies immediately so the user doesn't miss them.
        let mut files_to_delete = Vec::new();
        for copy in &resp.conflict_copies {
            upsert_remote_memo_tx(&tx, copy, &mut files_to_delete)?;
        }

        // The pull that carried these records may have skipped them (pending outbox) while still
        // advancing the cursor; apply them now so this device converges with the server.
        let mut server_records_applied = 0usize;
        for memo in &resp.server_memos {
            if !has_pending_outbox_tx(&tx, "memos", &memo.id)? {
                upsert_remote_memo_tx(&tx, memo, &mut files_to_delete)?;
                server_records_applied += 1;
            }
        }
        for tag in &resp.server_tags {
            if !has_pending_outbox_tx(&tx, "tags", &tag.path)? {
                upsert_remote_tag_tx(&tx, tag)?;
                server_records_applied += 1;
            }
        }
        for setting in &resp.server_settings {
            if !has_pending_outbox_tx(&tx, "settings", &setting.key)? {
                upsert_remote_setting_tx(&tx, setting)?;
                server_records_applied += 1;
            }
        }

        // Persist inline embeddings returned immediately by /api/v1/sync/push.
        let now = now_utc_iso();
        for emb in &resp.inline_embeddings {
            if has_pending_outbox_tx(&tx, "memos", &emb.memo_id)? {
                continue;
            }
            let local_hash: Option<String> = tx
                .query_row(
                    "SELECT content_hash FROM memos WHERE id = ?1 AND purged_at IS NULL",
                    [&emb.memo_id],
                    |r| r.get(0),
                )
                .optional()?;
            if local_hash.as_deref() == Some(emb.content_hash.as_str()) {
                if let Ok(vec_bytes) = decode_embedding_b64(&emb.embedding_i8) {
                    upsert_memo_embedding_tx(&tx, &emb.memo_id, &emb.content_hash, &vec_bytes, &now)?;
                }
            }
        }

        tx.commit()?;
        for p in files_to_delete {
            let _ = fs::remove_file(p);
        }
        Ok(PushAckStats {
            conflict_copies: resp.conflict_copies.len(),
            server_records_applied,
        })
    }

    /// Rebuild the outbox from the full local state so a (new) server receives every memo, tag and
    /// setting, and reset cursors and upload markers. Used when the sync server URL changes.
    /// Pending outbox entries are dropped: the snapshot already contains their effects.
    /// Attachments are re-uploaded only where the original image is cached locally.
    pub fn prepare_full_resync(&self) -> CoreResult<usize> {
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        tx.execute("DELETE FROM sync_outbox", [])?;
        tx.execute("DELETE FROM sync_cursors", [])?;

        let memos: Vec<Memo> = {
            let mut stmt = tx.prepare(&format!("SELECT {MEMO_COLUMNS} FROM memos ORDER BY id ASC"))?;
            let rows = stmt.query_map([], row_to_memo_base)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let mut relations = load_memo_relations(&tx, false)?;

        let mut enqueued = 0usize;
        for mut memo in memos {
            if let Some(rel) = relations.remove(&memo.id) {
                memo.tags = rel.tags;
                memo.referenced_ids = rel.referenced_ids;
                memo.attachment_ids = rel.attachment_ids;
            }
            let (op, payload) = if let Some(ref purged_at) = memo.purged_at {
                ("purge", json!({ "purged_at": purged_at }))
            } else {
                (
                    "create",
                    json!({
                        "content": memo.content,
                        "content_hash": memo.content_hash,
                        "tags": memo.tags,
                        "referenced_ids": memo.referenced_ids,
                        "annotation_of": memo.annotation_of,
                        "add_attachment_ids": memo.attachment_ids,
                        "is_pinned": memo.is_pinned,
                        "is_starred": memo.is_starred,
                        "review_excluded": memo.review_excluded,
                        "flag_updated_at": memo.flag_updated_at,
                        "deleted_at": memo.deleted_at,
                        "last_reviewed_at": memo.last_reviewed_at,
                        "prev_reviewed_at": memo.prev_reviewed_at,
                        "source": memo.source,
                        "created_at": memo.created_at,
                        "updated_at": memo.updated_at,
                    }),
                )
            };
            enqueue_outbox_tx(&tx, "memos", &memo.id, op, &payload, None, &now)?;
            enqueued += 1;
        }

        let tags: Vec<(String, i32, String, Option<String>)> = {
            let mut stmt = tx.prepare("SELECT path, is_pinned, updated_at, deleted_at FROM tags")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (path, is_pinned, updated_at, deleted_at) in tags {
            let op = if deleted_at.is_some() { "delete" } else { "upsert" };
            let payload = json!({
                "path": path,
                "is_pinned": is_pinned != 0,
                "updated_at": updated_at,
                "deleted_at": deleted_at,
            });
            enqueue_outbox_tx(&tx, "tags", &path, op, &payload, None, &now)?;
            enqueued += 1;
        }

        let settings: Vec<(String, String, String)> = {
            let mut stmt = tx.prepare("SELECT key, value, updated_at FROM settings")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        for (key, value, updated_at) in settings {
            let value: Value = serde_json::from_str(&value)?;
            let payload = json!({ "key": key, "value": value, "updated_at": updated_at });
            enqueue_outbox_tx(&tx, "settings", &key, "upsert", &payload, None, &now)?;
            enqueued += 1;
        }

        // Clear all old-server remote IDs and server_updated_at across every table so stale Drive
        // file IDs or timestamps from a previous server never leak into the new server.
        tx.execute(
            "UPDATE attachments SET drive_file_id = NULL, thumb_drive_file_id = NULL, server_updated_at = NULL",
            [],
        )?;
        tx.execute("UPDATE memos SET server_updated_at = NULL", [])?;
        tx.execute("UPDATE tags SET server_updated_at = NULL", [])?;
        tx.execute("UPDATE settings SET server_updated_at = NULL", [])?;
        tx.execute(
            "DELETE FROM memo_embeddings WHERE memo_id NOT IN (SELECT id FROM memos WHERE purged_at IS NULL)",
            [],
        )?;

        tx.commit()?;
        Ok(enqueued)
    }

    /// Load independent per-collection cursors.
    /// When `rewind_secs > 0`, subtracts `rewind_secs` from each cursor's `server_updated_at`
    /// and clears `last_id` so the overlap window is re-fetched idempotently (Section 5).
    pub fn get_sync_cursors(&self, rewind_secs: i64) -> CoreResult<SyncCursors> {
        Ok(SyncCursors {
            memos: self.load_cursor("memos", rewind_secs)?,
            attachments: self.load_cursor("attachments", rewind_secs)?,
            tags: self.load_cursor("tags", rewind_secs)?,
            settings: self.load_cursor("settings", rewind_secs)?,
        })
    }

    /// Clear all stored sync cursors (forces a clean full pull on next sync).
    pub fn reset_sync_cursors(&self) -> CoreResult<()> {
        self.conn.execute("DELETE FROM sync_cursors", [])?;
        Ok(())
    }

    /// Apply a pulled incremental page atomically:
    /// 1. `attachments` FIRST (Section 5)
    /// 2. `memos` (respecting tombstones and skipping memos with pending unpushed local edits)
    /// 3. `tags`
    /// 4. `settings`
    /// 5. Advance `sync_cursors`
    pub fn apply_pull_response(&self, resp: &SyncPullResponse) -> CoreResult<PullApplyStats> {
        let mut stats = PullApplyStats::default();
        let mut files_to_delete: Vec<String> = Vec::new();

        let tx = begin_write_tx(&self.conn)?;

        // 1. Attachments first
        for att in &resp.attachments {
            upsert_remote_attachment_tx(&tx, att, &mut files_to_delete)?;
            stats.attachments_applied += 1;
        }

        // 2. Memos
        for memo in &resp.memos {
            if has_pending_outbox_tx(&tx, "memos", &memo.id)? {
                // If local user edited this memo while pull was in flight, let the next push
                // resolve it properly via base_content_hash / tombstone protection.
                continue;
            }
            upsert_remote_memo_tx(&tx, memo, &mut files_to_delete)?;
            stats.memos_applied += 1;
        }

        // 3. Tags
        for tag in &resp.tags {
            if has_pending_outbox_tx(&tx, "tags", &tag.path)? {
                continue;
            }
            upsert_remote_tag_tx(&tx, tag)?;
            stats.tags_applied += 1;
        }

        // 4. Settings
        for setting in &resp.settings {
            if has_pending_outbox_tx(&tx, "settings", &setting.key)? {
                continue;
            }
            upsert_remote_setting_tx(&tx, setting)?;
            stats.settings_applied += 1;
        }

        // 5. Save cursors
        save_cursor_tx(&tx, "memos", &resp.next_cursors.memos)?;
        save_cursor_tx(&tx, "attachments", &resp.next_cursors.attachments)?;
        save_cursor_tx(&tx, "tags", &resp.next_cursors.tags)?;
        save_cursor_tx(&tx, "settings", &resp.next_cursors.settings)?;

        tx.commit()?;

        for path in files_to_delete {
            let _ = fs::remove_file(path);
        }

        Ok(stats)
    }

    /// Return local attachments of non-purged memos that have not yet been uploaded to Drive.
    /// Memos sitting in the trash still upload, because the trash is restorable.
    /// Also cancels and cleans up local files for unuploaded attachments whose memo was purged
    /// (or that were removed from their memo) before upload completed (Section 3.3.3).
    pub fn list_pending_attachment_uploads(&self, limit: u32) -> CoreResult<Vec<Attachment>> {
        self.list_pending_attachment_uploads_after(None, limit)
    }

    /// Keyset-paginated variant (`a.id > after_id`) so failed uploads never starve later attachments.
    pub fn list_pending_attachment_uploads_after(
        &self,
        after_id: Option<&str>,
        limit: u32,
    ) -> CoreResult<Vec<Attachment>> {
        // Only clean up abandoned rows that still have non-null local paths (avoids re-scanning history).
        if after_id.is_none() {
            let abandoned: Vec<(String, Option<String>, Option<String>)> = {
                let mut stmt = self.conn.prepare(
                    "SELECT a.id, a.local_path, a.local_thumb_path
                     FROM attachments a
                     LEFT JOIN memos m ON m.id = a.memo_id
                     WHERE a.memo_id != ''
                       AND a.drive_file_id IS NULL
                       AND (a.local_path IS NOT NULL OR a.local_thumb_path IS NOT NULL)
                       AND (
                           a.deleted_at IS NOT NULL
                           OR m.id IS NULL
                           OR m.purged_at IS NOT NULL
                       )",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, Option<String>>(1)?,
                        r.get::<_, Option<String>>(2)?,
                    ))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };

            if !abandoned.is_empty() {
                let tx = begin_write_tx(&self.conn)?;
                for (att_id, _, _) in &abandoned {
                    tx.execute(
                        "UPDATE attachments SET local_path = NULL, local_thumb_path = NULL WHERE id = ?1",
                        [att_id],
                    )?;
                }
                tx.commit()?;
                for (_, p1, p2) in abandoned {
                    if let Some(p) = p1 {
                        let _ = fs::remove_file(p);
                    }
                    if let Some(p) = p2 {
                        let _ = fs::remove_file(p);
                    }
                }
            }
        }

        let after_cursor = after_id.unwrap_or("");
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.memo_id, a.mime_type, a.width, a.height, a.size_bytes, a.sha256,
                    a.drive_file_id, a.thumb_drive_file_id, a.drive_rel_path,
                    a.local_path, a.local_thumb_path, a.updated_at, a.server_updated_at, a.deleted_at
             FROM attachments a
             JOIN memos m ON m.id = a.memo_id
             WHERE a.memo_id != ''
               AND a.id > ?1
               AND a.deleted_at IS NULL
               AND m.purged_at IS NULL
               AND (a.drive_file_id IS NULL OR a.thumb_drive_file_id IS NULL)
               -- Upload only after the memo change that attaches it reached the server; the server
               -- rejects images not listed in the memo's `attachment_ids`.
               AND NOT EXISTS (
                   SELECT 1 FROM sync_outbox o
                   WHERE o.entity_type = 'memos' AND o.entity_id = a.memo_id
               )
               AND a.local_path IS NOT NULL
             ORDER BY a.id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after_cursor, limit as i64], row_to_attachment)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Record Drive file IDs returned after uploading an attachment (original + thumbnail).
    pub fn mark_attachment_uploaded(
        &self,
        id: &str,
        drive_file_id: &str,
        thumb_drive_file_id: &str,
        server_updated_at: Option<&str>,
    ) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE attachments
             SET drive_file_id = ?1,
                 thumb_drive_file_id = ?2,
                 server_updated_at = COALESCE(?3, server_updated_at)
             WHERE id = ?4",
            params![drive_file_id, thumb_drive_file_id, server_updated_at, id],
        )?;
        Ok(())
    }

    /// Cache downloaded attachment bytes (thumbnail or full image) into `attachments_dir/YYYY/MM/`
    /// and update `local_path` / `local_thumb_path` in SQLite.
    pub fn cache_downloaded_attachment(
        &self,
        id: &str,
        thumb: bool,
        bytes: &[u8],
    ) -> CoreResult<PathBuf> {
        validate_safe_id(id, "attachment_id")?;
        let att = self.get_attachment(id)?;
        let (year, month) = parse_year_month_from_rel_path(&att.drive_rel_path).unwrap_or_else(|| {
            utc_to_local_year_month(&att.updated_at, crate::time::BUCKET_TIMEZONE)
                .unwrap_or((2026, 1))
        });

        let target_dir = self
            .attachments_dir
            .join(format!("{year:04}"))
            .join(format!("{month:02}"));
        fs::create_dir_all(&target_dir)?;

        let ext = extension_for_mime(&att.mime_type);
        let filename = if thumb {
            format!("{id}_thumb.{ext}")
        } else {
            format!("{id}.{ext}")
        };
        let target_path = target_dir.join(&filename);
        let canon_root = fs::canonicalize(&self.attachments_dir)?;
        let canon_dir = fs::canonicalize(&target_dir)?;
        if !canon_dir.starts_with(&canon_root) {
            return Err(CoreError::InvalidArgument(
                "attachment target directory escapes attachments_dir".into(),
            ));
        }

        // Write via sibling temp file and rename to avoid partially-written cache files on concurrent downloads.
        let tmp_name = format!(".{filename}.{}.tmp", crate::time::next_ulid());
        let tmp_path = target_dir.join(tmp_name);
        fs::write(&tmp_path, bytes)?;
        if let Err(err) = fs::rename(&tmp_path, &target_path) {
            // On Windows, rename fails if target already exists; fall back to direct write + cleanup.
            let write_res = fs::write(&target_path, bytes);
            let _ = fs::remove_file(&tmp_path);
            write_res.map_err(|_| err)?;
        }
        let path_str = target_path.to_string_lossy().to_string();

        if thumb {
            self.conn.execute(
                "UPDATE attachments SET local_thumb_path = ?1 WHERE id = ?2",
                params![path_str, id],
            )?;
        } else {
            self.conn.execute(
                "UPDATE attachments SET local_path = ?1 WHERE id = ?2",
                params![path_str, id],
            )?;
        }

        Ok(target_path)
    }

    fn load_cursor(&self, collection: &str, rewind_secs: i64) -> CoreResult<SyncCursor> {
        let row: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT server_updated_at, last_id FROM sync_cursors WHERE collection = ?1",
                [collection],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let Some((ts_opt, id_opt)) = row else {
            return Ok(SyncCursor::default());
        };

        if rewind_secs > 0 {
            if let Some(ref ts) = ts_opt {
                if let Ok(dt) = parse_utc_iso(ts) {
                    let rewound = format_utc_iso(dt - Duration::seconds(rewind_secs));
                    return Ok(SyncCursor {
                        server_updated_at: Some(rewound),
                        last_id: None,
                    });
                }
            }
        }

        Ok(SyncCursor {
            server_updated_at: ts_opt,
            last_id: id_opt,
        })
    }
}

fn has_pending_outbox_tx(
    tx: &rusqlite::Transaction<'_>,
    entity_type: &str,
    entity_id: &str,
) -> CoreResult<bool> {
    let exists: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM sync_outbox WHERE entity_type = ?1 AND entity_id = ?2 LIMIT 1",
            params![entity_type, entity_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(exists.is_some())
}

fn upsert_remote_attachment_tx(
    tx: &rusqlite::Transaction<'_>,
    att: &RemoteAttachment,
    files_to_delete: &mut Vec<String>,
) -> CoreResult<()> {
    validate_safe_id(&att.id, "attachment.id")?;
    if !att.memo_id.is_empty() {
        validate_safe_id(&att.memo_id, "attachment.memo_id")?;
    }
    let safe_mime = sanitize_image_mime(&att.mime_type);
    let existing_paths: Option<(Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT local_path, local_thumb_path FROM attachments WHERE id = ?1",
            [&att.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    let (keep_local, keep_thumb) = if att.deleted_at.is_some() {
        if let Some((p1, p2)) = existing_paths {
            if let Some(p) = p1 {
                files_to_delete.push(p);
            }
            if let Some(p) = p2 {
                files_to_delete.push(p);
            }
        }
        (None, None)
    } else {
        existing_paths.unwrap_or((None, None))
    };

    tx.execute(
        "INSERT INTO attachments (
            id, memo_id, mime_type, width, height, size_bytes, sha256,
            drive_file_id, thumb_drive_file_id, drive_rel_path,
            local_path, local_thumb_path, updated_at, server_updated_at, deleted_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)
         ON CONFLICT(id) DO UPDATE SET
            memo_id = excluded.memo_id,
            mime_type = excluded.mime_type,
            width = excluded.width,
            height = excluded.height,
            size_bytes = excluded.size_bytes,
            sha256 = excluded.sha256,
            drive_file_id = COALESCE(excluded.drive_file_id, attachments.drive_file_id),
            thumb_drive_file_id = COALESCE(excluded.thumb_drive_file_id, attachments.thumb_drive_file_id),
            drive_rel_path = excluded.drive_rel_path,
            local_path = excluded.local_path,
            local_thumb_path = excluded.local_thumb_path,
            updated_at = excluded.updated_at,
            server_updated_at = excluded.server_updated_at,
            deleted_at = excluded.deleted_at",
        params![
            att.id,
            att.memo_id,
            safe_mime,
            att.width,
            att.height,
            att.size_bytes as i64,
            att.sha256,
            att.drive_file_id,
            att.thumb_drive_file_id,
            att.drive_rel_path,
            keep_local,
            keep_thumb,
            att.updated_at,
            att.server_updated_at,
            att.deleted_at,
        ],
    )?;
    Ok(())
}

fn upsert_remote_memo_tx(
    tx: &rusqlite::Transaction<'_>,
    memo: &RemoteMemo,
    files_to_delete: &mut Vec<String>,
) -> CoreResult<()> {
    validate_safe_id(&memo.id, "memo.id")?;
    if let Some(ref pid) = memo.annotation_of {
        validate_safe_id(pid, "memo.annotation_of")?;
    }
    for att_id in &memo.attachment_ids {
        validate_safe_id(att_id, "memo.attachment_id")?;
    }
    let flags_json = serde_json::to_string(&memo.flag_updated_at)?;

    if memo.purged_at.is_some() {
        // Tombstone: collect local attachment files to remove, wipe content & relations.
        {
            let mut stmt = tx.prepare(
                "SELECT local_path, local_thumb_path FROM attachments WHERE memo_id = ?1",
            )?;
            let rows = stmt.query_map([&memo.id], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
            })?;
            for r in rows {
                let (p1, p2) = r?;
                if let Some(p) = p1 {
                    files_to_delete.push(p);
                }
                if let Some(p) = p2 {
                    files_to_delete.push(p);
                }
            }
        }

        tx.execute(
            "INSERT INTO memos (
                id, content, content_hash, annotation_of,
                is_pinned, is_starred, review_excluded, flag_updated_at,
                last_reviewed_at, prev_reviewed_at, created_at, updated_at, server_updated_at,
                deleted_at, purged_at, source
             ) VALUES (?1, '', '', NULL, 0, 0, 0, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                content = '',
                content_hash = '',
                annotation_of = NULL,
                is_pinned = 0,
                is_starred = 0,
                review_excluded = 0,
                flag_updated_at = excluded.flag_updated_at,
                last_reviewed_at = excluded.last_reviewed_at,
                prev_reviewed_at = excluded.prev_reviewed_at,
                updated_at = excluded.updated_at,
                server_updated_at = excluded.server_updated_at,
                deleted_at = COALESCE(excluded.deleted_at, excluded.purged_at),
                purged_at = COALESCE(memos.purged_at, excluded.purged_at)",
            params![
                memo.id,
                flags_json,
                memo.last_reviewed_at,
                memo.prev_reviewed_at,
                memo.created_at,
                memo.updated_at,
                memo.server_updated_at,
                memo.deleted_at.as_deref().or(memo.purged_at.as_deref()),
                memo.purged_at,
                memo.source.as_str(),
            ],
        )?;
        tx.execute("DELETE FROM memo_tags WHERE memo_id = ?1", [&memo.id])?;
        tx.execute("DELETE FROM memo_references WHERE memo_id = ?1", [&memo.id])?;
        tx.execute("DELETE FROM memo_attachments WHERE memo_id = ?1", [&memo.id])?;
        tx.execute("DELETE FROM memo_embeddings WHERE memo_id = ?1", [&memo.id])?;
        tx.execute(
            "UPDATE attachments SET deleted_at = COALESCE(deleted_at, ?1), local_path = NULL, local_thumb_path = NULL WHERE memo_id = ?2",
            params![memo.purged_at, memo.id],
        )?;
        delete_fts_tx(tx, &memo.id)?;
        return Ok(());
    }

    // Monotonic tombstone protection: never resurrect a locally purged tombstone from a stale remote snapshot.
    let local_purged: Option<Option<String>> = tx
        .query_row(
            "SELECT purged_at FROM memos WHERE id = ?1",
            [&memo.id],
            |r| r.get(0),
        )
        .optional()?;
    if matches!(local_purged, Some(Some(_))) {
        return Ok(());
    }

    tx.execute(
        "INSERT INTO memos (
            id, content, content_hash, annotation_of,
            is_pinned, is_starred, review_excluded, flag_updated_at,
            last_reviewed_at, prev_reviewed_at, created_at, updated_at, server_updated_at,
            deleted_at, purged_at, source
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, NULL, ?15)
         ON CONFLICT(id) DO UPDATE SET
            content = excluded.content,
            content_hash = excluded.content_hash,
            annotation_of = excluded.annotation_of,
            is_pinned = excluded.is_pinned,
            is_starred = excluded.is_starred,
            review_excluded = excluded.review_excluded,
            flag_updated_at = excluded.flag_updated_at,
            last_reviewed_at = excluded.last_reviewed_at,
            prev_reviewed_at = excluded.prev_reviewed_at,
            created_at = excluded.created_at,
            updated_at = excluded.updated_at,
            server_updated_at = excluded.server_updated_at,
            deleted_at = excluded.deleted_at,
            purged_at = NULL,
            source = excluded.source
         WHERE memos.purged_at IS NULL",
        params![
            memo.id,
            memo.content,
            memo.content_hash,
            memo.annotation_of,
            bool_to_i32(memo.is_pinned),
            bool_to_i32(memo.is_starred),
            bool_to_i32(memo.review_excluded),
            flags_json,
            memo.last_reviewed_at,
            memo.prev_reviewed_at,
            memo.created_at,
            memo.updated_at,
            memo.server_updated_at,
            memo.deleted_at,
            MemoSource::from_str_lossy(memo.source.as_str()).as_str(),
        ],
    )?;

    let parsed = parse_content(&memo.content);
    let tags = if memo.tags.is_empty() && !parsed.tags.is_empty() {
        &parsed.tags
    } else {
        &memo.tags
    };
    let refs = if memo.referenced_ids.is_empty() && !parsed.referenced_ids.is_empty() {
        &parsed.referenced_ids
    } else {
        &memo.referenced_ids
    };

    sync_memo_tags_tx(tx, &memo.id, tags)?;
    sync_memo_refs_tx(tx, &memo.id, refs)?;

    // Sync ordered memo_attachments; insert placeholder attachment row if metadata hasn't arrived yet
    // so FK constraints never fail during multi-page pulls (Section 5).
    tx.execute("DELETE FROM memo_attachments WHERE memo_id = ?1", [&memo.id])?;
    for (idx, att_id) in memo.attachment_ids.iter().enumerate() {
        tx.execute(
            "INSERT OR IGNORE INTO attachments (
                id, memo_id, mime_type, width, height, size_bytes, sha256,
                drive_rel_path, updated_at
             ) VALUES (?1, ?2, 'image/webp', 0, 0, 0, '', '', ?3)",
            params![att_id, memo.id, memo.updated_at],
        )?;
        tx.execute(
            "INSERT OR IGNORE INTO memo_attachments (memo_id, attachment_id, sort_order) VALUES (?1, ?2, ?3)",
            params![memo.id, att_id, idx as i64],
        )?;
    }

    if memo.deleted_at.is_none() {
        upsert_fts_tx(tx, &memo.id, &memo.content)?;
    } else {
        delete_fts_tx(tx, &memo.id)?;
    }

    // Sync local 256-byte embedding vector if provided and matching content_hash; otherwise clear stale vector.
    match (&memo.embedding_i8, &memo.embedding_content_hash) {
        (Some(b64), Some(emb_hash)) if emb_hash == &memo.content_hash => {
            if let Ok(vec_bytes) = decode_embedding_b64(b64) {
                upsert_memo_embedding_tx(tx, &memo.id, emb_hash, &vec_bytes, &memo.server_updated_at)?;
            } else {
                tx.execute(
                    "DELETE FROM memo_embeddings WHERE memo_id = ?1 AND content_hash != ?2",
                    params![memo.id, memo.content_hash],
                )?;
            }
        }
        _ => {
            if memo.content.trim().is_empty() {
                tx.execute("DELETE FROM memo_embeddings WHERE memo_id = ?1", [&memo.id])?;
            } else {
                tx.execute(
                    "DELETE FROM memo_embeddings WHERE memo_id = ?1 AND content_hash != ?2",
                    params![memo.id, memo.content_hash],
                )?;
            }
        }
    }

    Ok(())
}

pub(crate) fn upsert_memo_embedding_tx(
    tx: &rusqlite::Transaction<'_>,
    memo_id: &str,
    content_hash: &str,
    vec_bytes: &[u8],
    updated_at: &str,
) -> CoreResult<()> {
    if vec_bytes.len() != EMBEDDING_DIM {
        return Err(CoreError::InvalidArgument(format!(
            "embedding vector length mismatch: expected {EMBEDDING_DIM}, got {}",
            vec_bytes.len()
        )));
    }
    tx.execute(
        "INSERT INTO memo_embeddings (memo_id, content_hash, dim, vec, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(memo_id) DO UPDATE SET
            content_hash = excluded.content_hash,
            dim = excluded.dim,
            vec = excluded.vec,
            updated_at = excluded.updated_at",
        params![memo_id, content_hash, EMBEDDING_DIM as i64, vec_bytes, updated_at],
    )?;
    Ok(())
}

fn upsert_remote_tag_tx(tx: &rusqlite::Transaction<'_>, tag: &RemoteTag) -> CoreResult<()> {
    tx.execute(
        "INSERT INTO tags (path, is_pinned, updated_at, server_updated_at, deleted_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(path) DO UPDATE SET
            is_pinned = excluded.is_pinned,
            updated_at = excluded.updated_at,
            server_updated_at = excluded.server_updated_at,
            deleted_at = excluded.deleted_at",
        params![
            tag.path,
            bool_to_i32(tag.is_pinned),
            tag.updated_at,
            tag.server_updated_at,
            tag.deleted_at,
        ],
    )?;
    Ok(())
}

fn upsert_remote_setting_tx(
    tx: &rusqlite::Transaction<'_>,
    setting: &RemoteSetting,
) -> CoreResult<()> {
    validate_safe_setting_key(&setting.key)?;
    let serialized = serde_json::to_string(&setting.value)?;
    tx.execute(
        "INSERT INTO settings (key, value, updated_at, server_updated_at)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(key) DO UPDATE SET
            value = excluded.value,
            updated_at = excluded.updated_at,
            server_updated_at = excluded.server_updated_at",
        params![
            setting.key,
            serialized,
            setting.updated_at,
            setting.server_updated_at,
        ],
    )?;
    Ok(())
}

fn save_cursor_tx(
    tx: &rusqlite::Transaction<'_>,
    collection: &str,
    cursor: &SyncCursor,
) -> CoreResult<()> {
    let Some(ref new_ts) = cursor.server_updated_at else {
        return Ok(());
    };

    // Never regress an existing cursor (e.g. when a 5-second rewound idle pull echoes back the
    // rewound request cursor). Advance only when `(new_ts, new_id)` is strictly greater.
    let existing: Option<(Option<String>, Option<String>)> = tx
        .query_row(
            "SELECT server_updated_at, last_id FROM sync_cursors WHERE collection = ?1",
            [collection],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;

    if let Some((Some(old_ts), old_id)) = existing {
        let ord = compare_utc_iso(new_ts, &old_ts).then_with(|| {
            match (cursor.last_id.as_deref(), old_id.as_deref()) {
                (Some(ni), Some(oi)) => ni.cmp(oi),
                (Some(_), None) => Ordering::Greater,
                (None, Some(_)) => Ordering::Less,
                (None, None) => Ordering::Equal,
            }
        });
        if ord != Ordering::Greater {
            return Ok(());
        }
    }

    tx.execute(
        "INSERT INTO sync_cursors (collection, server_updated_at, last_id)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(collection) DO UPDATE SET
            server_updated_at = excluded.server_updated_at,
            last_id = excluded.last_id",
        params![collection, cursor.server_updated_at, cursor.last_id],
    )?;
    Ok(())
}

fn parse_year_month_from_rel_path(rel: &str) -> Option<(i32, u32)> {
    // Expected: "Attachments/YYYY/MM/<id>.webp"
    let parts: Vec<&str> = rel.split('/').collect();
    if parts.len() >= 3 && parts[0] == "Attachments" {
        let y = parts[1].parse::<i32>().ok()?;
        let m = parts[2].parse::<u32>().ok()?;
        if (1..=12).contains(&m) {
            return Some((y, m));
        }
    }
    None
}
