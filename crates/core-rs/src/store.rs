use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Utc};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

use crate::embedding::{cosine_similarity_i8, EMBEDDING_DIM};
use crate::error::{CoreError, CoreResult};
use crate::media::{process_and_save_image, ProcessedImage};
use crate::models::{
    content_hash, make_preview, Attachment, CalendarStatsBundle, CreateMemoInput, DailyReviewItem,
    DailyReviewResult, FlagUpdatedAt, HeatmapDay, HybridSearchHit, HybridSearchMatchKind,
    HybridSearchResponse, ListMemosQuery, Memo, MemoDetail, MemoSortOrder, MemoSource, MemoSummary,
    MemoViewFilter, MonthStats, OverviewStats, RandomWalkCandidatesResult, ReviewRule,
    SyncOutboxEntry, TagTreeNode, UpdateMemoInput, WalkCandidate, WalkCandidateSource, YearStats,
};
use crate::parser::{normalize_tag, parse_content, rewrite_tag_in_content};
use crate::schema::{begin_write_tx, init_schema};
use crate::sync_store::upsert_memo_embedding_tx;
use crate::time::{
    compare_utc_iso, days_in_month, format_utc_iso, local_day_utc_bounds, next_ulid,
    normalize_utc_iso, now_utc_iso, today_in_tz, today_start_utc, utc_to_local_date,
    validate_safe_id, validate_safe_setting_key, BUCKET_TIMEZONE,
};

pub struct CoolDogStore {
    pub(crate) conn: Connection,
    pub(crate) attachments_dir: PathBuf,
    /// Persistent data directory (`None` for in-memory stores); hosts the cross-process sync lock.
    pub(crate) data_dir: Option<PathBuf>,
}

impl CoolDogStore {
    /// Open or create a persistent store under `data_dir`.
    pub fn open(data_dir: impl AsRef<Path>) -> CoreResult<Self> {
        let data_dir = data_dir.as_ref();
        fs::create_dir_all(data_dir)?;
        let attachments_dir = data_dir.join("attachments");
        fs::create_dir_all(&attachments_dir)?;
        let db_path = data_dir.join("cooldog.db");
        let conn = Connection::open(db_path)?;
        init_schema(&conn)?;
        Ok(Self {
            conn,
            attachments_dir,
            data_dir: Some(data_dir.to_path_buf()),
        })
    }

    /// Open an in-memory store (with a temporary directory for attachments), primarily for tests.
    pub fn open_in_memory(attachments_dir: impl AsRef<Path>) -> CoreResult<Self> {
        let attachments_dir = attachments_dir.as_ref().to_path_buf();
        fs::create_dir_all(&attachments_dir)?;
        let conn = Connection::open_in_memory()?;
        init_schema(&conn)?;
        Ok(Self {
            conn,
            attachments_dir,
            data_dir: None,
        })
    }

    pub fn attachments_dir(&self) -> &Path {
        &self.attachments_dir
    }

    // -------------------------------------------------------------------------
    // Settings
    // -------------------------------------------------------------------------

    pub fn get_setting(&self, key: &str) -> CoreResult<Option<Value>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub fn set_setting(&self, key: &str, value: &Value) -> CoreResult<()> {
        validate_safe_setting_key(key)?;
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        set_setting_tx(&tx, key, value, &now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn get_review_rule(&self) -> CoreResult<ReviewRule> {
        let mut rule = ReviewRule::default();
        if let Some(v) = self.get_setting("review.daily_count")? {
            if let Some(n) = v.as_u64() {
                rule.daily_count = (n as u32).clamp(1, 50);
            }
        }
        if let Some(v) = self.get_setting("review.range")? {
            if let Some(s) = v.as_str() {
                rule.range = s.to_string();
            }
        }
        if let Some(v) = self.get_setting("review.tag_whitelist")? {
            if let Ok(list) = serde_json::from_value::<Vec<String>>(v) {
                rule.tag_whitelist = list;
            }
        }
        if let Some(v) = self.get_setting("review.tag_blacklist")? {
            if let Ok(list) = serde_json::from_value::<Vec<String>>(v) {
                rule.tag_blacklist = list;
            }
        }
        Ok(rule)
    }

    pub fn set_review_rule(&self, rule: &ReviewRule) -> CoreResult<()> {
        let count = rule.daily_count.clamp(1, 50);
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        set_setting_tx(&tx, "review.daily_count", &json!(count), &now)?;
        set_setting_tx(&tx, "review.range", &json!(rule.range), &now)?;
        set_setting_tx(&tx, "review.tag_whitelist", &json!(rule.tag_whitelist), &now)?;
        set_setting_tx(&tx, "review.tag_blacklist", &json!(rule.tag_blacklist), &now)?;
        tx.commit()?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Memos CRUD
    // -------------------------------------------------------------------------

    pub fn create_memo(&self, input: CreateMemoInput) -> CoreResult<MemoDetail> {
        let mut dedup_attachments = Vec::with_capacity(input.attachment_ids.len());
        let mut seen_att = HashSet::new();
        for att_id in input.attachment_ids {
            validate_safe_id(&att_id, "attachment_id")?;
            if seen_att.insert(att_id.clone()) {
                dedup_attachments.push(att_id);
            }
        }
        if let Some(ref parent_id) = input.annotation_of {
            validate_safe_id(parent_id, "annotation_of")?;
        }

        if input.content.trim().is_empty() && dedup_attachments.is_empty() {
            return Err(CoreError::InvalidArgument(
                "memo content and attachments cannot both be empty".into(),
            ));
        }

        let id = next_ulid();
        let now = now_utc_iso();
        let created_at = match input.created_at {
            Some(ts) => normalize_utc_iso(&ts)?,
            None => now.clone(),
        };
        let updated_at = created_at.clone();
        let hash = content_hash(&input.content);
        let parsed = parse_content(&input.content);

        let mut flags = FlagUpdatedAt::default();
        if input.is_pinned {
            flags.is_pinned = Some(now.clone());
        }
        if input.is_starred {
            flags.is_starred = Some(now.clone());
        }
        if input.source != MemoSource::Manual {
            flags.source = Some(now.clone());
        }
        let flags_json = serde_json::to_string(&flags)?;

        let tx = begin_write_tx(&self.conn)?;

        // Validate every attachment exists, is not deleted, and is not owned by another memo.
        for att_id in &dedup_attachments {
            let owner: Option<(String, Option<String>)> = tx
                .query_row(
                    "SELECT memo_id, deleted_at FROM attachments WHERE id = ?1",
                    [att_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match owner {
                Some((memo_id, None)) if memo_id.is_empty() => {}
                Some((memo_id, Some(_))) if memo_id.is_empty() => {
                    return Err(CoreError::InvalidArgument(format!(
                        "attachment {att_id} is deleted"
                    )));
                }
                Some(_) => {
                    return Err(CoreError::InvalidArgument(format!(
                        "attachment {att_id} already belongs to another memo"
                    )));
                }
                None => {
                    return Err(CoreError::InvalidArgument(format!(
                        "attachment {att_id} does not exist"
                    )));
                }
            }
        }

        tx.execute(
            "INSERT INTO memos (
                id, content, content_hash, annotation_of,
                is_pinned, is_starred, review_excluded, flag_updated_at,
                created_at, updated_at, source
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 0, ?7, ?8, ?9, ?10)",
            params![
                id,
                input.content,
                hash,
                input.annotation_of,
                bool_to_i32(input.is_pinned),
                bool_to_i32(input.is_starred),
                flags_json,
                created_at,
                updated_at,
                input.source.as_str()
            ],
        )?;

        sync_memo_tags_tx(&tx, &id, &parsed.tags)?;
        sync_memo_refs_tx(&tx, &id, &parsed.referenced_ids)?;

        for (idx, att_id) in dedup_attachments.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO memo_attachments (memo_id, attachment_id, sort_order) VALUES (?1, ?2, ?3)",
                params![id, att_id, idx as i64],
            )?;
            tx.execute(
                "UPDATE attachments SET memo_id = ?1, updated_at = ?2 WHERE id = ?3 AND memo_id = ''",
                params![id, now, att_id],
            )?;
        }

        upsert_fts_tx(&tx, &id, &input.content)?;

        enqueue_outbox_tx(
            &tx,
            "memos",
            &id,
            "create",
            &json!({
                "content": input.content,
                "content_hash": hash,
                "tags": parsed.tags,
                "referenced_ids": parsed.referenced_ids,
                "annotation_of": input.annotation_of,
                "add_attachment_ids": dedup_attachments,
                "is_pinned": input.is_pinned,
                "is_starred": input.is_starred,
                "flag_updated_at": flags,
                "source": input.source,
                "created_at": created_at,
                "updated_at": updated_at,
            }),
            None,
            &now,
        )?;

        tx.commit()?;
        self.get_memo(&id)
    }

    pub fn update_memo(&self, id: &str, input: UpdateMemoInput) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Err(CoreError::InvalidArgument(
                "cannot update a purged memo".into(),
            ));
        }

        let mut add_ids = Vec::with_capacity(input.add_attachment_ids.len());
        let mut add_set = HashSet::new();
        for att_id in input.add_attachment_ids {
            validate_safe_id(&att_id, "attachment_id")?;
            if add_set.insert(att_id.clone()) {
                add_ids.push(att_id);
            }
        }
        let mut remove_ids = Vec::with_capacity(input.remove_attachment_ids.len());
        let mut remove_set = HashSet::new();
        for att_id in input.remove_attachment_ids {
            validate_safe_id(&att_id, "attachment_id")?;
            if !add_set.contains(&att_id) && remove_set.insert(att_id.clone()) {
                remove_ids.push(att_id);
            }
        }

        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;

        // Validate every attachment being added exists and is either staged or already owned by this memo.
        for att_id in &add_ids {
            let owner: Option<String> = tx
                .query_row(
                    "SELECT memo_id FROM attachments WHERE id = ?1",
                    [att_id],
                    |r| r.get(0),
                )
                .optional()?;
            match owner {
                Some(memo_id) if memo_id.is_empty() || memo_id == id => {}
                Some(_) => {
                    return Err(CoreError::InvalidArgument(format!(
                        "attachment {att_id} belongs to another memo"
                    )));
                }
                None => {
                    return Err(CoreError::InvalidArgument(format!(
                        "attachment {att_id} does not exist"
                    )));
                }
            }
        }

        let mut payload = serde_json::Map::new();
        let mut base_hash: Option<String> = None;
        let mut removed_local_files: Vec<String> = Vec::new();

        let final_content_trimmed_empty = match input.content.as_deref() {
            Some(c) => c.trim().is_empty(),
            None => existing.content.trim().is_empty(),
        };

        if let Some(new_content) = input.content {
            let new_hash = content_hash(&new_content);
            let parsed = parse_content(&new_content);
            base_hash = Some(existing.content_hash.clone());

            tx.execute(
                "UPDATE memos SET content = ?1, content_hash = ?2, updated_at = ?3 WHERE id = ?4",
                params![new_content, new_hash, now, id],
            )?;
            if new_hash != existing.content_hash {
                tx.execute("DELETE FROM memo_embeddings WHERE memo_id = ?1", [id])?;
            }
            sync_memo_tags_tx(&tx, id, &parsed.tags)?;
            sync_memo_refs_tx(&tx, id, &parsed.referenced_ids)?;

            if existing.deleted_at.is_none() {
                upsert_fts_tx(&tx, id, &new_content)?;
            }

            payload.insert("content".into(), json!(new_content));
            payload.insert("content_hash".into(), json!(new_hash));
            payload.insert("tags".into(), json!(parsed.tags));
            payload.insert("referenced_ids".into(), json!(parsed.referenced_ids));
        }

        if !remove_ids.is_empty() {
            let mut actually_removed = Vec::new();
            for att_id in &remove_ids {
                let paths: Option<(Option<String>, Option<String>)> = tx
                    .query_row(
                        "SELECT local_path, local_thumb_path FROM attachments WHERE id = ?1 AND memo_id = ?2",
                        params![att_id, id],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                let unlinked = tx.execute(
                    "DELETE FROM memo_attachments WHERE memo_id = ?1 AND attachment_id = ?2",
                    params![id, att_id],
                )?;
                let updated = tx.execute(
                    "UPDATE attachments SET deleted_at = ?1, updated_at = ?1, local_path = NULL, local_thumb_path = NULL WHERE id = ?2 AND memo_id = ?3",
                    params![now, att_id, id],
                )?;
                if unlinked > 0 || updated > 0 {
                    actually_removed.push(att_id.clone());
                    if let Some((p1, p2)) = paths {
                        if let Some(p) = p1 {
                            removed_local_files.push(p);
                        }
                        if let Some(p) = p2 {
                            removed_local_files.push(p);
                        }
                    }
                }
            }
            if !actually_removed.is_empty() {
                payload.insert("remove_attachment_ids".into(), json!(actually_removed));
            }
        }

        if !add_ids.is_empty() {
            let max_order: i64 = tx.query_row(
                "SELECT COALESCE(MAX(sort_order), -1) FROM memo_attachments WHERE memo_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            for (offset, att_id) in add_ids.iter().enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO memo_attachments (memo_id, attachment_id, sort_order) VALUES (?1, ?2, ?3)",
                    params![id, att_id, max_order + 1 + offset as i64],
                )?;
                tx.execute(
                    "UPDATE attachments SET memo_id = ?1, updated_at = ?2, deleted_at = NULL WHERE id = ?3 AND (memo_id = '' OR memo_id = ?1)",
                    params![id, now, att_id],
                )?;
            }
            payload.insert("add_attachment_ids".into(), json!(add_ids));
        }

        if let Some(new_source) = input.source {
            if new_source != existing.source {
                let mut flags = existing.flag_updated_at.clone();
                flags.source = Some(now.clone());
                let flags_json = serde_json::to_string(&flags)?;
                tx.execute(
                    "UPDATE memos SET source = ?1, flag_updated_at = ?2, updated_at = ?3 WHERE id = ?4",
                    params![new_source.as_str(), flags_json, now, id],
                )?;
                payload.insert("source".into(), json!(new_source));
                payload.insert("flag_updated_at".into(), json!(flags));
            }
        }

        // Enforce the same non-empty invariant as create_memo.
        let remaining_attachments: i64 = tx.query_row(
            "SELECT COUNT(*) FROM memo_attachments ma
             JOIN attachments a ON a.id = ma.attachment_id
             WHERE ma.memo_id = ?1 AND a.deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )?;
        if final_content_trimmed_empty && remaining_attachments == 0 {
            return Err(CoreError::InvalidArgument(
                "memo content and attachments cannot both be empty".into(),
            ));
        }

        if !payload.is_empty() {
            tx.execute(
                "UPDATE memos SET updated_at = ?1 WHERE id = ?2",
                params![now, id],
            )?;
            payload.insert("updated_at".into(), json!(now));
            enqueue_outbox_tx(
                &tx,
                "memos",
                id,
                "update",
                &Value::Object(payload),
                base_hash.as_deref(),
                &now,
            )?;
        }

        tx.commit()?;
        for path in removed_local_files {
            let _ = fs::remove_file(path);
        }
        self.get_memo(id)
    }

