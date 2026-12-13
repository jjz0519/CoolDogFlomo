use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock};

use crate::error::{ServerError, ServerResult};

const METADATA_TOKEN_URL: &str =
    "http://metadata.google.internal/computeMetadata/v1/instance/service-accounts/default/token";
const OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const GCP_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

#[derive(Debug, Clone)]
struct CachedToken {
    access_token: String,
    expires_at: Instant,
}

/// Acquires and caches short-lived GCP OAuth2 access tokens for Firestore & Secret Manager REST calls.
/// Resolution order:
/// 1. `GCP_ACCESS_TOKEN` env override (useful for quick local smoke tests)
/// 2. `GOOGLE_APPLICATION_CREDENTIALS` JSON file (service_account or authorized_user)
/// 3. Default `gcloud` ADC file (`application_default_credentials.json`)
/// 4. Cloud Run / GCE Metadata Server
#[derive(Clone)]
pub struct GcpAccessTokenProvider {
    pub(crate) http: Client,
    cache: Arc<RwLock<Option<CachedToken>>>,
    refresh_lock: Arc<Mutex<()>>,
}

impl Default for GcpAccessTokenProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl GcpAccessTokenProvider {
    pub fn new() -> Self {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("failed to build reqwest client");
        Self {
            http,
            cache: Arc::new(RwLock::new(None)),
            refresh_lock: Arc::new(Mutex::new(())),
        }
    }

    pub async fn invalidate_token(&self) {
        let mut guard = self.cache.write().await;
        *guard = None;
    }

    pub async fn get_token(&self) -> ServerResult<String> {
        if let Ok(override_tok) = std::env::var("GCP_ACCESS_TOKEN") {
            let trimmed = override_tok.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }

        // Fast path: cached token with > 2 minutes remaining
        {
            let guard = self.cache.read().await;
            if let Some(ref tok) = *guard {
                if Instant::now() + Duration::from_secs(120) < tok.expires_at {
                    return Ok(tok.access_token.clone());
                }
            }
        }

        // Single-flight refresh prevents thundering herd on cold start / hourly expiry.
        let _refresh_guard = self.refresh_lock.lock().await;
        {
            let guard = self.cache.read().await;
            if let Some(ref tok) = *guard {
                if Instant::now() + Duration::from_secs(120) < tok.expires_at {
                    return Ok(tok.access_token.clone());
                }
            }
        }

        let fresh = self.fetch_fresh_token().await?;
        let token_str = fresh.access_token.clone();
        {
            let mut guard = self.cache.write().await;
            *guard = Some(fresh);
        }
        Ok(token_str)
    }

