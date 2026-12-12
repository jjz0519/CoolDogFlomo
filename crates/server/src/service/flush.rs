use std::collections::HashSet;

use chrono::{Duration, Utc};
use core_rs::time::{
    format_utc_iso, local_month_utc_bounds, now_utc_iso, today_in_tz, BUCKET_TIMEZONE,
};
use core_rs::{render_monthly_markdown, FlushSummary};

use crate::config::ServerConfig;
use crate::drive::DriveStorage;
use crate::error::ServerResult;
use crate::repository::memory::is_backup_due;
use crate::repository::CloudRepository;
use crate::service::backup::export_backup_jsonl_gz;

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
            for dm in dirty_months {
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
    let sys_state = repo.get_system_state().await?;
    if force_backup || is_backup_due(sys_state.last_backup_at.as_deref(), &now_iso) {
        match run_weekly_backup(repo, drive, config, tz, &now_iso).await {
            Ok((backup_name, pruned)) => {
                summary.backup_created = Some(backup_name);
                summary.pruned_backups = pruned;
            }
            Err(e) => summary.errors.push(format!("weekly_backup failed: {e}")),
        }
    }

    // 5. Cleanup expired webhook idempotency keys (> 7 days)
    let idem_cutoff = format_utc_iso(Utc::now() - Duration::days(7));
    match repo.cleanup_expired_idempotency_keys(&idem_cutoff).await {
        Ok(n) => summary.cleaned_idempotency_keys = n,
        Err(e) => summary
            .errors
            .push(format!("cleanup_expired_idempotency_keys failed: {e}")),
    }

    Ok(summary)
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
    let drive_file_id = drive
        .upload_or_update_file(
            &folder_id,
            &file_name,
            dm.drive_file_id.as_deref(),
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
) -> ServerResult<(String, u32)> {
    let gz_bytes = export_backup_jsonl_gz(repo).await?;
    let folder_id = drive
        .ensure_folder_path(repo, &[&config.drive_root_folder, "Backups"])
        .await?;

    let today_str = today_in_tz(tz).format("%Y-%m-%d").to_string();
    let file_name = format!("{today_str}.jsonl.gz");

    // Check if today's backup file already exists so re-running is idempotent
    let existing_files = drive.list_files_in_folder(&folder_id).await?;
    let existing_today_id = existing_files
        .iter()
        .find(|f| f.name == file_name)
        .map(|f| f.id.as_str());

    let _ = drive
        .upload_or_update_file(
            &folder_id,
            &file_name,
            existing_today_id,
            "application/gzip",
            gz_bytes,
        )
        .await?;

    repo.set_last_backup_at(now_iso).await?;

    // Prune older backups beyond `backup_retention_count`
    let mut pruned = 0u32;
    let all_backups: Vec<_> = drive
        .list_files_in_folder(&folder_id)
        .await?
        .into_iter()
        .filter(|f| f.name.ends_with(".jsonl.gz"))
        .collect();
    if all_backups.len() > config.backup_retention_count {
        for old in &all_backups[config.backup_retention_count..] {
            if drive.delete_file(&old.id).await.is_ok() {
                pruned += 1;
            }
        }
    }

    Ok((file_name, pruned))
}
