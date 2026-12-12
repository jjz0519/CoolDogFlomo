use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use chrono::{Datelike, Duration, Utc};
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use serde_json::{json, Value};

use crate::error::{CoreError, CoreResult};
use crate::media::process_and_save_image;
use crate::models::{
    content_hash, make_preview, Attachment, CalendarStatsBundle, CreateMemoInput, DailyReviewItem,
    DailyReviewResult, FlagUpdatedAt, HeatmapDay, ListMemosQuery, Memo, MemoDetail, MemoSortOrder,
    MemoSource, MemoSummary, MemoViewFilter, MonthStats, OverviewStats, ReviewRule,
    SyncOutboxEntry, TagTreeNode, UpdateMemoInput, YearStats,
};
use crate::parser::{normalize_tag, parse_content, rewrite_tag_in_content};
use crate::schema::init_schema;
use crate::time::{
    days_in_month, format_utc_iso, local_day_utc_bounds, next_ulid, now_utc_iso, parse_utc_iso,
    today_in_tz, today_start_utc, utc_to_local_date, BUCKET_TIMEZONE,
};

pub struct CoolDogStore {
    pub(crate) conn: Connection,
    pub(crate) attachments_dir: PathBuf,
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
        let now = now_utc_iso();
        let serialized = serde_json::to_string(value)?;
        self.conn.execute(
            "INSERT INTO settings (key, value, updated_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value, updated_at = excluded.updated_at",
            params![key, serialized, now],
        )?;
        self.enqueue_outbox(
            "settings",
            key,
            "upsert",
            &json!({ "key": key, "value": value, "updated_at": now }),
            None,
        )?;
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
        self.set_setting("review.daily_count", &json!(count))?;
        self.set_setting("review.range", &json!(rule.range))?;
        self.set_setting("review.tag_whitelist", &json!(rule.tag_whitelist))?;
        self.set_setting("review.tag_blacklist", &json!(rule.tag_blacklist))?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Memos CRUD
    // -------------------------------------------------------------------------

