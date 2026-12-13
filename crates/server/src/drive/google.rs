use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::json;
use tokio::sync::{Mutex, RwLock};

use crate::drive::{DriveFileMeta, DriveStorage};
use crate::error::{ServerError, ServerResult};
use crate::repository::CloudRepository;

const OAUTH_TOKEN_URL: &str = "https://oauth2.googleapis.com/token";
const DRIVE_API_BASE: &str = "https://www.googleapis.com/drive/v3";
const DRIVE_UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";
/// Google Drive documents a 5 MB max for `uploadType=multipart`/`media`; switch to `resumable` above 4 MiB.
const RESUMABLE_THRESHOLD_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone)]
struct CachedDriveToken {
    access_token: String,
    expires_at: Instant,
}

/// Google Drive REST API v3 client using OAuth2 `drive.file` refresh token (Section 3.3.3 & 6.3).
#[derive(Clone)]
pub struct GoogleDriveStorage {
    http: Client,
    client_id: String,
    client_secret: String,
    refresh_token: String,
    token_cache: Arc<RwLock<Option<CachedDriveToken>>>,
    token_refresh_lock: Arc<Mutex<()>>,
    /// Serializes folder lookup-then-create within the instance to prevent duplicate folders.
    folder_lock: Arc<Mutex<()>>,
}

impl GoogleDriveStorage {
    pub fn new(
        client_id: String,
        client_secret: String,
        refresh_token: String,
    ) -> ServerResult<Self> {
        if client_id.trim().is_empty()
            || client_secret.trim().is_empty()
            || refresh_token.trim().is_empty()
        {
            return Err(ServerError::Internal(
                "Google Drive OAuth2 credentials (drive_client_id / drive_client_secret / drive_refresh_token) are incomplete".into(),
            ));
        }
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| ServerError::Internal(format!("failed to build Drive HTTP client: {e}")))?;

