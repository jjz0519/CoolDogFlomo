use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration as StdDuration, Instant};

use chrono::{Duration, Utc};
use core_rs::embedding::encode_embedding_b64;
use core_rs::time::{
    format_utc_iso, local_month_utc_bounds, now_utc_iso, today_in_tz, BUCKET_TIMEZONE,
};
use core_rs::{render_monthly_markdown, FlushSummary};

use crate::config::ServerConfig;
use crate::drive::DriveStorage;
use crate::embedding::{EmbeddingClient, EmbeddingTaskType};
use crate::error::{ServerError, ServerResult};
use crate::repository::CloudRepository;
use crate::service::backup::{export_backup_jsonl_gz, is_backup_due};

/// Maximum dirty months rendered in a single `/internal/flush` tick so bulk restores
/// complete smoothly across ticks without hitting Cloud Run's 120s timeout.
const MAX_DIRTY_MONTHS_PER_FLUSH: usize = 15;
/// Maximum pending memos embedded in a single `/internal/flush` tick.
const MAX_EMBEDDINGS_PER_FLUSH: u32 = 40;
const FLUSH_EMBED_CONCURRENCY: usize = 4;
const FLUSH_EMBED_BUDGET: StdDuration = StdDuration::from_secs(35);
/// Share (percent) of `DAILY_EMBEDDING_LIMIT` the scheduled backfill may spend. The remainder
/// stays reserved for `/embed/query` searches and inline push/webhook embeddings, so a large
/// historical backlog never disables semantic search for the rest of the day.
const FLUSH_QUOTA_SHARE_PERCENT: u64 = 80;
/// Permanent (HTTP 400-class) embedding rejections tolerated per memo content before the memo
/// leaves the pending queue, so a poison memo cannot fail, alert and burn quota forever.
pub const MAX_EMBED_ATTEMPTS: u32 = 3;
/// Consecutive failures within one tick that abort the remaining backfill and raise an alert.
const MAX_CONSECUTIVE_EMBED_FAILURES: usize = 3;

/// Daily quota ceiling applied to `/internal/flush` backfill (80% of the configured limit).
pub fn backfill_quota_limit(daily_limit: u64) -> u64 {
    daily_limit.saturating_mul(FLUSH_QUOTA_SHARE_PERCENT) / 100
}

