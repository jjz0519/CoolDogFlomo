pub mod auth;
pub mod config;
pub mod drive;
pub mod error;
pub mod gcp_auth;
pub mod repository;
pub mod routes;
pub mod service;

use std::sync::Arc;

use crate::auth::OidcVerifier;
use crate::config::{ServerConfig, StorageBackend};
use crate::drive::google::GoogleDriveStorage;
use crate::drive::memory::MemoryDriveStorage;
use crate::drive::DriveStorage;
use crate::error::{ServerError, ServerResult};
use crate::gcp_auth::GcpAccessTokenProvider;
use crate::repository::firestore::FirestoreRepository;
use crate::repository::memory::MemoryRepository;
use crate::repository::CloudRepository;
use crate::routes::AppState;

/// Construct `AppState` from `ServerConfig` (wiring Firestore + Google Drive in production,
/// or in-memory backends when `STORAGE_BACKEND=memory`).
pub fn build_app_state(config: ServerConfig) -> ServerResult<AppState> {
    let config = Arc::new(config);
    let (repo, drive): (Arc<dyn CloudRepository>, Arc<dyn DriveStorage>) =
        match config.storage_backend {
            StorageBackend::Memory => (
                Arc::new(MemoryRepository::new()),
                Arc::new(MemoryDriveStorage::new()),
            ),
            StorageBackend::Firestore => {
                if config.allow_unauthenticated_flush {
                    return Err(ServerError::Internal(
                        "ALLOW_UNAUTHENTICATED_FLUSH=true is forbidden when STORAGE_BACKEND=firestore".into(),
                    ));
                }
                let token_provider = GcpAccessTokenProvider::new();
                let fs = FirestoreRepository::new(
                    &config.gcp_project_id,
                    &config.firestore_database,
                    token_provider,
                )?;
                // No silent in-memory fallback here: uploads would "succeed" and vanish when the
                // instance is recycled.
                if !config.has_drive_credentials() {
                    return Err(ServerError::Internal(
                        "Google Drive OAuth2 credentials (drive_client_id / drive_client_secret / drive_refresh_token) are required when STORAGE_BACKEND=firestore".into(),
                    ));
                }
                let drive: Arc<dyn DriveStorage> = Arc::new(GoogleDriveStorage::new(
                    config.secrets.drive_client_id.clone(),
                    config.secrets.drive_client_secret.clone(),
                    config.secrets.drive_refresh_token.clone(),
                )?);
                (Arc::new(fs), drive)
            }
        };

    Ok(AppState {
        config,
        repo,
        drive,
        oidc: OidcVerifier::new(),
    })
}