        Ok(Self {
            http,
            client_id: client_id.trim().to_string(),
            client_secret: client_secret.trim().to_string(),
            refresh_token: refresh_token.trim().to_string(),
            token_cache: Arc::new(RwLock::new(None)),
            token_refresh_lock: Arc::new(Mutex::new(())),
            folder_lock: Arc::new(Mutex::new(())),
        })
    }

    pub async fn invalidate_token(&self) {
        let mut guard = self.token_cache.write().await;
        *guard = None;
    }

    pub async fn get_access_token(&self) -> ServerResult<String> {
        {
            let guard = self.token_cache.read().await;
            if let Some(ref tok) = *guard {
                if Instant::now() + Duration::from_secs(120) < tok.expires_at {
                    return Ok(tok.access_token.clone());
                }
            }
        }

        let _refresh_guard = self.token_refresh_lock.lock().await;
        {
            let guard = self.token_cache.read().await;
            if let Some(ref tok) = *guard {
                if Instant::now() + Duration::from_secs(120) < tok.expires_at {
                    return Ok(tok.access_token.clone());
                }
            }
        }

        let resp = self
            .http
            .post(OAUTH_TOKEN_URL)
            .form(&[
                ("grant_type", "refresh_token"),
                ("client_id", self.client_id.as_str()),
                ("client_secret", self.client_secret.as_str()),
                ("refresh_token", self.refresh_token.as_str()),
            ])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Google Drive OAuth refresh failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Google Drive OAuth refresh HTTP {status}: {body}"
            )));
        }

        #[derive(Deserialize)]
        struct TokenResp {
            access_token: String,
            #[serde(default = "default_exp")]
            expires_in: u64,
        }
        fn default_exp() -> u64 {
            3600
        }

        let parsed: TokenResp = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive OAuth token JSON: {e}")))?;

        let access = parsed.access_token.clone();
        let mut guard = self.token_cache.write().await;
        *guard = Some(CachedDriveToken {
            access_token: parsed.access_token,
            expires_at: Instant::now() + Duration::from_secs(parsed.expires_in.max(60)),
        });
        Ok(access)
    }

    async fn send_drive_request<F>(&self, build: F, op_name: &str) -> ServerResult<reqwest::Response>
    where
        F: Fn(&Client, &str) -> reqwest::RequestBuilder,
    {
        let mut refreshed_on_401 = false;
        for attempt in 0..3u32 {
            let token = self.get_access_token().await?;
            let resp = match build(&self.http, &token).send().await {
                Ok(r) => r,
                Err(_e) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(100 * (attempt + 1) as u64)).await;
                    continue;
                }
                Err(e) => {
                    return Err(ServerError::Upstream(format!("Drive {op_name} failed: {e}")));
                }
            };
            if resp.status() == StatusCode::UNAUTHORIZED && !refreshed_on_401 {
                refreshed_on_401 = true;
                self.invalidate_token().await;
                continue;
            }
            if matches!(
                resp.status(),
                StatusCode::TOO_MANY_REQUESTS
                    | StatusCode::SERVICE_UNAVAILABLE
                    | StatusCode::BAD_GATEWAY
                    | StatusCode::GATEWAY_TIMEOUT
            ) && attempt < 2
            {
                tokio::time::sleep(Duration::from_millis(150 * (attempt + 1) as u64)).await;
                continue;
            }
            return Ok(resp);
        }
        Err(ServerError::Upstream(format!(
            "Drive {op_name} exhausted retries"
        )))
    }

    async fn find_folder_by_name(
        &self,
        name: &str,
        parent_id: Option<&str>,
    ) -> ServerResult<Option<String>> {
        let escaped_name = escape_drive_query_literal(name);
        let mut q = format!(
            "name = '{escaped_name}' and mimeType = '{FOLDER_MIME}' and trashed = false"
        );
        if let Some(pid) = parent_id {
            let escaped_pid = escape_drive_query_literal(pid);
            q.push_str(&format!(" and '{escaped_pid}' in parents"));
        } else {
            q.push_str(" and 'root' in parents");
        }

        let resp = self
            .send_drive_request(
                |http, token| {
                    http.get(format!("{DRIVE_API_BASE}/files"))
                        .bearer_auth(token)
                        .query(&[
                            ("q", q.as_str()),
                            ("fields", "files(id,name)"),
                            ("pageSize", "1"),
                            ("spaces", "drive"),
                        ])
                },
                "folder lookup",
            )
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive folder lookup HTTP {status}: {body}"
            )));
        }

        #[derive(Deserialize)]
        struct ListResp {
            #[serde(default)]
            files: Vec<IdOnly>,
        }
        #[derive(Deserialize)]
        struct IdOnly {
            id: String,
        }

        let parsed: ListResp = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive list JSON: {e}")))?;
        Ok(parsed.files.into_iter().next().map(|f| f.id))
    }

    async fn create_folder(&self, name: &str, parent_id: Option<&str>) -> ServerResult<String> {
        let mut meta = json!({
            "name": name,
            "mimeType": FOLDER_MIME,
        });
        if let Some(pid) = parent_id {
            meta["parents"] = json!([pid]);
        }

        let resp = self
            .send_drive_request(
                |http, token| {
                    http.post(format!("{DRIVE_API_BASE}/files"))
                        .bearer_auth(token)
                        .query(&[("fields", "id")])
                        .json(&meta)
                },
                "create_folder",
            )
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive create_folder HTTP {status}: {body}"
            )));
        }

        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive create_folder JSON: {e}")))?;
        v.get("id")
            .and_then(|i| i.as_str())
            .map(String::from)
            .ok_or_else(|| ServerError::Upstream("Drive create_folder missing id".into()))
    }

    /// Build a standard `multipart/related` payload for Google Drive REST v3 `uploadType=multipart`.
    /// Strips CR/LF from `mime_type` to prevent MIME header injection.
    pub fn build_multipart_related_body(
        metadata_json: &str,
        mime_type: &str,
        file_bytes: &[u8],
        boundary: &str,
    ) -> Vec<u8> {
        let safe_mime: String = mime_type
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        let mut body = Vec::with_capacity(metadata_json.len() + file_bytes.len() + 256);
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
        body.extend_from_slice(metadata_json.as_bytes());
        body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
        body.extend_from_slice(format!("Content-Type: {safe_mime}\r\n\r\n").as_bytes());
        body.extend_from_slice(file_bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        body
    }

    async fn create_file_multipart(
        &self,
        folder_id: &str,
        file_name: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> ServerResult<String> {
        let boundary = format!("cooldog_boundary_{}", core_rs::time::next_ulid());
        let meta = serde_json::to_string(&json!({
            "name": file_name,
            "parents": [folder_id],
        }))
        .map_err(|e| ServerError::Internal(format!("Drive metadata serialization failed: {e}")))?;
        let body = Self::build_multipart_related_body(&meta, mime_type, bytes, &boundary);
        let content_type = format!("multipart/related; boundary={boundary}");

        let resp = self
            .send_drive_request(
                |http, token| {
                    http.post(format!("{DRIVE_UPLOAD_BASE}/files"))
                        .bearer_auth(token)
                        .query(&[("uploadType", "multipart"), ("fields", "id")])
                        .header(reqwest::header::CONTENT_TYPE, &content_type)
                        .body(body.clone())
                },
                "multipart upload",
            )
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive multipart upload HTTP {status}: {text}"
            )));
        }
        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive upload JSON: {e}")))?;
        v.get("id")
            .and_then(|i| i.as_str())
            .map(String::from)
            .ok_or_else(|| ServerError::Upstream("Drive upload response missing id".into()))
    }

    async fn update_file_media(
        &self,
        file_id: &str,
        mime_type: &str,
        bytes: &[u8],
    ) -> ServerResult<Option<String>> {
        let safe_mime: String = mime_type
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        let url = format!("{DRIVE_UPLOAD_BASE}/files/{}", url_encode_segment(file_id));
        let resp = self
            .send_drive_request(
                |http, token| {
                    http.patch(&url)
                        .bearer_auth(token)
                        .query(&[("uploadType", "media"), ("fields", "id")])
                        .header(reqwest::header::CONTENT_TYPE, &safe_mime)
                        .body(bytes.to_vec())
                },
                "media update",
            )
            .await?;

        if resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive media update HTTP {status}: {text}"
            )));
        }
        let v: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive update JSON: {e}")))?;
        Ok(Some(
            v.get("id")
                .and_then(|i| i.as_str())
                .unwrap_or(file_id)
                .to_string(),
        ))
    }

    /// Google Drive `uploadType=resumable` for payloads > 4 MiB (attachments up to 25 MiB and large backups).
    async fn upload_resumable(
        &self,
        existing_file_id: Option<&str>,
        folder_id: &str,
        file_name: &str,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> ServerResult<Option<String>> {
        let safe_mime: String = mime_type
            .chars()
            .filter(|&c| c != '\r' && c != '\n')
            .collect();
        let total_len = bytes.len();

        let init_resp = if let Some(fid) = existing_file_id {
            let url = format!("{DRIVE_UPLOAD_BASE}/files/{}", url_encode_segment(fid));
            self.send_drive_request(
                |http, token| {
                    http.patch(&url)
                        .bearer_auth(token)
                        .query(&[("uploadType", "resumable"), ("fields", "id")])
                        .header("X-Upload-Content-Type", &safe_mime)
                        .header("X-Upload-Content-Length", total_len.to_string())
                        .json(&json!({}))
                },
                "resumable update init",
            )
            .await?
        } else {
            let meta = json!({
                "name": file_name,
                "parents": [folder_id],
            });
            self.send_drive_request(
                |http, token| {
                    http.post(format!("{DRIVE_UPLOAD_BASE}/files"))
                        .bearer_auth(token)
                        .query(&[("uploadType", "resumable"), ("fields", "id")])
                        .header("X-Upload-Content-Type", &safe_mime)
                        .header("X-Upload-Content-Length", total_len.to_string())
                        .json(&meta)
                },
                "resumable create init",
            )
            .await?
        };

        if existing_file_id.is_some() && init_resp.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !init_resp.status().is_success() {
            let status = init_resp.status().as_u16();
            let text = init_resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive resumable init HTTP {status}: {text}"
            )));
        }

        let upload_uri = init_resp
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .ok_or_else(|| {
                ServerError::Upstream("Drive resumable init missing Location header".into())
            })?
            .to_string();

        let put_resp = self
            .http
            .put(&upload_uri)
            .header(reqwest::header::CONTENT_TYPE, &safe_mime)
            .header(reqwest::header::CONTENT_LENGTH, total_len.to_string())
            .body(bytes)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive resumable PUT failed: {e}")))?;

        if !put_resp.status().is_success() {
            let status = put_resp.status().as_u16();
            let text = put_resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive resumable PUT HTTP {status}: {text}"
            )));
        }

        let v: serde_json::Value = put_resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive resumable JSON: {e}")))?;
        let id = v
            .get("id")
            .and_then(|i| i.as_str())
            .map(String::from)
            .or_else(|| existing_file_id.map(String::from))
            .ok_or_else(|| ServerError::Upstream("Drive resumable response missing id".into()))?;
        Ok(Some(id))
    }

    /// Smoke-test Drive OAuth2 + folder + upload/update/download/delete (used by `verify-gcp` CLI).
    pub async fn smoke_test_connection(&self, root_folder: &str) -> ServerResult<String> {
        let root_id = match self.find_folder_by_name(root_folder, None).await? {
            Some(id) => id,
            None => self.create_folder(root_folder, None).await?,
        };
        let fname = format!("_cooldog_smoke_{}.txt", core_rs::time::next_ulid());
        let fid = self
            .create_file_multipart(&root_id, &fname, "text/plain", b"hello-v1")
            .await?;
        let updated = self
            .update_file_media(&fid, "text/plain", b"hello-v2")
            .await?;
        if updated.as_deref() != Some(fid.as_str()) {
            return Err(ServerError::Upstream(
                "Drive smoke test media update did not return expected file id".into(),
            ));
        }
        let (_, downloaded) = self.download_file(&fid).await?;
        if downloaded != b"hello-v2" {
            return Err(ServerError::Upstream(
                "Drive smoke test downloaded bytes mismatch".into(),
            ));
        }
        self.delete_file(&fid).await?;
        Ok(root_id)
    }
}

