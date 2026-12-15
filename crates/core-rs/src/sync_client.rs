use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::sync::Mutex;
use std::time::Duration;

use reqwest::multipart::{Form, Part};
use reqwest::redirect::Policy;
use reqwest::{Client, StatusCode, Url};

use crate::embedding::{decode_embedding_b64, EMBEDDING_DIM};
use crate::error::{CoreError, CoreResult};
use crate::media::{extension_for_mime, sanitize_image_mime};
use crate::store::CoolDogStore;
use crate::sync_store::SyncProcessLock;
use crate::sync::{
    AttachmentUploadMetadata, EmbedQueryRequest, EmbedQueryResponse, RemoteAttachment, SyncCursor,
    SyncCursors, SyncPullRequest, SyncPullResponse, SyncPushResponse, SyncReport,
    SYNC_CURSOR_REWIND_SECS, SYNC_PULL_PAGE_LIMIT, SYNC_PUSH_BATCH_SIZE,
};
use crate::time::validate_safe_id;

/// Maximum attachments uploaded per batch page during a sync cycle.
const PENDING_UPLOAD_PAGE_LIMIT: u32 = 50;
/// Maximum response body size for downloaded attachments (30 MiB).
const MAX_DOWNLOAD_BYTES: usize = 30 * 1024 * 1024;
/// Maximum response body size read for error diagnostics (4 KiB).
const MAX_ERROR_BODY_BYTES: usize = 4096;
/// Safety loop cap for push/pull pages per sync cycle.
const MAX_SYNC_PAGES_PER_CYCLE: usize = 200;

#[derive(Clone)]
pub struct SyncClientConfig {
    pub server_url: String,
    pub master_token: String,
    pub device_name: String,
}

impl fmt::Debug for SyncClientConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SyncClientConfig")
            .field("server_url", &self.server_url)
            .field(
                "master_token",
                &if self.master_token.is_empty() {
                    "<empty>"
                } else {
                    "<redacted>"
                },
            )
            .field("device_name", &self.device_name)
            .finish()
    }
}

