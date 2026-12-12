use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use core_rs::time::now_utc_iso;
use tokio::sync::{Mutex, RwLock};

use crate::drive::{DriveFileMeta, DriveStorage};
use crate::error::{ServerError, ServerResult};
use crate::repository::CloudRepository;

#[derive(Debug, Clone)]
pub struct MemoryDriveFile {
    pub id: String,
    pub folder_id: String,
    pub name: String,
    pub mime_type: String,
    pub bytes: Vec<u8>,
    pub update_count: u32,
    pub modified_time: String,
}

#[derive(Default)]
struct MemoryDriveState {
    next_id: u64,
    /// full_path -> folder_id
    folders_by_path: HashMap<String, String>,
    /// file_id -> file
    files: HashMap<String, MemoryDriveFile>,
}

/// In-memory Google Drive implementation for fast deterministic integration tests & local dev.
#[derive(Clone, Default)]
pub struct MemoryDriveStorage {
    state: Arc<RwLock<MemoryDriveState>>,
    folder_lock: Arc<Mutex<()>>,
}

impl MemoryDriveStorage {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn get_file_by_path(&self, folder_path: &str, file_name: &str) -> Option<MemoryDriveFile> {
        let guard = self.state.read().await;
        let folder_id = guard.folders_by_path.get(folder_path)?;
        guard
            .files
            .values()
            .find(|f| &f.folder_id == folder_id && f.name == file_name)
            .cloned()
    }

    pub async fn get_file_by_id(&self, file_id: &str) -> Option<MemoryDriveFile> {
        self.state.read().await.files.get(file_id).cloned()
    }

    pub async fn all_files(&self) -> Vec<MemoryDriveFile> {
        self.state.read().await.files.values().cloned().collect()
    }

    pub async fn folder_count(&self) -> usize {
        self.state.read().await.folders_by_path.len()
    }
}

#[async_trait]
impl DriveStorage for MemoryDriveStorage {
    async fn ensure_folder_path(
        &self,
        repo: &dyn CloudRepository,
        segments: &[&str],
    ) -> ServerResult<String> {
        let full_path = segments.join("/");
        if let Some(cached) = repo.get_drive_folder_id(&full_path).await? {
            return Ok(cached);
        }

        let _lock = self.folder_lock.lock().await;
        if let Some(cached) = repo.get_drive_folder_id(&full_path).await? {
            return Ok(cached);
        }

        let mut current_path = String::new();
        let mut last_id = None;
        for seg in segments {
            if !current_path.is_empty() {
                current_path.push('/');
            }
            current_path.push_str(seg);

            if let Some(existing) = repo.get_drive_folder_id(&current_path).await? {
                last_id = Some(existing);
                continue;
            }

            let mut guard = self.state.write().await;
            let fid = if let Some(found) = guard.folders_by_path.get(&current_path) {
                found.clone()
            } else {
                guard.next_id += 1;
                let id = format!("mem_folder_{}", guard.next_id);
                guard.folders_by_path.insert(current_path.clone(), id.clone());
                id
            };
            drop(guard);

            repo.set_drive_folder_id(&current_path, &fid).await?;
            last_id = Some(fid);
        }

        last_id.ok_or_else(|| ServerError::BadRequest("empty folder path".into()))
    }

    async fn upload_or_update_file(
        &self,
        folder_id: &str,
        file_name: &str,
        existing_file_id: Option<&str>,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> ServerResult<String> {
        let mut guard = self.state.write().await;
        if let Some(fid) = existing_file_id {
            if let Some(existing) = guard.files.get_mut(fid) {
                existing.bytes = bytes;
                existing.mime_type = mime_type.to_string();
                existing.update_count += 1;
                existing.modified_time = now_utc_iso();
                return Ok(fid.to_string());
            }
        }
        guard.next_id += 1;
        let id = format!("mem_file_{}", guard.next_id);
        guard.files.insert(
            id.clone(),
            MemoryDriveFile {
                id: id.clone(),
                folder_id: folder_id.to_string(),
                name: file_name.to_string(),
                mime_type: mime_type.to_string(),
                bytes,
                update_count: 1,
                modified_time: now_utc_iso(),
            },
        );
        Ok(id)
    }

    async fn find_file_in_folder(
        &self,
        folder_id: &str,
        file_name: &str,
    ) -> ServerResult<Option<String>> {
        let guard = self.state.read().await;
        Ok(guard
            .files
            .values()
            .find(|f| f.folder_id == folder_id && f.name == file_name)
            .map(|f| f.id.clone()))
    }

    async fn download_file(&self, file_id: &str) -> ServerResult<(String, Vec<u8>)> {
        let guard = self.state.read().await;
        let f = guard
            .files
            .get(file_id)
            .ok_or_else(|| ServerError::NotFound(format!("Drive file {file_id} not found")))?;
        Ok((f.mime_type.clone(), f.bytes.clone()))
    }

    async fn delete_file(&self, file_id: &str) -> ServerResult<()> {
        self.state.write().await.files.remove(file_id);
        Ok(())
    }

    async fn list_files_in_folder(&self, folder_id: &str) -> ServerResult<Vec<DriveFileMeta>> {
        let guard = self.state.read().await;
        let mut list: Vec<DriveFileMeta> = guard
            .files
            .values()
            .filter(|f| f.folder_id == folder_id)
            .map(|f| DriveFileMeta {
                id: f.id.clone(),
                name: f.name.clone(),
                mime_type: f.mime_type.clone(),
                modified_time: Some(f.modified_time.clone()),
            })
            .collect();
        list.sort_by(|a, b| b.name.cmp(&a.name));
        Ok(list)
    }
}