/// Execute all idempotent scheduled background jobs for `/internal/flush` (Section 3.3.1, 3.3.3, 5):
/// 1. Convert expired trash memos (`deleted_at <= now - 30d`) to permanent tombstones.
/// 2. Asynchronously delete Drive files for soft-deleted/purged attachments and backfill `drive_deleted_at`.
/// 3. Rewrite dirty monthly Markdown mirror files (`CoolDogFlomo/Memos/YYYY/YYYY-MM.md`) in place.
/// 4. Perform weekly streaming full backup (`CoolDogFlomo/Backups/YYYY-MM-DD.jsonl.gz`, excluding vectors)
///    and prune old backups beyond retention policy.
/// 5. Clean expired webhook `idempotency_keys` (> 7 days old).
pub async fn run_flush(
    repo: &dyn CloudRepository,
    drive: &dyn DriveStorage,
    embedding: &dyn EmbeddingClient,
    config: &ServerConfig,
    force_backup: bool,
) -> ServerResult<FlushSummary> {
    let mut summary = FlushSummary::default();
    let now_iso = now_utc_iso();

    // 1. Purge expired trash (> trash_retention_days, default 30d)
    let trash_cutoff = format_utc_iso(Utc::now() - Duration::days(config.trash_retention_days));
    match repo.list_expired_trash(&trash_cutoff, 100).await {
        Ok(expired_ids) => {
            for memo_id in expired_ids {
                match repo.purge_memo_server(&memo_id, &now_iso).await {
                    Ok(()) => summary.purged_trash += 1,
                    Err(e) => summary
                        .errors
                        .push(format!("purge_memo({memo_id}) failed: {e}")),
                }
            }
        }
        Err(e) => summary
            .errors
            .push(format!("list_expired_trash failed: {e}")),
    }

    // 2. Async Drive deletion for deleted attachments
    match repo.list_pending_drive_attachment_deletions(100).await {
        Ok(pending_atts) => {
            for att in pending_atts {
                let mut ok = true;
                if let Some(ref fid) = att.remote.drive_file_id {
                    if let Err(e) = drive.delete_file(fid).await {
                        summary.errors.push(format!(
                            "delete Drive original {} ({fid}) failed: {e}",
                            att.remote.id
                        ));
                        ok = false;
                    }
                }
                if let Some(ref tid) = att.remote.thumb_drive_file_id {
                    if let Err(e) = drive.delete_file(tid).await {
                        summary.errors.push(format!(
                            "delete Drive thumb {} ({tid}) failed: {e}",
                            att.remote.id
                        ));
                        ok = false;
                    }
                }
                if ok {
                    if let Err(e) = repo
                        .mark_attachment_drive_deleted(&att.remote.id, &now_iso)
                        .await
                    {
                        summary.errors.push(format!(
                            "mark_attachment_drive_deleted({}) failed: {e}",
                            att.remote.id
                        ));
                    } else {
                        summary.deleted_drive_attachments += 1;
                    }
                }
            }
        }
        Err(e) => summary
            .errors
            .push(format!("list_pending_drive_attachment_deletions failed: {e}")),
    }

    // 3. Rewrite dirty monthly Markdown mirror files (always bucketed in Pacific/Auckland)
    let tz = BUCKET_TIMEZONE;
    match repo.list_dirty_months().await {
        Ok(dirty_months) => {
            for dm in dirty_months.into_iter().take(MAX_DIRTY_MONTHS_PER_FLUSH) {
                match rewrite_monthly_mirror(repo, drive, config, &dm, tz).await {
                    Ok(()) => summary.rendered_months.push(dm.month),
                    Err(e) => summary
                        .errors
                        .push(format!("rewrite_monthly_mirror({}) failed: {e}", dm.month)),
                }
            }
        }
        Err(e) => summary
            .errors
            .push(format!("list_dirty_months failed: {e}")),
    }

    // 4. Weekly streaming full backup (excluding `embedding`)
    match repo.get_system_state().await {
        Ok(sys_state) => {
            if force_backup || is_backup_due(sys_state.last_backup_at.as_deref(), &now_iso) {
                match run_weekly_backup(repo, drive, config, tz, &now_iso).await {
                    Ok((backup_name, pruned, prune_errors)) => {
                        summary.backup_created = Some(backup_name);
                        summary.pruned_backups = pruned;
                        summary.errors.extend(prune_errors);
                    }
                    Err(e) => summary.errors.push(format!("weekly_backup failed: {e}")),
                }
            }
        }
        Err(e) => summary
            .errors
            .push(format!("get_system_state failed: {e}")),
    }

    // 5. Cleanup expired webhook idempotency keys (> 7 days)
    let idem_cutoff = format_utc_iso(Utc::now() - Duration::days(7));
    match repo.cleanup_expired_idempotency_keys(&idem_cutoff).await {
        Ok(n) => summary.cleaned_idempotency_keys = n,
        Err(e) => summary
            .errors
            .push(format!("cleanup_expired_idempotency_keys failed: {e}")),
    }

    // 6. Backfill 256-byte quantized embeddings for pending active memos (max 40, concurrency 4,
    //    35s budget, protected by daily quota fuse). Quota exhaustion is NOT an error.
    if embedding.is_enabled() {
        backfill_embeddings(repo, embedding, config, &mut summary).await;
    }

    Ok(summary)
}

