use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::HeaderMap;
use jsonwebtoken::{Algorithm, DecodingKey, Validation};
use reqwest::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use tokio::sync::{Mutex, RwLock};

use crate::config::{ServerConfig, StorageBackend};
use crate::error::{ServerError, ServerResult};
use crate::routes::AppState;

const GOOGLE_JWKS_URL: &str = "https://www.googleapis.com/oauth2/v3/certs";
const JWKS_CACHE_TTL: Duration = Duration::from_secs(3600);
/// Minimum cooldown between outbound Google JWKS fetches to prevent unauthenticated
/// unknown-`kid` amplification DoS on `--allow-unauthenticated` Cloud Run endpoints.
const JWKS_MIN_REFRESH_INTERVAL: Duration = Duration::from_secs(60);

type JwksKeyMap = HashMap<String, (String, String)>;

struct CachedJwks {
    fetched_at: Instant,
    keys: JwksKeyMap,
}

/// Constant-time comparison of two secret strings (hashes both with SHA-256 first so even
/// mismatched lengths cannot leak length timing information).
pub fn constant_time_eq(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let da = Sha256::digest(a.as_bytes());
    let db = Sha256::digest(b.as_bytes());
    bool::from(da.ct_eq(&db))
}

pub fn extract_bearer(headers: &HeaderMap) -> ServerResult<&str> {
    let raw = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| ServerError::Unauthorized("missing Authorization header".into()))?;
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))
        .ok_or_else(|| ServerError::Unauthorized("Authorization must use Bearer scheme".into()))?
        .trim();
    if token.is_empty() {
        return Err(ServerError::Unauthorized("empty bearer token".into()));
    }
    Ok(token)
}

pub fn verify_master_token(headers: &HeaderMap, config: &ServerConfig) -> ServerResult<()> {
    let token = extract_bearer(headers)?;
    if config.secrets.master_api_token.is_empty() {
        return Err(ServerError::Internal(
            "MASTER_API_TOKEN is not configured on server".into(),
        ));
    }
    if !constant_time_eq(token, &config.secrets.master_api_token) {
        return Err(ServerError::Unauthorized("invalid master API token".into()));
    }
    Ok(())
}

pub fn verify_webhook_token(headers: &HeaderMap, config: &ServerConfig) -> ServerResult<()> {
    let token = extract_bearer(headers)?;
    if config.secrets.webhook_token.is_empty() {
        return Err(ServerError::Internal(
            "WEBHOOK_TOKEN is not configured on server".into(),
        ));
    }
    if !constant_time_eq(token, &config.secrets.webhook_token) {
        return Err(ServerError::Unauthorized("invalid webhook token".into()));
    }
    Ok(())
}

/// Axum `FromRequestParts` extractor enforcing `MASTER_API_TOKEN` *before* JSON/multipart body parsing.
pub struct MasterAuth;

impl FromRequestParts<AppState> for MasterAuth {
    type Rejection = ServerError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        verify_master_token(&parts.headers, &state.config)?;
        Ok(Self)
    }
}

/// Axum `FromRequestParts` extractor enforcing `WEBHOOK_TOKEN` *before* JSON body parsing.
pub struct WebhookAuth;

impl FromRequestParts<AppState> for WebhookAuth {
    type Rejection = ServerError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        verify_webhook_token(&parts.headers, &state.config)?;
        Ok(Self)
    }
}

/// Verifies Cloud Scheduler Google-signed OIDC JWT tokens for `/internal/flush` (Section 6.2).
#[derive(Clone)]
pub struct OidcVerifier {
    http: Client,
    jwks_cache: Arc<RwLock<Option<CachedJwks>>>,
    refresh_lock: Arc<Mutex<()>>,
}

impl Default for OidcVerifier {
    fn default() -> Self {
        Self::new()
    }
}

impl OidcVerifier {
    pub fn new() -> Self {
        Self {
            http: Client::builder()
                .connect_timeout(Duration::from_secs(5))
                .timeout(Duration::from_secs(10))
                .build()
                .expect("failed to build OIDC client"),
            jwks_cache: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
        }
    }

    pub async fn verify_scheduler_request(
        &self,
        headers: &HeaderMap,
        config: &ServerConfig,
    ) -> ServerResult<()> {
        if config.allow_unauthenticated_flush && config.storage_backend == StorageBackend::Memory {
            return Ok(());
        }
        // Fail closed: any Google account can mint a Google-signed ID token, so the signature alone
        // proves nothing. Only the configured Cloud Scheduler service account may call flush.
        let Some(expected_sa) = config
            .secrets
            .scheduler_service_account
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return Err(ServerError::Internal(
                "scheduler_service_account (SCHEDULER_SERVICE_ACCOUNT) is not configured; refusing /internal/flush".into(),
            ));
        };

        let expected_aud = config
            .secrets
            .scheduler_audience
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        if config.storage_backend == StorageBackend::Firestore && expected_aud.is_none() {
            return Err(ServerError::Internal(
                "scheduler_audience (SCHEDULER_AUDIENCE) is required in Firestore mode; refusing /internal/flush".into(),
            ));
        }

        let token = extract_bearer(headers)?;
        let header = jsonwebtoken::decode_header(token)
            .map_err(|e| ServerError::Unauthorized(format!("invalid OIDC JWT header: {e}")))?;
        let kid = header
            .kid
            .ok_or_else(|| ServerError::Unauthorized("OIDC JWT missing kid".into()))?;

        let (n, e) = self.get_rsa_key(&kid).await?;
        let decoding_key = DecodingKey::from_rsa_components(&n, &e)
            .map_err(|err| ServerError::Upstream(format!("invalid Google JWKS key: {err}")))?;

