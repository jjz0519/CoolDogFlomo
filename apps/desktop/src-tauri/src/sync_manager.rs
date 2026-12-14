use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use core_rs::time::now_utc_iso;
use core_rs::{
    sanitize_image_mime, validate_safe_id, CoolDogStore, SyncClient, SyncClientConfig, SyncReport,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex as AsyncMutex, MutexGuard as AsyncMutexGuard};

pub const EVENT_SYNC_STATE: &str = "sync-state-changed";
pub const EVENT_SYNC_DATA_UPDATED: &str = "sync-data-updated";
/// Minimum cooldown between focus-triggered pulls so Alt-Tabbing or closing file pickers
/// doesn't fire back-to-back redundant HTTP cycles.
const FOCUS_SYNC_COOLDOWN: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Default)]
pub struct SyncRuntimeConfig {
    pub enabled: bool,
    pub server_url: String,
    pub device_name: String,
    pub master_token: Option<String>,
}

impl SyncRuntimeConfig {
    pub fn has_token(&self) -> bool {
        self.master_token
            .as_deref()
            .map(|s| !s.trim().is_empty())
            .unwrap_or(false)
    }

    pub fn is_configured(&self) -> bool {
        !self.server_url.trim().is_empty() && self.has_token()
    }

    pub fn is_ready(&self) -> bool {
        self.enabled && self.is_configured()
    }

    pub fn build_client(&self) -> Result<SyncClient, String> {
        let token = self
            .master_token
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| "尚未配置 MASTER_API_TOKEN".to_string())?;
        SyncClient::new(SyncClientConfig {
            server_url: self.server_url.clone(),
            master_token: token.to_string(),
            device_name: self.device_name.clone(),
        })
        .map_err(|e| e.to_string())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct SyncStatusSnapshot {
    /// `"unconfigured"` | `"idle"` | `"syncing"` | `"synced"` | `"offline"` | `"error"`
    pub status: String,
    pub enabled: bool,
    pub configured: bool,
    pub last_sync_at: Option<String>,
    pub last_error: Option<String>,
    pub pending_count: u64,
}

#[derive(Debug)]
enum SyncCommand {
    DebouncedPush,
    FullSync,
    PullOnFocus,
    Shutdown,
}

type DownloadLockMap = HashMap<(String, bool), Arc<AsyncMutex<()>>>;

pub struct SyncManager {
    app: AppHandle,
    store: Arc<Mutex<CoolDogStore>>,
    config: Arc<RwLock<SyncRuntimeConfig>>,
    cached_client: Arc<RwLock<Option<SyncClient>>>,
    config_gen: Arc<AtomicU64>,
    status: Arc<RwLock<SyncStatusSnapshot>>,
    sync_mutex: Arc<AsyncMutex<()>>,
    download_locks: Arc<AsyncMutex<DownloadLockMap>>,
    tx: mpsc::UnboundedSender<SyncCommand>,
}

impl SyncManager {
    pub fn start(
        app: AppHandle,
        store: Arc<Mutex<CoolDogStore>>,
        initial_config: SyncRuntimeConfig,
        startup_error: Option<String>,
    ) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        let pending_count = count_total_pending(&store);
        let configured = initial_config.is_configured();
        let enabled = initial_config.enabled;
        let initial_client = if initial_config.is_ready() {
            initial_config.build_client().ok()
        } else {
            None
        };
        let initial_status = if startup_error.is_some() {
            "error"
        } else if !initial_config.is_ready() {
            "unconfigured"
        } else {
            "idle"
        };

        let mgr = Arc::new(Self {
            app,
            store,
            config: Arc::new(RwLock::new(initial_config)),
            cached_client: Arc::new(RwLock::new(initial_client)),
            config_gen: Arc::new(AtomicU64::new(1)),
            status: Arc::new(RwLock::new(SyncStatusSnapshot {
                status: initial_status.to_string(),
                enabled,
                configured,
                last_sync_at: None,
                last_error: startup_error,
                pending_count,
            })),
            sync_mutex: Arc::new(AsyncMutex::new(())),
            download_locks: Arc::new(AsyncMutex::new(HashMap::new())),
            tx,
        });