async fn backfill_embeddings(
    repo: &dyn CloudRepository,
    embedding: &dyn EmbeddingClient,
    config: &ServerConfig,
    summary: &mut FlushSummary,
) {
    let pending = match repo
        .list_embedding_pending_memos(MAX_EMBEDDINGS_PER_FLUSH)
        .await
    {
        Ok(list) => list,
        Err(e) => {
            summary
                .errors
                .push(format!("list_embedding_pending_memos failed: {e}"));
            return;
        }
    };
    if pending.is_empty() {
        return;
    }

    let today_nz = today_in_tz(BUCKET_TIMEZONE).format("%Y-%m-%d").to_string();
    let backfill_limit = backfill_quota_limit(config.daily_embedding_limit);
    let deadline = Instant::now() + FLUSH_EMBED_BUDGET;
    let quota_reached = Arc::new(AtomicBool::new(false));
    let consecutive_errors = Arc::new(AtomicUsize::new(0));
    let generated = Arc::new(AtomicUsize::new(0));
    let errors = Arc::new(tokio::sync::Mutex::new(Vec::<String>::new()));

    // Process pending memos in concurrent chunks of 4, respecting the 35s budget & daily quota fuse.
    // Reserve quota ONCE per chunk before fanning out to avoid Firestore contention on system_state/global.
    for chunk in pending.chunks(FLUSH_EMBED_CONCURRENCY) {
        if quota_reached.load(Ordering::SeqCst)
            || consecutive_errors.load(Ordering::SeqCst) >= MAX_CONSECUTIVE_EMBED_FAILURES
            || Instant::now() >= deadline
        {
            break;
        }

        let desired = chunk.len();
        let allowed_count = match repo
            .try_consume_embedding_quota(&today_nz, desired as u64, backfill_limit)
            .await
        {
            Ok(true) => desired,
            Ok(false) => {
                // Near the exact daily boundary: grab whatever single slots remain, then mark quota reached.
                let mut grabbed = 0usize;
                for _ in 0..desired {
                    match repo
                        .try_consume_embedding_quota(&today_nz, 1, backfill_limit)
                        .await
                    {
                        Ok(true) => grabbed += 1,
                        Ok(false) => break,
                        Err(e) => {
                            consecutive_errors.fetch_add(1, Ordering::SeqCst);
                            errors
                                .lock()
                                .await
                                .push(format!("try_consume_embedding_quota failed: {e}"));
                            break;
                        }
                    }
                }
                quota_reached.store(true, Ordering::SeqCst);
                grabbed
            }
            Err(e) => {
                consecutive_errors.fetch_add(1, Ordering::SeqCst);
                errors
                    .lock()
                    .await
                    .push(format!("try_consume_embedding_quota failed: {e}"));
                continue;
            }
        };

        if allowed_count == 0 {
            break;
        }

        let make_fut = |memo: crate::repository::CloudMemo| {
            let err_streak = Arc::clone(&consecutive_errors);
            let gen_counter = Arc::clone(&generated);
            let err_list = Arc::clone(&errors);
            async move {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return;
                }

                let embed_res = tokio::time::timeout(
                    remaining,
                    embedding.embed_one(&memo.remote.content, EmbeddingTaskType::RetrievalDocument),
                )
                .await;

                match embed_res {
                    Ok(Ok(vec_bytes)) => {
                        err_streak.store(0, Ordering::SeqCst);
                        let b64 = encode_embedding_b64(&vec_bytes);
                        match repo
                            .save_memo_embedding_if_hash_matches(
                                &memo.remote.id,
                                &memo.remote.content_hash,
                                &b64,
                            )
                            .await
                        {
                            Ok(true) => {
                                gen_counter.fetch_add(1, Ordering::SeqCst);
                            }
                            Ok(false) => {}
                            Err(e) => {
                                err_list.lock().await.push(format!(
                                    "save_memo_embedding({}) failed: {e}",
                                    memo.remote.id
                                ));
                            }
                        }
                    }
                    Ok(Err(ServerError::BadRequest(msg))) => {
                        // Vertex rejected this exact input: retrying the same content cannot
                        // succeed, so count it against the memo instead of alerting every tick.
                        err_streak.fetch_add(1, Ordering::SeqCst);
                        match repo
                            .record_embedding_failure(
                                &memo.remote.id,
                                &memo.remote.content_hash,
                                MAX_EMBED_ATTEMPTS,
                            )
                            .await
                        {
                            Ok(gave_up) => tracing::warn!(
                                memo_id = %memo.remote.id,
                                error = %msg,
                                gave_up,
                                "embedding input rejected by Vertex AI"
                            ),
                            Err(e) => err_list.lock().await.push(format!(
                                "record_embedding_failure({}) failed: {e}",
                                memo.remote.id
                            )),
                        }
                    }
                    Ok(Err(e)) => {
                        err_streak.fetch_add(1, Ordering::SeqCst);
                        err_list.lock().await.push(format!(
                            "embed_one({}) failed: {e}",
                            memo.remote.id
                        ));
                    }
                    Err(_) => {
                        // Hit flush time budget; remaining memos will be picked up next tick.
                    }
                }
            }
        };

        let mut iter = chunk[..allowed_count].iter().cloned().map(make_fut);
        match (iter.next(), iter.next(), iter.next(), iter.next()) {
            (Some(a), Some(b), Some(c), Some(d)) => {
                let _ = tokio::join!(a, b, c, d);
            }
            (Some(a), Some(b), Some(c), None) => {
                let _ = tokio::join!(a, b, c);
            }
            (Some(a), Some(b), None, None) => {
                let _ = tokio::join!(a, b);
            }
            (Some(a), None, None, None) => {
                a.await;
            }
            _ => {}
        }
    }

    let streak = consecutive_errors.load(Ordering::SeqCst);
    if streak >= MAX_CONSECUTIVE_EMBED_FAILURES {
        errors.lock().await.push(format!(
            "embedding backfill aborted after {streak} consecutive failures"
        ));
    }

    summary.embeddings_generated = generated.load(Ordering::SeqCst) as u32;
    summary.embedding_quota_reached = quota_reached.load(Ordering::SeqCst);
    let mut errs = errors.lock().await;
    summary.errors.append(&mut errs);
}

