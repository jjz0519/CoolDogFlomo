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
            folder_lock: Arc::new(Mutex::new(())),
        })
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

    async fn find_folder_by_name(
        &self,
        name: &str,
        parent_id: Option<&str>,
    ) -> ServerResult<Option<String>> {
        let token = self.get_access_token().await?;
        let escaped_name = name.replace('\\', "\\\\").replace('\'', "\\'");
        let mut q = format!(
            "name = '{escaped_name}' and mimeType = '{FOLDER_MIME}' and trashed = false"
        );
        if let Some(pid) = parent_id {
            let escaped_pid = pid.replace('\'', "\\'");
            q.push_str(&format!(" and '{escaped_pid}' in parents"));
        } else {
            q.push_str(" and 'root' in parents");
        }

        let resp = self
            .http
            .get(format!("{DRIVE_API_BASE}/files"))
            .bearer_auth(&token)
            .query(&[
                ("q", q.as_str()),
                ("fields", "files(id,name)"),
                ("pageSize", "1"),
                ("spaces", "drive"),
            ])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive folder lookup failed: {e}")))?;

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
        let token = self.get_access_token().await?;
        let mut meta = json!({
            "name": name,
            "mimeType": FOLDER_MIME,
        });
        if let Some(pid) = parent_id {
            meta["parents"] = json!([pid]);
        }

        let resp = self
            .http
            .post(format!("{DRIVE_API_BASE}/files"))
            .bearer_auth(&token)
            .query(&[("fields", "id")])
            .json(&meta)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive create_folder failed: {e}")))?;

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
    pub fn build_multipart_related_body(
        metadata_json: &str,
        mime_type: &str,
        file_bytes: &[u8],
        boundary: &str,
    ) -> Vec<u8> {
        let mut body = Vec::with_capacity(metadata_json.len() + file_bytes.len() + 256);
        body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
        body.extend_from_slice(b"Content-Type: application/json; charset=UTF-8\r\n\r\n");
        body.extend_from_slice(metadata_json.as_bytes());
        body.extend_from_slice(format!("\r\n--{boundary}\r\n").as_bytes());
        body.extend_from_slice(format!("Content-Type: {mime_type}\r\n\r\n").as_bytes());
        body.extend_from_slice(file_bytes);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        body
    }

    async fn create_file_multipart(
        &self,
        folder_id: &str,
        file_name: &str,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> ServerResult<String> {
        let token = self.get_access_token().await?;
        let boundary = format!("cooldog_boundary_{}", core_rs::time::next_ulid());
        let meta = serde_json::to_string(&json!({
            "name": file_name,
            "parents": [folder_id],
        }))?;
        let body = Self::build_multipart_related_body(&meta, mime_type, &bytes, &boundary);

        let resp = self
            .http
            .post(format!("{DRIVE_UPLOAD_BASE}/files"))
            .bearer_auth(&token)
            .query(&[("uploadType", "multipart"), ("fields", "id")])
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/related; boundary={boundary}"),
            )
            .body(body)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive multipart upload failed: {e}")))?;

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
        bytes: Vec<u8>,
    ) -> ServerResult<Option<String>> {
        let token = self.get_access_token().await?;
        let resp = self
            .http
            .patch(format!("{DRIVE_UPLOAD_BASE}/files/{file_id}"))
            .bearer_auth(&token)
            .query(&[("uploadType", "media"), ("fields", "id")])
            .header(reqwest::header::CONTENT_TYPE, mime_type)
            .body(bytes)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive media update failed: {e}")))?;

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

    /// Smoke-test Drive OAuth2 + folder + upload/update/download/delete (used by `verify-gcp` CLI).
    pub async fn smoke_test_connection(&self, root_folder: &str) -> ServerResult<String> {
        let root_id = match self.find_folder_by_name(root_folder, None).await? {
            Some(id) => id,
            None => self.create_folder(root_folder, None).await?,
        };
        let fname = format!("_cooldog_smoke_{}.txt", core_rs::time::next_ulid());
        let fid = self
            .create_file_multipart(&root_id, &fname, "text/plain", b"hello-v1".to_vec())
            .await?;
        let updated = self
            .update_file_media(&fid, "text/plain", b"hello-v2".to_vec())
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
        if let Some(fid) = existing_file_id {
            if let Some(updated_id) = self.update_file_media(fid, mime_type, bytes.clone()).await? {
                return Ok(updated_id);
            }
        }
        self.create_file_multipart(folder_id, file_name, mime_type, bytes)
            .await
    }

    async fn find_file_in_folder(
        &self,
        folder_id: &str,
        file_name: &str,
    ) -> ServerResult<Option<String>> {
        let token = self.get_access_token().await?;
        let escaped_name = file_name.replace('\\', "\\\\").replace('\'', "\\'");
        let escaped_folder = folder_id.replace('\'', "\\'");
        let q = format!(
            "name = '{escaped_name}' and '{escaped_folder}' in parents and trashed = false and mimeType != '{FOLDER_MIME}'"
        );
        let resp = self
            .http
            .get(format!("{DRIVE_API_BASE}/files"))
            .bearer_auth(&token)
            .query(&[
                ("q", q.as_str()),
                ("fields", "files(id)"),
                ("pageSize", "1"),
                ("spaces", "drive"),
            ])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive file lookup failed: {e}")))?;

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
        let token = self.get_access_token().await?;
        let resp = self
            .http
            .get(format!("{DRIVE_API_BASE}/files/{file_id}"))
            .bearer_auth(&token)
            .query(&[("alt", "media")])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive download failed: {e}")))?;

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
        let token = self.get_access_token().await?;
        let resp = self
            .http
            .delete(format!("{DRIVE_API_BASE}/files/{file_id}"))
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive delete failed: {e}")))?;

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
        let token = self.get_access_token().await?;
        let escaped = folder_id.replace('\'', "\\'");
        let q = format!(
            "'{escaped}' in parents and trashed = false and mimeType != '{FOLDER_MIME}'"
        );
        let resp = self
            .http
            .get(format!("{DRIVE_API_BASE}/files"))
            .bearer_auth(&token)
            .query(&[
                ("q", q.as_str()),
                ("fields", "files(id,name,mimeType,modifiedTime)"),
                ("orderBy", "name desc"),
                ("pageSize", "200"),
                ("spaces", "drive"),
            ])
            .send()
            .await
            .map_err(|e| ServerError::Upstream(format!("Drive list_files failed: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(ServerError::Upstream(format!(
                "Drive list_files HTTP {status}: {body}"
            )));
        }

        #[derive(Deserialize)]
        struct ListResp {
            #[serde(default)]
            files: Vec<FileItem>,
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

        let parsed: ListResp = resp
            .json()
            .await
            .map_err(|e| ServerError::Upstream(format!("invalid Drive list JSON: {e}")))?;
        Ok(parsed
            .files
            .into_iter()
            .map(|f| DriveFileMeta {
                id: f.id,
                name: f.name,
                mime_type: f.mime_type,
                modified_time: f.modified_time,
            })
            .collect())
    }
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
