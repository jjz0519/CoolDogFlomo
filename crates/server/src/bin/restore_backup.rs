use std::fs::File;
use std::io::Cursor;

use cooldog_server::config::ServerConfig;
use cooldog_server::drive::google::GoogleDriveStorage;
use cooldog_server::drive::DriveStorage;
use cooldog_server::gcp_auth::GcpAccessTokenProvider;
use cooldog_server::repository::firestore::FirestoreRepository;
use cooldog_server::service::backup::restore_backup_jsonl_gz;

/// Restore a CoolDogFlomo weekly `.jsonl.gz` backup into Firestore (DESIGN.md Section 3.3.3 & 8.2).
/// Active memos are automatically marked `embedding_pending = true` and all historical months are marked `dirty = true`.
///
/// Usage:
///   # From a local backup file:
///   GCP_PROJECT_ID=... cargo run -p cooldog-server --bin restore-backup -- path/to/2026-12-12.jsonl.gz
///
///   # Directly from Google Drive CoolDogFlomo/Backups/:
///   GCP_PROJECT_ID=... COOLDOG_SECRET_JSON=... cargo run -p cooldog-server --bin restore-backup -- --from-drive 2026-12-12.jsonl.gz
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() || args.iter().any(|a| a == "-h" || a == "--help") {
        eprintln!("Usage:");
        eprintln!("  restore-backup <local-file.jsonl.gz>");
        eprintln!("  restore-backup --from-drive <YYYY-MM-DD.jsonl.gz>");
        std::process::exit(if args.is_empty() { 2 } else { 0 });
    }

    let config = ServerConfig::from_env().await?;
    let provider = GcpAccessTokenProvider::new();
    let repo = FirestoreRepository::new(
        &config.gcp_project_id,
        &config.firestore_database,
        provider,
    )?;

    let stats = if args[0] == "--from-drive" {
        let filename = args.get(1).ok_or("missing backup filename after --from-drive")?;
        let drive = GoogleDriveStorage::new(
            config.secrets.drive_client_id.clone(),
            config.secrets.drive_client_secret.clone(),
            config.secrets.drive_refresh_token.clone(),
        )?;
        let folder_id = drive
            .ensure_folder_path(&repo, &[&config.drive_root_folder, "Backups"])
            .await?;
        let files = drive.list_files_in_folder(&folder_id).await?;
        let target = files
            .into_iter()
            .find(|f| f.name == *filename)
            .ok_or_else(|| format!("backup '{filename}' not found in Drive Backups folder"))?;
        println!("Downloading {} ({}) from Google Drive...", target.name, target.id);
        let (_, bytes) = drive.download_file(&target.id).await?;
        restore_backup_jsonl_gz(&repo, Cursor::new(bytes)).await?
    } else {
        let path = &args[0];
        println!("Restoring backup from local file: {path}");
        let file = File::open(path)?;
        restore_backup_jsonl_gz(&repo, file).await?
    };

    println!(
        "Restore complete!\n  memos: {}\n  attachments: {}\n  tags: {}\n  settings: {}\n  dirty_months_marked: {}",
        stats.memos_restored,
        stats.attachments_restored,
        stats.tags_restored,
        stats.settings_restored,
        stats.dirty_months_marked,
    );
    println!("Note: Active memos have been flagged embedding_pending=true; run /internal/flush to regenerate monthly Drive .md mirrors.");
    Ok(())
}