    pub fn toggle_pin(&self, id: &str) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Err(CoreError::InvalidArgument(
                "cannot modify a purged memo".into(),
            ));
        }
        let next = !existing.is_pinned;
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.is_pinned = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = begin_write_tx(&self.conn)?;
        tx.execute(
            "UPDATE memos SET is_pinned = ?1, flag_updated_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![bool_to_i32(next), flags_json, now, id],
        )?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "flag",
            &json!({ "is_pinned": next, "flag_updated_at": { "is_pinned": now } }),
            None,
            &now,
        )?;
        tx.commit()?;
        self.get_memo(id)
    }

    pub fn toggle_star(&self, id: &str) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Err(CoreError::InvalidArgument(
                "cannot modify a purged memo".into(),
            ));
        }
        let next = !existing.is_starred;
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.is_starred = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = begin_write_tx(&self.conn)?;
        tx.execute(
            "UPDATE memos SET is_starred = ?1, flag_updated_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![bool_to_i32(next), flags_json, now, id],
        )?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "flag",
            &json!({ "is_starred": next, "flag_updated_at": { "is_starred": now } }),
            None,
            &now,
        )?;
        tx.commit()?;
        self.get_memo(id)
    }

    pub fn set_review_excluded(&self, id: &str, excluded: bool) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Err(CoreError::InvalidArgument(
                "cannot modify a purged memo".into(),
            ));
        }
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.review_excluded = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = begin_write_tx(&self.conn)?;
        tx.execute(
            "UPDATE memos SET review_excluded = ?1, flag_updated_at = ?2, updated_at = ?3 WHERE id = ?4",
            params![bool_to_i32(excluded), flags_json, now, id],
        )?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "flag",
            &json!({ "review_excluded": excluded, "flag_updated_at": { "review_excluded": now } }),
            None,
            &now,
        )?;
        tx.commit()?;
        self.get_memo(id)
    }

    pub fn mark_reviewed(&self, id: &str) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Err(CoreError::InvalidArgument(
                "cannot modify a purged memo".into(),
            ));
        }
        let now = now_utc_iso();
        let today_start = format_utc_iso(today_start_utc(BUCKET_TIMEZONE));
        let next_prev_reviewed_at = match existing.last_reviewed_at.as_deref() {
            Some(old_ts) if compare_utc_iso(old_ts, &today_start) == Ordering::Less => {
                Some(old_ts.to_string())
            }
            _ => existing.prev_reviewed_at.clone(),
        };

        let tx = begin_write_tx(&self.conn)?;
        tx.execute(
            "UPDATE memos SET last_reviewed_at = ?1, prev_reviewed_at = ?2 WHERE id = ?3",
            params![now, next_prev_reviewed_at, id],
        )?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "reviewed",
            &json!({
                "last_reviewed_at": now,
                "prev_reviewed_at": next_prev_reviewed_at,
            }),
            None,
            &now,
        )?;
        tx.commit()?;
        self.get_memo(id)
    }

    pub fn soft_delete_memo(&self, id: &str) -> CoreResult<()> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Ok(());
        }
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.deleted_at = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = begin_write_tx(&self.conn)?;
        tx.execute(
            "UPDATE memos SET deleted_at = ?1, flag_updated_at = ?2, updated_at = ?1 WHERE id = ?3",
            params![now, flags_json, id],
        )?;
        delete_fts_tx(&tx, id)?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "soft_delete",
            &json!({ "deleted_at": now, "flag_updated_at": { "deleted_at": now } }),
            None,
            &now,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn restore_memo(&self, id: &str) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Err(CoreError::InvalidArgument(
                "cannot restore a purged memo".into(),
            ));
        }
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.deleted_at = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = begin_write_tx(&self.conn)?;
        tx.execute(
            "UPDATE memos SET deleted_at = NULL, flag_updated_at = ?1, updated_at = ?2 WHERE id = ?3",
            params![flags_json, now, id],
        )?;
        upsert_fts_tx(&tx, id, &existing.content)?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "restore",
            &json!({ "deleted_at": Value::Null, "flag_updated_at": { "deleted_at": now } }),
            None,
            &now,
        )?;
        tx.commit()?;
        self.get_memo(id)
    }

    /// Permanently purge a memo: clear content, tags, references, attachment links, remove local files,
    /// and leave a tombstone (`purged_at != NULL`) for sync propagation.
    pub fn purge_memo(&self, id: &str) -> CoreResult<()> {
        let existing = self.get_memo_raw(id)?;
        if existing.purged_at.is_some() {
            return Ok(());
        }
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        let local_files = purge_memo_tx(&tx, id, &now)?;
        tx.commit()?;

        for path in local_files {
            let _ = fs::remove_file(path);
        }
        Ok(())
    }

    pub fn empty_trash(&self) -> CoreResult<u32> {
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM memos WHERE deleted_at IS NOT NULL AND purged_at IS NULL",
            )?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        self.purge_memo_batch(&ids)
    }

    pub fn purge_expired_trash(&self, retention_days: i64) -> CoreResult<u32> {
        let cutoff = format_utc_iso(Utc::now() - Duration::days(retention_days));
        let ids: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT id FROM memos WHERE deleted_at IS NOT NULL AND purged_at IS NULL AND deleted_at <= ?1",
            )?;
            let rows = stmt.query_map([cutoff], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        self.purge_memo_batch(&ids)
    }

    fn purge_memo_batch(&self, ids: &[String]) -> CoreResult<u32> {
        if ids.is_empty() {
            return Ok(0);
        }
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        let mut all_files = Vec::new();
        for id in ids {
            all_files.extend(purge_memo_tx(&tx, id, &now)?);
        }
        tx.commit()?;
        for path in all_files {
            let _ = fs::remove_file(path);
        }
        Ok(ids.len() as u32)
    }

    pub fn get_memo(&self, id: &str) -> CoreResult<MemoDetail> {
        let memo = self.get_memo_raw(id)?;
        self.hydrate_memo_detail(memo)
    }

    pub fn list_memos(&self, query: &ListMemosQuery) -> CoreResult<Vec<MemoDetail>> {
        let memos = self.list_memos_light(query)?;
        self.hydrate_memo_details(memos)
    }

    /// Lightweight list query returning `Memo` with tags/refs/attachment IDs populated in bulk,
    /// without hydrating attachments/annotations/references/backlinks (ideal for FFI list views).
    pub fn list_memos_light(&self, query: &ListMemosQuery) -> CoreResult<Vec<Memo>> {
        let Some((where_clauses, mut sql_params)) = build_list_where_clauses(query, true)? else {
            return Ok(Vec::new());
        };

        let order_by = match query.view {
            MemoViewFilter::Trash => "m.deleted_at DESC, m.id DESC",
            _ => match query.sort {
                MemoSortOrder::CreatedDesc => "m.is_pinned DESC, m.created_at DESC, m.id DESC",
                MemoSortOrder::CreatedAsc => "m.is_pinned DESC, m.created_at ASC, m.id ASC",
                MemoSortOrder::UpdatedDesc => "m.is_pinned DESC, m.updated_at DESC, m.id DESC",
                MemoSortOrder::UpdatedAsc => "m.is_pinned DESC, m.updated_at ASC, m.id ASC",
            },
        };

        let limit = query.limit.unwrap_or(200).min(1000) as i64;
        let offset = query.offset.unwrap_or(0) as i64;

        let sql = format!(
            "SELECT m.id, m.content, m.content_hash, m.annotation_of,
                    m.is_pinned, m.is_starred, m.review_excluded, m.flag_updated_at,
                    m.last_reviewed_at, m.created_at, m.updated_at, m.server_updated_at,
                    m.deleted_at, m.purged_at, m.source, m.prev_reviewed_at
             FROM memos m
             WHERE {}
             ORDER BY {}
             LIMIT ? OFFSET ?",
            where_clauses.join(" AND "),
            order_by
        );

        sql_params.push(rusqlite::types::Value::Integer(limit));
        sql_params.push(rusqlite::types::Value::Integer(offset));

        let mut memos: Vec<Memo> = {
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(sql_params.iter()), row_to_memo_base)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        if !memos.is_empty() {
            let ids: Vec<String> = memos.iter().map(|m| m.id.clone()).collect();
            let mut relations = load_memo_relations_for_ids(&self.conn, &ids)?;
            for m in &mut memos {
                if let Some(rel) = relations.remove(&m.id) {
                    m.tags = rel.tags;
                    m.referenced_ids = rel.referenced_ids;
                    m.attachment_ids = rel.attachment_ids;
                }
            }
        }

        Ok(memos)
    }

    // -------------------------------------------------------------------------
    // Local Embeddings & Hybrid Semantic Search (FTS5 + 256B int8 Cosine + RRF)
    // -------------------------------------------------------------------------

    /// Count active memos that currently have an up-to-date local embedding vector.
    pub fn count_embedded_active_memos(&self) -> CoreResult<u32> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*)
             FROM memo_embeddings e
             JOIN memos m ON m.id = e.memo_id
             WHERE m.deleted_at IS NULL
               AND m.purged_at IS NULL
               AND e.content_hash = m.content_hash
               AND e.dim = ?1",
            [EMBEDDING_DIM as i64],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// Whether at least one active memo has an up-to-date local embedding (cheap `EXISTS` probe for
    /// deciding whether a remote query vector is worth fetching, instead of a full `COUNT`).
    pub fn has_embedded_active_memos(&self) -> CoreResult<bool> {
        let exists: i64 = self.conn.query_row(
            "SELECT EXISTS(
                SELECT 1
                FROM memo_embeddings e
                JOIN memos m ON m.id = e.memo_id
                WHERE m.deleted_at IS NULL
                  AND m.purged_at IS NULL
                  AND e.content_hash = m.content_hash
                  AND e.dim = ?1
             )",
            [EMBEDDING_DIM as i64],
            |r| r.get(0),
        )?;
        Ok(exists != 0)
    }

    /// Directly store a 256-byte quantized embedding for an existing memo (used by sync & tests).
    pub fn upsert_memo_embedding(
        &self,
        memo_id: &str,
        content_hash_val: &str,
        vec_bytes: &[u8],
    ) -> CoreResult<()> {
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        upsert_memo_embedding_tx(&tx, memo_id, content_hash_val, vec_bytes, &now)?;
        tx.commit()?;
        Ok(())
    }

    /// Retrieve the valid 256-byte embedding for a memo (returns `None` if absent or stale).
    pub fn get_memo_embedding(&self, memo_id: &str) -> CoreResult<Option<Vec<u8>>> {
        let row: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT e.vec
                 FROM memo_embeddings e
                 JOIN memos m ON m.id = e.memo_id
                 WHERE e.memo_id = ?1
                   AND m.purged_at IS NULL
                   AND e.content_hash = m.content_hash
                   AND e.dim = ?2",
                params![memo_id, EMBEDDING_DIM as i64],
                |r| r.get(0),
            )
            .optional()?;
        Ok(row.filter(|v| v.len() == EMBEDDING_DIM))
    }

    /// Keyword track for hybrid RRF fusion: the same structural filters as `list_memos_light`,
    /// but ordered by FTS5 `bm25` relevance (then recency) instead of pinned-first chronology, so
    /// pinned cards no longer win rank #1 just for containing the keyword. Terms shorter than
    /// 3 chars only filter via `LIKE` (no relevance signal) and fall back to recency.
    fn keyword_track_ids(&self, query: &ListMemosQuery, limit: usize) -> CoreResult<Vec<String>> {
        let Some((mut where_clauses, where_params)) = build_list_where_clauses(query, false)?
        else {
            return Ok(Vec::new());
        };
        let terms = build_search_terms(
            query.search.as_deref().unwrap_or(""),
            matches!(query.view, MemoViewFilter::Trash),
        );
        where_clauses.extend(terms.like_clauses);

        let mut params: Vec<rusqlite::types::Value> = Vec::new();
        let sql = match terms.fts_match {
            Some(fts_match) => {
                // The MATCH placeholder precedes the WHERE placeholders textually.
                params.push(rusqlite::types::Value::Text(fts_match));
                format!(
                    "SELECT m.id
                     FROM memos m
                     JOIN (SELECT rowid AS fts_rowid, bm25(memos_fts) AS fts_score
                           FROM memos_fts WHERE memos_fts MATCH ?) f
                       ON f.fts_rowid = m.rowid
                     WHERE {}
                     ORDER BY f.fts_score ASC, m.created_at DESC, m.id DESC
                     LIMIT ?",
                    where_clauses.join(" AND ")
                )
            }
            None => format!(
                "SELECT m.id FROM memos m WHERE {} ORDER BY m.created_at DESC, m.id DESC LIMIT ?",
                where_clauses.join(" AND ")
            ),
        };
        params.extend(where_params);
        params.extend(terms.like_params);
        params.push(rusqlite::types::Value::Integer(limit as i64));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Local hybrid search combining FTS5/LIKE keyword results with local 256-byte int8 cosine
    /// similarity via Reciprocal Rank Fusion (RRF). Falls back cleanly to keyword-only when
    /// `query_embedding` is `None`, search text is blank, view is Trash, or no local embeddings exist.
    pub fn hybrid_search(
        &self,
        query: &ListMemosQuery,
        query_embedding: Option<&[u8]>,
    ) -> CoreResult<HybridSearchResponse> {
        const HYBRID_TRACK_CANDIDATES: usize = 60;
        const SEMANTIC_MIN_SIMILARITY: f32 = 0.42;
        const RRF_K: f32 = 60.0;
        const RRF_KW_WEIGHT: f32 = 1.15;
        const RRF_SEM_WEIGHT: f32 = 1.0;

        let embedded_memo_count = self.count_embedded_active_memos()?;
        let has_search_text = query
            .search
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false);
        let is_trash = matches!(query.view, MemoViewFilter::Trash);

        let valid_qvec = query_embedding.filter(|v| v.len() == EMBEDDING_DIM);

        // Pure keyword fallback when no query vector, empty search, trash view, or zero local embeddings.
        if valid_qvec.is_none() || !has_search_text || is_trash || embedded_memo_count == 0 {
            let mut fallback_query = query.clone();
            if fallback_query.limit.is_none() {
                fallback_query.limit = Some(40);
            }
            let memos = self.list_memos_light(&fallback_query)?;
            let details = self.hydrate_memo_details(memos)?;
            let hits = details
                .into_iter()
                .enumerate()
                .map(|(idx, memo)| HybridSearchHit {
                    memo,
                    match_kind: HybridSearchMatchKind::Keyword,
                    semantic_score: None,
                    rrf_score: RRF_KW_WEIGHT / (RRF_K + (idx + 1) as f32),
                })
                .collect();
            let fallback_reason = if valid_qvec.is_some() && has_search_text && !is_trash && embedded_memo_count == 0 {
                Some("本地暂无卡片向量，等待同步回填".to_string())
            } else {
                None
            };
            return Ok(HybridSearchResponse {
                hits,
                semantic_used: false,
                semantic_fallback_reason: fallback_reason,
                embedded_memo_count,
            });
        }

        let qvec = valid_qvec.unwrap();
        let limit = query.limit.unwrap_or(40).min(1000) as usize;
        let offset = query.offset.unwrap_or(0) as usize;
        let track_limit = HYBRID_TRACK_CANDIDATES.max(offset.saturating_add(limit)).min(1000);

        // 1. Keyword track (ranked by FTS5 bm25 relevance, not pinned-first chronology)
        let kw_ids = self.keyword_track_ids(query, track_limit)?;
        let kw_memos = self.load_memos_by_ids(&kw_ids)?;

        let mut kw_rank_map: HashMap<String, usize> = HashMap::with_capacity(kw_memos.len());
        let mut memo_cache: HashMap<String, Memo> = HashMap::with_capacity(kw_memos.len());
        for (idx, memo) in kw_memos.into_iter().enumerate() {
            kw_rank_map.insert(memo.id.clone(), idx + 1);
            memo_cache.insert(memo.id.clone(), memo);
        }

        // 2. Semantic track (streaming SQL over memo_embeddings with identical structural filters)
        let mut sem_top: Vec<(String, f32)> = Vec::new();
        if let Some((where_clauses, sql_params)) = build_list_where_clauses(query, false)? {
            let sql = format!(
                "SELECT m.id, e.vec
                 FROM memos m
                 JOIN memo_embeddings e ON e.memo_id = m.id
                 WHERE {}
                   AND e.content_hash = m.content_hash
                   AND e.dim = ?",
                where_clauses.join(" AND ")
            );
            let mut params = sql_params;
            params.push(rusqlite::types::Value::Integer(EMBEDDING_DIM as i64));

            let mut heap: BinaryHeap<Reverse<ScoredId>> =
                BinaryHeap::with_capacity(track_limit + 1);
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(params.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, Vec<u8>>(1)?))
            })?;
            for row in rows {
                let (id, vec_blob) = row?;
                if vec_blob.len() != EMBEDDING_DIM {
                    continue;
                }
                let sim = cosine_similarity_i8(qvec, &vec_blob);
                if sim < SEMANTIC_MIN_SIMILARITY {
                    continue;
                }
                let item = ScoredId { score: sim, id };
                if heap.len() < track_limit {
                    heap.push(Reverse(item));
                } else if let Some(min_entry) = heap.peek() {
                    if item > min_entry.0 {
                        heap.pop();
                        heap.push(Reverse(item));
                    }
                }
            }

            let mut extracted: Vec<ScoredId> = heap.into_iter().map(|r| r.0).collect();
            extracted.sort_by(|a, b| b.cmp(a));
            sem_top = extracted.into_iter().map(|s| (s.id, s.score)).collect();
        }

        let mut sem_rank_map: HashMap<String, (usize, f32)> = HashMap::with_capacity(sem_top.len());
        for (idx, (id, score)) in sem_top.into_iter().enumerate() {
            sem_rank_map.insert(id, (idx + 1, score));
        }

        // 3. RRF Fusion
        let mut all_ids: HashSet<String> =
            HashSet::with_capacity(kw_rank_map.len() + sem_rank_map.len());
        all_ids.extend(kw_rank_map.keys().cloned());
        all_ids.extend(sem_rank_map.keys().cloned());

        struct FusedEntry {
            id: String,
            match_kind: HybridSearchMatchKind,
            semantic_score: Option<f32>,
            rrf_score: f32,
            kw_rank: usize,
        }

        let mut fused: Vec<FusedEntry> = Vec::with_capacity(all_ids.len());
        for id in all_ids {
            let kw = kw_rank_map.get(&id).copied();
            let sem = sem_rank_map.get(&id).copied();
            let (match_kind, semantic_score, rrf_score) = match (kw, sem) {
                (Some(kr), Some((sr, score))) => (
                    HybridSearchMatchKind::Both,
                    Some(score),
                    RRF_KW_WEIGHT / (RRF_K + kr as f32) + RRF_SEM_WEIGHT / (RRF_K + sr as f32),
                ),
                (Some(kr), None) => (
                    HybridSearchMatchKind::Keyword,
                    None,
                    RRF_KW_WEIGHT / (RRF_K + kr as f32),
                ),
                (None, Some((sr, score))) => (
                    HybridSearchMatchKind::Semantic,
                    Some(score),
                    RRF_SEM_WEIGHT / (RRF_K + sr as f32),
                ),
                (None, None) => continue,
            };
            fused.push(FusedEntry {
                id,
                match_kind,
                semantic_score,
                rrf_score,
                kw_rank: kw.unwrap_or(usize::MAX),
            });
        }

        fused.sort_by(|a, b| {
            b.rrf_score
                .total_cmp(&a.rrf_score)
                .then_with(|| {
                    b.semantic_score
                        .unwrap_or(-2.0)
                        .total_cmp(&a.semantic_score.unwrap_or(-2.0))
                })
                .then_with(|| a.kw_rank.cmp(&b.kw_rank))
                .then_with(|| b.id.cmp(&a.id))
        });

        let page: Vec<FusedEntry> = fused.into_iter().skip(offset).take(limit).collect();
        if page.is_empty() {
            return Ok(HybridSearchResponse {
                hits: Vec::new(),
                semantic_used: true,
                semantic_fallback_reason: None,
                embedded_memo_count,
            });
        }

        // Load Memo structs for semantic-only winners that weren't in kw_memos
        let missing_ids: Vec<String> = page
            .iter()
            .filter(|e| !memo_cache.contains_key(&e.id))
            .map(|e| e.id.clone())
            .collect();
        if !missing_ids.is_empty() {
            for m in self.load_memos_by_ids(&missing_ids)? {
                memo_cache.insert(m.id.clone(), m);
            }
        }

        let mut ordered_memos = Vec::with_capacity(page.len());
        let mut ordered_meta = Vec::with_capacity(page.len());
        for entry in page {
            if let Some(memo) = memo_cache.remove(&entry.id) {
                ordered_memos.push(memo);
                ordered_meta.push((entry.match_kind, entry.semantic_score, entry.rrf_score));
            }
        }

        let details = self.hydrate_memo_details(ordered_memos)?;
        let hits = details
            .into_iter()
            .zip(ordered_meta)
            .map(|(memo, (match_kind, semantic_score, rrf_score))| HybridSearchHit {
                memo,
                match_kind,
                semantic_score,
                rrf_score,
            })
            .collect();

        Ok(HybridSearchResponse {
            hits,
            semantic_used: true,
            semantic_fallback_reason: None,
            embedded_memo_count,
        })
    }

    // -------------------------------------------------------------------------
    // Attachments
    // -------------------------------------------------------------------------

    /// Process image bytes (resize <= 2048px, generate 300px thumb) and insert as a staged attachment.
    pub fn stage_attachment(&self, bytes: &[u8]) -> CoreResult<Attachment> {
        let processed = process_and_save_image(&self.attachments_dir, bytes, BUCKET_TIMEZONE)?;
        self.record_staged_attachment(processed)
    }

    /// Insert an already-processed image into SQLite as a staged attachment.
    /// Allows callers (like Tauri commands) to decode/resize outside the DB mutex.
    pub fn record_staged_attachment(&self, processed: ProcessedImage) -> CoreResult<Attachment> {
        let local_path_str = processed.local_path.to_string_lossy().to_string();
        let local_thumb_str = processed.local_thumb_path.to_string_lossy().to_string();

        self.conn.execute(
            "INSERT INTO attachments (
                id, memo_id, mime_type, width, height, size_bytes, sha256,
                drive_rel_path, local_path, local_thumb_path, updated_at
             ) VALUES (?1, '', ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                processed.id,
                processed.mime_type,
                processed.width,
                processed.height,
                processed.size_bytes as i64,
                processed.sha256,
                processed.drive_rel_path,
                local_path_str,
                local_thumb_str,
                processed.created_at
            ],
        )?;

        self.get_attachment(&processed.id)
    }

    pub fn cancel_staged_attachment(&self, id: &str) -> CoreResult<()> {
        let att = match self.get_attachment(id) {
            Ok(a) => a,
            Err(CoreError::NotFound(_)) => return Ok(()),
            Err(e) => return Err(e),
        };
        if att.memo_id.is_empty() {
            self.conn
                .execute("DELETE FROM attachments WHERE id = ?1", [id])?;
            if let Some(p) = att.local_path {
                let _ = fs::remove_file(p);
            }
            if let Some(p) = att.local_thumb_path {
                let _ = fs::remove_file(p);
            }
        }
        Ok(())
    }

    pub fn get_staged_attachments(&self, ids: &[String]) -> CoreResult<Vec<Attachment>> {
        let mut seen = HashSet::new();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if !seen.insert(id.as_str()) {
                continue;
            }
            if let Ok(att) = self.get_attachment(id) {
                let file_exists = att
                    .local_path
                    .as_deref()
                    .map(|p| std::path::Path::new(p).exists())
                    .unwrap_or(false)
                    || att
                        .local_thumb_path
                        .as_deref()
                        .map(|p| std::path::Path::new(p).exists())
                        .unwrap_or(false);
                if att.memo_id.is_empty() && att.deleted_at.is_none() && file_exists {
                    out.push(att);
                }
            }
        }
        Ok(out)
    }

    pub fn get_attachment(&self, id: &str) -> CoreResult<Attachment> {
        self.conn
            .query_row(
                "SELECT id, memo_id, mime_type, width, height, size_bytes, sha256,
                        drive_file_id, thumb_drive_file_id, drive_rel_path,
                        local_path, local_thumb_path, updated_at, server_updated_at, deleted_at
                 FROM attachments WHERE id = ?1",
                [id],
                row_to_attachment,
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("attachment {id}")))
    }

    pub fn read_attachment_bytes(&self, id: &str, thumb: bool) -> CoreResult<(String, Vec<u8>)> {
        let att = self.get_attachment(id)?;
        let path = if thumb {
            att.local_thumb_path.or(att.local_path)
        } else {
            att.local_path.or(att.local_thumb_path)
        }
        .ok_or_else(|| CoreError::NotFound(format!("local file for attachment {id}")))?;
        let bytes = fs::read(path)?;
        Ok((att.mime_type, bytes))
    }

    // -------------------------------------------------------------------------
    // Tags Management
    // -------------------------------------------------------------------------

    pub fn get_tag_tree(&self) -> CoreResult<Vec<TagTreeNode>> {
        // Count active memos per tag path
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT mt.tag, COUNT(DISTINCT mt.memo_id)
                 FROM memo_tags mt
                 JOIN memos m ON m.id = mt.memo_id
                 WHERE m.deleted_at IS NULL AND m.purged_at IS NULL
                 GROUP BY mt.tag",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, u32>(1)?)))?;
            for row in rows {
                let (tag, cnt) = row?;
                counts.insert(tag, cnt);
            }
        }

        // Load pinned status from tags table
        let mut pinned_map: HashMap<String, bool> = HashMap::new();
        {
            let mut stmt = self
                .conn
                .prepare("SELECT path, is_pinned FROM tags WHERE deleted_at IS NULL")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)? != 0))
            })?;
            for row in rows {
                let (path, pinned) = row?;
                pinned_map.insert(path.clone(), pinned);
                // Keep explicitly pinned empty tags visible until cleaned
                if pinned && !counts.contains_key(&path) {
                    counts.insert(path, 0);
                }
            }
        }

        Ok(build_tag_tree(&counts, &pinned_map))
    }

    pub fn suggest_tags(&self, prefix: &str, limit: usize) -> CoreResult<Vec<String>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let cleaned = prefix.trim().trim_start_matches('#');
        let mut stmt = self.conn.prepare(
            "SELECT mt.tag, COUNT(DISTINCT mt.memo_id) AS cnt
             FROM memo_tags mt
             JOIN memos m ON m.id = mt.memo_id
             WHERE m.deleted_at IS NULL AND m.purged_at IS NULL
             GROUP BY mt.tag
             ORDER BY cnt DESC, mt.tag ASC",
        )?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        let lower_prefix = cleaned.to_lowercase();
        let mut results = Vec::new();
        for row in rows {
            let tag = row?;
            if lower_prefix.is_empty() || tag.to_lowercase().contains(&lower_prefix) {
                results.push(tag);
                if results.len() >= limit {
                    break;
                }
            }
        }
        Ok(results)
    }

    pub fn toggle_tag_pin(&self, path: &str) -> CoreResult<bool> {
        let norm = normalize_tag(path)
            .ok_or_else(|| CoreError::InvalidArgument(format!("invalid tag '{path}'")))?;
        let now = now_utc_iso();
        let tx = begin_write_tx(&self.conn)?;
        let current: Option<i32> = tx
            .query_row(
                "SELECT is_pinned FROM tags WHERE path = ?1 AND deleted_at IS NULL",
                [&norm],
                |r| r.get(0),
            )
            .optional()?;
        let next = current.unwrap_or(0) == 0;

        tx.execute(
            "INSERT INTO tags (path, is_pinned, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, NULL)
             ON CONFLICT(path) DO UPDATE SET is_pinned = excluded.is_pinned, updated_at = excluded.updated_at, deleted_at = NULL",
            params![norm, bool_to_i32(next), now],
        )?;
        enqueue_outbox_tx(
            &tx,
            "tags",
            &norm,
            "upsert",
            &json!({ "path": norm, "is_pinned": next, "updated_at": now, "deleted_at": Value::Null }),
            None,
            &now,
        )?;
        tx.commit()?;
        Ok(next)
    }

    /// Rename a tag (and its sub-tags) across all active memos, migrate `tags` pin state,
    /// and update `settings` review tag whitelist/blacklist.
    pub fn rename_tag(&self, old_path: &str, new_path: &str) -> CoreResult<u32> {
        let old_norm = normalize_tag(old_path)
            .ok_or_else(|| CoreError::InvalidArgument(format!("invalid old tag '{old_path}'")))?;
        let new_norm = normalize_tag(new_path)
            .ok_or_else(|| CoreError::InvalidArgument(format!("invalid new tag '{new_path}'")))?;
        if old_norm == new_norm {
            return Ok(0);
        }

        let now = now_utc_iso();

        // Find all active memos containing old_norm (which includes sub-tags due to ancestor expansion)
        let affected: Vec<(String, String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT DISTINCT m.id, m.content, m.content_hash
                 FROM memos m
                 JOIN memo_tags mt ON mt.memo_id = m.id
                 WHERE m.deleted_at IS NULL AND m.purged_at IS NULL AND mt.tag = ?1",
            )?;
            let rows = stmt.query_map([&old_norm], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let tx = begin_write_tx(&self.conn)?;
        let mut updated_count = 0u32;

        for (memo_id, old_content, old_hash) in affected {
            let (new_content, changed) = rewrite_tag_in_content(&old_content, &old_norm, &new_norm);
            if !changed {
                continue;
            }
            let new_hash = content_hash(&new_content);
            let parsed = parse_content(&new_content);
            tx.execute(
                "UPDATE memos SET content = ?1, content_hash = ?2, updated_at = ?3 WHERE id = ?4",
                params![new_content, new_hash, now, memo_id],
            )?;
            if new_hash != old_hash {
                tx.execute("DELETE FROM memo_embeddings WHERE memo_id = ?1", [&memo_id])?;
            }
            sync_memo_tags_tx(&tx, &memo_id, &parsed.tags)?;
            sync_memo_refs_tx(&tx, &memo_id, &parsed.referenced_ids)?;
            upsert_fts_tx(&tx, &memo_id, &new_content)?;
            enqueue_outbox_tx(
                &tx,
                "memos",
                &memo_id,
                "update",
                &json!({
                    "content": new_content,
                    "content_hash": new_hash,
                    "tags": parsed.tags,
                    "referenced_ids": parsed.referenced_ids,
                    "updated_at": now,
                }),
                Some(&old_hash),
                &now,
            )?;
            updated_count += 1;
        }

        // Migrate `tags` table pin attributes for old_norm and its descendants (case-sensitive,
        // supporting `_` in tag names, safe when renaming into a descendant like `a` -> `a/b`,
        // and preserving merged `is_pinned` identically in SQLite and sync_outbox).
        let old_prefix = format!("{old_norm}/");
        let tag_rows: Vec<(String, i32)> = {
            let mut stmt = tx.prepare(
                "SELECT path, is_pinned FROM tags WHERE deleted_at IS NULL AND (path = ?1 OR path LIKE ?2 ESCAPE '\\')",
            )?;
            let like_pat = format!("{}%", escape_like(&old_prefix));
            let rows = stmt.query_map(params![old_norm, like_pat], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let mut source_paths: Vec<String> = Vec::new();
        let mut target_pins: BTreeMap<String, bool> = BTreeMap::new();
        for (tag_path, is_pinned) in tag_rows {
            // Exact case-sensitive match (SQLite LIKE is ASCII case-insensitive).
            let mapped_path = if tag_path == old_norm {
                new_norm.clone()
            } else if let Some(rest) = tag_path.strip_prefix(&old_prefix) {
                format!("{new_norm}/{rest}")
            } else {
                continue;
            };
            source_paths.push(tag_path);
            let entry = target_pins.entry(mapped_path).or_insert(false);
            *entry = *entry || (is_pinned != 0);
        }

        // Merge with any already-existing active pin state at each destination path.
        for (mapped_path, pinned) in target_pins.iter_mut() {
            let existing_pin: Option<i32> = tx
                .query_row(
                    "SELECT is_pinned FROM tags WHERE path = ?1 AND deleted_at IS NULL",
                    [mapped_path.as_str()],
                    |r| r.get(0),
                )
                .optional()?;
            if existing_pin.unwrap_or(0) != 0 {
                *pinned = true;
            }
        }

        // Only soft-delete source paths that are NOT also destination paths (fixes `a` -> `a/b`).
        for tag_path in source_paths {
            if target_pins.contains_key(&tag_path) {
                continue;
            }
            tx.execute(
                "UPDATE tags SET deleted_at = ?1, updated_at = ?1 WHERE path = ?2",
                params![now, tag_path],
            )?;
            enqueue_outbox_tx(
                &tx,
                "tags",
                &tag_path,
                "delete",
                &json!({ "path": tag_path, "deleted_at": now, "updated_at": now }),
                None,
                &now,
            )?;
        }

        for (mapped_path, pinned) in target_pins {
            tx.execute(
                "INSERT INTO tags (path, is_pinned, updated_at, deleted_at)
                 VALUES (?1, ?2, ?3, NULL)
                 ON CONFLICT(path) DO UPDATE SET is_pinned = excluded.is_pinned, updated_at = excluded.updated_at, deleted_at = NULL",
                params![mapped_path, bool_to_i32(pinned), now],
            )?;
            enqueue_outbox_tx(
                &tx,
                "tags",
                &mapped_path,
                "upsert",
                &json!({ "path": mapped_path, "is_pinned": pinned, "updated_at": now, "deleted_at": Value::Null }),
                None,
                &now,
            )?;
        }

        // Migrate review whitelist & blacklist settings atomically within the same transaction.
        for setting_key in ["review.tag_whitelist", "review.tag_blacklist"] {
            let raw: Option<String> = tx
                .query_row(
                    "SELECT value FROM settings WHERE key = ?1",
                    [setting_key],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(raw_str) = raw {
                if let Ok(mut list) = serde_json::from_str::<Vec<String>>(&raw_str) {
                    let mut changed = false;
                    for item in &mut list {
                        if *item == old_norm {
                            *item = new_norm.clone();
                            changed = true;
                        } else if let Some(rest) = item.strip_prefix(&old_prefix) {
                            *item = format!("{new_norm}/{rest}");
                            changed = true;
                        }
                    }
                    if changed {
                        let mut seen = HashSet::new();
                        list.retain(|x| seen.insert(x.clone()));
                        set_setting_tx(&tx, setting_key, &json!(list), &now)?;
                    }
                }
            }
        }

        tx.commit()?;
        Ok(updated_count)
    }

    pub fn clean_empty_tags(&self) -> CoreResult<u32> {
        let now = now_utc_iso();
        let empty_paths: Vec<String> = {
            let mut stmt = self.conn.prepare(
                "SELECT t.path FROM tags t
                 WHERE t.deleted_at IS NULL
                   AND NOT EXISTS (
                       SELECT 1 FROM memo_tags mt
                       JOIN memos m ON m.id = mt.memo_id
                       WHERE mt.tag = t.path AND m.deleted_at IS NULL AND m.purged_at IS NULL
                   )",
            )?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        let tx = begin_write_tx(&self.conn)?;
        for path in &empty_paths {
            tx.execute(
                "UPDATE tags SET deleted_at = ?1, updated_at = ?1 WHERE path = ?2",
                params![now, path],
            )?;
            enqueue_outbox_tx(
                &tx,
                "tags",
                path,
                "delete",
                &json!({ "path": path, "deleted_at": now, "updated_at": now }),
                None,
                &now,
            )?;
        }
        tx.commit()?;
        Ok(empty_paths.len() as u32)
    }

    // -------------------------------------------------------------------------
    // Stats & Heatmap (bucket timezone: Pacific/Auckland)
    // -------------------------------------------------------------------------

    pub fn get_overview_stats(&self) -> CoreResult<OverviewStats> {
        let tz = BUCKET_TIMEZONE;

        let total_memos: u32 = self.conn.query_row(
            "SELECT COUNT(*) FROM memos WHERE deleted_at IS NULL AND purged_at IS NULL",
            [],
            |r| r.get(0),
        )?;

        let trash_count: u32 = self.conn.query_row(
            "SELECT COUNT(*) FROM memos WHERE deleted_at IS NOT NULL AND purged_at IS NULL",
            [],
            |r| r.get(0),
        )?;

        let total_tags: u32 = self.conn.query_row(
            "SELECT COUNT(DISTINCT mt.tag)
             FROM memo_tags mt
             JOIN memos m ON m.id = mt.memo_id
             WHERE m.deleted_at IS NULL AND m.purged_at IS NULL",
            [],
            |r| r.get(0),
        )?;

        let mut days_set: HashSet<String> = HashSet::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT created_at FROM memos WHERE deleted_at IS NULL AND purged_at IS NULL",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            for row in rows {
                let ts = row?;
                if let Ok(d) = utc_to_local_date(&ts, tz) {
                    days_set.insert(d.format("%Y-%m-%d").to_string());
                }
            }
        }

        Ok(OverviewStats {
            total_memos,
            total_tags,
            total_days: days_set.len() as u32,
            trash_count,
        })
    }

    /// Return daily counts for the trailing `days` calendar days (inclusive of today) in the bucket timezone.
    pub fn get_heatmap(&self, days: u32) -> CoreResult<Vec<HeatmapDay>> {
        let tz = BUCKET_TIMEZONE;
        let days = days.clamp(7, 366);
        let today = today_in_tz(tz);
        let start_date = today - Duration::days((days - 1) as i64);

        let (start_utc, _) = local_day_utc_bounds(&start_date.format("%Y-%m-%d").to_string(), tz)?;

        let mut daily: HashMap<String, (u32, u64)> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT created_at, content FROM memos
                 WHERE deleted_at IS NULL AND purged_at IS NULL AND created_at >= ?1",
            )?;
            let rows = stmt.query_map([start_utc], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (ts, content) = row?;
                if let Ok(local_date) = utc_to_local_date(&ts, tz) {
                    let key = local_date.format("%Y-%m-%d").to_string();
                    let entry = daily.entry(key).or_insert((0, 0));
                    entry.0 += 1;
                    entry.1 += count_non_ws_chars(&content);
                }
            }
        }

        let mut out = Vec::with_capacity(days as usize);
        let mut cursor = start_date;
        while cursor <= today {
            let date_str = cursor.format("%Y-%m-%d").to_string();
            let (count, day_chars) = daily.get(&date_str).copied().unwrap_or((0, 0));
            out.push(HeatmapDay {
                date: date_str,
                count,
                char_count: day_chars,
                level: heatmap_level(count),
                dot_count: heatmap_dot_count(count, day_chars),
            });
            cursor = cursor.succ_opt().unwrap();
        }
        Ok(out)
    }

    /// Return calendar heatmap & stats for ONLY the current calendar month in the bucket timezone.
    pub fn get_current_month_heatmap(&self) -> CoreResult<MonthStats> {
        let today = today_in_tz(BUCKET_TIMEZONE);
        self.get_month_heatmap(today.year(), today.month())
    }

    /// Return calendar heatmap & stats for a specific calendar month `(year, month)` in the bucket timezone.
    pub fn get_month_heatmap(&self, year: i32, month: u32) -> CoreResult<MonthStats> {
        if !(1..=12).contains(&month) {
            return Err(CoreError::InvalidArgument(format!(
                "invalid month: {month} (expected 1..=12)"
            )));
        }
        if !(1970..=9999).contains(&year) {
            return Err(CoreError::InvalidArgument(format!(
                "invalid year: {year} (expected 1970..=9999)"
            )));
        }
        let tz = BUCKET_TIMEZONE;
        let total_days = days_in_month(year, month);
        let first_date = format!("{year:04}-{month:02}-01");
        let last_date = format!("{year:04}-{month:02}-{total_days:02}");
        let (start_utc, _) = local_day_utc_bounds(&first_date, tz)?;
        let (_, end_utc) = local_day_utc_bounds(&last_date, tz)?;

        let mut day_stats: HashMap<u32, (u32, u64)> = HashMap::new();
        let mut memo_count = 0u32;
        let mut char_count = 0u64;

        {
            let mut stmt = self.conn.prepare(
                "SELECT created_at, content FROM memos
                 WHERE deleted_at IS NULL AND purged_at IS NULL
                   AND created_at >= ?1 AND created_at < ?2",
            )?;
            let rows = stmt.query_map(params![start_utc, end_utc], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (ts, content) = row?;
                if let Ok(local_date) = utc_to_local_date(&ts, tz) {
                    if local_date.year() == year && local_date.month() == month {
                        let chars = count_non_ws_chars(&content);
                        let entry = day_stats.entry(local_date.day()).or_insert((0, 0));
                        entry.0 += 1;
                        entry.1 += chars;
                        memo_count += 1;
                        char_count += chars;
                    }
                }
            }
        }

        let mut days = Vec::with_capacity(total_days as usize);
        for d in 1..=total_days {
            let (count, day_chars) = day_stats.get(&d).copied().unwrap_or((0, 0));
            days.push(HeatmapDay {
                date: format!("{year:04}-{month:02}-{d:02}"),
                count,
                char_count: day_chars,
                level: heatmap_level(count),
                dot_count: heatmap_dot_count(count, day_chars),
            });
        }

        Ok(MonthStats {
            year,
            month,
            memo_count,
            char_count,
            active_days: day_stats.len() as u32,
            days,
        })
    }

    /// Return full multi-year / multi-month calendar statistics for the "记录统计" modal.
    pub fn get_calendar_stats(&self) -> CoreResult<CalendarStatsBundle> {
        let tz = BUCKET_TIMEZONE;
        let today = today_in_tz(tz);
        let current_year = today.year();
        let current_month = today.month();

        // Map: (year, month, day) -> (memo_count, char_count)
        let mut daily: HashMap<(i32, u32, u32), (u32, u64)> = HashMap::new();
        let mut years_set: BTreeSet<i32> = BTreeSet::new();
        years_set.insert(current_year);

        {
            let mut stmt = self.conn.prepare(
                "SELECT created_at, content FROM memos
                 WHERE deleted_at IS NULL AND purged_at IS NULL",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (ts, content) = row?;
                if let Ok(d) = utc_to_local_date(&ts, tz) {
                    let y = d.year();
                    years_set.insert(y);
                    let entry = daily.entry((y, d.month(), d.day())).or_insert((0, 0));
                    entry.0 += 1;
                    entry.1 += count_non_ws_chars(&content);
                }
            }
        }

        let available_years: Vec<i32> = years_set.into_iter().rev().collect();

        let mut years = Vec::with_capacity(available_years.len());
        for &year in &available_years {
            let max_month = if year == current_year {
                current_month
            } else {
                12
            };
            let mut year_memos = 0u32;
            let mut year_chars = 0u64;
            let mut year_active_days = 0u32;
            let mut months = Vec::with_capacity(max_month as usize);

            for month in (1..=max_month).rev() {
                let total_days = days_in_month(year, month);
                let mut m_memos = 0u32;
                let mut m_chars = 0u64;
                let mut m_active = 0u32;
                let mut days = Vec::with_capacity(total_days as usize);

                for day in 1..=total_days {
                    let (cnt, chars) = daily.get(&(year, month, day)).copied().unwrap_or((0, 0));
                    if cnt > 0 {
                        m_memos += cnt;
                        m_chars += chars;
                        m_active += 1;
                    }
                    days.push(HeatmapDay {
                        date: format!("{year:04}-{month:02}-{day:02}"),
                        count: cnt,
                        char_count: chars,
                        level: heatmap_level(cnt),
                        dot_count: heatmap_dot_count(cnt, chars),
                    });
                }

                year_memos += m_memos;
                year_chars += m_chars;
                year_active_days += m_active;

                months.push(MonthStats {
                    year,
                    month,
                    memo_count: m_memos,
                    char_count: m_chars,
                    active_days: m_active,
                    days,
                });
            }

            years.push(YearStats {
                year,
                memo_count: year_memos,
                char_count: year_chars,
                active_days: year_active_days,
                months,
            });
        }

        Ok(CalendarStatsBundle {
            current_year,
            current_month,
            available_years,
            years,
        })
    }

    // -------------------------------------------------------------------------
    // Daily Review (Deterministic Local Mix) & Offline Random Walk
    // -------------------------------------------------------------------------

    pub fn get_daily_review(&self) -> CoreResult<DailyReviewResult> {
        let tz = BUCKET_TIMEZONE;
        let rule = self.get_review_rule()?;
        let today = today_in_tz(tz);
        let today_str = today.format("%Y-%m-%d").to_string();
        let today_start = format_utc_iso(today_start_utc(tz));

        let range_cutoff_date = match rule.range.as_str() {
            "1y" => Some(today - Duration::days(365)),
            "6m" => Some(today - Duration::days(180)),
            "3m" => Some(today - Duration::days(90)),
            "30d" => Some(today - Duration::days(30)),
            _ => None,
        };

        let whitelist: Vec<String> = rule
            .tag_whitelist
            .iter()
            .filter_map(|t| normalize_tag(t))
            .collect();
        let blacklist: Vec<String> = rule
            .tag_blacklist
            .iter()
            .filter_map(|t| normalize_tag(t))
            .collect();

        let light_candidates = self.load_light_review_candidates()?;
        let need_tags = !whitelist.is_empty() || !blacklist.is_empty();
        let tags_by_id: HashMap<String, Vec<String>> = if need_tags {
            load_active_tags_map(&self.conn)?
        } else {
            HashMap::new()
        };

        let mut eligible_ids: HashSet<String> = HashSet::new();
        let mut on_this_day: Vec<LightReviewCandidate> = Vec::new();
        let mut spaced: Vec<LightReviewCandidate> = Vec::new();
        let mut dormant: Vec<LightReviewCandidate> = Vec::new();

        for cand in light_candidates {
            let local_date = match utc_to_local_date(&cand.created_at, tz) {
                Ok(d) => d,
                Err(_) => continue,
            };
            // Exclude memos created today
            if local_date >= today {
                continue;
            }
            if let Some(cutoff) = range_cutoff_date {
                if local_date < cutoff {
                    continue;
                }
            }
            // Normalized tag whitelist / blacklist
            if need_tags {
                let empty_tags: &[String] = &[];
                let memo_tags = tags_by_id
                    .get(&cand.id)
                    .map(Vec::as_slice)
                    .unwrap_or(empty_tags);
                if !whitelist.is_empty() && !memo_tags.iter().any(|t| whitelist.contains(t)) {
                    continue;
                }
                if !blacklist.is_empty() && memo_tags.iter().any(|t| blacklist.contains(t)) {
                    continue;
                }
            }

            eligible_ids.insert(cand.id.clone());

            let age_days = (today - local_date).num_days();
            if local_date.month() == today.month()
                && local_date.day() == today.day()
                && local_date.year() < today.year()
            {
                on_this_day.push(cand);
            } else if matches!(age_days, 7 | 30 | 90 | 180) {
                spaced.push(cand);
            } else {
                dormant.push(cand);
            }
        }

        let target = rule.daily_count as usize;
        let rule_hash = content_hash(&serde_json::to_string(&json!({
            "daily_count": rule.daily_count,
            "range": rule.range,
            "whitelist": whitelist,
            "blacklist": blacklist,
        }))?);

        // Reuse persisted same-day pool if the rule hasn't changed so marking previously-reviewed
        // dormant cards as reviewed today can never reshuffle today's list.
        let cached_pairs: Option<Vec<(String, String)>> = self
            .conn
            .query_row(
                "SELECT items_json FROM daily_review_cache WHERE date = ?1 AND rule_hash = ?2",
                params![today_str, rule_hash],
                |r| r.get::<_, String>(0),
            )
            .optional()?
            .and_then(|s| serde_json::from_str::<Vec<(String, String)>>(&s).ok());

        let mut chosen: Vec<(String, String)> = Vec::with_capacity(target);
        let mut chosen_ids: HashSet<String> = HashSet::new();

        if let Some(cached) = cached_pairs {
            for (memo_id, reason) in cached {
                if chosen.len() >= target {
                    break;
                }
                if eligible_ids.contains(&memo_id) && chosen_ids.insert(memo_id.clone()) {
                    chosen.push((memo_id, reason));
                }
            }
        }

        // Compute deterministic selection for any remaining slots (first call today, or if a cached card was deleted/excluded).
        if chosen.len() < target {
            let mut rng = DeterministicRng::from_seed_str(&format!("cooldog-review-{today_str}"));
            rng.shuffle(&mut on_this_day);
            rng.shuffle(&mut spaced);

            dormant.sort_by(|a, b| {
                let eff_a = effective_review_ts(
                    a.last_reviewed_at.as_deref(),
                    a.prev_reviewed_at.as_deref(),
                    &today_start,
                );
                let eff_b = effective_review_ts(
                    b.last_reviewed_at.as_deref(),
                    b.prev_reviewed_at.as_deref(),
                    &today_start,
                );
                compare_utc_iso(eff_a, eff_b).then_with(|| a.id.cmp(&b.id))
            });
            let top_window = dormant.len().min((rule.daily_count as usize) * 4);
            rng.shuffle(&mut dormant[..top_window]);

            let otd_take = (target / 3).max(1).min(on_this_day.len());
            for c in on_this_day.drain(..otd_take) {
                if chosen.len() < target && chosen_ids.insert(c.id.clone()) {
                    chosen.push((c.id, "on_this_day".to_string()));
                }
            }
            let spaced_take = (target / 3).max(1).min(spaced.len());
            for c in spaced.drain(..spaced_take) {
                if chosen.len() < target && chosen_ids.insert(c.id.clone()) {
                    chosen.push((c.id, "spaced_interval".to_string()));
                }
            }
            for c in dormant.into_iter() {
                if chosen.len() >= target {
                    break;
                }
                if chosen_ids.insert(c.id.clone()) {
                    chosen.push((c.id, "long_unreviewed".to_string()));
                }
            }
            for c in on_this_day.into_iter() {
                if chosen.len() >= target {
                    break;
                }
                if chosen_ids.insert(c.id.clone()) {
                    chosen.push((c.id, "on_this_day".to_string()));
                }
            }
            for c in spaced.into_iter() {
                if chosen.len() >= target {
                    break;
                }
                if chosen_ids.insert(c.id.clone()) {
                    chosen.push((c.id, "spaced_interval".to_string()));
                }
            }

            // Persist today's stable selection locally (not synced).
            let cache_json = serde_json::to_string(&chosen)?;
            let tx = begin_write_tx(&self.conn)?;
            tx.execute("DELETE FROM daily_review_cache WHERE date != ?1", [&today_str])?;
            tx.execute(
                "INSERT OR REPLACE INTO daily_review_cache (date, rule_hash, items_json) VALUES (?1, ?2, ?3)",
                params![today_str, rule_hash, cache_json],
            )?;
            tx.commit()?;
        }

        let (selected_ids, reasons): (Vec<String>, Vec<String>) = chosen.into_iter().unzip();
        let chosen_memos = self.load_memos_by_ids(&selected_ids)?;
        let details = self.hydrate_memo_details(chosen_memos)?;
        let items: Vec<DailyReviewItem> = details
            .into_iter()
            .zip(reasons)
            .map(|(detail, reason)| {
                let reviewed_today = detail
                    .memo
                    .last_reviewed_at
                    .as_deref()
                    .map(|ts| compare_utc_iso(ts, &today_start) != Ordering::Less)
                    .unwrap_or(false);
                DailyReviewItem {
                    memo: detail,
                    reason,
                    reviewed_today,
                }
            })
            .collect();

        Ok(DailyReviewResult {
            date: today_str,
            items,
        })
    }

    /// Completely offline semantic Random Walk candidate recommendation.
    ///
    /// Streams 256-byte `i8` vectors from `memo_embeddings` (never loading full `content` for
    /// non-selected cards) and recommends `count` (1..=5, default 3) cross-day, cross-tag
    /// semantically related next-hop cards, smoothly falling back to lightweight cross-day/cross-tag
    /// random candidates when vectors are absent or insufficient.
    pub fn random_walk_candidates(
        &self,
        visited_ids: &[String],
        exclude_ids: &[String],
        current_id: Option<&str>,
        count: u32,
    ) -> CoreResult<RandomWalkCandidatesResult> {
        let tz = BUCKET_TIMEZONE;
        let target = count.clamp(1, 5) as usize;

        let mut visited: HashSet<&str> = visited_ids.iter().map(String::as_str).collect();
        if let Some(cid) = current_id {
            visited.insert(cid);
        }
        let excluded: HashSet<&str> = exclude_ids.iter().map(String::as_str).collect();

        // Lightweight active list: ONLY (id, created_at), never content.
        let unvisited: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, created_at FROM memos
                 WHERE deleted_at IS NULL AND purged_at IS NULL",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            let mut list = Vec::new();
            for row in rows {
                let (id, created_at) = row?;
                if !visited.contains(id.as_str()) {
                    list.push((id, created_at));
                }
            }
            list
        };

        if unvisited.is_empty() {
            return Ok(RandomWalkCandidatesResult {
                candidates: Vec::new(),
                used_semantic: false,
                exhausted: true,
            });
        }

        let seed = format!(
            "walk-cand-{}-{}-{}-{}",
            now_utc_iso(),
            visited_ids.len(),
            exclude_ids.len(),
            current_id.unwrap_or("")
        );
        let mut rng = DeterministicRng::from_seed_str(&seed);

        let mut picked: Vec<(String, WalkCandidateSource, Option<f32>)> =
            Vec::with_capacity(target);
        let mut picked_ids: HashSet<String> = HashSet::with_capacity(target);

        // Current card metadata (lightweight: created_at, tags, embedding only)
        let (cur_day, cur_tags, cur_vec): (Option<String>, HashSet<String>, Option<Vec<u8>>) =
            if let Some(cid) = current_id {
                let meta: Option<(String, String)> = self
                    .conn
                    .query_row(
                        "SELECT created_at, content_hash FROM memos WHERE id = ?1",
                        [cid],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                if let Some((created_at, hash)) = meta {
                    let day = utc_to_local_date(&created_at, tz)
                        .ok()
                        .map(|d| d.format("%Y-%m-%d").to_string());
                    let tags: HashSet<String> = {
                        let mut stmt = self
                            .conn
                            .prepare("SELECT tag FROM memo_tags WHERE memo_id = ?1")?;
                        let rows = stmt.query_map([cid], |r| r.get::<_, String>(0))?;
                        rows.collect::<Result<HashSet<_>, _>>()?
                    };
                    let vec_opt: Option<Vec<u8>> = self
                        .conn
                        .query_row(
                            "SELECT vec FROM memo_embeddings
                             WHERE memo_id = ?1 AND content_hash = ?2 AND dim = ?3",
                            params![cid, hash, EMBEDDING_DIM as i64],
                            |r| r.get(0),
                        )
                        .optional()?
                        .filter(|v: &Vec<u8>| v.len() == EMBEDDING_DIM);
                    (day, tags, vec_opt)
                } else {
                    (None, HashSet::new(), None)
                }
            } else {
                (None, HashSet::new(), None)
            };

        // Resolve the current card's local day to UTC bounds once, so the per-row same-day check
        // is a plain string comparison instead of a timezone conversion for every memo.
        let cur_day_bounds = cur_day
            .as_deref()
            .and_then(|d| local_day_utc_bounds(d, tz).ok());

        // 1. Semantic path when current card has a valid 256B embedding
        if let Some(ref cvec) = cur_vec {
            const DIFF_DAY_HEAP_CAP: usize = 40;
            const RELAXED_HEAP_CAP: usize = 30;
            const EXCL_HEAP_CAP: usize = 10;

            let mut diff_day_heap: BinaryHeap<Reverse<ScoredId>> =
                BinaryHeap::with_capacity(DIFF_DAY_HEAP_CAP + 1);
            let mut relaxed_heap: BinaryHeap<Reverse<ScoredId>> =
                BinaryHeap::with_capacity(RELAXED_HEAP_CAP + 1);
            let mut excl_heap: BinaryHeap<Reverse<ScoredId>> =
                BinaryHeap::with_capacity(EXCL_HEAP_CAP + 1);

            let mut stmt = self.conn.prepare(
                "SELECT m.id, m.created_at, e.vec
                 FROM memo_embeddings e
                 JOIN memos m ON m.id = e.memo_id
                 WHERE m.deleted_at IS NULL
                   AND m.purged_at IS NULL
                   AND e.content_hash = m.content_hash
                   AND e.dim = ?1",
            )?;
            let rows = stmt.query_map([EMBEDDING_DIM as i64], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Vec<u8>>(2)?,
                ))
            })?;

            for row in rows {
                let (id, created_at, vec_blob) = row?;
                if visited.contains(id.as_str()) || vec_blob.len() != EMBEDDING_DIM {
                    continue;
                }
                let sim = cosine_similarity_i8(cvec, &vec_blob);
                let is_excl = excluded.contains(id.as_str());

                if is_excl {
                    push_top_k(&mut excl_heap, ScoredId { score: sim, id }, EXCL_HEAP_CAP);
                    continue;
                }

                let same_day = in_utc_bounds(cur_day_bounds.as_ref(), &created_at);

                if !same_day {
                    push_top_k(
                        &mut diff_day_heap,
                        ScoredId {
                            score: sim,
                            id: id.clone(),
                        },
                        DIFF_DAY_HEAP_CAP,
                    );
                }
                push_top_k(
                    &mut relaxed_heap,
                    ScoredId { score: sim, id },
                    RELAXED_HEAP_CAP,
                );
            }

            let mut diff_day_list: Vec<ScoredId> =
                diff_day_heap.into_iter().map(|r| r.0).collect();
            diff_day_list.sort_by(|a, b| b.cmp(a));

            let top_ids: Vec<String> = diff_day_list.iter().map(|s| s.id.clone()).collect();
            let top_tags = load_tags_for_ids(&self.conn, &top_ids)?;

            let mut strict: Vec<ScoredId> = Vec::new();
            let mut diff_day_same_tags: Vec<ScoredId> = Vec::new();
            for item in diff_day_list {
                let m_tags = top_tags.get(&item.id);
                let same_tags = !cur_tags.is_empty()
                    && m_tags.is_some_and(|ts| ts.len() == cur_tags.len() && ts.iter().all(|t| cur_tags.contains(t)));
                if same_tags {
                    diff_day_same_tags.push(item);
                } else {
                    strict.push(item);
                }
            }

            // Mild jitter inside top 6 of strict pool so repeated walks stay fresh while honoring relevance.
            let jitter_window = strict.len().min(6);
            if jitter_window > target {
                rng.shuffle(&mut strict[..jitter_window]);
                strict[..target].sort_by(|a, b| b.cmp(a));
            }

            let take_semantic = |pool: Vec<ScoredId>,
                                 picked: &mut Vec<(String, WalkCandidateSource, Option<f32>)>,
                                 picked_ids: &mut HashSet<String>| {
                for item in pool {
                    if picked.len() >= target {
                        break;
                    }
                    if picked_ids.insert(item.id.clone()) {
                        picked.push((item.id, WalkCandidateSource::Semantic, Some(item.score)));
                    }
                }
            };

            take_semantic(strict, &mut picked, &mut picked_ids);
            if picked.len() < target {
                take_semantic(diff_day_same_tags, &mut picked, &mut picked_ids);
            }
            if picked.len() < target {
                let mut relaxed_list: Vec<ScoredId> =
                    relaxed_heap.into_iter().map(|r| r.0).collect();
                relaxed_list.sort_by(|a, b| b.cmp(a));
                take_semantic(relaxed_list, &mut picked, &mut picked_ids);
            }
            if picked.len() < target {
                let mut excl_list: Vec<ScoredId> = excl_heap.into_iter().map(|r| r.0).collect();
                excl_list.sort_by(|a, b| b.cmp(a));
                take_semantic(excl_list, &mut picked, &mut picked_ids);
            }
        }

        // 2. Lightweight random fallback (cross-day & cross-tag preferred) to fill remaining slots
        if picked.len() < target {
            let mut diff_day_non_excl: Vec<String> = Vec::new();
            let mut same_day_non_excl: Vec<String> = Vec::new();
            let mut fallback_excl: Vec<String> = Vec::new();

            for (id, created_at) in &unvisited {
                if picked_ids.contains(id) {
                    continue;
                }
                if excluded.contains(id.as_str()) {
                    fallback_excl.push(id.clone());
                    continue;
                }
                let same_day = in_utc_bounds(cur_day_bounds.as_ref(), created_at);
                if same_day {
                    same_day_non_excl.push(id.clone());
                } else {
                    diff_day_non_excl.push(id.clone());
                }
            }

            rng.shuffle(&mut diff_day_non_excl);
            rng.shuffle(&mut same_day_non_excl);
            rng.shuffle(&mut fallback_excl);

            // Check tags only on a bounded sample (<= 30) to prefer cross-tag cards cheaply.
            if !cur_tags.is_empty() && !diff_day_non_excl.is_empty() {
                let sample_len = diff_day_non_excl.len().min(30);
                let sample_tags = load_tags_for_ids(&self.conn, &diff_day_non_excl[..sample_len])?;
                let mut diff_tags = Vec::new();
                let mut same_tags = Vec::new();
                for id in diff_day_non_excl.drain(..sample_len) {
                    let is_same = sample_tags.get(&id).is_some_and(|ts| {
                        ts.len() == cur_tags.len() && ts.iter().all(|t| cur_tags.contains(t))
                    });
                    if is_same {
                        same_tags.push(id);
                    } else {
                        diff_tags.push(id);
                    }
                }
                let rest = diff_day_non_excl;
                diff_day_non_excl = diff_tags;
                diff_day_non_excl.extend(rest);
                diff_day_non_excl.extend(same_tags);
            }

            for id in diff_day_non_excl
                .into_iter()
                .chain(same_day_non_excl.into_iter())
                .chain(fallback_excl.into_iter())
            {
                if picked.len() >= target {
                    break;
                }
                if picked_ids.insert(id.clone()) {
                    picked.push((id, WalkCandidateSource::Random, None));
                }
            }
        }

        let final_ids: Vec<String> = picked.iter().map(|(id, _, _)| id.clone()).collect();
        let memos = self.load_memos_by_ids(&final_ids)?;
        let details = self.hydrate_memo_details(memos)?;

        let candidates: Vec<WalkCandidate> = details
            .into_iter()
            .zip(picked)
            .map(|(memo, (_, source, similarity))| WalkCandidate {
                memo,
                source,
                similarity,
            })
            .collect();
        let used_semantic = candidates
            .iter()
            .any(|c| c.source == WalkCandidateSource::Semantic);
        let exhausted = candidates.is_empty();

        Ok(RandomWalkCandidatesResult {
            candidates,
            used_semantic,
            exhausted,
        })
    }

    /// Lightweight offline Random Walk single-hop selection (compatibility wrapper & "随机跳一张"):
    /// picks 1 random unvisited card preferring different day and different tag set from `current_id`,
    /// without loading full `content` for the whole database.
    pub fn random_walk_next(
        &self,
        visited_ids: &[String],
        current_id: Option<&str>,
    ) -> CoreResult<Option<MemoDetail>> {
        let tz = BUCKET_TIMEZONE;
        let mut visited: HashSet<&str> = visited_ids.iter().map(String::as_str).collect();
        if let Some(cid) = current_id {
            visited.insert(cid);
        }

        let unvisited: Vec<(String, String)> = {
            let mut stmt = self.conn.prepare(
                "SELECT id, created_at FROM memos
                 WHERE deleted_at IS NULL AND purged_at IS NULL",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            let mut list = Vec::new();
            for row in rows {
                let (id, created_at) = row?;
                if !visited.contains(id.as_str()) {
                    list.push((id, created_at));
                }
            }
            list
        };

        if unvisited.is_empty() {
            return Ok(None);
        }

        let (cur_day, cur_tags): (Option<String>, HashSet<String>) = if let Some(cid) = current_id {
            let created_opt: Option<String> = self
                .conn
                .query_row("SELECT created_at FROM memos WHERE id = ?1", [cid], |r| {
                    r.get(0)
                })
                .optional()?;
            if let Some(created_at) = created_opt {
                let day = utc_to_local_date(&created_at, tz)
                    .ok()
                    .map(|d| d.format("%Y-%m-%d").to_string());
                let mut stmt = self
                    .conn
                    .prepare("SELECT tag FROM memo_tags WHERE memo_id = ?1")?;
                let tags = stmt
                    .query_map([cid], |r| r.get::<_, String>(0))?
                    .collect::<Result<HashSet<_>, _>>()?;
                (day, tags)
            } else {
                (None, HashSet::new())
            }
        } else {
            (None, HashSet::new())
        };

        // Resolve the current card's local day to UTC bounds once, so the per-row same-day check
        // is a plain string comparison instead of a timezone conversion for every memo.
        let cur_day_bounds = cur_day
            .as_deref()
            .and_then(|d| local_day_utc_bounds(d, tz).ok());

        let mut diff_day: Vec<String> = Vec::new();
        let mut same_day: Vec<String> = Vec::new();
        for (id, created_at) in unvisited {
            let is_same_day = in_utc_bounds(cur_day_bounds.as_ref(), &created_at);
            if is_same_day {
                same_day.push(id);
            } else {
                diff_day.push(id);
            }
        }

        let seed = format!("walk-{}-{}", now_utc_iso(), visited_ids.len());
        let mut rng = DeterministicRng::from_seed_str(&seed);
        rng.shuffle(&mut diff_day);
        rng.shuffle(&mut same_day);

        let picked_id = if !cur_tags.is_empty() && !diff_day.is_empty() {
            let sample_len = diff_day.len().min(30);
            let sample_tags = load_tags_for_ids(&self.conn, &diff_day[..sample_len])?;
            diff_day[..sample_len]
                .iter()
                .find(|id| {
                    !sample_tags.get(*id).is_some_and(|ts| {
                        ts.len() == cur_tags.len() && ts.iter().all(|t| cur_tags.contains(t))
                    })
                })
                .cloned()
                .or_else(|| diff_day.first().cloned())
        } else {
            diff_day.first().cloned()
        }
        .or_else(|| same_day.first().cloned());

        match picked_id {
            Some(id) => Ok(Some(self.get_memo(&id)?)),
            None => Ok(None),
        }
    }

    // -------------------------------------------------------------------------
    // Sync Outbox Inspection (for tests & Phase 2 readiness)
    // -------------------------------------------------------------------------

    pub fn list_outbox(&self, limit: u32) -> CoreResult<Vec<SyncOutboxEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT local_seq, entity_type, entity_id, op_type, payload_json, base_content_hash, created_at
             FROM sync_outbox
             ORDER BY local_seq ASC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], |r| {
            Ok(SyncOutboxEntry {
                local_seq: r.get(0)?,
                entity_type: r.get(1)?,
                entity_id: r.get(2)?,
                op_type: r.get(3)?,
                payload_json: r.get(4)?,
                base_content_hash: r.get(5)?,
                created_at: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    // -------------------------------------------------------------------------
    // Internal Helpers
    // -------------------------------------------------------------------------

    fn get_memo_raw(&self, id: &str) -> CoreResult<Memo> {
        let mut memo = self
            .conn
            .query_row(
                &format!("SELECT {MEMO_COLUMNS} FROM memos WHERE id = ?1"),
                [id],
                row_to_memo_base,
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("memo {id}")))?;
        self.populate_memo_relations(&mut memo)?;
        Ok(memo)
    }

    /// Batch-load `Memo` rows with relations in the exact order of `ids`.
    fn load_memos_by_ids(&self, ids: &[String]) -> CoreResult<Vec<Memo>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut by_id: HashMap<String, Memo> = HashMap::with_capacity(ids.len());
        for chunk in ids.chunks(500) {
            let placeholders = sql_placeholders(chunk.len());
            let sql = format!("SELECT {MEMO_COLUMNS} FROM memos WHERE id IN ({placeholders})");
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), row_to_memo_base)?;
            for row in rows {
                let m = row?;
                by_id.insert(m.id.clone(), m);
            }
        }
        let mut relations = load_memo_relations_for_ids(&self.conn, ids)?;
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(mut m) = by_id.remove(id) {
                if let Some(rel) = relations.remove(&m.id) {
                    m.tags = rel.tags;
                    m.referenced_ids = rel.referenced_ids;
                    m.attachment_ids = rel.attachment_ids;
                }
                out.push(m);
            }
        }
        Ok(out)
    }

    fn populate_memo_relations(&self, memo: &mut Memo) -> CoreResult<()> {
        {
            let mut stmt = self
                .conn
                .prepare("SELECT tag FROM memo_tags WHERE memo_id = ?1 ORDER BY tag ASC")?;
            let rows = stmt.query_map([&memo.id], |r| r.get::<_, String>(0))?;
            memo.tags = rows.collect::<Result<Vec<_>, _>>()?;
        }
        {
            let mut stmt = self.conn.prepare(
                "SELECT target_id FROM memo_references WHERE memo_id = ?1 ORDER BY rowid ASC",
            )?;
            let rows = stmt.query_map([&memo.id], |r| r.get::<_, String>(0))?;
            memo.referenced_ids = rows.collect::<Result<Vec<_>, _>>()?;
        }
        {
            let mut stmt = self.conn.prepare(
                "SELECT attachment_id FROM memo_attachments WHERE memo_id = ?1 ORDER BY sort_order ASC",
            )?;
            let rows = stmt.query_map([&memo.id], |r| r.get::<_, String>(0))?;
            memo.attachment_ids = rows.collect::<Result<Vec<_>, _>>()?;
        }
        Ok(())
    }

    fn hydrate_memo_detail(&self, memo: Memo) -> CoreResult<MemoDetail> {
        let mut list = self.hydrate_memo_details(vec![memo])?;
        Ok(list.remove(0))
    }

    /// Batch-hydrate `MemoDetail` for a slice of memos using a fixed number of chunked SQL queries
    /// instead of N+1 per-memo queries.
    fn hydrate_memo_details(&self, memos: Vec<Memo>) -> CoreResult<Vec<MemoDetail>> {
        if memos.is_empty() {
            return Ok(Vec::new());
        }

        let memo_ids: Vec<String> = memos.iter().map(|m| m.id.clone()).collect();

        // 1. Batch-load attachments for all memos
        let mut att_map: HashMap<String, Vec<Attachment>> = HashMap::new();
        for chunk in memo_ids.chunks(500) {
            let placeholders = sql_placeholders(chunk.len());
            let sql = format!(
                "SELECT ma.memo_id,
                        a.id, a.memo_id, a.mime_type, a.width, a.height, a.size_bytes, a.sha256,
                        a.drive_file_id, a.thumb_drive_file_id, a.drive_rel_path,
                        a.local_path, a.local_thumb_path, a.updated_at, a.server_updated_at, a.deleted_at
                 FROM memo_attachments ma
                 JOIN attachments a ON a.id = ma.attachment_id
                 WHERE ma.memo_id IN ({placeholders}) AND a.deleted_at IS NULL
                 ORDER BY ma.memo_id, ma.sort_order ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
                let owner_id: String = r.get(0)?;
                let att = Attachment {
                    id: r.get(1)?,
                    memo_id: r.get(2)?,
                    mime_type: r.get(3)?,
                    width: r.get::<_, u32>(4)?,
                    height: r.get::<_, u32>(5)?,
                    size_bytes: r.get::<_, i64>(6)? as u64,
                    sha256: r.get(7)?,
                    drive_file_id: r.get(8)?,
                    thumb_drive_file_id: r.get(9)?,
                    drive_rel_path: r.get(10)?,
                    local_path: r.get(11)?,
                    local_thumb_path: r.get(12)?,
                    updated_at: r.get(13)?,
                    server_updated_at: r.get(14)?,
                    deleted_at: r.get(15)?,
                };
                Ok((owner_id, att))
            })?;
            for row in rows {
                let (owner_id, att) = row?;
                att_map.entry(owner_id).or_default().push(att);
            }
        }

        // 2. Batch-load active annotations pointing to any of these memos
        let mut annotations_map: HashMap<String, Vec<MemoSummary>> = HashMap::new();
        for chunk in memo_ids.chunks(500) {
            let placeholders = sql_placeholders(chunk.len());
            let sql = format!(
                "SELECT annotation_of, id, content, created_at, deleted_at, purged_at
                 FROM memos
                 WHERE annotation_of IN ({placeholders}) AND deleted_at IS NULL AND purged_at IS NULL
                 ORDER BY created_at ASC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
                let parent_id: String = r.get(0)?;
                let content: String = r.get(2)?;
                let deleted_at: Option<String> = r.get(4)?;
                let purged_at: Option<String> = r.get(5)?;
                Ok((
                    parent_id,
                    MemoSummary {
                        id: r.get(1)?,
                        content_preview: make_preview(&content, 80),
                        created_at: r.get(3)?,
                        is_deleted: deleted_at.is_some(),
                        is_purged: purged_at.is_some(),
                    },
                ))
            })?;
            for row in rows {
                let (parent_id, summary) = row?;
                annotations_map.entry(parent_id).or_default().push(summary);
            }
        }

        // 3. Batch-load active backlinks pointing to any of these memos
        let mut backlinks_map: HashMap<String, Vec<MemoSummary>> = HashMap::new();
        for chunk in memo_ids.chunks(500) {
            let placeholders = sql_placeholders(chunk.len());
            let sql = format!(
                "SELECT mr.target_id, m.id, m.content, m.created_at, m.deleted_at, m.purged_at
                 FROM memo_references mr
                 JOIN memos m ON m.id = mr.memo_id
                 WHERE mr.target_id IN ({placeholders}) AND m.deleted_at IS NULL AND m.purged_at IS NULL
                 ORDER BY m.created_at DESC"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
                let target_id: String = r.get(0)?;
                let content: String = r.get(2)?;
                let deleted_at: Option<String> = r.get(4)?;
                let purged_at: Option<String> = r.get(5)?;
                Ok((
                    target_id,
                    MemoSummary {
                        id: r.get(1)?,
                        content_preview: make_preview(&content, 80),
                        created_at: r.get(3)?,
                        is_deleted: deleted_at.is_some(),
                        is_purged: purged_at.is_some(),
                    },
                ))
            })?;
            for row in rows {
                let (target_id, summary) = row?;
                backlinks_map.entry(target_id).or_default().push(summary);
            }
        }

        // 4. Batch-load all unique target summaries (annotation_of + referenced_ids)
        let mut summary_ids_set: HashSet<String> = HashSet::new();
        for m in &memos {
            if let Some(ref pid) = m.annotation_of {
                summary_ids_set.insert(pid.clone());
            }
            for rid in &m.referenced_ids {
                summary_ids_set.insert(rid.clone());
            }
        }
        let summary_ids: Vec<String> = summary_ids_set.into_iter().collect();
        let mut summary_map: HashMap<String, MemoSummary> = HashMap::new();
        for chunk in summary_ids.chunks(500) {
            let placeholders = sql_placeholders(chunk.len());
            let sql = format!(
                "SELECT id, content, created_at, deleted_at, purged_at
                 FROM memos WHERE id IN ({placeholders})"
            );
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), row_to_memo_summary)?;
            for row in rows {
                let s = row?;
                summary_map.insert(s.id.clone(), s);
            }
        }

        let resolve_summary = |id: &str| -> MemoSummary {
            match summary_map.get(id) {
                Some(summary) if !summary.is_deleted && !summary.is_purged => summary.clone(),
                Some(summary) => MemoSummary {
                    id: summary.id.clone(),
                    content_preview: "原卡片已删除".to_string(),
                    created_at: summary.created_at.clone(),
                    is_deleted: true,
                    is_purged: summary.is_purged,
                },
                None => MemoSummary {
                    id: id.to_string(),
                    content_preview: "原卡片已删除".to_string(),
                    created_at: String::new(),
                    is_deleted: true,
                    is_purged: true,
                },
            }
        };

        let mut details = Vec::with_capacity(memos.len());
        for memo in memos {
            let id = memo.id.clone();
            let attachments = att_map.remove(&id).unwrap_or_default();
            let annotation_parent = memo.annotation_of.as_deref().map(resolve_summary);
            let annotations = annotations_map.remove(&id).unwrap_or_default();
            let references = memo
                .referenced_ids
                .iter()
                .map(|rid| resolve_summary(rid))
                .collect();
            let backlinks = backlinks_map.remove(&id).unwrap_or_default();
            details.push(MemoDetail {
                memo,
                attachments,
                annotation_parent,
                annotations,
                references,
                backlinks,
            });
        }
        Ok(details)
    }

    /// Lightweight scan of active non-excluded memos for daily review (never loads `content`).
    fn load_light_review_candidates(&self) -> CoreResult<Vec<LightReviewCandidate>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, created_at, last_reviewed_at, prev_reviewed_at
             FROM memos
             WHERE deleted_at IS NULL AND purged_at IS NULL AND review_excluded = 0
             ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LightReviewCandidate {
                id: r.get(0)?,
                created_at: r.get(1)?,
                last_reviewed_at: r.get(2)?,
                prev_reviewed_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }
}

