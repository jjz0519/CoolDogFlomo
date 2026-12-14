use std::fmt;

use serde::Deserialize;

use crate::error::{ServerError, ServerResult};

/// Single merged JSON Secret stored in GCP Secret Manager (Section 6.2).
/// Mounted into Cloud Run as `COOLDOG_SECRET_JSON` (or fetched via `GCP_SECRET_RESOURCE`),
/// with individual environment variable overrides for local development.
#[derive(Clone, Default, Deserialize)]
pub struct SecretBundle {
    #[serde(default)]
    pub master_api_token: String,
    #[serde(default)]
    pub mcp_token: String,
    #[serde(default)]
    pub webhook_token: String,
    #[serde(default)]
    pub drive_client_id: String,
    #[serde(default)]
    pub drive_client_secret: String,
    #[serde(default)]
    pub drive_refresh_token: String,
    #[serde(default)]
    pub drive_root_folder: Option<String>,
    #[serde(default)]
    pub scheduler_service_account: Option<String>,
    #[serde(default)]
    pub scheduler_audience: Option<String>,
}

impl fmt::Debug for SecretBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SecretBundle")
            .field("master_api_token", &redact(&self.master_api_token))
            .field("mcp_token", &redact(&self.mcp_token))
            .field("webhook_token", &redact(&self.webhook_token))
            .field("drive_client_id", &redact(&self.drive_client_id))
            .field("drive_client_secret", &redact(&self.drive_client_secret))
            .field("drive_refresh_token", &redact(&self.drive_refresh_token))
            .field("drive_root_folder", &self.drive_root_folder)
            .field("scheduler_service_account", &self.scheduler_service_account)
            .field("scheduler_audience", &self.scheduler_audience)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageBackend {
    Firestore,
    Memory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmbeddingBackend {
    Vertex,
    Mock,
    Disabled,
}

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub port: u16,
    pub storage_backend: StorageBackend,
    pub gcp_project_id: String,
    pub firestore_database: String,
    pub drive_root_folder: String,
    pub backup_retention_count: usize,
    pub trash_retention_days: i64,
    pub allow_unauthenticated_flush: bool,
    pub vertex_ai_location: String,
    pub vertex_ai_embedding_model: String,
    pub daily_embedding_limit: u64,
    pub embedding_backend: EmbeddingBackend,
    pub secrets: SecretBundle,
}

impl ServerConfig {
    /// Load configuration from `COOLDOG_SECRET_JSON` (or `GCP_SECRET_RESOURCE` via Secret Manager),
    /// overlaid with standard environment variables.
    pub async fn from_env() -> ServerResult<Self> {
        let mut secrets = if let Ok(raw_json) = std::env::var("COOLDOG_SECRET_JSON") {
            if !raw_json.trim().is_empty() {
                serde_json::from_str::<SecretBundle>(&raw_json).map_err(|e| {
                    ServerError::Internal(format!("invalid COOLDOG_SECRET_JSON: {e}"))
                })?
            } else {
                SecretBundle::default()
            }
        } else if let Ok(secret_resource) = std::env::var("GCP_SECRET_RESOURCE") {
            let trimmed = secret_resource.trim();
            if !trimmed.is_empty() {
                let provider = crate::gcp_auth::GcpAccessTokenProvider::new();
                let payload =
                    crate::gcp_auth::fetch_secret_manager_payload(trimmed, &provider).await?;
                serde_json::from_str::<SecretBundle>(&payload).map_err(|e| {
                    ServerError::Internal(format!("invalid Secret Manager JSON payload: {e}"))
                })?
            } else {
                SecretBundle::default()
            }
        } else {
            SecretBundle::default()
        };

        // Individual env overrides (convenient for local dev / tests)
        overlay_env(&mut secrets.master_api_token, "MASTER_API_TOKEN");
        overlay_env(&mut secrets.mcp_token, "MCP_TOKEN");
        overlay_env(&mut secrets.webhook_token, "WEBHOOK_TOKEN");
        overlay_env(&mut secrets.drive_client_id, "DRIVE_CLIENT_ID");
        overlay_env(&mut secrets.drive_client_secret, "DRIVE_CLIENT_SECRET");
        overlay_env(&mut secrets.drive_refresh_token, "DRIVE_REFRESH_TOKEN");

        if let Ok(v) = std::env::var("SCHEDULER_SERVICE_ACCOUNT") {
            if !v.trim().is_empty() {
                secrets.scheduler_service_account = Some(v.trim().to_string());
            }
        }
        if let Ok(v) = std::env::var("SCHEDULER_AUDIENCE") {
            if !v.trim().is_empty() {
                secrets.scheduler_audience = Some(v.trim().to_string());
            }
        }

        // Normalize blank optional secret strings to None so "" never passes is_some() checks.
        secrets.drive_root_folder = normalize_opt_string(secrets.drive_root_folder);
        secrets.scheduler_service_account = normalize_opt_string(secrets.scheduler_service_account);
        secrets.scheduler_audience = normalize_opt_string(secrets.scheduler_audience);

        let port = std::env::var("PORT")
            .ok()
            .and_then(|s| s.parse::<u16>().ok())
            .unwrap_or(8080);

        let raw_backend = std::env::var("STORAGE_BACKEND")
            .unwrap_or_else(|_| "firestore".to_string());
        let storage_backend = match raw_backend.trim().to_ascii_lowercase().as_str() {
            "memory" | "mem" => StorageBackend::Memory,
            "firestore" | "" => StorageBackend::Firestore,
            other => {
                return Err(ServerError::Internal(format!(
                    "unsupported STORAGE_BACKEND '{other}'; expected 'firestore' or 'memory'"
                )));
            }
        };

        let gcp_project_id = std::env::var("GCP_PROJECT_ID")
            .or_else(|_| std::env::var("GOOGLE_CLOUD_PROJECT"))
            .unwrap_or_default();

        let firestore_database = std::env::var("FIRESTORE_DATABASE")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "(default)".to_string());

