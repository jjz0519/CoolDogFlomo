use std::io::{BufRead, BufReader, Read, Write};

use core_rs::time::now_utc_iso;
use core_rs::{BackupLine, SyncCursor};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;

use crate::error::{ServerError, ServerResult};
use crate::repository::CloudRepository;

pub const BACKUP_FORMAT_VERSION: u32 = 1;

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
    let tz = repo.get_user_timezone().await?;
    let exported_at = now_utc_iso();

    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());

    write_line(
        &mut encoder,
        &BackupLine::Meta {
            version: BACKUP_FORMAT_VERSION,
            exported_at,
            timezone: tz.name().to_string(),
        },
    )?;

    // Stream memos in pages of 500 (Firestore pull already projects out `embedding`)
    let mut cursor = SyncCursor::default();
    loop {
        let page = repo.pull_memos(&cursor, 500).await?;
        for memo in page.items {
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

/// Restore a `.jsonl.gz` backup stream into `repo`:
/// - Restores settings, tags, attachments, and memos (marking active non-empty memos `embedding_pending = true`)
/// - Marks all historical months `dirty = true` so `/internal/flush` can regenerate Drive mirrors.
pub async fn restore_backup_jsonl_gz<R: Read>(
    repo: &dyn CloudRepository,
    reader: R,
) -> ServerResult<RestoreStats> {
    let decoder = GzDecoder::new(reader);
    let buf = BufReader::new(decoder);
    let mut stats = RestoreStats::default();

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
            BackupLine::Meta { .. } => {}
            BackupLine::Setting(s) => {
                repo.restore_setting(s).await?;
                stats.settings_restored += 1;
            }
            BackupLine::Tag(t) => {
                repo.restore_tag(t).await?;
                stats.tags_restored += 1;
            }
            BackupLine::Attachment(a) => {
                repo.restore_attachment(a).await?;
                stats.attachments_restored += 1;
            }
            BackupLine::Memo(m) => {
                repo.restore_memo(m).await?;
                stats.memos_restored += 1;
            }
        }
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