#[async_trait]
impl DriveStorage for GoogleDriveStorage {
    async fn ensure_folder_path(
        &self,
        repo: &dyn CloudRepository,
        segments: &[&str],
    ) -> ServerResult<String> {
        let full_path = segments.join("/");
        if let Some(cached) = repo.get_drive_folder_id(&full_path).await? {
            return Ok(cached);
        }

        // Serialize folder creation to prevent duplicate folders in Google Drive (Section 3.3.3)
        let _guard = self.folder_lock.lock().await;
        if let Some(cached) = repo.get_drive_folder_id(&full_path).await? {
            return Ok(cached);
        }

        let mut parent_id: Option<String> = None;
        let mut current_path = String::new();

        for seg in segments {
            if !current_path.is_empty() {
                current_path.push('/');
            }
            current_path.push_str(seg);

            if let Some(existing_id) = repo.get_drive_folder_id(&current_path).await? {
                parent_id = Some(existing_id);
                continue;
            }

            let fid = match self
                .find_folder_by_name(seg, parent_id.as_deref())
                .await?
            {
                Some(found) => found,
                None => self.create_folder(seg, parent_id.as_deref()).await?,
            };
            repo.set_drive_folder_id(&current_path, &fid).await?;
            parent_id = Some(fid);
        }

        parent_id.ok_or_else(|| ServerError::BadRequest("folder path cannot be empty".into()))
    }

