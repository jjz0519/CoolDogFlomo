use std::io::{BufRead, BufReader, Read, Write};

use chrono::Duration;
use core_rs::time::{now_utc_iso, parse_utc_iso, BUCKET_TIMEZONE_NAME};
use core_rs::{BackupLine, RemoteAttachment, RemoteMemo, RemoteSetting, RemoteTag, SyncCursor};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::error::{ServerError, ServerResult};
use crate::repository::CloudRepository;

pub const BACKUP_FORMAT_VERSION: u32 = 1;
const RESTORE_BATCH_SIZE: usize = 300;

/// Check whether a weekly backup is due (>= 7 days since `last_backup_at`).
pub fn is_backup_due(last_backup_at: Option<&str>, now_iso: &str) -> bool {
    let Some(last) = last_backup_at else {
        return true;
    };
    let Ok(last_dt) = parse_utc_iso(last) else {
        return true;
    };
    let Ok(now_dt) = parse_utc_iso(now_iso) else {
        return true;
    };
    now_dt - last_dt >= Duration::days(7)
}

#[derive(Debug, Clone, Default)]
pub struct RestoreStats {
    pub memos_restored: usize,
    pub attachments_restored: usize,
    pub tags_restored: usize,
    pub settings_restored: usize,
    pub dirty_months_marked: usize,
}

/// Stream-paginate all collections (`memos` without `embedding`, `attachments`, `tags`, `settings`)
/// into a gzipped JSONL byte buffer (Section 3.3.3).
/// Streams directly into `GzEncoder` page-by-page without loading full vectors into memory.
pub async fn export_backup_jsonl_gz(repo: &dyn CloudRepository) -> ServerResult<Vec<u8>> {
    let exported_at = now_utc_iso();

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

    write_line(
        &mut encoder,
        &BackupLine::Meta {
            version: BACKUP_FORMAT_VERSION,
            exported_at,
            timezone: BUCKET_TIMEZONE_NAME.to_string(),
        },
    )?;

    // Stream memos in pages of 500 (strictly strip embeddings from backup archive)
    let mut cursor = SyncCursor::default();
    loop {
        let page = repo.pull_memos(&cursor, 500).await?;
        for mut memo in page.items {
            memo.embedding_i8 = None;
            memo.embedding_content_hash = None;
            write_line(&mut encoder, &BackupLine::Memo(memo))?;
        }
        if !page.has_more {
            break;
        }
        cursor = page.next_cursor;
    }

    // Stream attachments
    let mut cursor = SyncCursor::default();
    loop {
        let page = repo.pull_attachments(&cursor, 500).await?;
        for att in page.items {
            write_line(&mut encoder, &BackupLine::Attachment(att))?;
        }
        if !page.has_more {
            break;
        }
        cursor = page.next_cursor;
    }

    // Stream tags
    let mut cursor = SyncCursor::default();
    loop {
        let page = repo.pull_tags(&cursor, 500).await?;
        for tag in page.items {
            write_line(&mut encoder, &BackupLine::Tag(tag))?;
        }
        if !page.has_more {
            break;
        }
        cursor = page.next_cursor;
    }

    // Stream settings
    let mut cursor = SyncCursor::default();
    loop {
        let page = repo.pull_settings(&cursor, 500).await?;
        for setting in page.items {
            write_line(&mut encoder, &BackupLine::Setting(setting))?;
        }
        if !page.has_more {
            break;
        }
        cursor = page.next_cursor;
    }

    encoder
        .finish()
        .map_err(|e| ServerError::Internal(format!("failed to finalize gzip backup: {e}")))
}

/// Restore a `.jsonl.gz` backup stream into `repo` in chunks (up to 300 docs per batch commit):
/// - Validates `Meta.version == BACKUP_FORMAT_VERSION`
/// - Restores settings, tags, attachments, and memos (marking active non-empty memos `embedding_pending = true`)
/// - Marks all historical months `dirty = true` so `/internal/flush` can regenerate Drive mirrors.
pub async fn restore_backup_jsonl_gz<R: Read>(
    repo: &dyn CloudRepository,
    reader: R,
) -> ServerResult<RestoreStats> {
    let decoder = GzDecoder::new(reader);
    let buf = BufReader::new(decoder);
    let mut stats = RestoreStats::default();

    let mut memos: Vec<RemoteMemo> = Vec::new();
    let mut attachments: Vec<RemoteAttachment> = Vec::new();
    let mut tags: Vec<RemoteTag> = Vec::new();
    let mut settings: Vec<RemoteSetting> = Vec::new();

    for (line_no, line_res) in buf.lines().enumerate() {
        let line = line_res.map_err(|e| {
            ServerError::BadRequest(format!("failed reading backup line {}: {e}", line_no + 1))
        })?;
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let record: BackupLine = serde_json::from_str(trimmed).map_err(|e| {
            ServerError::BadRequest(format!("invalid JSON on backup line {}: {e}", line_no + 1))
        })?;

        match record {
            BackupLine::Meta { version, .. } => {
                if version != BACKUP_FORMAT_VERSION {
                    return Err(ServerError::BadRequest(format!(
                        "unsupported backup format version {version} (expected {BACKUP_FORMAT_VERSION})"
                    )));
                }
            }
            BackupLine::Setting(s) => {
                settings.push(s);
                stats.settings_restored += 1;
            }
            BackupLine::Tag(t) => {
                tags.push(t);
                stats.tags_restored += 1;
            }
            BackupLine::Attachment(a) => {
                attachments.push(a);
                stats.attachments_restored += 1;
            }
            BackupLine::Memo(m) => {
                memos.push(m);
                stats.memos_restored += 1;
            }
        }

        let pending = memos.len() + attachments.len() + tags.len() + settings.len();
        if pending >= RESTORE_BATCH_SIZE {
            repo.restore_batch(
                std::mem::take(&mut memos),
                std::mem::take(&mut attachments),
                std::mem::take(&mut tags),
                std::mem::take(&mut settings),
            )
            .await?;
        }
    }

    if !memos.is_empty() || !attachments.is_empty() || !tags.is_empty() || !settings.is_empty() {
        repo.restore_batch(memos, attachments, tags, settings)
            .await?;
    }

    stats.dirty_months_marked = repo.mark_all_months_dirty(&now_utc_iso()).await?;
    Ok(stats)
}

fn write_line<W: Write>(w: &mut W, item: &BackupLine) -> ServerResult<()> {
    serde_json::to_writer(&mut *w, item)
        .map_err(|e| ServerError::Internal(format!("failed to serialize backup record: {e}")))?;
    w.write_all(b"\n")
        .map_err(|e| ServerError::Internal(format!("failed to write backup newline: {e}")))?;
    Ok(())
}