        let drive_root_folder = std::env::var("DRIVE_ROOT_FOLDER")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| secrets.drive_root_folder.clone())
            .unwrap_or_else(|| "CoolDogFlomo".to_string());

        let backup_retention_count = std::env::var("BACKUP_RETENTION_COUNT")
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(12)
            .max(1);

        let trash_retention_days = std::env::var("TRASH_RETENTION_DAYS")
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(30)
            .max(1);

        let allow_unauthenticated_flush = std::env::var("ALLOW_UNAUTHENTICATED_FLUSH")
            .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
            .unwrap_or(false);

        let vertex_ai_location = std::env::var("VERTEX_AI_LOCATION")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "us-central1".to_string());

        let vertex_ai_embedding_model = std::env::var("VERTEX_AI_EMBEDDING_MODEL")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "gemini-embedding-001".to_string());

        let daily_embedding_limit = std::env::var("DAILY_EMBEDDING_LIMIT")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(2000);

        let embedding_backend = match std::env::var("EMBEDDING_BACKEND")
            .ok()
            .map(|s| s.trim().to_ascii_lowercase())
            .as_deref()
        {
            Some("vertex") => EmbeddingBackend::Vertex,
            Some("mock") => EmbeddingBackend::Mock,
            Some("disabled") | Some("none") | Some("off") => EmbeddingBackend::Disabled,
            None | Some("") => match storage_backend {
                StorageBackend::Firestore => EmbeddingBackend::Vertex,
                StorageBackend::Memory => EmbeddingBackend::Mock,
            },
            Some(other) => {
                return Err(ServerError::Internal(format!(
                    "unsupported EMBEDDING_BACKEND '{other}'; expected 'vertex', 'mock', or 'disabled'"
                )));
            }
        };

        Ok(Self {
            port,
            storage_backend,
            gcp_project_id,
            firestore_database,
            drive_root_folder,
            backup_retention_count,
            trash_retention_days,
            allow_unauthenticated_flush,
            vertex_ai_location,
            vertex_ai_embedding_model,
            daily_embedding_limit,
            embedding_backend,
            secrets,
        })
    }

    pub fn has_drive_credentials(&self) -> bool {
        !self.secrets.drive_client_id.trim().is_empty()
            && !self.secrets.drive_client_secret.trim().is_empty()
            && !self.secrets.drive_refresh_token.trim().is_empty()
    }
}

fn overlay_env(target: &mut String, key: &str) {
    if let Ok(v) = std::env::var(key) {
        if !v.trim().is_empty() {
            *target = v.trim().to_string();
        }
    }
}

fn normalize_opt_string(v: Option<String>) -> Option<String> {
    v.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

fn redact(s: &str) -> &'static str {
    if s.is_empty() {
        "<empty>"
    } else {
        "<redacted>"
    }
}