    pub fn create_memo(&self, input: CreateMemoInput) -> CoreResult<MemoDetail> {
        if input.content.trim().is_empty() && input.attachment_ids.is_empty() {
            return Err(CoreError::InvalidArgument(
                "memo content and attachments cannot both be empty".into(),
            ));
        }

        let id = next_ulid();
        let now = now_utc_iso();
        let created_at = match input.created_at {
            Some(ts) => {
                parse_utc_iso(&ts)?;
                ts
            }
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
        let flags_json = serde_json::to_string(&flags)?;

        let tx = self.conn.unchecked_transaction()?;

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

        for (idx, att_id) in input.attachment_ids.iter().enumerate() {
            tx.execute(
                "INSERT OR IGNORE INTO memo_attachments (memo_id, attachment_id, sort_order) VALUES (?1, ?2, ?3)",
                params![id, att_id, idx as i64],
            )?;
            tx.execute(
                "UPDATE attachments SET memo_id = ?1, updated_at = ?2 WHERE id = ?3",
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
                "add_attachment_ids": input.attachment_ids,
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

        let now = now_utc_iso();
        let tx = self.conn.unchecked_transaction()?;

        let mut payload = serde_json::Map::new();
        let mut base_hash: Option<String> = None;

        if let Some(new_content) = input.content {
            let new_hash = content_hash(&new_content);
            let parsed = parse_content(&new_content);
            base_hash = Some(existing.content_hash.clone());

            tx.execute(
                "UPDATE memos SET content = ?1, content_hash = ?2, updated_at = ?3 WHERE id = ?4",
                params![new_content, new_hash, now, id],
            )?;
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

        if !input.remove_attachment_ids.is_empty() {
            for att_id in &input.remove_attachment_ids {
                tx.execute(
                    "DELETE FROM memo_attachments WHERE memo_id = ?1 AND attachment_id = ?2",
                    params![id, att_id],
                )?;
                tx.execute(
                    "UPDATE attachments SET deleted_at = ?1, updated_at = ?1 WHERE id = ?2 AND memo_id = ?3",
                    params![now, att_id, id],
                )?;
            }
            payload.insert(
                "remove_attachment_ids".into(),
                json!(input.remove_attachment_ids),
            );
        }

        if !input.add_attachment_ids.is_empty() {
            let max_order: i64 = tx.query_row(
                "SELECT COALESCE(MAX(sort_order), -1) FROM memo_attachments WHERE memo_id = ?1",
                [id],
                |r| r.get(0),
            )?;
            for (offset, att_id) in input.add_attachment_ids.iter().enumerate() {
                tx.execute(
                    "INSERT OR IGNORE INTO memo_attachments (memo_id, attachment_id, sort_order) VALUES (?1, ?2, ?3)",
                    params![id, att_id, max_order + 1 + offset as i64],
                )?;
                tx.execute(
                    "UPDATE attachments SET memo_id = ?1, updated_at = ?2, deleted_at = NULL WHERE id = ?3",
                    params![id, now, att_id],
                )?;
            }
            payload.insert("add_attachment_ids".into(), json!(input.add_attachment_ids));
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
        self.get_memo(id)
    }

    pub fn toggle_pin(&self, id: &str) -> CoreResult<MemoDetail> {
        let existing = self.get_memo_raw(id)?;
        let next = !existing.is_pinned;
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.is_pinned = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = self.conn.unchecked_transaction()?;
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
        let next = !existing.is_starred;
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.is_starred = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = self.conn.unchecked_transaction()?;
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
        let now = now_utc_iso();
        let mut flags = existing.flag_updated_at.clone();
        flags.review_excluded = Some(now.clone());
        let flags_json = serde_json::to_string(&flags)?;

        let tx = self.conn.unchecked_transaction()?;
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
        let _ = self.get_memo_raw(id)?;
        let now = now_utc_iso();
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE memos SET last_reviewed_at = ?1 WHERE id = ?2",
            params![now, id],
        )?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "reviewed",
            &json!({ "last_reviewed_at": now }),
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

        let tx = self.conn.unchecked_transaction()?;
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

        let tx = self.conn.unchecked_transaction()?;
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
        let _ = self.get_memo_raw(id)?;
        let now = now_utc_iso();

        // Collect attachment local paths to clean up after commit
        let local_files = self.get_memo_attachment_paths(id)?;

        let tx = self.conn.unchecked_transaction()?;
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
        tx.execute(
            "UPDATE attachments SET deleted_at = COALESCE(deleted_at, ?1), updated_at = ?1 WHERE memo_id = ?2",
            params![now, id],
        )?;
        delete_fts_tx(&tx, id)?;
        enqueue_outbox_tx(
            &tx,
            "memos",
            id,
            "purge",
            &json!({ "purged_at": now }),
            None,
            &now,
        )?;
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
        let count = ids.len() as u32;
        for id in ids {
            self.purge_memo(&id)?;
        }
        Ok(count)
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
        let count = ids.len() as u32;
        for id in ids {
            self.purge_memo(&id)?;
        }
        Ok(count)
    }

    pub fn get_memo(&self, id: &str) -> CoreResult<MemoDetail> {
        let memo = self.get_memo_raw(id)?;
        self.hydrate_memo_detail(memo)
    }

    pub fn list_memos(&self, query: &ListMemosQuery) -> CoreResult<Vec<MemoDetail>> {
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

        // Multi-tag AND filter
        for tag in &query.tags {
            if let Some(norm) = normalize_tag(tag) {
                where_clauses.push(
                    "EXISTS (SELECT 1 FROM memo_tags mt WHERE mt.memo_id = m.id AND mt.tag = ?)".into(),
                );
                sql_params.push(rusqlite::types::Value::Text(norm));
            }
        }

        // Date filter in the bucket timezone (Pacific/Auckland)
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

        // Hybrid local search: per whitespace-separated term,
        // >= 3 chars -> FTS5 trigram MATCH, < 3 chars -> LIKE with escaped % and _
        if let Some(ref raw_search) = query.search {
            let terms: Vec<&str> = raw_search.split_whitespace().collect();
            for term in terms {
                if term.chars().count() >= 3 && !matches!(query.view, MemoViewFilter::Trash) {
                    let fts_query = escape_fts5_phrase(term);
                    where_clauses.push(
                        "m.id IN (SELECT memo_id FROM memos_fts WHERE memos_fts MATCH ?)".into(),
                    );
                    sql_params.push(rusqlite::types::Value::Text(fts_query));
                } else {
                    let escaped = escape_like(term);
                    where_clauses.push("LOWER(m.content) LIKE LOWER(?) ESCAPE '\\'".into());
                    sql_params.push(rusqlite::types::Value::Text(format!("%{escaped}%")));
                }
            }
        }

        let order_by = match query.view {
            MemoViewFilter::Trash => "m.deleted_at DESC, m.id DESC",
            _ => match query.sort {
                MemoSortOrder::CreatedDesc => "m.is_pinned DESC, m.created_at DESC, m.id DESC",
                MemoSortOrder::CreatedAsc => "m.is_pinned DESC, m.created_at ASC, m.id ASC",
                MemoSortOrder::UpdatedDesc => "m.is_pinned DESC, m.updated_at DESC, m.id DESC",
                MemoSortOrder::UpdatedAsc => "m.is_pinned DESC, m.updated_at ASC, m.id ASC",
            },
        };

        let limit = query.limit.unwrap_or(200) as i64;
        let offset = query.offset.unwrap_or(0) as i64;

        let sql = format!(
            "SELECT m.id, m.content, m.content_hash, m.annotation_of,
                    m.is_pinned, m.is_starred, m.review_excluded, m.flag_updated_at,
                    m.last_reviewed_at, m.created_at, m.updated_at, m.server_updated_at,
                    m.deleted_at, m.purged_at, m.source
             FROM memos m
             WHERE {}
             ORDER BY {}
             LIMIT ? OFFSET ?",
            where_clauses.join(" AND "),
            order_by
        );

        sql_params.push(rusqlite::types::Value::Integer(limit));
        sql_params.push(rusqlite::types::Value::Integer(offset));

        let memos: Vec<Memo> = {
            let mut stmt = self.conn.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(sql_params.iter()), row_to_memo_base)?;
            let mut list = Vec::new();
            for r in rows {
                let mut m = r?;
                self.populate_memo_relations(&mut m)?;
                list.push(m);
            }
            list
        };

        let mut details = Vec::with_capacity(memos.len());
        for m in memos {
            details.push(self.hydrate_memo_detail(m)?);
        }
        Ok(details)
    }

    // -------------------------------------------------------------------------
    // Attachments
    // -------------------------------------------------------------------------

    /// Process image bytes (resize <= 2048px, generate 300px thumb, save WebP) and insert as a staged attachment.
    pub fn stage_attachment(&self, bytes: &[u8]) -> CoreResult<Attachment> {
        let tz = BUCKET_TIMEZONE;
        let processed = process_and_save_image(&self.attachments_dir, bytes, tz)?;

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
        if let Ok(att) = self.get_attachment(id) {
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
        }
        Ok(())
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
        let current: Option<i32> = self
            .conn
            .query_row(
                "SELECT is_pinned FROM tags WHERE path = ?1 AND deleted_at IS NULL",
                [&norm],
                |r| r.get(0),
            )
            .optional()?;
        let next = current.unwrap_or(0) == 0;

        self.conn.execute(
            "INSERT INTO tags (path, is_pinned, updated_at, deleted_at)
             VALUES (?1, ?2, ?3, NULL)
             ON CONFLICT(path) DO UPDATE SET is_pinned = excluded.is_pinned, updated_at = excluded.updated_at, deleted_at = NULL",
            params![norm, bool_to_i32(next), now],
        )?;
        self.enqueue_outbox(
            "tags",
            &norm,
            "upsert",
            &json!({ "path": norm, "is_pinned": next, "updated_at": now, "deleted_at": Value::Null }),
            None,
        )?;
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

        let tx = self.conn.unchecked_transaction()?;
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

        // Migrate `tags` table pin attributes for old_norm and its descendants
        let old_prefix = format!("{old_norm}/");
        let tag_rows: Vec<(String, i32)> = {
            let mut stmt = tx.prepare(
                "SELECT path, is_pinned FROM tags WHERE deleted_at IS NULL AND (path = ?1 OR path LIKE ?2)",
            )?;
            let like_pat = format!("{}%", escape_like(&old_prefix));
            let rows = stmt.query_map(params![old_norm, like_pat], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i32>(1)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        for (tag_path, is_pinned) in tag_rows {
            let mapped_path = if tag_path == old_norm {
                new_norm.clone()
            } else if let Some(rest) = tag_path.strip_prefix(&old_prefix) {
                format!("{new_norm}/{rest}")
            } else {
                continue;
            };
            // Soft-delete old tag record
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
            // Upsert migrated tag record
            tx.execute(
                "INSERT INTO tags (path, is_pinned, updated_at, deleted_at)
                 VALUES (?1, ?2, ?3, NULL)
                 ON CONFLICT(path) DO UPDATE SET is_pinned = MAX(is_pinned, excluded.is_pinned), updated_at = excluded.updated_at, deleted_at = NULL",
                params![mapped_path, is_pinned, now],
            )?;
            enqueue_outbox_tx(
                &tx,
                "tags",
                &mapped_path,
                "upsert",
                &json!({ "path": mapped_path, "is_pinned": is_pinned != 0, "updated_at": now, "deleted_at": Value::Null }),
                None,
                &now,
            )?;
        }

        tx.commit()?;

        // Migrate review whitelist & blacklist settings
        for setting_key in ["review.tag_whitelist", "review.tag_blacklist"] {
            if let Some(val) = self.get_setting(setting_key)? {
                if let Ok(mut list) = serde_json::from_value::<Vec<String>>(val) {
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
                        // Deduplicate preserving order
                        let mut seen = HashSet::new();
                        list.retain(|x| seen.insert(x.clone()));
                        self.set_setting(setting_key, &json!(list))?;
                    }
                }
            }
        }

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

        let tx = self.conn.unchecked_transaction()?;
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

        let mut counts: HashMap<String, u32> = HashMap::new();
        {
            let mut stmt = self.conn.prepare(
                "SELECT created_at FROM memos
                 WHERE deleted_at IS NULL AND purged_at IS NULL AND created_at >= ?1",
            )?;
            let rows = stmt.query_map([start_utc], |r| r.get::<_, String>(0))?;
            for row in rows {
                let ts = row?;
                if let Ok(local_date) = utc_to_local_date(&ts, tz) {
                    let key = local_date.format("%Y-%m-%d").to_string();
                    *counts.entry(key).or_insert(0) += 1;
                }
            }
        }

        let mut out = Vec::with_capacity(days as usize);
        let mut cursor = start_date;
        while cursor <= today {
            let date_str = cursor.format("%Y-%m-%d").to_string();
            let count = counts.get(&date_str).copied().unwrap_or(0);
            let level = match count {
                0 => 0,
                1..=2 => 1,
                3..=5 => 2,
                _ => 3,
            };
            out.push(HeatmapDay {
                date: date_str,
                count,
                level,
            });
            cursor = cursor.succ_opt().unwrap();
        }
        Ok(out)
    }

    /// Return calendar heatmap & stats for ONLY the current calendar month in the bucket timezone.
    pub fn get_current_month_heatmap(&self) -> CoreResult<MonthStats> {
        let tz = BUCKET_TIMEZONE;
        let today = today_in_tz(tz);
        let year = today.year();
        let month = today.month();
        let total_days = days_in_month(year, month);
        let first_date = format!("{year:04}-{month:02}-01");
        let last_date = format!("{year:04}-{month:02}-{total_days:02}");
        let (start_utc, _) = local_day_utc_bounds(&first_date, tz)?;
        let (_, end_utc) = local_day_utc_bounds(&last_date, tz)?;

        let mut day_counts: HashMap<u32, u32> = HashMap::new();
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
                        *day_counts.entry(local_date.day()).or_insert(0) += 1;
                        memo_count += 1;
                        char_count += count_non_ws_chars(&content);
                    }
                }
            }
        }

        let mut days = Vec::with_capacity(total_days as usize);
        for d in 1..=total_days {
            let count = day_counts.get(&d).copied().unwrap_or(0);
            days.push(HeatmapDay {
                date: format!("{year:04}-{month:02}-{d:02}"),
                count,
                level: heatmap_level(count),
            });
        }

        Ok(MonthStats {
            year,
            month,
            memo_count,
            char_count,
            active_days: day_counts.len() as u32,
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
        let mut min_year = current_year;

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
                    if y < min_year {
                        min_year = y;
                    }
                    let entry = daily.entry((y, d.month(), d.day())).or_insert((0, 0));
                    entry.0 += 1;
                    entry.1 += count_non_ws_chars(&content);
                }
            }
        }