        let mut validation = Validation::new(Algorithm::RS256);
        validation.set_issuer(&["https://accounts.google.com", "accounts.google.com"]);
        if let Some(aud) = expected_aud {
            validation.set_audience(&[aud]);
        } else {
            validation.validate_aud = false;
        }

        #[derive(Deserialize)]
        struct GoogleOidcClaims {
            #[serde(default)]
            email: Option<String>,
            #[serde(default)]
            email_verified: Option<bool>,
        }

        let decoded = jsonwebtoken::decode::<GoogleOidcClaims>(token, &decoding_key, &validation)
            .map_err(|e| ServerError::Unauthorized(format!("OIDC JWT verification failed: {e}")))?;

        let actual_email = decoded.claims.email.as_deref().unwrap_or("");
        let verified = decoded.claims.email_verified.unwrap_or(false);
        if !verified || !actual_email.eq_ignore_ascii_case(expected_sa) {
            return Err(ServerError::Forbidden(format!(
                "OIDC principal '{actual_email}' is not authorized to invoke /internal/flush"
            )));
        }

        Ok(())
    }

    async fn get_rsa_key(&self, kid: &str) -> ServerResult<(String, String)> {
        // Fast path: valid cache hit, or within cooldown window for an unknown `kid`.
        {
            let guard = self.jwks_cache.read().await;
            if let Some(ref cached) = *guard {
                let elapsed = cached.fetched_at.elapsed();
                if elapsed < JWKS_CACHE_TTL {
                    if let Some(pair) = cached.keys.get(kid) {
                        return Ok(pair.clone());
                    }
                    if elapsed < JWKS_MIN_REFRESH_INTERVAL {
                        return Err(ServerError::Unauthorized(format!(
                            "OIDC key id '{kid}' not found in cached Google JWKS"
                        )));
                    }
                }
            }
        }

        // Single-flight refresh guarded by cooldown to prevent thundering herd & DoS amplification.
        let _refresh_guard = self.refresh_lock.lock().await;
        {
            let guard = self.jwks_cache.read().await;
            if let Some(ref cached) = *guard {
                let elapsed = cached.fetched_at.elapsed();
                if elapsed < JWKS_CACHE_TTL {
                    if let Some(pair) = cached.keys.get(kid) {
                        return Ok(pair.clone());
                    }
                    if elapsed < JWKS_MIN_REFRESH_INTERVAL {
                        return Err(ServerError::Unauthorized(format!(
                            "OIDC key id '{kid}' not found in cached Google JWKS"
                        )));
                    }
                }
            }
        }

        #[derive(Deserialize)]
        struct JwksResp {
            keys: Vec<JwkEntry>,
        }
        #[derive(Deserialize)]
        struct JwkEntry {
            kid: String,
            n: String,
            e: String,
        }

        let resp = self
            .http
            .get(GOOGLE_JWKS_URL)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("failed to fetch Google JWKS: {e}")))?;
        if !resp.status().is_success() {
            return Err(ServerError::Upstream(format!(
                "Google JWKS returned HTTP {}",
                resp.status().as_u16()
            )));
        }
        let jwks: JwksResp = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Google JWKS JSON: {e}")))?;

        let mut map = HashMap::new();
        for k in jwks.keys {
            map.insert(k.kid, (k.n, k.e));
        }
        let pair = map.get(kid).cloned();

        {
            let mut guard = self.jwks_cache.write().await;
            *guard = Some(CachedJwks {
                fetched_at: Instant::now(),
                keys: map,
            });
        }

        pair.ok_or_else(|| {
            ServerError::Unauthorized(format!("OIDC key id '{kid}' not found in Google JWKS"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{EmbeddingBackend, SecretBundle, StorageBackend};

    fn config(
        backend: StorageBackend,
        scheduler_sa: Option<&str>,
        scheduler_aud: Option<&str>,
    ) -> ServerConfig {
        ServerConfig {
            port: 0,
            storage_backend: backend,
            gcp_project_id: String::new(),
            firestore_database: "(default)".into(),
            drive_root_folder: "CoolDogFlomo".into(),
            backup_retention_count: 1,
            trash_retention_days: 30,
            allow_unauthenticated_flush: false,
            vertex_ai_location: "us-central1".into(),
            vertex_ai_embedding_model: "gemini-embedding-001".into(),
            daily_embedding_limit: 2000,
            embedding_backend: EmbeddingBackend::Mock,
            secrets: SecretBundle {
                scheduler_service_account: scheduler_sa.map(String::from),
                scheduler_audience: scheduler_aud.map(String::from),
                ..Default::default()
            },
        }
    }

    #[tokio::test]
    async fn flush_auth_fails_closed_without_scheduler_service_account() {
        let mut headers = HeaderMap::new();
        headers.insert(
            axum::http::header::AUTHORIZATION,
            "Bearer any-google-signed-token".parse().unwrap(),
        );
        let err = OidcVerifier::new()
            .verify_scheduler_request(&headers, &config(StorageBackend::Memory, None, None))
            .await
            .unwrap_err();
        assert!(matches!(err, ServerError::Internal(_)));

        // In Firestore mode, missing scheduler_audience also fails closed.
        let err = OidcVerifier::new()
            .verify_scheduler_request(
                &headers,
                &config(
                    StorageBackend::Firestore,
                    Some("sa@p.iam.gserviceaccount.com"),
                    None,
                ),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ServerError::Internal(_)));

        // With both configured, a non-JWT bearer is rejected before any network call.
        let err = OidcVerifier::new()
            .verify_scheduler_request(
                &headers,
                &config(
                    StorageBackend::Firestore,
                    Some("sa@p.iam.gserviceaccount.com"),
                    Some("https://example.run.app"),
                ),
            )
            .await
            .unwrap_err();
        assert!(matches!(err, ServerError::Unauthorized(_)));
    }
}