    async fn fetch_fresh_token(&self) -> ServerResult<CachedToken> {
        if let Some(cred_path) = resolve_adc_path() {
            if tokio::fs::try_exists(&cred_path).await.unwrap_or(false) {
                let raw = tokio::fs::read_to_string(&cred_path).await.map_err(|e| {
                    ServerError::Upstream(format!("failed to read GCP credentials file: {e}"))
                })?;
                return self.token_from_credentials_json(&raw).await;
            }
        }

        // Fallback to Cloud Run / GCE Metadata Server
        let resp = self
            .http
            .get(METADATA_TOKEN_URL)
            .header("Metadata-Flavor", "Google")
            .send()
            .await
            .map_err(|e| {
                ServerError::Upstream(format!(
                    "failed to query GCP metadata server (and no local ADC found): {e}"
                ))
            })?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "metadata token request failed (HTTP {status}): {body}"
            )));
        }

        let payload: OAuthTokenResponse = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid metadata token JSON: {e}")))?;

        Ok(CachedToken {
            access_token: payload.access_token,
            expires_at: Instant::now() + Duration::from_secs(payload.expires_in.max(60)),
        })
    }

    async fn token_from_credentials_json(&self, raw: &str) -> ServerResult<CachedToken> {
        let val: serde_json::Value = serde_json::from_str(raw).map_err(|e| {
            ServerError::Upstream(format!("invalid GCP credentials JSON: {e}"))
        })?;
        let cred_type = val.get("type").and_then(|v| v.as_str()).unwrap_or("");

        match cred_type {
            "service_account" => {
                let sa: ServiceAccountFile = serde_json::from_value(val).map_err(|e| {
                    ServerError::Upstream(format!("invalid service account JSON: {e}"))
                })?;
                self.exchange_service_account_jwt(&sa).await
            }
            "authorized_user" => {
                let au: AuthorizedUserFile = serde_json::from_value(val).map_err(|e| {
                    ServerError::Upstream(format!("invalid authorized user JSON: {e}"))
                })?;
                self.exchange_refresh_token(
                    &au.client_id,
                    &au.client_secret,
                    &au.refresh_token,
                )
                .await
            }
            other => Err(ServerError::Upstream(format!(
                "unsupported GCP credentials type '{other}'"
            ))),
        }
    }

    async fn exchange_service_account_jwt(
        &self,
        sa: &ServiceAccountFile,
    ) -> ServerResult<CachedToken> {
        let now = chrono::Utc::now().timestamp();
        let token_uri = sa
            .token_uri
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(OAUTH_TOKEN_URL);

        #[derive(Serialize)]
        struct SaClaims<'a> {
            iss: &'a str,
            scope: &'a str,
            aud: &'a str,
            iat: i64,
            exp: i64,
        }

        let claims = SaClaims {
            iss: &sa.client_email,
            scope: GCP_SCOPE,
            aud: token_uri,
            iat: now,
            exp: now + 3600,
        };

        let key = EncodingKey::from_rsa_pem(sa.private_key.as_bytes()).map_err(|e| {
            ServerError::Upstream(format!("invalid service account RSA private key: {e}"))
        })?;

        let assertion = jsonwebtoken::encode(&Header::new(Algorithm::RS256), &claims, &key)
            .map_err(|e| ServerError::Upstream(format!("failed to sign SA JWT: {e}")))?;

        let resp = self
            .http
            .post(token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", assertion.as_str()),
            ])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("SA token exchange failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "SA token exchange HTTP {status}: {body}"
            )));
        }

        let payload: OAuthTokenResponse = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid SA token response: {e}")))?;

        Ok(CachedToken {
            access_token: payload.access_token,
            expires_at: Instant::now() + Duration::from_secs(payload.expires_in.max(60)),
        })
    }

    async fn exchange_refresh_token(
        &self,
        client_id: &str,
        client_secret: &str,
        refresh_token: &str,
    ) -> ServerResult<CachedToken> {
        let resp = self
            .http
            .post(OAUTH_TOKEN_URL)
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", client_id),
                ("client_secret", client_secret),
                ("refresh_token", refresh_token),
            ])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("ADC refresh token exchange failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "ADC refresh token HTTP {status}: {body}"
            )));
        }

        let payload: OAuthTokenResponse = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid ADC token response: {e}")))?;

        Ok(CachedToken {
            access_token: payload.access_token,
            expires_at: Instant::now() + Duration::from_secs(payload.expires_in.max(60)),
        })
    }
}

/// Fetch a single Secret Manager secret version payload via REST API.
/// `resource_name` format: `projects/{project}/secrets/{secret}/versions/latest`
pub async fn fetch_secret_manager_payload(
    resource_name: &str,
    token_provider: &GcpAccessTokenProvider,
) -> ServerResult<String> {
    let token = token_provider.get_token().await?;
    let url = format!(
        "https://secretmanager.googleapis.com/v1/{}:access",
        resource_name.trim_start_matches('/')
    );
    let resp = token_provider
        .http
        .get(&url)
        .bearer_auth(&token)
        .send()
        .await
        .map_err(|e| ServerError::Upstream(format!("Secret Manager request failed: {e}")))?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(ServerError::Upstream(format!(
            "Secret Manager HTTP {status}: {body}"
        )));
    }

    #[derive(Deserialize)]
    struct SecretAccessResp {
        payload: SecretPayload,
    }
    #[derive(Deserialize)]
    struct SecretPayload {
        data: String,
    }

    let parsed: SecretAccessResp = resp
        .json()
        .await
        .map_err(|e| ServerError::Upstream(format!("invalid Secret Manager response: {e}")))?;

    let decoded = base64::engine::general_purpose::STANDARD
        .decode(parsed.payload.data.trim())
        .map_err(|e| ServerError::Upstream(format!("invalid base64 secret payload: {e}")))?;

    String::from_utf8(decoded)
        .map_err(|e| ServerError::Upstream(format!("secret payload is not UTF-8: {e}")))
}

fn resolve_adc_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("GOOGLE_APPLICATION_CREDENTIALS") {
        let trimmed = p.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return Some(
                PathBuf::from(appdata)
                    .join("gcloud")
                    .join("application_default_credentials.json"),
            );
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return Some(
                PathBuf::from(home)
                    .join(".config")
                    .join("gcloud")
                    .join("application_default_credentials.json"),
            );
        }
    }
    None
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    #[serde(default = "default_expires")]
    expires_in: u64,
}

fn default_expires() -> u64 {
    3600
}

#[derive(Deserialize)]
struct ServiceAccountFile {
    client_email: String,
    private_key: String,
    #[serde(default)]
    token_uri: Option<String>,
}

#[derive(Deserialize)]
struct AuthorizedUserFile {
    client_id: String,
    client_secret: String,
    refresh_token: String,
}