    async fn upload_or_update_file(
        &self,
        folder_id: &str,
        file_name: &str,
        existing_file_id: Option<&str>,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> ServerResult<String> {
        if bytes.len() > RESUMABLE_THRESHOLD_BYTES {
            if let Some(fid) = existing_file_id {
                if let Some(updated_id) = self
                    .upload_resumable(Some(fid), folder_id, file_name, mime_type, bytes.clone())
                    .await?
                {
                    return Ok(updated_id);
                }
            }
            return self
                .upload_resumable(None, folder_id, file_name, mime_type, bytes)
                .await?
                .ok_or_else(|| {
                    ServerError::Upstream("Drive resumable create returned empty id".into())
                });
        }

        if let Some(fid) = existing_file_id {
            if let Some(updated_id) = self.update_file_media(fid, mime_type, &bytes).await? {
                return Ok(updated_id);
            }
        }
        self.create_file_multipart(folder_id, file_name, mime_type, &bytes)
            .await
    }

    async fn find_file_in_folder(
        &self,
        folder_id: &str,
        file_name: &str,
    ) -> ServerResult<Option<String>> {
        let escaped_name = escape_drive_query_literal(file_name);
        let escaped_folder = escape_drive_query_literal(folder_id);
        let q = format!(
            "name = '{escaped_name}' and '{escaped_folder}' in parents and trashed = false and mimeType != '{FOLDER_MIME}'"
        );
        let resp = self
            .send_drive_request(
                |http, token| {
                    http.get(format!("{DRIVE_API_BASE}/files"))
                        .bearer_auth(token)
                        .query(&[
                            ("q", q.as_str()),
                            ("fields", "files(id)"),
                            ("pageSize", "1"),
                            ("spaces", "drive"),
                        ])
                },
                "file lookup",
            )
            .await?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive file lookup HTTP {status}: {body}"
            )));
        }

        #[derive(Deserialize)]
        struct ListResp {
            #[serde(default)]
            files: Vec<IdOnly>,
        }
        #[derive(Deserialize)]
        struct IdOnly {
            id: String,
        }
        let parsed: ListResp = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive list JSON: {e}")))?;
        Ok(parsed.files.into_iter().next().map(|f| f.id))
    }

    async fn download_file(&self, file_id: &str) -> ServerResult<(String, Vec<u8>)> {
        let url = format!("{DRIVE_API_BASE}/files/{}", url_encode_segment(file_id));
        let resp = self
            .send_drive_request(
                |http, token| http.get(&url).bearer_auth(token).query(&[("alt", "media")]),
                "download",
            )
            .await?;

        if resp.status() == StatusCode::NOT_FOUND {
            return Err(ServerError::NotFound(format!(
                "Drive file {file_id} not found"
            )));
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive download HTTP {status}: {body}"
            )));
        }

        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("application/octet-stream")
            .to_string();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive download stream failed: {e}")))?
            .to_vec();
        Ok((mime, bytes))
    }

    async fn delete_file(&self, file_id: &str) -> ServerResult<()> {
        let url = format!("{DRIVE_API_BASE}/files/{}", url_encode_segment(file_id));
        let resp = self
            .send_drive_request(
                |http, token| http.delete(&url).bearer_auth(token),
                "delete",
            )
            .await?;

        if resp.status() == StatusCode::NOT_FOUND || resp.status().is_success() {
            return Ok(());
        }
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        Err(ServerError::Upstream(format!(
            "Drive delete HTTP {status}: {body}"
        )))
    }

    async fn list_files_in_folder(&self, folder_id: &str) -> ServerResult<Vec<DriveFileMeta>> {
        let escaped = escape_drive_query_literal(folder_id);
        let q = format!(
            "'{escaped}' in parents and trashed = false and mimeType != '{FOLDER_MIME}'"
        );

        #[derive(Deserialize)]
        struct ListResp {
            #[serde(default)]
            files: Vec<FileItem>,
            #[serde(rename = "nextPageToken", default)]
            next_page_token: Option<String>,
        }
        #[derive(Deserialize)]
        struct FileItem {
            id: String,
            name: String,
            #[serde(rename = "mimeType", default)]
            mime_type: String,
            #[serde(rename = "modifiedTime", default)]
            modified_time: Option<String>,
        }

        let mut all_files = Vec::new();
        let mut page_token: Option<String> = None;

        for _ in 0..50 {
            let token_param = page_token.clone();
            let resp = self
                .send_drive_request(
                    |http, token| {
                        let mut req = http
                            .get(format!("{DRIVE_API_BASE}/files"))
                            .bearer_auth(token)
                            .query(&[
                                ("q", q.as_str()),
                                ("fields", "nextPageToken,files(id,name,mimeType,modifiedTime)"),
                                ("orderBy", "name desc"),
                                ("pageSize", "200"),
                                ("spaces", "drive"),
                            ]);
                        if let Some(ref pt) = token_param {
                            req = req.query(&[("pageToken", pt.as_str())]);
                        }
                        req
                    },
                    "list_files",
                )
                .await?;

            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let body = resp.text().await.unwrap_or_default();
                return Err(ServerError::Upstream(format!(
                    "Drive list_files HTTP {status}: {body}"
                )));
            }

            let parsed: ListResp = resp
                .json()
                .await
                .map_err(|e| ServerError::Upstream(format!("invalid Drive list JSON: {e}")))?;

            all_files.extend(parsed.files.into_iter().map(|f| DriveFileMeta {
                id: f.id,
                name: f.name,
                mime_type: f.mime_type,
                modified_time: f.modified_time,
            }));

            match parsed.next_page_token {
                Some(next) if !next.is_empty() => page_token = Some(next),
                _ => break,
            }
        }

        Ok(all_files)
    }
}

fn escape_drive_query_literal(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

fn url_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multipart_related_body_format() {
        let body = GoogleDriveStorage::build_multipart_related_body(
            r#"{"name":"2026-12.md","parents":["fld1"]}"#,
            "text/markdown; charset=utf-8",
            b"# 2026-12\n",
            "test_bnd",
        );
        let text = String::from_utf8(body).unwrap();
        assert!(text.starts_with("--test_bnd\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n"));
        assert!(text.contains(r#"{"name":"2026-12.md","parents":["fld1"]}"#));
        assert!(text.contains("\r\n--test_bnd\r\nContent-Type: text/markdown; charset=utf-8\r\n\r\n# 2026-12\n\r\n--test_bnd--\r\n"));
    }
}