struct LightReviewCandidate {
    id: String,
    created_at: String,
    last_reviewed_at: Option<String>,
    prev_reviewed_at: Option<String>,
}

#[derive(Debug, Clone)]
struct ScoredId {
    score: f32,
    id: String,
}

impl PartialEq for ScoredId {
    fn eq(&self, other: &Self) -> bool {
        self.score.to_bits() == other.score.to_bits() && self.id == other.id
    }
}

impl Eq for ScoredId {}

impl PartialOrd for ScoredId {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScoredId {
    fn cmp(&self, other: &Self) -> Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| self.id.cmp(&other.id))
    }
}

/// Whether a normalized UTC ISO `created_at` falls inside `[start, end)` (lexical comparison of
/// the same normalized format the SQL day filters rely on). `None` bounds never match.
fn in_utc_bounds(bounds: Option<&(String, String)>, created_at: &str) -> bool {
    bounds.is_some_and(|(start, end)| created_at >= start.as_str() && created_at < end.as_str())
}

fn push_top_k(heap: &mut BinaryHeap<Reverse<ScoredId>>, item: ScoredId, cap: usize) {
    if cap == 0 {
        return;
    }
    if heap.len() < cap {
        heap.push(Reverse(item));
    } else if let Some(min_entry) = heap.peek() {
        if item > min_entry.0 {
            heap.pop();
            heap.push(Reverse(item));
        }
    }
}