        let worker_mgr = Arc::clone(&mgr);
        tauri::async_runtime::spawn(async move {
            worker_mgr.run_loop(rx).await;
        });

        // Startup sync (Section 5)
        if mgr.is_ready() {
            let _ = mgr.tx.send(SyncCommand::FullSync);
        }

        mgr
    }

    pub fn shutdown(&self) {
        let _ = self.tx.send(SyncCommand::Shutdown);
    }

    /// Acquire the exclusive sync cycle mutex so config changes / resyncs / cursor resets never
    /// race against an in-flight `SyncClient::sync_once`.
    pub async fn lock_sync_cycle(&self) -> AsyncMutexGuard<'_, ()> {
        self.sync_mutex.lock().await
    }

    pub fn is_ready(&self) -> bool {
        self.config
            .read()
            .map(|c| c.is_ready())
            .unwrap_or(false)
    }

    /// Return a clone of the shared `SyncClient` when cloud sync is enabled and configured.
    pub fn active_client(&self) -> Option<SyncClient> {
        self.cached_client.read().ok().and_then(|g| g.clone())
    }

    pub fn status_snapshot(&self) -> SyncStatusSnapshot {
        let pending = count_total_pending(&self.store);
        let mut snap = self
            .status
            .read()
            .map(|s| s.clone())
            .unwrap_or(SyncStatusSnapshot {
                status: "unconfigured".into(),
                enabled: false,
                configured: false,
                last_sync_at: None,
                last_error: None,
                pending_count: 0,
            });
        snap.pending_count = pending;
        snap
    }

    pub fn update_config(&self, next: SyncRuntimeConfig) -> SyncStatusSnapshot {
        let ready = next.is_ready();
        let configured = next.is_configured();
        let enabled = next.enabled;
        let next_client = if ready {
            next.build_client().ok()
        } else {
            None
        };

        self.config_gen.fetch_add(1, Ordering::AcqRel);
        if let Ok(mut cfg) = self.config.write() {
            *cfg = next;
        }
        if let Ok(mut cli) = self.cached_client.write() {
            *cli = next_client;
        }
        if let Ok(mut st) = self.status.write() {
            st.enabled = enabled;
            st.configured = configured;
            if !ready {
                st.status = "unconfigured".into();
                st.last_error = None;
            } else if st.status == "unconfigured" {
                st.status = "idle".into();
            }
        }
        let snap = self.status_snapshot();
        self.emit_status(&snap);
        if ready {
            let _ = self.tx.send(SyncCommand::FullSync);
        }
        snap
    }

    /// Notify sync coordinator after any local SQLite write (triggers 2-second debounced push).
    pub fn notify_local_write(&self) {
        let snap = self.status_snapshot();
        self.emit_status(&snap);
        if self.is_ready() {
            let _ = self.tx.send(SyncCommand::DebouncedPush);
        }
    }

    pub fn request_focus_sync(&self) {
        if self.is_ready() {
            let _ = self.tx.send(SyncCommand::PullOnFocus);
        }
    }

    /// Execute an immediate full sync cycle and return its `SyncReport`.
    pub async fn sync_now(&self) -> Result<SyncReport, String> {
        self.execute_sync(false).await
    }

    /// Reset local pull cursors and immediately run a full sync cycle to re-pull cloud records
    /// (e.g. backfilling missing 256B embeddings) without re-pushing local data.
    pub async fn reset_cursors_and_sync(&self) -> Result<SyncReport, String> {
        let _guard = self.sync_mutex.lock().await;
        {
            let store = self
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?;
            store.reset_sync_cursors().map_err(|e| e.to_string())?;
        }
        self.execute_sync_locked(false).await
    }

    /// Read attachment bytes from local cache, or fetch on-demand from Cloud Run Drive proxy and cache locally.
    /// Returns `(sanitized_mime, bytes, is_fallback)` where `is_fallback == true` when serving the
    /// alternate variant (e.g. thumbnail when offline for a full-size request) so callers do not
    /// cache fallback bytes immutably.
    pub async fn get_or_fetch_attachment_bytes(
        &self,
        attachment_id: &str,
        thumb: bool,
    ) -> Result<(String, Vec<u8>, bool), String> {
        validate_safe_id(attachment_id, "attachment_id").map_err(|e| e.to_string())?;

        // Fast path: check local SQLite record & exact local cache first.
        // Crucially, NEVER issue a remote GET unless the attachment exists in local SQLite!
        let (has_remote, has_exact) = {
            let guard = self
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?;
            let att = guard
                .get_attachment(attachment_id)
                .map_err(|e| e.to_string())?;
            let exact = if thumb {
                att.local_thumb_path.is_some()
            } else {
                att.local_path.is_some()
            };
            if exact {
                if let Ok((mime, bytes)) = guard.read_attachment_bytes(attachment_id, thumb) {
                    return Ok((sanitize_image_mime(&mime), bytes, false));
                }
            }
            let remote = if thumb {
                att.thumb_drive_file_id.is_some() || att.drive_file_id.is_some()
            } else {
                att.drive_file_id.is_some()
            };
            (remote, exact)
        };

        // Single-flight per-(attachment_id, thumb) lock to deduplicate concurrent downloads.
        if has_remote && !has_exact {
            let key = (attachment_id.to_string(), thumb);
            let entry_lock = {
                let mut map = self.download_locks.lock().await;
                Arc::clone(map.entry(key.clone()).or_insert_with(|| Arc::new(AsyncMutex::new(()))))
            };
            let _dl_guard = entry_lock.lock().await;

            // Re-check cache after acquiring single-flight lock (another request may have cached it).
            if let Ok(guard) = self.store.lock() {
                if let Ok(att) = guard.get_attachment(attachment_id) {
                    let now_exact = if thumb {
                        att.local_thumb_path.is_some()
                    } else {
                        att.local_path.is_some()
                    };
                    if now_exact {
                        if let Ok((mime, bytes)) = guard.read_attachment_bytes(attachment_id, thumb) {
                            return Ok((sanitize_image_mime(&mime), bytes, false));
                        }
                    }
                }
            }

            let client_opt = self.cached_client.read().ok().and_then(|c| c.clone());
            if let Some(client) = client_opt {
                if let Ok((mime, bytes)) = client
                    .ensure_attachment_bytes(&self.store, attachment_id, thumb)
                    .await
                {
                    return Ok((sanitize_image_mime(&mime), bytes, false));
                }
            }
        }

        // Fallback to whichever local variant exists (e.g., thumbnail when offline).
        let guard = self
            .store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?;
        let (mime, bytes) = guard
            .read_attachment_bytes(attachment_id, thumb)
            .map_err(|e| e.to_string())?;
        Ok((sanitize_image_mime(&mime), bytes, true))
    }

    async fn run_loop(self: Arc<Self>, mut rx: mpsc::UnboundedReceiver<SyncCommand>) {
        // Foreground periodic sync every 5 minutes (Section 5)
        let periodic_interval = Duration::from_secs(300);
        let mut next_periodic = tokio::time::Instant::now() + periodic_interval;
        let mut debounce_deadline: Option<tokio::time::Instant> = None;
        let mut last_focus_sync: Option<Instant> = None;

        loop {
            let wake_at = match debounce_deadline {
                Some(d) if d < next_periodic => d,
                _ => next_periodic,
            };

            match tokio::time::timeout_at(wake_at, rx.recv()).await {
                Ok(Some(cmd)) => match cmd {
                    SyncCommand::Shutdown => break,
                    SyncCommand::DebouncedPush => {
                        // 2-second debounce after local edits (Section 5)
                        debounce_deadline =
                            Some(tokio::time::Instant::now() + Duration::from_secs(2));
                    }
                    SyncCommand::FullSync => {
                        debounce_deadline = None;
                        let _ = self.execute_sync(false).await;
                        next_periodic = tokio::time::Instant::now() + periodic_interval;
                        self.drain_redundant_focus(&mut rx);
                    }
                    SyncCommand::PullOnFocus => {
                        if last_focus_sync.is_some_and(|t| t.elapsed() < FOCUS_SYNC_COOLDOWN) {
                            continue;
                        }
                        last_focus_sync = Some(Instant::now());
                        let has_pending = count_total_pending(&self.store) > 0;
                        if has_pending {
                            // Clear pending debounce timer since we are running a full sync now.
                            debounce_deadline = None;
                        }
                        let _ = self.execute_sync(!has_pending).await;
                        next_periodic = tokio::time::Instant::now() + periodic_interval;
                        self.drain_redundant_focus(&mut rx);
                    }
                },
                Ok(None) => break,
                Err(_) => {
                    let now = tokio::time::Instant::now();
                    if debounce_deadline.is_some_and(|d| now >= d) {
                        debounce_deadline = None;
                        let _ = self.execute_sync(false).await;
                        next_periodic = tokio::time::Instant::now() + periodic_interval;
                    } else if now >= next_periodic {
                        if self.is_ready() {
                            let _ = self.execute_sync(false).await;
                        }
                        next_periodic = tokio::time::Instant::now() + periodic_interval;
                    }
                }
            }
        }
    }

    fn drain_redundant_focus(&self, rx: &mut mpsc::UnboundedReceiver<SyncCommand>) {
        // Coalesce any duplicate PullOnFocus signals queued while a sync cycle was running.
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                SyncCommand::PullOnFocus => continue,
                other => {
                    let _ = self.tx.send(other);
                    break;
                }
            }
        }
    }

    async fn execute_sync(&self, pull_only: bool) -> Result<SyncReport, String> {
        let _guard = self.sync_mutex.lock().await;
        self.execute_sync_locked(pull_only).await
    }

    async fn execute_sync_locked(&self, pull_only: bool) -> Result<SyncReport, String> {
        let gen_before = self.config_gen.load(Ordering::Acquire);

        let client = self
            .cached_client
            .read()
            .map_err(|_| "client lock poisoned".to_string())?
            .clone()
            .ok_or_else(|| "云端同步未启用或配置不完整".to_string())?;

        self.set_state("syncing", None, None);

        let res = if pull_only {
            client.pull_only(&self.store).await
        } else {
            client.sync_once(&self.store).await
        };

        // If config changed while syncing (e.g. disabled / token cleared), do not clobber status.
        if self.config_gen.load(Ordering::Acquire) != gen_before {
            return res.map_err(|e| e.to_string());
        }

        match res {
            Ok(report) => {
                if report.failed_uploads > 0 {
                    // Text sync succeeded; surface the image upload problem without hiding it.
                    let msg = format!(
                        "{} 张图片上传失败：{}",
                        report.failed_uploads,
                        report.upload_error.as_deref().unwrap_or("未知错误")
                    );
                    self.set_state("error", Some(now_utc_iso()), Some(msg));
                } else {
                    self.set_state("synced", Some(now_utc_iso()), None);
                }
                if report.has_remote_changes() {
                    let _ = self.app.emit(EVENT_SYNC_DATA_UPDATED, &report);
                }
                Ok(report)
            }
            Err(err) => {
                let msg = err.to_string();
                let next_status = if is_likely_offline(&msg) {
                    "offline"
                } else {
                    "error"
                };
                self.set_state(next_status, None, Some(msg.clone()));
                Err(msg)
            }
        }
    }

    fn set_state(&self, status: &str, last_sync_at: Option<String>, last_error: Option<String>) {
        if let Ok(mut st) = self.status.write() {
            st.status = status.to_string();
            if let Some(ts) = last_sync_at {
                st.last_sync_at = Some(ts);
            }
            st.last_error = last_error;
        }
        let snap = self.status_snapshot();
        self.emit_status(&snap);
    }

    fn emit_status(&self, snap: &SyncStatusSnapshot) {
        let _ = self.app.emit(EVENT_SYNC_STATE, snap);
    }
}

fn count_total_pending(store: &Mutex<CoolDogStore>) -> u64 {
    store
        .lock()
        .ok()
        .map(|s| {
            let outbox = s.count_pending_outbox().unwrap_or(0);
            let uploads = s.count_pending_attachment_uploads().unwrap_or(0);
            outbox.saturating_add(uploads)
        })
        .unwrap_or(0)
}

fn is_likely_offline(msg: &str) -> bool {
    let lower = msg.to_ascii_lowercase();
    lower.contains("dns")
        || lower.contains("connect")
        || lower.contains("timed out")
        || lower.contains("timeout")
        || lower.contains("network")
        || lower.contains("unreachable")
        || lower.contains("无法连接")
}