/// Validate and normalize a sync server URL.
/// Requires `https://`, permitting cleartext `http://` ONLY for loopback hosts
/// (`localhost`, `127.0.0.1`, `::1`). Rejects embedded credentials, query strings, or fragments.
pub fn validate_server_url(raw: &str) -> CoreResult<String> {
    let trimmed = raw.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(CoreError::InvalidArgument(
            "server_url cannot be empty".into(),
        ));
    }
    let parsed = Url::parse(trimmed)
        .map_err(|e| CoreError::InvalidArgument(format!("无效的服务器地址: {e}")))?;

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CoreError::InvalidArgument(
            "服务器地址不能包含内嵌凭据".into(),
        ));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(CoreError::InvalidArgument(
            "服务器地址不能包含查询参数或锚点".into(),
        ));
    }

    let is_loopback = matches!(
        parsed.host_str(),
        Some("localhost") | Some("127.0.0.1") | Some("[::1]") | Some("::1")
    );
    match parsed.scheme() {
        "https" => {}
        "http" if is_loopback => {}
        "http" => {
            return Err(CoreError::InvalidArgument(
                "非本机服务器必须使用 HTTPS（防止同步密钥明文传输）".into(),
            ));
        }
        other => {
            return Err(CoreError::InvalidArgument(format!(
                "不支持的服务器协议: {other}"
            )));
        }
    }

    Ok(trimmed.to_string())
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
        let base_url = validate_server_url(&config.server_url)?;
        if config.master_token.trim().is_empty() {
            return Err(CoreError::InvalidArgument(
                "master_token cannot be empty".into(),
            ));
        }
        let mut builder = Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(60))
            // Never automatically forward Authorization Bearer tokens across redirects.
            .redirect(Policy::none());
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
        let health_url = format!("{}/api/v1/health", self.base_url);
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
            let text = read_bounded_error_body(resp).await;
            return Err(CoreError::Sync(format!("服务器返回错误 HTTP {status}: {text}")));
        }

        Ok(())
    }

    /// Run a full incremental sync cycle:
    /// 1. Push pending outbox batches (`<= 50` per request) with `local_seq` watermark protection.
    /// 2. Upload pending local attachments (original + thumbnail) to Google Drive via server.
    /// 3. Pull changes per collection (rewinding cursor 5s on first page, exact pagination after).
    pub async fn sync_once(&self, store: &Mutex<CoolDogStore>) -> CoreResult<SyncReport> {
        let _process_lock = acquire_process_sync_lock(store).await?;
        let mut report = SyncReport::default();

        // 1. Push loop
        let mut push_hit_cap = true;
        for _ in 0..MAX_SYNC_PAGES_PER_CYCLE {
            let next_batch = {
                let guard = lock_store(store)?;
                guard.build_push_batch(&self.device_name, Some(SYNC_PUSH_BATCH_SIZE))?
            };
            let Some((push_req, pushed_seq)) = next_batch else {
                push_hit_cap = false;
                break;
            };
            let sent_seqs: HashSet<i64> = push_req.mutations.iter().map(|m| m.local_seq).collect();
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
                let body = read_bounded_error_body(resp).await;
                return Err(CoreError::Sync(format!("推送失败 (HTTP {status}): {body}")));
            }

            let push_resp: SyncPushResponse = resp
                .json()
                .await
                .map_err(|e| CoreError::Sync(format!("解析推送响应失败: {e}")))?;

            // Verify every sent mutation was acknowledged before ack_push_response deletes them.
            let acked_seqs: HashSet<i64> = push_resp.results.iter().map(|r| r.local_seq).collect();
            if !sent_seqs.iter().all(|s| acked_seqs.contains(s)) {
                return Err(CoreError::Sync(
                    "服务器返回的推送确认不完整，已保留本地队列等待重试".into(),
                ));
            }

            let ack = {
                let guard = lock_store(store)?;
                guard.ack_push_response(pushed_seq, &push_resp)?
            };
            report.pushed_mutations += batch_len;
            report.conflict_copies_created += ack.conflict_copies;
            report.server_records_applied += ack.server_records_applied;
        }
        if push_hit_cap {
            let still_pending = lock_store(store)?.count_pending_outbox()? > 0;
            if still_pending {
                report.incomplete = true;
            }
        }

        // 2. Upload pending attachments using keyset pagination (`after_id`) so failed items
        //    never starve later attachments, and missing local files are surfaced in `report`.
        let mut after_id: Option<String> = None;
        for _ in 0..MAX_SYNC_PAGES_PER_CYCLE {
            let pending = {
                let guard = lock_store(store)?;
                guard.list_pending_attachment_uploads_after(
                    after_id.as_deref(),
                    PENDING_UPLOAD_PAGE_LIMIT,
                )?
            };
            if pending.is_empty() {
                break;
            }
            for att in pending {
                after_id = Some(att.id.clone());
                let Some(local_path) = att.local_path.as_deref() else {
                    report.failed_uploads += 1;
                    report.upload_error = Some(format!("附件 {} 缺少本地文件路径", att.id));
                    continue;
                };
                let file_bytes = match fs::read(local_path) {
                    Ok(b) => b,
                    Err(e) => {
                        report.failed_uploads += 1;
                        report.upload_error = Some(format!("读取本地附件失败 ({}): {e}", att.id));
                        continue;
                    }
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
                    size_bytes: file_bytes.len() as u64,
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
                        report.failed_uploads += 1;
                        report.upload_error = Some(e.to_string());
                        continue;
                    }
                };

                if let (Some(fid), Some(tid)) = (
                    uploaded.drive_file_id.as_deref(),
                    uploaded.thumb_drive_file_id.as_deref(),
                ) {
                    let guard = lock_store(store)?;
                    guard.mark_attachment_uploaded(
                        &uploaded.id,
                        fid,
                        tid,
                        Some(&uploaded.server_updated_at),
                    )?;
                    report.uploaded_attachments += 1;
                }
            }
        }

        // 3. Pull loop
        self.pull_into_report(store, &mut report).await?;
        Ok(report)
    }

    /// Pull-only sync (e.g., on window focus when there are no local mutations to push).
    pub async fn pull_only(&self, store: &Mutex<CoolDogStore>) -> CoreResult<SyncReport> {
        let _process_lock = acquire_process_sync_lock(store).await?;
        let mut report = SyncReport::default();
        self.pull_into_report(store, &mut report).await?;
        Ok(report)
    }

    async fn pull_into_report(
        &self,
        store: &Mutex<CoolDogStore>,
        report: &mut SyncReport,
    ) -> CoreResult<()> {
        let mut cursors = {
            let guard = lock_store(store)?;
            guard.get_sync_cursors(SYNC_CURSOR_REWIND_SECS)?
        };

        let mut hit_cap = true;
        for _ in 0..MAX_SYNC_PAGES_PER_CYCLE {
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
                let body = read_bounded_error_body(resp).await;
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
                hit_cap = false;
                break;
            }
            cursors = pull_resp.next_cursors;
        }

        if hit_cap {
            report.incomplete = true;
        }
        Ok(())
    }

    async fn upload_attachment_multipart(
        &self,
        meta: &AttachmentUploadMetadata,
        file_bytes: Vec<u8>,
        thumb_bytes: Vec<u8>,
    ) -> CoreResult<RemoteAttachment> {
        validate_safe_id(&meta.id, "attachment.id")?;
        let ext = extension_for_mime(&meta.mime_type);
        let safe_mime = sanitize_image_mime(&meta.mime_type);
        let meta_json = serde_json::to_string(meta)?;
        let form = Form::new()
            .text("metadata", meta_json)
            .part(
                "file",
                Part::bytes(file_bytes)
                    .file_name(format!("{}.{ext}", meta.id))
                    .mime_str(&safe_mime)
                    .map_err(|e| CoreError::Sync(format!("invalid mime type: {e}")))?,
            )
            .part(
                "thumb",
                Part::bytes(thumb_bytes)
                    .file_name(format!("{}_thumb.{ext}", meta.id))
                    .mime_str(&safe_mime)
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
            let body = read_bounded_error_body(resp).await;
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
        validate_safe_id(attachment_id, "attachment_id")?;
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

        if let Some(len) = resp.content_length() {
            if len as usize > MAX_DOWNLOAD_BYTES {
                return Err(CoreError::Sync("附件体积超过下载上限".into()));
            }
        }

        let raw_mime = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/webp");
        let mime = sanitize_image_mime(raw_mime);
        let bytes = read_bounded_bytes(resp, MAX_DOWNLOAD_BYTES).await?;
        Ok((mime, bytes))
    }

    /// Read attachment bytes from local cache if available; otherwise fetch from Cloud Run & cache locally.
    pub async fn ensure_attachment_bytes(
        &self,
        store: &Mutex<CoolDogStore>,
        attachment_id: &str,
        thumb: bool,
    ) -> CoreResult<(String, Vec<u8>)> {
        validate_safe_id(attachment_id, "attachment_id")?;
        {
            let guard = lock_store(store)?;
            let att = guard.get_attachment(attachment_id)?;
            let has_exact = if thumb {
                att.local_thumb_path.is_some()
            } else {
                att.local_path.is_some()
            };
            if has_exact {
                if let Ok(local) = guard.read_attachment_bytes(attachment_id, thumb) {
                    return Ok(local);
                }
            }
            // Only attempt remote fetch if the server has a remote Drive copy recorded.
            let has_remote = if thumb {
                att.thumb_drive_file_id.is_some() || att.drive_file_id.is_some()
            } else {
                att.drive_file_id.is_some()
            };
            if !has_remote {
                return Err(CoreError::NotFound(format!(
                    "attachment {attachment_id} has no remote copy"
                )));
            }
        }

        let (mime, bytes) = self.download_attachment(attachment_id, thumb).await?;
        {
            let guard = lock_store(store)?;
            let _ = guard.cache_downloaded_attachment(attachment_id, thumb, &bytes);
        }
        Ok((mime, bytes))
    }

    /// Fetch a 256-byte quantized `i8` query vector from `POST /api/v1/embed/query`
    /// with a short 3.5-second timeout so search gracefully falls back to FTS5 on latency spikes.
    pub async fn embed_query(&self, query: &str) -> CoreResult<Vec<u8>> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err(CoreError::InvalidArgument("search query cannot be empty".into()));
        }
        let capped: String = trimmed.chars().take(500).collect();
        let url = format!("{}/api/v1/embed/query", self.base_url);
        let resp = self
            .http
            .post(&url)
            .bearer_auth(&self.master_token)
            .timeout(Duration::from_millis(3500))
            .json(&EmbedQueryRequest { query: capped })
            .send()
            .await
            .map_err(|e| CoreError::Sync(format!("请求查询向量失败: {e}")))?;

        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let body = read_bounded_error_body(resp).await;
            return Err(CoreError::Sync(format!(
                "获取查询向量失败 (HTTP {status}): {body}"
            )));
        }

        let body: EmbedQueryResponse = resp
            .json()
            .await
            .map_err(|e| CoreError::Sync(format!("解析查询向量响应失败: {e}")))?;
        if body.dim != EMBEDDING_DIM {
            return Err(CoreError::Sync(format!(
                "查询向量维度不匹配: expected {EMBEDDING_DIM}, got {}",
                body.dim
            )));
        }
        decode_embedding_b64(&body.embedding_i8)
    }
}