fn build_list_where_clauses(
    query: &ListMemosQuery,
    include_search: bool,
) -> CoreResult<Option<(Vec<String>, Vec<rusqlite::types::Value>)>> {
    let tz = BUCKET_TIMEZONE;
    let mut where_clauses: Vec<String> = Vec::new();
    let mut sql_params: Vec<rusqlite::types::Value> = Vec::new();

    match query.view {
        MemoViewFilter::All => {
            where_clauses.push("m.deleted_at IS NULL AND m.purged_at IS NULL".into());
        }
        MemoViewFilter::PinnedStarred => {
            where_clauses.push(
                "m.deleted_at IS NULL AND m.purged_at IS NULL AND (m.is_pinned = 1 OR m.is_starred = 1)".into(),
            );
        }
        MemoViewFilter::Trash => {
            where_clauses.push("m.deleted_at IS NOT NULL AND m.purged_at IS NULL".into());
        }
    }

    for tag in &query.tags {
        let Some(norm) = normalize_tag(tag) else {
            return Ok(None);
        };
        where_clauses.push(
            "EXISTS (SELECT 1 FROM memo_tags mt WHERE mt.memo_id = m.id AND mt.tag = ?)".into(),
        );
        sql_params.push(rusqlite::types::Value::Text(norm));
    }

    if let Some(ref date) = query.date {
        let (start_utc, end_utc) = local_day_utc_bounds(date, tz)?;
        where_clauses.push("m.created_at >= ? AND m.created_at < ?".into());
        sql_params.push(rusqlite::types::Value::Text(start_utc));
        sql_params.push(rusqlite::types::Value::Text(end_utc));
    } else {
        if let Some(ref date_from) = query.date_from {
            let (start_utc, _) = local_day_utc_bounds(date_from, tz)?;
            where_clauses.push("m.created_at >= ?".into());
            sql_params.push(rusqlite::types::Value::Text(start_utc));
        }
        if let Some(ref date_to) = query.date_to {
            let (_, end_utc) = local_day_utc_bounds(date_to, tz)?;
            where_clauses.push("m.created_at < ?".into());
            sql_params.push(rusqlite::types::Value::Text(end_utc));
        }
    }

    if let Some(has_att) = query.has_attachments {
        if has_att {
            where_clauses.push(
                "EXISTS (SELECT 1 FROM memo_attachments ma WHERE ma.memo_id = m.id)".into(),
            );
        } else {
            where_clauses.push(
                "NOT EXISTS (SELECT 1 FROM memo_attachments ma WHERE ma.memo_id = m.id)".into(),
            );
        }
    }

    if let Some(starred) = query.is_starred {
        where_clauses.push("m.is_starred = ?".into());
        sql_params.push(rusqlite::types::Value::Integer(bool_to_i32(starred) as i64));
    }

    if let Some(pinned) = query.is_pinned {
        where_clauses.push("m.is_pinned = ?".into());
        sql_params.push(rusqlite::types::Value::Integer(bool_to_i32(pinned) as i64));
    }

    if let Some(source) = query.source {
        where_clauses.push("m.source = ?".into());
        sql_params.push(rusqlite::types::Value::Text(source.as_str().to_string()));
    }

    if include_search {
        if let Some(ref raw_search) = query.search {
            let terms =
                build_search_terms(raw_search, matches!(query.view, MemoViewFilter::Trash));
            where_clauses.extend(terms.like_clauses);
            sql_params.extend(terms.like_params);
            if let Some(fts_match) = terms.fts_match {
                where_clauses.push(
                    "m.rowid IN (SELECT rowid FROM memos_fts WHERE memos_fts MATCH ?)".into(),
                );
                sql_params.push(rusqlite::types::Value::Text(fts_match));
            }
        }
    }

    Ok(Some((where_clauses, sql_params)))
}