        let mut available_years: Vec<i32> = (min_year..=current_year).rev().collect();
        if available_years.is_empty() {
            available_years.push(current_year);
        }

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
                        level: heatmap_level(cnt),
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

        let all_candidates = self.load_active_review_candidates()?;
        let mut on_this_day: Vec<Memo> = Vec::new();
        let mut spaced: Vec<Memo> = Vec::new();
        let mut dormant: Vec<Memo> = Vec::new();

        for memo in all_candidates {
            if memo.review_excluded {
                continue;
            }
            let local_date = match utc_to_local_date(&memo.created_at, tz) {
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
            // Tag whitelist / blacklist
            if !rule.tag_whitelist.is_empty()
                && !memo.tags.iter().any(|t| rule.tag_whitelist.contains(t))
            {
                continue;
            }
            if !rule.tag_blacklist.is_empty()
                && memo.tags.iter().any(|t| rule.tag_blacklist.contains(t))
            {
                continue;
            }

            let age_days = (today - local_date).num_days();
            if local_date.month() == today.month()
                && local_date.day() == today.day()
                && local_date.year() < today.year()
            {
                on_this_day.push(memo);
            } else if matches!(age_days, 7 | 30 | 90 | 180) {
                spaced.push(memo);
            } else {
                dormant.push(memo);
            }
        }

        // Deterministic PRNG seeded by today's date in the bucket timezone
        let mut rng = DeterministicRng::from_seed_str(&format!("cooldog-review-{today_str}"));
        rng.shuffle(&mut on_this_day);
        rng.shuffle(&mut spaced);

        // Same-day stability constraint: only consider last_reviewed_at strictly earlier than today 00:00
        dormant.sort_by(|a, b| {
            let eff_a = effective_review_ts(a.last_reviewed_at.as_deref(), &today_start);
            let eff_b = effective_review_ts(b.last_reviewed_at.as_deref(), &today_start);
            eff_a.cmp(eff_b).then_with(|| a.id.cmp(&b.id))
        });
        // Shuffle within top dormant window for variety while staying deterministic for the day
        let top_window = dormant.len().min((rule.daily_count as usize) * 4);
        rng.shuffle(&mut dormant[..top_window]);

        let target = rule.daily_count as usize;
        let mut chosen: Vec<(Memo, &'static str)> = Vec::with_capacity(target);

        let otd_take = (target / 3).max(1).min(on_this_day.len());
        for m in on_this_day.drain(..otd_take) {
            if chosen.len() < target {
                chosen.push((m, "on_this_day"));
            }
        }
        let spaced_take = (target / 3).max(1).min(spaced.len());
        for m in spaced.drain(..spaced_take) {
            if chosen.len() < target {
                chosen.push((m, "spaced_interval"));
            }
        }
        for m in dormant.into_iter() {
            if chosen.len() >= target {
                break;
            }
            chosen.push((m, "long_unreviewed"));
        }
        // Top up from remaining pools if still under target
        for m in on_this_day.into_iter() {
            if chosen.len() >= target {
                break;
            }
            chosen.push((m, "on_this_day"));
        }
        for m in spaced.into_iter() {
            if chosen.len() >= target {
                break;
            }
            chosen.push((m, "spaced_interval"));
        }

        let mut items = Vec::with_capacity(chosen.len());
        for (memo, reason) in chosen {
            let reviewed_today = memo
                .last_reviewed_at
                .as_deref()
                .map(|ts| ts >= today_start.as_str())
                .unwrap_or(false);
            let detail = self.hydrate_memo_detail(memo)?;
            items.push(DailyReviewItem {
                memo: detail,
                reason: reason.to_string(),
                reviewed_today,
            });
        }

        Ok(DailyReviewResult {
            date: today_str,
            items,
        })
    }

    /// Offline Random Walk next-hop selection (2.6): picks a card not in `visited_ids`,
    /// preferring different day and different tag set from `current_id`.
    pub fn random_walk_next(
        &self,
        visited_ids: &[String],
        current_id: Option<&str>,
    ) -> CoreResult<Option<MemoDetail>> {
        let tz = BUCKET_TIMEZONE;
        let visited: HashSet<&str> = visited_ids.iter().map(String::as_str).collect();
        let all = self.load_active_review_candidates()?;
        let unvisited: Vec<Memo> = all
            .into_iter()
            .filter(|m| !visited.contains(m.id.as_str()))
            .collect();

        if unvisited.is_empty() {
            return Ok(None);
        }

        let (cur_day, cur_tags): (Option<String>, HashSet<String>) = if let Some(cid) = current_id {
            if let Ok(cur) = self.get_memo_raw(cid) {
                let day = utc_to_local_date(&cur.created_at, tz)
                    .ok()
                    .map(|d| d.format("%Y-%m-%d").to_string());
                let tags = cur.tags.into_iter().collect();
                (day, tags)
            } else {
                (None, HashSet::new())
            }
        } else {
            (None, HashSet::new())
        };

        // Preferred pool: different local day AND not identical tag set (when tags exist)
        let preferred: Vec<&Memo> = unvisited
            .iter()
            .filter(|m| {
                let same_day = cur_day.as_ref().is_some_and(|cd| {
                    utc_to_local_date(&m.created_at, tz)
                        .ok()
                        .map(|d| d.format("%Y-%m-%d").to_string())
                        .as_deref()
                        == Some(cd.as_str())
                });
                let m_tags: HashSet<String> = m.tags.iter().cloned().collect();
                let same_tags = !cur_tags.is_empty() && m_tags == cur_tags;
                !same_day && !same_tags
            })
            .collect();

        let pool: Vec<&Memo> = if !preferred.is_empty() {
            preferred
        } else {
            unvisited.iter().collect()
        };

        let seed = format!("walk-{}-{}", now_utc_iso(), visited_ids.len());
        let mut rng = DeterministicRng::from_seed_str(&seed);
        let idx = (rng.next_u64() as usize) % pool.len();
        let picked = pool[idx].clone();
        Ok(Some(self.hydrate_memo_detail(picked)?))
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

    fn enqueue_outbox(
        &self,
        entity_type: &str,
        entity_id: &str,
        op_type: &str,
        payload: &Value,
        base_content_hash: Option<&str>,
    ) -> CoreResult<()> {
        let now = now_utc_iso();
        self.conn.execute(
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

    fn get_memo_raw(&self, id: &str) -> CoreResult<Memo> {
        let mut memo = self
            .conn
            .query_row(
                "SELECT id, content, content_hash, annotation_of,
                        is_pinned, is_starred, review_excluded, flag_updated_at,
                        last_reviewed_at, created_at, updated_at, server_updated_at,
                        deleted_at, purged_at, source
                 FROM memos WHERE id = ?1",
                [id],
                row_to_memo_base,
            )
            .optional()?
            .ok_or_else(|| CoreError::NotFound(format!("memo {id}")))?;
        self.populate_memo_relations(&mut memo)?;
        Ok(memo)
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
        let attachments = self.get_memo_attachments(&memo.id)?;

        let annotation_parent = match &memo.annotation_of {
            Some(parent_id) => Some(self.get_memo_summary_or_placeholder(parent_id)?),
            None => None,
        };

        // Active annotations pointing to this memo
        let annotations = {
            let mut stmt = self.conn.prepare(
                "SELECT id, content, created_at, deleted_at, purged_at
                 FROM memos
                 WHERE annotation_of = ?1 AND deleted_at IS NULL AND purged_at IS NULL
                 ORDER BY created_at ASC",
            )?;
            let rows = stmt.query_map([&memo.id], row_to_memo_summary)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        // Forward references (show deleted placeholder if target is trashed/purged/missing)
        let mut references = Vec::with_capacity(memo.referenced_ids.len());
        for target_id in &memo.referenced_ids {
            references.push(self.get_memo_summary_or_placeholder(target_id)?);
        }

        // Active backlinks (excluding trashed/purged memos!)
        let backlinks = {
            let mut stmt = self.conn.prepare(
                "SELECT m.id, m.content, m.created_at, m.deleted_at, m.purged_at
                 FROM memo_references mr
                 JOIN memos m ON m.id = mr.memo_id
                 WHERE mr.target_id = ?1 AND m.deleted_at IS NULL AND m.purged_at IS NULL
                 ORDER BY m.created_at DESC",
            )?;
            let rows = stmt.query_map([&memo.id], row_to_memo_summary)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };

        Ok(MemoDetail {
            memo,
            attachments,
            annotation_parent,
            annotations,
            references,
            backlinks,
        })
    }

    fn get_memo_summary_or_placeholder(&self, id: &str) -> CoreResult<MemoSummary> {
        let row = self
            .conn
            .query_row(
                "SELECT id, content, created_at, deleted_at, purged_at FROM memos WHERE id = ?1",
                [id],
                row_to_memo_summary,
            )
            .optional()?;

        Ok(match row {
            Some(summary) if !summary.is_deleted && !summary.is_purged => summary,
            Some(summary) => MemoSummary {
                id: summary.id,
                content_preview: "原卡片已删除".to_string(),
                created_at: summary.created_at,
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
        })
    }

    fn get_memo_attachments(&self, memo_id: &str) -> CoreResult<Vec<Attachment>> {
        let mut stmt = self.conn.prepare(
            "SELECT a.id, a.memo_id, a.mime_type, a.width, a.height, a.size_bytes, a.sha256,
                    a.drive_file_id, a.thumb_drive_file_id, a.drive_rel_path,
                    a.local_path, a.local_thumb_path, a.updated_at, a.server_updated_at, a.deleted_at
             FROM memo_attachments ma
             JOIN attachments a ON a.id = ma.attachment_id
             WHERE ma.memo_id = ?1 AND a.deleted_at IS NULL
             ORDER BY ma.sort_order ASC",
        )?;
        let rows = stmt.query_map([memo_id], row_to_attachment)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub(crate) fn get_memo_attachment_paths(&self, memo_id: &str) -> CoreResult<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT local_path, local_thumb_path FROM attachments WHERE memo_id = ?1",
        )?;
        let rows = stmt.query_map([memo_id], |r| {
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
        Ok(paths)
    }

    /// Load every active memo with its relations using a fixed number of queries
    /// (instead of three per memo), so review and random walk stay fast on large libraries.
    fn load_active_review_candidates(&self) -> CoreResult<Vec<Memo>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {MEMO_COLUMNS} FROM memos
             WHERE deleted_at IS NULL AND purged_at IS NULL
             ORDER BY created_at DESC"
        ))?;
        let rows = stmt.query_map([], row_to_memo_base)?;
        let mut relations = load_memo_relations(&self.conn, true)?;
        let mut memos = Vec::new();
        for r in rows {
            let mut m = r?;
            if let Some(rel) = relations.remove(&m.id) {
                m.tags = rel.tags;
                m.referenced_ids = rel.referenced_ids;
                m.attachment_ids = rel.attachment_ids;
            }
            memos.push(m);
        }
        Ok(memos)
    }
}

pub(crate) const MEMO_COLUMNS: &str = "id, content, content_hash, annotation_of,
    is_pinned, is_starred, review_excluded, flag_updated_at,
    last_reviewed_at, created_at, updated_at, server_updated_at,
    deleted_at, purged_at, source";

#[derive(Default)]
pub(crate) struct MemoRelations {
    pub tags: Vec<String>,
    pub referenced_ids: Vec<String>,
    pub attachment_ids: Vec<String>,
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
    tx.execute("DELETE FROM memos_fts WHERE memo_id = ?1", [memo_id])?;
    tx.execute(
        "INSERT INTO memos_fts (memo_id, content) VALUES (?1, ?2)",
        params![memo_id, content],
    )?;
    Ok(())
}

pub(crate) fn delete_fts_tx(tx: &rusqlite::Transaction<'_>, memo_id: &str) -> CoreResult<()> {
    tx.execute("DELETE FROM memos_fts WHERE memo_id = ?1", [memo_id])?;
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

fn effective_review_ts<'a>(last_reviewed_at: Option<&'a str>, today_start: &str) -> &'a str {
    match last_reviewed_at {
        Some(ts) if ts < today_start => ts,
        _ => "1970-01-01T00:00:00.000Z",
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
