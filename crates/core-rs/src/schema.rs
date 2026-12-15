use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};

use crate::error::{CoreError, CoreResult};

pub const SCHEMA_VERSION: i32 = 5;

/// Begin a write transaction with `BEGIN IMMEDIATE`.
///
/// The desktop app and `cooldog` CLI write the same WAL database from separate processes. A
/// deferred transaction that reads first and writes later fails instantly with `SQLITE_BUSY`
/// (the busy timeout does not apply) if the other process commits in between; taking the write
/// lock up front makes contention wait on `busy_timeout` instead.
pub(crate) fn begin_write_tx(conn: &Connection) -> rusqlite::Result<Transaction<'_>> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate)
}

pub fn init_schema(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(
        r#"
        PRAGMA busy_timeout = 5000;
        PRAGMA foreign_keys = ON;
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;

        CREATE TABLE IF NOT EXISTS schema_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );
        "#,
    )?;

    let existing_version: i32 = conn
        .query_row(
            "SELECT value FROM schema_meta WHERE key = 'version'",
            [],
            |r| r.get::<_, String>(0),
        )
        .optional()?
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);

    if existing_version > SCHEMA_VERSION {
        return Err(CoreError::InvalidArgument(format!(
            "database schema version {existing_version} is newer than supported version {SCHEMA_VERSION}; please upgrade CoolDogFlomo"
        )));
    }

    conn.execute_batch(
        r#"
        CREATE TABLE IF NOT EXISTS memos (
            id TEXT PRIMARY KEY,
            content TEXT NOT NULL,
            content_hash TEXT NOT NULL,
            annotation_of TEXT,
            is_pinned INTEGER NOT NULL DEFAULT 0,
            is_starred INTEGER NOT NULL DEFAULT 0,
            review_excluded INTEGER NOT NULL DEFAULT 0,
            flag_updated_at TEXT NOT NULL DEFAULT '{}',
            last_reviewed_at TEXT,
            prev_reviewed_at TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            server_updated_at TEXT,
            deleted_at TEXT,
            purged_at TEXT,
            source TEXT NOT NULL DEFAULT 'manual'
        );

        CREATE INDEX IF NOT EXISTS idx_memos_created_at ON memos(created_at DESC);
        CREATE INDEX IF NOT EXISTS idx_memos_updated_at ON memos(updated_at DESC);
        CREATE INDEX IF NOT EXISTS idx_memos_annotation_of ON memos(annotation_of);
        CREATE INDEX IF NOT EXISTS idx_memos_deleted_purged ON memos(deleted_at, purged_at);
        CREATE INDEX IF NOT EXISTS idx_memos_active_feed
            ON memos(is_pinned DESC, created_at DESC, id DESC)
            WHERE deleted_at IS NULL AND purged_at IS NULL;

        CREATE TABLE IF NOT EXISTS memo_embeddings (
            memo_id TEXT PRIMARY KEY REFERENCES memos(id) ON DELETE CASCADE,
            content_hash TEXT NOT NULL,
            dim INTEGER NOT NULL,
            vec BLOB NOT NULL,
            updated_at TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS memo_tags (
            memo_id TEXT NOT NULL,
            tag TEXT NOT NULL,
            PRIMARY KEY (memo_id, tag),
            FOREIGN KEY (memo_id) REFERENCES memos(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_memo_tags_tag ON memo_tags(tag);

        CREATE TABLE IF NOT EXISTS memo_references (
            memo_id TEXT NOT NULL,
            target_id TEXT NOT NULL,
            PRIMARY KEY (memo_id, target_id),
            FOREIGN KEY (memo_id) REFERENCES memos(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_memo_references_target ON memo_references(target_id);

        CREATE TABLE IF NOT EXISTS attachments (
            id TEXT PRIMARY KEY,
            memo_id TEXT NOT NULL DEFAULT '',
            mime_type TEXT NOT NULL,
            width INTEGER NOT NULL,
            height INTEGER NOT NULL,
            size_bytes INTEGER NOT NULL,
            sha256 TEXT NOT NULL,
            drive_file_id TEXT,
            thumb_drive_file_id TEXT,
            drive_rel_path TEXT NOT NULL,
            local_path TEXT,
            local_thumb_path TEXT,
            updated_at TEXT NOT NULL,
            server_updated_at TEXT,
            deleted_at TEXT
        );
        CREATE INDEX IF NOT EXISTS idx_attachments_memo_id ON attachments(memo_id);

        CREATE TABLE IF NOT EXISTS memo_attachments (
            memo_id TEXT NOT NULL,
            attachment_id TEXT NOT NULL,
            sort_order INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (memo_id, attachment_id),
            FOREIGN KEY (memo_id) REFERENCES memos(id) ON DELETE CASCADE,
            FOREIGN KEY (attachment_id) REFERENCES attachments(id) ON DELETE CASCADE
        );
        CREATE INDEX IF NOT EXISTS idx_memo_attachments_att ON memo_attachments(attachment_id);

        CREATE TABLE IF NOT EXISTS tags (
            path TEXT PRIMARY KEY,
            is_pinned INTEGER NOT NULL DEFAULT 0,
            updated_at TEXT NOT NULL,
            server_updated_at TEXT,
            deleted_at TEXT
        );

        CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            server_updated_at TEXT
        );

        CREATE TABLE IF NOT EXISTS daily_review_cache (
            date TEXT PRIMARY KEY,
            rule_hash TEXT NOT NULL,
            items_json TEXT NOT NULL
        );

        CREATE TABLE IF NOT EXISTS sync_outbox (
            local_seq INTEGER PRIMARY KEY AUTOINCREMENT,
            entity_type TEXT NOT NULL,
            entity_id TEXT NOT NULL,
            op_type TEXT NOT NULL,
            payload_json TEXT NOT NULL,
            base_content_hash TEXT,
            created_at TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS idx_sync_outbox_entity ON sync_outbox(entity_type, entity_id);

        CREATE TABLE IF NOT EXISTS sync_cursors (
            collection TEXT PRIMARY KEY,
            server_updated_at TEXT,
            last_id TEXT
        );

        CREATE VIRTUAL TABLE IF NOT EXISTS memos_fts USING fts5(
            memo_id UNINDEXED,
            content,
            tokenize='trigram'
        );
        "#,
    )?;

    let tx = begin_write_tx(conn)?;
    migrate_schema_tx(&tx, existing_version)?;
    tx.execute(
        "INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('version', ?1)",
        [SCHEMA_VERSION.to_string()],
    )?;
    tx.commit()?;

    Ok(())
}

fn migrate_schema_tx(tx: &rusqlite::Transaction<'_>, existing_version: i32) -> CoreResult<()> {
    let (has_source_col, has_prev_reviewed_col) = {
        let mut stmt = tx.prepare("PRAGMA table_info(memos)")?;
        let mut rows = stmt.query([])?;
        let mut found_source = false;
        let mut found_prev_reviewed = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "source" {
                found_source = true;
            } else if name == "prev_reviewed_at" {
                found_prev_reviewed = true;
            }
        }
        (found_source, found_prev_reviewed)
    };

    if !has_source_col {
        tx.execute(
            "ALTER TABLE memos ADD COLUMN source TEXT NOT NULL DEFAULT 'manual'",
            [],
        )?;
    }

    if !has_prev_reviewed_col {
        tx.execute("ALTER TABLE memos ADD COLUMN prev_reviewed_at TEXT", [])?;
    }

    tx.execute(
        "CREATE INDEX IF NOT EXISTS idx_memos_source ON memos(source)",
        [],
    )?;
    tx.execute(
        "CREATE INDEX IF NOT EXISTS idx_memos_active_feed
         ON memos(is_pinned DESC, created_at DESC, id DESC)
         WHERE deleted_at IS NULL AND purged_at IS NULL",
        [],
    )?;

    // v3: align memos_fts.rowid with memos.rowid so FTS5 deletes & upserts are O(log N) instead of full scans.
    if existing_version < 3 {
        tx.execute("DELETE FROM memos_fts", [])?;
        tx.execute(
            "INSERT INTO memos_fts (rowid, memo_id, content)
             SELECT rowid, id, content FROM memos
             WHERE deleted_at IS NULL AND purged_at IS NULL",
            [],
        )?;
    }

    // v4/v5: ensure existing clients upgrading from pre-v4 (or v4 with partially skipped embeddings)
    // reset the memos pull cursor once so incremental sync re-pulls missing 256B embeddings from cloud.
    if existing_version > 0 && existing_version < 5 {
        let missing_embeddings: i64 = if existing_version < 4 {
            1
        } else {
            tx.query_row(
                "SELECT EXISTS(
                    SELECT 1 FROM memos m
                    LEFT JOIN memo_embeddings e
                      ON e.memo_id = m.id
                     AND e.content_hash = m.content_hash
                     AND e.dim = ?1
                    WHERE m.deleted_at IS NULL
                      AND m.purged_at IS NULL
                      AND TRIM(m.content) != ''
                      AND e.memo_id IS NULL
                )",
                [crate::embedding::EMBEDDING_DIM as i64],
                |r| r.get(0),
            )?
        };
        if missing_embeddings != 0 {
            tx.execute("DELETE FROM sync_cursors WHERE collection = 'memos'", [])?;
        }
    }

    Ok(())
}