struct SearchTerms {
    /// `LIKE` filters for terms shorter than 3 chars (or every term in the Trash view, whose memos
    /// are not indexed in FTS5).
    like_clauses: Vec<String>,
    like_params: Vec<rusqlite::types::Value>,
    /// FTS5 `trigram` MATCH expression intersecting all terms of 3+ chars.
    fts_match: Option<String>,
}

fn build_search_terms(raw_search: &str, is_trash: bool) -> SearchTerms {
    let mut terms = SearchTerms {
        like_clauses: Vec::new(),
        like_params: Vec::new(),
        fts_match: None,
    };
    let mut fts_phrases = Vec::new();
    for term in raw_search.split_whitespace() {
        if term.chars().count() >= 3 && !is_trash {
            fts_phrases.push(escape_fts5_phrase(term));
        } else {
            let escaped = escape_like(term);
            terms
                .like_clauses
                .push("LOWER(m.content) LIKE LOWER(?) ESCAPE '\\'".into());
            terms
                .like_params
                .push(rusqlite::types::Value::Text(format!("%{escaped}%")));
        }
    }
    if !fts_phrases.is_empty() {
        terms.fts_match = Some(fts_phrases.join(" "));
    }
    terms
}

fn load_active_tags_map(conn: &Connection) -> CoreResult<HashMap<String, Vec<String>>> {
    let mut stmt = conn.prepare(
        "SELECT mt.memo_id, mt.tag
         FROM memo_tags mt
         JOIN memos m ON m.id = mt.memo_id
         WHERE m.deleted_at IS NULL AND m.purged_at IS NULL AND m.review_excluded = 0",
    )?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows {
        let (memo_id, tag) = row?;
        map.entry(memo_id).or_default().push(tag);
    }
    Ok(map)
}

