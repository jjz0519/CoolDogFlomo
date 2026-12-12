use rusqlite::Connection;

use crate::error::CoreResult;

pub const SCHEMA_VERSION: i32 = 2;

pub fn init_schema(conn: &Connection) -> CoreResult<()> {
    conn.execute_batch(
        r#"
        PRAGMA foreign_keys = ON;
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;

        CREATE TABLE IF NOT EXISTS schema_meta (
            key TEXT PRIMARY KEY,
            value TEXT NOT NULL
        );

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

    migrate_schema(conn)?;

    conn.execute(
        "INSERT OR REPLACE INTO schema_meta (key, value) VALUES ('version', ?1)",
        [SCHEMA_VERSION.to_string()],
    )?;

    Ok(())
}

fn migrate_schema(conn: &Connection) -> CoreResult<()> {
    let has_source_col = {
        let mut stmt = conn.prepare("PRAGMA table_info(memos)")?;
        let mut rows = stmt.query([])?;
        let mut found = false;
        while let Some(row) = rows.next()? {
            let name: String = row.get(1)?;
            if name == "source" {
                found = true;
                break;
            }
        }
        found
    };

    if !has_source_col {
        conn.execute(
            "ALTER TABLE memos ADD COLUMN source TEXT NOT NULL DEFAULT 'manual'",
            [],
        )?;
    }

    conn.execute(
        "CREATE INDEX IF NOT EXISTS idx_memos_source ON memos(source)",
        [],
    )?;

    Ok(())
}
