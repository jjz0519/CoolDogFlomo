use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use core_rs::time::now_utc_iso;
use core_rs::{CoolDogStore, SyncClient, SyncClientConfig, SyncReport};
use serde::Serialize;
use tauri::{AppHandle, Emitter};
use tokio::sync::{mpsc, Mutex as AsyncMutex};

pub const EVENT_SYNC_STATE: &str = "sync-state-changed";
pub const EVENT_SYNC_DATA_UPDATED: &str = "sync-data-updated";

#[derive(Debug, Clone, Default)]
pub struct SyncRuntimeConfig {
    pub enabled: bool,
    pub server_url: String,
    pub device_name: String,
    pub master_token: Option<String>,
}

impl SyncRuntimeConfig {
    pub fn is_ready(&self) -> bool {
        self.enabled
            && !self.server_url.trim().is_empty()
            && self
                .master_token
                .as_deref()
                .map(|s| !s.trim().is_empty())
                .unwrap_or(false)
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
}

pub struct SyncManager {
    app: AppHandle,
    store: Arc<Mutex<CoolDogStore>>,
    config: Arc<RwLock<SyncRuntimeConfig>>,
    status: Arc<RwLock<SyncStatusSnapshot>>,
    sync_mutex: Arc<AsyncMutex<()>>,
    tx: mpsc::UnboundedSender<SyncCommand>,
}

impl SyncManager {
    pub fn start(
        app: AppHandle,
        store: Arc<Mutex<CoolDogStore>>,
        initial_config: SyncRuntimeConfig,
    ) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        let pending_count = store
            .lock()
            .ok()
            .and_then(|s| s.count_pending_outbox().ok())
            .unwrap_or(0);
        let configured = !initial_config.server_url.trim().is_empty()
            && initial_config.master_token.is_some();
        let initial_status = if !initial_config.is_ready() {
            "unconfigured"
        } else {
            "idle"
        };

        let mgr = Arc::new(Self {
            app,
            store,
            config: Arc::new(RwLock::new(initial_config)),
            status: Arc::new(RwLock::new(SyncStatusSnapshot {
                status: initial_status.to_string(),
                enabled: initial_status != "unconfigured",
                configured,
                last_sync_at: None,
                last_error: None,
                pending_count,
            })),
            sync_mutex: Arc::new(AsyncMutex::new(())),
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

    pub fn is_ready(&self) -> bool {
        self.config
            .read()
            .map(|c| c.is_ready())
            .unwrap_or(false)
    }

    pub fn status_snapshot(&self) -> SyncStatusSnapshot {
        let pending = self
            .store
            .lock()
            .ok()
            .and_then(|s| s.count_pending_outbox().ok())
            .unwrap_or(0);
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
        let configured = !next.server_url.trim().is_empty() && next.master_token.is_some();
        let enabled = next.enabled;
        if let Ok(mut cfg) = self.config.write() {
            *cfg = next;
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

    /// Read attachment bytes from local cache, or fetch on-demand from Cloud Run Drive proxy and cache locally.
    pub fn get_or_fetch_attachment_bytes(
        &self,
        attachment_id: &str,
        thumb: bool,
    ) -> Result<(String, Vec<u8>), String> {
        // Fast path: check local cache first without touching network
        if let Ok(guard) = self.store.lock() {
            if let Ok(att) = guard.get_attachment(attachment_id) {
                let has_requested = if thumb {
                    att.local_thumb_path.is_some()
                } else {
                    att.local_path.is_some()
                };
                if has_requested {
                    if let Ok(bytes) = guard.read_attachment_bytes(attachment_id, thumb) {
                        return Ok(bytes);
                    }
                }
            }
        }

        // On-demand remote fetch if sync client is configured
        let cfg = self
            .config
            .read()
            .map(|c| c.clone())
            .map_err(|_| "config lock poisoned".to_string())?;
        if cfg.is_ready() {
            if let Ok(client) = cfg.build_client() {
                let store = Arc::clone(&self.store);
                let id = attachment_id.to_string();
                let fetched = tauri::async_runtime::block_on(async move {
                    client.ensure_attachment_bytes(&store, &id, thumb).await
                });
                if let Ok(pair) = fetched {
                    return Ok(pair);
                }
            }
        }

        // Fallback to whichever local variant exists (e.g. thumb when offline)
        let guard = self
            .store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?;
        guard
            .read_attachment_bytes(attachment_id, thumb)
            .map_err(|e| e.to_string())
    }

    async fn run_loop(self: Arc<Self>, mut rx: mpsc::UnboundedReceiver<SyncCommand>) {
        // Foreground periodic sync every 5 minutes (Section 5)
        let periodic_interval = Duration::from_secs(300);
        let mut next_periodic = tokio::time::Instant::now() + periodic_interval;
        let mut debounce_deadline: Option<tokio::time::Instant> = None;

        loop {
            let wake_at = match debounce_deadline {
                Some(d) if d < next_periodic => d,
                _ => next_periodic,
            };

            match tokio::time::timeout_at(wake_at, rx.recv()).await {
                Ok(Some(cmd)) => match cmd {
                    SyncCommand::DebouncedPush => {
                        // 2-second debounce after local edits (Section 5)
                        debounce_deadline =
                            Some(tokio::time::Instant::now() + Duration::from_secs(2));
                    }
                    SyncCommand::FullSync => {
                        debounce_deadline = None;
                        let _ = self.execute_sync(false).await;
                        next_periodic = tokio::time::Instant::now() + periodic_interval;
                    }
                    SyncCommand::PullOnFocus => {
                        let has_pending = self
                            .store
                            .lock()
                            .ok()
                            .and_then(|s| s.count_pending_outbox().ok())
                            .unwrap_or(0)
                            > 0;
                        let _ = self.execute_sync(!has_pending).await;
                        next_periodic = tokio::time::Instant::now() + periodic_interval;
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

    async fn execute_sync(&self, pull_only: bool) -> Result<SyncReport, String> {
        let _guard = self.sync_mutex.lock().await;

        let cfg = self
            .config
            .read()
            .map(|c| c.clone())
            .map_err(|_| "config lock poisoned".to_string())?;
        if !cfg.is_ready() {
            return Err("云端同步未启用或配置不完整".into());
        }

        let client = cfg.build_client()?;
        self.set_state("syncing", None, None);

        let res = if pull_only {
            client.pull_only(&self.store).await
        } else {
            client.sync_once(&self.store).await
        };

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