fn load_tags_for_ids(conn: &Connection, ids: &[String]) -> CoreResult<HashMap<String, Vec<String>>> {
    let mut map: HashMap<String, Vec<String>> = HashMap::new();
    for chunk in ids.chunks(500) {
        let placeholders = sql_placeholders(chunk.len());
        let sql = format!("SELECT memo_id, tag FROM memo_tags WHERE memo_id IN ({placeholders})");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (memo_id, tag) = row?;
            map.entry(memo_id).or_default().push(tag);
        }
    }
    Ok(map)
}

pub(crate) const MEMO_COLUMNS: &str = "id, content, content_hash, annotation_of,
    is_pinned, is_starred, review_excluded, flag_updated_at,
    last_reviewed_at, created_at, updated_at, server_updated_at,
    deleted_at, purged_at, source, prev_reviewed_at";

#[derive(Default)]
pub(crate) struct MemoRelations {
    pub tags: Vec<String>,
    pub referenced_ids: Vec<String>,
    pub attachment_ids: Vec<String>,
}

/// Bulk-load tags, references and ordered attachment IDs for a specific set of memo IDs.
fn load_memo_relations_for_ids(
    conn: &Connection,
    ids: &[String],
) -> CoreResult<HashMap<String, MemoRelations>> {
    let mut out: HashMap<String, MemoRelations> = HashMap::new();
    for chunk in ids.chunks(500) {
        let placeholders = sql_placeholders(chunk.len());
        let queries = [
            format!("SELECT memo_id, tag FROM memo_tags WHERE memo_id IN ({placeholders}) ORDER BY memo_id, tag"),
            format!("SELECT memo_id, target_id FROM memo_references WHERE memo_id IN ({placeholders}) ORDER BY memo_id, rowid"),
            format!("SELECT memo_id, attachment_id FROM memo_attachments WHERE memo_id IN ({placeholders}) ORDER BY memo_id, sort_order"),
        ];
        for (kind, sql) in queries.iter().enumerate() {
            let mut stmt = conn.prepare(sql)?;
            let rows = stmt.query_map(params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?;
            for row in rows {
                let (memo_id, value) = row?;
                let rel = out.entry(memo_id).or_default();
                match kind {
                    0 => rel.tags.push(value),
                    1 => rel.referenced_ids.push(value),
                    _ => rel.attachment_ids.push(value),
                }
            }
        }
    }
    Ok(out)
}

fn sql_placeholders(n: usize) -> String {
    let mut s = String::with_capacity(n * 2);
    for i in 0..n {
        if i > 0 {
            s.push(',');
        }
        s.push('?');
    }
    s
}

fn set_setting_tx(
    tx: &rusqlite::Transaction<'_>,
    key: &str,
    value: &Value,
    now: &str,
) -> CoreResult<()> {
    let serialized = serde_json::to_string(value)?;
    tx.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
        params![key, serialized, now],
    )?;
    enqueue_outbox_tx(
        tx,
        "settings",
        key,
        "upsert",
        &json!({ "key": key, "value": value, "updated_at": now }),
        None,
        now,
    )?;
    Ok(())
}