async fn read_bounded_bytes(mut resp: reqwest::Response, max_bytes: usize) -> CoreResult<Vec<u8>> {
    let mut buf = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| CoreError::Sync(format!("读取响应流失败: {e}")))?
    {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(CoreError::Sync("响应体积超过允许上限".into()));
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

async fn read_bounded_error_body(resp: reqwest::Response) -> String {
    match read_bounded_bytes(resp, MAX_ERROR_BODY_BYTES).await {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => "<error body truncated>".to_string(),
    }
}

/// Wait (up to 30s) for the cross-process sync lock so the desktop app and `cooldog` CLI never run
/// overlapping sync cycles against the same data directory.
async fn acquire_process_sync_lock(store: &Mutex<CoolDogStore>) -> CoreResult<SyncProcessLock> {
    const WAIT_BUDGET: Duration = Duration::from_secs(30);
    const POLL_INTERVAL: Duration = Duration::from_millis(200);
    let deadline = std::time::Instant::now() + WAIT_BUDGET;
    loop {
        let attempt = lock_store(store)?.try_acquire_sync_lock()?;
        if let Some(lock) = attempt {
            return Ok(lock);
        }
        if std::time::Instant::now() >= deadline {
            return Err(CoreError::Sync(
                "另一个进程（桌面端或 cooldog CLI）正在同步，请稍后重试".into(),
            ));
        }
        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

fn lock_store<'a>(
    store: &'a Mutex<CoolDogStore>,
) -> CoreResult<std::sync::MutexGuard<'a, CoolDogStore>> {
    store
        .lock()
        .map_err(|_| CoreError::Sync("store mutex poisoned".into()))
}
