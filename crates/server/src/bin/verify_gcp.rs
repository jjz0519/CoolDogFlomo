use cooldog_server::config::ServerConfig;
use cooldog_server::drive::google::GoogleDriveStorage;
use cooldog_server::gcp_auth::GcpAccessTokenProvider;
use cooldog_server::repository::firestore::FirestoreRepository;

/// Minimal verification binary for Rust -> Firestore REST v1 and Google Drive REST v3
/// (DESIGN.md Section 3.3.1 & 8.2).
///
/// Usage:
///   GCP_PROJECT_ID=... DRIVE_CLIENT_ID=... DRIVE_CLIENT_SECRET=... DRIVE_REFRESH_TOKEN=... \
///   cargo run -p cooldog-server --bin verify-gcp
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = ServerConfig::from_env().await?;
    let mut ran_any = false;

    if !config.gcp_project_id.trim().is_empty() {
        ran_any = true;
        println!(
            "[1/2] Verifying Firestore REST v1 (project={}, database={})...",
            config.gcp_project_id, config.firestore_database
        );
        let provider = GcpAccessTokenProvider::new();
        let fs = FirestoreRepository::new(
            &config.gcp_project_id,
            &config.firestore_database,
            provider,
        )?;
        let commit_time = fs.smoke_test_connection().await?;
        println!("  OK! Firestore write/read/REQUEST_TIME/delete succeeded (commitTime={commit_time})");
    } else {
        println!("[1/2] Skipping Firestore check (set GCP_PROJECT_ID to enable).");
    }

    if config.has_drive_credentials() {
        ran_any = true;
        println!(
            "[2/2] Verifying Google Drive REST v3 (root_folder={})...",
            config.drive_root_folder
        );
        let drive = GoogleDriveStorage::new(
            config.secrets.drive_client_id.clone(),
            config.secrets.drive_client_secret.clone(),
            config.secrets.drive_refresh_token.clone(),
        )?;
        let root_id = drive
            .smoke_test_connection(&config.drive_root_folder)
            .await?;
        println!(
            "  OK! Drive OAuth refresh + folder + multipart upload + in-place media update + download + delete succeeded (root_folder_id={root_id})"
        );
    } else {
        println!(
            "[2/2] Skipping Google Drive check (set DRIVE_CLIENT_ID, DRIVE_CLIENT_SECRET, DRIVE_REFRESH_TOKEN or COOLDOG_SECRET_JSON)."
        );
    }

    if !ran_any {
        eprintln!(
            "No live GCP/Drive credentials provided. Set GCP_PROJECT_ID and/or DRIVE_* env vars and retry."
        );
        std::process::exit(2);
    }

    println!("All requested live GCP/Drive REST API verifications passed.");
    Ok(())
}