fn purge_memo_tx(tx: &rusqlite::Transaction<'_>, id: &str, now: &str) -> CoreResult<Vec<String>> {
    let local_files: Vec<String> = {
        let mut stmt = tx.prepare(
            "SELECT local_path, local_thumb_path FROM attachments WHERE memo_id = ?1",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?))
        })?;
        let mut paths = Vec::new();
        for row in rows {
            let (p1, p2) = row?;
            if let Some(p) = p1 {
                paths.push(p);
            }
            if let Some(p) = p2 {
                paths.push(p);
            }
        }
        paths
    };

    tx.execute(
        "UPDATE memos
         SET content = '',
             content_hash = '',
             annotation_of = NULL,
             is_pinned = 0,
             is_starred = 0,
             review_excluded = 0,
             deleted_at = COALESCE(deleted_at, ?1),
             purged_at = ?1,
             updated_at = ?1
         WHERE id = ?2",
        params![now, id],
    )?;
    tx.execute("DELETE FROM memo_tags WHERE memo_id = ?1", [id])?;
    tx.execute("DELETE FROM memo_references WHERE memo_id = ?1", [id])?;
    tx.execute("DELETE FROM memo_attachments WHERE memo_id = ?1", [id])?;
    tx.execute("DELETE FROM memo_embeddings WHERE memo_id = ?1", [id])?;
    tx.execute(
        "UPDATE attachments
         SET deleted_at = COALESCE(deleted_at, ?1),
             local_path = NULL,
             local_thumb_path = NULL,
             updated_at = ?1
         WHERE memo_id = ?2",
        params![now, id],
    )?;
    delete_fts_tx(tx, id)?;
    enqueue_outbox_tx(
        tx,
        "memos",
        id,
        "purge",
        &json!({ "purged_at": now }),
        None,
        now,
    )?;
    Ok(local_files)
}

