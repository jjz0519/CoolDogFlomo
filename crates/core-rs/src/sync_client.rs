use std::collections::HashSet;
use std::fs;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::multipart::{Form, Part};
use reqwest::{Client, StatusCode};

use crate::error::{CoreError, CoreResult};
use crate::store::CoolDogStore;
use crate::sync::{
    AttachmentUploadMetadata, RemoteAttachment, SyncCursor, SyncCursors, SyncPullRequest,
    SyncPullResponse, SyncPushResponse, SyncReport, SYNC_CURSOR_REWIND_SECS, SYNC_PULL_PAGE_LIMIT,
    SYNC_PUSH_BATCH_SIZE,
};

/// How many pending uploads to scan per round, so attachments that failed earlier in the cycle
/// cannot starve the ones queued behind them.
const PENDING_UPLOAD_SCAN_LIMIT: u32 = 200;

#[derive(Debug, Clone)]
pub struct SyncClientConfig {
    pub server_url: String,
    pub master_token: String,
    pub device_name: String,
}

#[derive(Clone)]
pub struct SyncClient {
    http: Client,
    base_url: String,
    master_token: String,
    device_name: String,
}

impl SyncClient {
    pub fn new(config: SyncClientConfig) -> CoreResult<Self> {
        let base_url = config.server_url.trim().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(CoreError::InvalidArgument(
                "server_url cannot be empty".into(),
            ));
        }
        if config.master_token.trim().is_empty() {
            return Err(CoreError::InvalidArgument(
                "master_token cannot be empty".into(),
            ));
        }
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60));
        if base_url.starts_with("http://127.0.0.1")
            || base_url.starts_with("http://localhost")
            || base_url.starts_with("http://[::1]")
        {
            builder = builder.no_proxy();
        }
        let http = builder
            .build()
            .map_err(|e| CoreError::Sync(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            http,
            base_url,
            master_token: config.master_token.trim().to_string(),
            device_name: if config.device_name.trim().is_empty() {
                "Desktop".to_string()
            } else {
                config.device_name.trim().to_string()
            },
        })
    }

    /// Verify server reachability and `MASTER_API_TOKEN` validity.
    pub async fn test_connection(&self) -> CoreResult<()> {
        let health_url = format!("{}/healthz", self.base_url);
        let health_resp = self
            .http
            .get(&health_url)
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("无法连接服务器: {e}")))?;
        if !health_resp.status().is_success() {
            return Err(CoreError::Sync(format!(
                "健康检查失败 (HTTP {})",
                health_resp.status().as_u16()
            )));
        }

        // Verify MASTER_API_TOKEN with a lightweight zero-hit pull probe
        let far_future = SyncCursor {
            server_updated_at: Some("9999-12-31T23:59:59.999Z".to_string()),
            last_id: None,
        };
        let probe = SyncPullRequest {
            cursors: SyncCursors {
                memos: far_future.clone(),
                attachments: far_future.clone(),
                tags: far_future.clone(),
                settings: far_future,
            },
            limit: Some(1),
        };
        let pull_url = format!("{}/api/v1/sync/pull", self.base_url);
        let resp = self
            .http
            .post(&pull_url)
            .bearer_auth(&self.master_token)
            .json(&probe)
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("认证校验请求失败: {e}")))?;

        if resp.status() == StatusCode::UNAUTHORIZED || resp.status() == StatusCode::FORBIDDEN {
            return Err(CoreError::Sync("MASTER_API_TOKEN 认证失败，请检查密钥".into()));
        }
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            return Err(CoreError::Sync(format!("服务器返回错误 HTTP {status}: {text}")));
        }

        Ok(())
    }

    /// Run a full incremental sync cycle:
    /// 1. Push pending outbox batches (`<= 50` per request) with `local_seq` watermark protection.
    /// 2. Upload pending local attachments (original + thumbnail) to Google Drive via server.
    /// 3. Pull changes per collection (rewinding cursor 5s on first page, exact pagination after).
    pub async fn sync_once(&self, store: &Mutex<CoolDogStore>) -> CoreResult<SyncReport> {
        let mut report = SyncReport::default();

        // 1. Push loop
        for _ in 0..200 {
            let next_batch = {
                let guard = lock_store(store)?;
                guard.build_push_batch(&self.device_name, Some(SYNC_PUSH_BATCH_SIZE))?
            };
            let Some((push_req, pushed_seq)) = next_batch else {
                break;
            };
            let batch_len = push_req.mutations.len();
            let push_url = format!("{}/api/v1/sync/push", self.base_url);
            let resp = self
                .http
                .post(&push_url)
                .bearer_auth(&self.master_token)
                .json(&push_req)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("推送请求失败: {e}")))?;

            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let body = resp.text().await.unwrap_or_default();
                return Err(CoreError::Sync(format!("推送失败 (HTTP {status}): {body}")));
            }

            let push_resp: SyncPushResponse = resp
                .json()
                .await
                .map_err(|e| CoreError::Sync(format!("解析推送响应失败: {e}")))?;

            let ack = {
                let guard = lock_store(store)?;
                guard.ack_push_response(pushed_seq, &push_resp)?
            };
            report.pushed_mutations += batch_len;
            report.conflict_copies_created += ack.conflict_copies;
            report.server_records_applied += ack.server_records_applied;
        }

        // 2. Upload pending attachments (original + thumb). A failed upload is recorded and skipped
        //    for the rest of this cycle, so it never blocks the pull below (images use their own queue).
        let mut failed_ids: HashSet<String> = HashSet::new();
        for _ in 0..50 {
            let pending: Vec<_> = {
                let guard = lock_store(store)?;
                guard.list_pending_attachment_uploads(PENDING_UPLOAD_SCAN_LIMIT)?
            }
            .into_iter()
            .filter(|a| !failed_ids.contains(&a.id))
            .take(10)
            .collect();
            if pending.is_empty() {
                break;
            }
            for att in pending {
                let Some(local_path) = att.local_path.as_deref() else {
                    failed_ids.insert(att.id.clone());
                    continue;
                };
                let Ok(file_bytes) = fs::read(local_path) else {
                    failed_ids.insert(att.id.clone());
                    continue;
                };
                let thumb_bytes = att
                    .local_thumb_path
                    .as_deref()
                    .and_then(|p| fs::read(p).ok())
                    .unwrap_or_else(|| file_bytes.clone());

                let meta = AttachmentUploadMetadata {
                    id: att.id.clone(),
                    memo_id: att.memo_id.clone(),
                    mime_type: att.mime_type.clone(),
                    width: att.width,
                    height: att.height,
                    size_bytes: att.size_bytes,
                    sha256: att.sha256.clone(),
                    drive_rel_path: att.drive_rel_path.clone(),
                    updated_at: att.updated_at.clone(),
                };
                let uploaded = match self
                    .upload_attachment_multipart(&meta, file_bytes, thumb_bytes)
                    .await
                {
                    Ok(u) => u,
                    Err(e) => {
                        failed_ids.insert(att.id.clone());
                        report.failed_uploads += 1;
                        report.upload_error = Some(e.to_string());
                        continue;
                    }
                };

                if let (Some(fid), Some(tid)) =
                    (uploaded.drive_file_id.as_deref(), uploaded.thumb_drive_file_id.as_deref())
                {
                    let guard = lock_store(store)?;
                    guard.mark_attachment_uploaded(
                        &uploaded.id,
                        fid,
                        tid,
                        Some(&uploaded.server_updated_at),
                    )?;
                    report.uploaded_attachments += 1;
                } else {
                    // The server refused to store it (e.g. memo purged / image removed meanwhile);
                    // the pull below brings the deleted attachment record.
                    failed_ids.insert(att.id.clone());
                }
            }
        }

        // 3. Pull loop (first page rewinds 5s; subsequent pages use exact next_cursors)
        let mut cursors = {
            let guard = lock_store(store)?;
            guard.get_sync_cursors(SYNC_CURSOR_REWIND_SECS)?
        };

        for _ in 0..200 {
            let pull_req = SyncPullRequest {
                cursors: cursors.clone(),
                limit: Some(SYNC_PULL_PAGE_LIMIT),
            };
            let pull_url = format!("{}/api/v1/sync/pull", self.base_url);
            let resp = self
                .http
                .post(&pull_url)
                .bearer_auth(&self.master_token)
                .json(&pull_req)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("拉取请求失败: {e}")))?;

            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let body = resp.text().await.unwrap_or_default();
                return Err(CoreError::Sync(format!("拉取失败 (HTTP {status}): {body}")));
            }

            let pull_resp: SyncPullResponse = resp
                .json()
                .await
                .map_err(|e| CoreError::Sync(format!("解析拉取响应失败: {e}")))?;

            let stats = {
                let guard = lock_store(store)?;
                guard.apply_pull_response(&pull_resp)?
            };

            report.pulled_memos += stats.memos_applied;
            report.pulled_attachments += stats.attachments_applied;
            report.pulled_tags += stats.tags_applied;
            report.pulled_settings += stats.settings_applied;

            if !pull_resp.has_more {
                break;
            }
            cursors = pull_resp.next_cursors;
        }

        Ok(report)
    }

    /// Pull-only sync (e.g., on window focus when there are no local mutations to push).
    pub async fn pull_only(&self, store: &Mutex<CoolDogStore>) -> CoreResult<SyncReport> {
        let mut report = SyncReport::default();
        let mut cursors = {
            let guard = lock_store(store)?;
            guard.get_sync_cursors(SYNC_CURSOR_REWIND_SECS)?
        };

        for _ in 0..200 {
            let pull_req = SyncPullRequest {
                cursors: cursors.clone(),
                limit: Some(SYNC_PULL_PAGE_LIMIT),
            };
            let pull_url = format!("{}/api/v1/sync/pull", self.base_url);
            let resp = self
                .http
                .post(&pull_url)
                .bearer_auth(&self.master_token)
                .json(&pull_req)
                .send()
                .await
                .map_err(|e| CoreError::Sync(format!("拉取请求失败: {e}")))?;

            if !resp.status().is_success() {
                let status = resp.status().as_u16();
                let body = resp.text().await.unwrap_or_default();
                return Err(CoreError::Sync(format!("拉取失败 (HTTP {status}): {body}")));
            }

            let pull_resp: SyncPullResponse = resp
                .json()
                .await
                .map_err(|e| CoreError::Sync(format!("解析拉取响应失败: {e}")))?;

            let stats = {
                let guard = lock_store(store)?;
                guard.apply_pull_response(&pull_resp)?
            };

            report.pulled_memos += stats.memos_applied;
            report.pulled_attachments += stats.attachments_applied;
            report.pulled_tags += stats.tags_applied;
            report.pulled_settings += stats.settings_applied;

            if !pull_resp.has_more {
                break;
            }
            cursors = pull_resp.next_cursors;
        }

        Ok(report)
    }

    async fn upload_attachment_multipart(
        &self,
        meta: &AttachmentUploadMetadata,
        file_bytes: Vec<u8>,
        thumb_bytes: Vec<u8>,
    ) -> CoreResult<RemoteAttachment> {
        let meta_json = serde_json::to_string(meta)?;
        let form = Form::new()
            .text("metadata", meta_json)
            .part(
                "file",
                Part::bytes(file_bytes)
                    .file_name(format!("{}.webp", meta.id))
                    .mime_str(&meta.mime_type)
                    .map_err(|e| CoreError::Sync(format!("invalid mime type: {e}")))?,
            )
            .part(
                "thumb",
                Part::bytes(thumb_bytes)
                    .file_name(format!("{}_thumb.webp", meta.id))
                    .mime_str(&meta.mime_type)
                    .map_err(|e| CoreError::Sync(format!("invalid mime type: {e}")))?,
            );

        let url = format!("{}/api/v1/sync/attachments/upload", self.base_url);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.master_token)
            .multipart(form)
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("上传附件失败: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::Sync(format!(
                "上传附件失败 (HTTP {status}): {body}"
            )));
        }

        resp.json::<RemoteAttachment>()
            .await
            .map_err(|e| CoreError::Sync(format!("解析附件上传响应失败: {e}")))
    }

    /// Download attachment bytes (thumbnail or full image) via the Cloud Run Drive proxy.
    pub async fn download_attachment(
        &self,
        attachment_id: &str,
        thumb: bool,
    ) -> CoreResult<(String, Vec<u8>)> {
        let url = format!(
            "{}/api/v1/sync/attachments/{}?thumb={}",
            self.base_url,
            attachment_id,
            if thumb { "1" } else { "0" }
        );
        let resp = self
            .http
            .get(&url)
            .bearer_auth(&self.master_token)
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("下载附件失败: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            return Err(CoreError::Sync(format!(
                "下载附件失败 (HTTP {status})"
            )));
        }

        let mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/webp")
            .to_string();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| CoreError::Sync(format!("读取附件流失败: {e}")))?
            .to_vec();
        Ok((mime, bytes))
    }

    /// Read attachment bytes from local cache if available; otherwise fetch from Cloud Run & cache locally.
    pub async fn ensure_attachment_bytes(
        &self,
        store: &Mutex<CoolDogStore>,
        attachment_id: &str,
        thumb: bool,
    ) -> CoreResult<(String, Vec<u8>)> {
        {
            let guard = lock_store(store)?;
            if let Ok(local) = guard.read_attachment_bytes(attachment_id, thumb) {
                // Only short-circuit if the requested variant (full vs thumb) is genuinely cached.
                if let Ok(att) = guard.get_attachment(attachment_id) {
                    let has_exact = if thumb {
                        att.local_thumb_path.is_some()
                    } else {
                        att.local_path.is_some()
                    };
                    if has_exact {
                        return Ok(local);
                    }
                }
            }
        }

        let (mime, bytes) = self.download_attachment(attachment_id, thumb).await?;
        {
            let guard = lock_store(store)?;
            let _ = guard.cache_downloaded_attachment(attachment_id, thumb, &bytes);
        }
        Ok((mime, bytes))
    }
}

fn lock_store<'a>(
    store: &'a Mutex<CoolDogStore>,
) -> CoreResult<std::sync::MutexGuard<'a, CoolDogStore>> {
    store
        .lock()
        .map_err(|_| CoreError::Sync("store mutex poisoned".into()))
}