async fn rewrite_monthly_mirror(
    repo: &dyn CloudRepository,
    drive: &dyn DriveStorage,
    config: &ServerConfig,
    dm: &crate::repository::DriveMonthState,
    tz: chrono_tz::Tz,
) -> ServerResult<()> {
    let (start_utc, end_utc) = local_month_utc_bounds(&dm.month, tz)?;
    let memos = repo.list_active_memos_in_range(&start_utc, &end_utc).await?;

    // Collect all attachment IDs and referenced/annotation memo IDs needed to render this month
    let mut att_ids: Vec<String> = Vec::new();
    let mut att_seen = HashSet::new();
    let mut ref_ids: Vec<String> = Vec::new();
    let mut ref_seen = HashSet::new();

    for m in &memos {
        for aid in &m.attachment_ids {
            if att_seen.insert(aid.clone()) {
                att_ids.push(aid.clone());
            }
        }
        if let Some(ref parent) = m.annotation_of {
            if ref_seen.insert(parent.clone()) {
                ref_ids.push(parent.clone());
            }
        }
        for rid in &m.referenced_ids {
            if ref_seen.insert(rid.clone()) {
                ref_ids.push(rid.clone());
            }
        }
    }

    let attachments = repo.get_attachments_by_ids(&att_ids).await?;
    let ref_previews = repo.get_memo_previews_by_ids(&ref_ids).await?;
    let markdown = render_monthly_markdown(&dm.month, &memos, &attachments, &ref_previews, tz);

    let year = dm.month.split('-').next().unwrap_or("2026");
    let folder_id = drive
        .ensure_folder_path(repo, &[&config.drive_root_folder, "Memos", year])
        .await?;

    let file_name = format!("{}.md", dm.month);
    // Avoid creating duplicate YYYY-MM.md files if a previous flush uploaded the file but failed
    // before persisting `drive_file_id` in Firestore.
    let existing_file_id = match dm.drive_file_id.clone() {
        Some(id) => Some(id),
        None => drive.find_file_in_folder(&folder_id, &file_name).await?,
    };
    let drive_file_id = drive
        .upload_or_update_file(
            &folder_id,
            &file_name,
            existing_file_id.as_deref(),
            "text/markdown; charset=utf-8",
            markdown.into_bytes(),
        )
        .await?;

    repo.clear_month_dirty(&dm.month, dm.dirty_since.as_deref(), &drive_file_id)
        .await?;
    Ok(())
}

async fn run_weekly_backup(
    repo: &dyn CloudRepository,
    drive: &dyn DriveStorage,
    config: &ServerConfig,
    tz: chrono_tz::Tz,
    now_iso: &str,
) -> ServerResult<(String, u32, Vec<String>)> {
    let gz_bytes = export_backup_jsonl_gz(repo).await?;
    let folder_id = drive
        .ensure_folder_path(repo, &[&config.drive_root_folder, "Backups"])
        .await?;

    let today_str = today_in_tz(tz).format("%Y-%m-%d").to_string();
    let file_name = format!("{today_str}.jsonl.gz");

    // List existing backup files once to find today's file (idempotent update) AND prune old ones.
    let mut existing_files = drive.list_files_in_folder(&folder_id).await?;
    let existing_today_id = existing_files
        .iter()
        .find(|f| f.name == file_name)
        .map(|f| f.id.clone());

    let uploaded_id = drive
        .upload_or_update_file(
            &folder_id,
            &file_name,
            existing_today_id.as_deref(),
            "application/gzip",
            gz_bytes,
        )
        .await?;

    repo.set_last_backup_at(now_iso).await?;

    if existing_today_id.is_none() {
        existing_files.push(crate::drive::DriveFileMeta {
            id: uploaded_id,
            name: file_name.clone(),
            mime_type: "application/gzip".to_string(),
            modified_time: Some(now_iso.to_string()),
        });
    }

    // Sort backup filenames descending (YYYY-MM-DD.jsonl.gz) and prune beyond retention policy.
    let mut all_backups: Vec<_> = existing_files
        .into_iter()
        .filter(|f| f.name.ends_with(".jsonl.gz"))
        .collect();
    all_backups.sort_by(|a, b| b.name.cmp(&a.name));

    let mut pruned = 0u32;
    let mut prune_errors = Vec::new();
    if all_backups.len() > config.backup_retention_count {
        for old in &all_backups[config.backup_retention_count..] {
            match drive.delete_file(&old.id).await {
                Ok(()) => pruned += 1,
                Err(e) => prune_errors.push(format!("prune backup {} failed: {e}", old.name)),
            }
        }
    }

    Ok((file_name, pruned, prune_errors))
}