/// Bulk-load tags, references and ordered attachment IDs keyed by memo ID
/// (same ordering as `populate_memo_relations`).
pub(crate) fn load_memo_relations(
    conn: &Connection,
    active_only: bool,
) -> CoreResult<HashMap<String, MemoRelations>> {
    let filter = if active_only {
        "WHERE x.memo_id IN (SELECT id FROM memos WHERE deleted_at IS NULL AND purged_at IS NULL)"
    } else {
        ""
    };
    let mut out: HashMap<String, MemoRelations> = HashMap::new();

    let queries = [
        format!("SELECT x.memo_id, x.tag FROM memo_tags x {filter} ORDER BY x.memo_id, x.tag"),
        format!("SELECT x.memo_id, x.target_id FROM memo_references x {filter} ORDER BY x.memo_id, x.rowid"),
        format!("SELECT x.memo_id, x.attachment_id FROM memo_attachments x {filter} ORDER BY x.memo_id, x.sort_order"),
    ];
    for (kind, sql) in queries.iter().enumerate() {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (memo_id, value) = row?;
            let rel = out.entry(memo_id).or_default();
            match kind {
                0 => rel.tags.push(value),
                1 => rel.referenced_ids.push(value),
                _ => rel.attachment_ids.push(value),
            }
        }
    }
    Ok(out)
}

// -----------------------------------------------------------------------------
// Free Helpers
// -----------------------------------------------------------------------------

pub(crate) fn bool_to_i32(b: bool) -> i32 {
    if b { 1 } else { 0 }
}

fn heatmap_level(count: u32) -> u8 {
    match count {
        0 => 0,
        1..=2 => 1,
        3..=5 => 2,
        _ => 3,
    }
}

/// Compute 0..=5 dot intensity from both daily memo count and total non-whitespace character count.
pub fn heatmap_dot_count(count: u32, char_count: u64) -> u8 {
    if count == 0 {
        return 0;
    }
    let by_count = match count {
        0 => 0,
        1 => 1,
        2 => 2,
        3..=4 => 3,
        5..=6 => 4,
        _ => 5,
    };
    let by_chars = match char_count {
        0..=99 => 1,
        100..=249 => 2,
        250..=499 => 3,
        500..=999 => 4,
        _ => 5,
    };
    by_count.max(by_chars)
}

fn count_non_ws_chars(content: &str) -> u64 {
    content.chars().filter(|c| !c.is_whitespace()).count() as u64
}

pub(crate) fn row_to_memo_base(row: &Row<'_>) -> rusqlite::Result<Memo> {
    let flags_str: String = row.get(7)?;
    let flag_updated_at: FlagUpdatedAt = serde_json::from_str(&flags_str).unwrap_or_default();
    let source_str: String = row.get(14)?;
    Ok(Memo {
        id: row.get(0)?,
        content: row.get(1)?,
        content_hash: row.get(2)?,
        tags: Vec::new(),
        referenced_ids: Vec::new(),
        annotation_of: row.get(3)?,
        attachment_ids: Vec::new(),
        is_pinned: row.get::<_, i32>(4)? != 0,
        is_starred: row.get::<_, i32>(5)? != 0,
        review_excluded: row.get::<_, i32>(6)? != 0,
        flag_updated_at,
        last_reviewed_at: row.get(8)?,
        prev_reviewed_at: row.get(15)?,
        created_at: row.get(9)?,
        updated_at: row.get(10)?,
        server_updated_at: row.get(11)?,
        deleted_at: row.get(12)?,
        purged_at: row.get(13)?,
        source: MemoSource::from_str_lossy(&source_str),
    })
}

fn row_to_memo_summary(row: &Row<'_>) -> rusqlite::Result<MemoSummary> {
    let content: String = row.get(1)?;
    let deleted_at: Option<String> = row.get(3)?;
    let purged_at: Option<String> = row.get(4)?;
    Ok(MemoSummary {
        id: row.get(0)?,
        content_preview: make_preview(&content, 80),
        created_at: row.get(2)?,
        is_deleted: deleted_at.is_some(),
        is_purged: purged_at.is_some(),
    })
}

pub(crate) fn row_to_attachment(row: &Row<'_>) -> rusqlite::Result<Attachment> {
    Ok(Attachment {
        id: row.get(0)?,
        memo_id: row.get(1)?,
        mime_type: row.get(2)?,
        width: row.get::<_, u32>(3)?,
        height: row.get::<_, u32>(4)?,
        size_bytes: row.get::<_, i64>(5)? as u64,
        sha256: row.get(6)?,
        drive_file_id: row.get(7)?,
        thumb_drive_file_id: row.get(8)?,
        drive_rel_path: row.get(9)?,
        local_path: row.get(10)?,
        local_thumb_path: row.get(11)?,
        updated_at: row.get(12)?,
        server_updated_at: row.get(13)?,
        deleted_at: row.get(14)?,
    })
}

pub(crate) fn sync_memo_tags_tx(tx: &rusqlite::Transaction<'_>, memo_id: &str, tags: &[String]) -> CoreResult<()> {
    tx.execute("DELETE FROM memo_tags WHERE memo_id = ?1", [memo_id])?;
    for tag in tags {
        tx.execute(
            "INSERT OR IGNORE INTO memo_tags (memo_id, tag) VALUES (?1, ?2)",
            params![memo_id, tag],
        )?;
    }
    Ok(())
}

pub(crate) fn sync_memo_refs_tx(tx: &rusqlite::Transaction<'_>, memo_id: &str, refs: &[String]) -> CoreResult<()> {
    tx.execute("DELETE FROM memo_references WHERE memo_id = ?1", [memo_id])?;
    for target_id in refs {
        if target_id == memo_id {
            continue;
        }
        tx.execute(
            "INSERT OR IGNORE INTO memo_references (memo_id, target_id) VALUES (?1, ?2)",
            params![memo_id, target_id],
        )?;
    }
    Ok(())
}

pub(crate) fn upsert_fts_tx(tx: &rusqlite::Transaction<'_>, memo_id: &str, content: &str) -> CoreResult<()> {
    delete_fts_tx(tx, memo_id)?;
    tx.execute(
        "INSERT INTO memos_fts (rowid, memo_id, content)
         SELECT rowid, id, ?2 FROM memos WHERE id = ?1",
        params![memo_id, content],
    )?;
    Ok(())
}

pub(crate) fn delete_fts_tx(tx: &rusqlite::Transaction<'_>, memo_id: &str) -> CoreResult<()> {
    tx.execute(
        "DELETE FROM memos_fts WHERE rowid = (SELECT rowid FROM memos WHERE id = ?1)",
        [memo_id],
    )?;
    Ok(())
}

pub(crate) fn enqueue_outbox_tx(
    tx: &rusqlite::Transaction<'_>,
    entity_type: &str,
    entity_id: &str,
    op_type: &str,
    payload: &Value,
    base_content_hash: Option<&str>,
    now: &str,
) -> CoreResult<()> {
    tx.execute(
        "INSERT INTO sync_outbox (entity_type, entity_id, op_type, payload_json, base_content_hash, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            entity_type,
            entity_id,
            op_type,
            serde_json::to_string(payload)?,
            base_content_hash,
            now
        ],
    )?;
    Ok(())
}

fn escape_fts5_phrase(term: &str) -> String {
    let escaped = term.replace('"', "\"\"");
    format!("\"{escaped}\"")
}

fn escape_like(term: &str) -> String {
    term.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn effective_review_ts<'a>(
    last_reviewed_at: Option<&'a str>,
    prev_reviewed_at: Option<&'a str>,
    today_start: &str,
) -> &'a str {
    match last_reviewed_at {
        Some(ts) if compare_utc_iso(ts, today_start) == Ordering::Less => ts,
        Some(_) => prev_reviewed_at
            .filter(|p| compare_utc_iso(p, today_start) == Ordering::Less)
            .unwrap_or("1970-01-01T00:00:00.000Z"),
        None => "1970-01-01T00:00:00.000Z",
    }
}

fn build_tag_tree(
    counts: &BTreeMap<String, u32>,
    pinned_map: &HashMap<String, bool>,
) -> Vec<TagTreeNode> {
    #[derive(Default)]
    struct TempNode {
        name: String,
        full_path: String,
        count: u32,
        is_pinned: bool,
        children: BTreeMap<String, TempNode>,
    }

    fn insert(
        map: &mut BTreeMap<String, TempNode>,
        segments: &[&str],
        prefix: &str,
        count: u32,
        pinned_map: &HashMap<String, bool>,
    ) {
        if segments.is_empty() {
            return;
        }
        let seg = segments[0];
        let full = if prefix.is_empty() {
            seg.to_string()
        } else {
            format!("{prefix}/{seg}")
        };
        let entry = map.entry(seg.to_string()).or_insert_with(|| TempNode {
            name: seg.to_string(),
            full_path: full.clone(),
            count: 0,
            is_pinned: pinned_map.get(&full).copied().unwrap_or(false),
            children: BTreeMap::new(),
        });
        if segments.len() == 1 {
            entry.count = count;
            entry.is_pinned = pinned_map.get(&full).copied().unwrap_or(false);
        } else {
            insert(&mut entry.children, &segments[1..], &full, count, pinned_map);
        }
    }

    fn finalize(map: BTreeMap<String, TempNode>) -> Vec<TagTreeNode> {
        let mut nodes: Vec<TagTreeNode> = map
            .into_values()
            .map(|n| TagTreeNode {
                name: n.name,
                full_path: n.full_path,
                count: n.count,
                is_pinned: n.is_pinned,
                children: finalize(n.children),
            })
            .collect();
        nodes.sort_by(|a, b| {
            b.is_pinned
                .cmp(&a.is_pinned)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                .then_with(|| a.name.cmp(&b.name))
        });
        nodes
    }

    let mut root: BTreeMap<String, TempNode> = BTreeMap::new();
    for (path, &count) in counts {
        let segs: Vec<&str> = path.split('/').collect();
        insert(&mut root, &segs, "", count, pinned_map);
    }
    finalize(root)
}

struct DeterministicRng {
    state: u64,
}

impl DeterministicRng {
    fn from_seed_str(seed: &str) -> Self {
        // FNV-1a 64-bit hash
        let mut h: u64 = 0xcbf29ce484222325;
        for b in seed.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        if h == 0 {
            h = 0x9e3779b97f4a7c15;
        }
        Self { state: h }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    fn shuffle<T>(&mut self, slice: &mut [T]) {
        let len = slice.len();
        if len <= 1 {
            return;
        }
        for i in (1..len).rev() {
            let j = (self.next_u64() as usize) % (i + 1);
            slice.swap(i, j);
        }
    }
}
