pub mod google;
pub mod memory;

use async_trait::async_trait;

use crate::error::ServerResult;
use crate::repository::CloudRepository;

#[derive(Debug, Clone)]
pub struct DriveFileMeta {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    pub modified_time: Option<String>,
}

#[async_trait]
pub trait DriveStorage: Send + Sync {
    /// Ensure a nested folder path under Google Drive root (e.g. `["CoolDogFlomo", "Memos", "2026"]`)
    /// exists idempotently, using `repo`'s `drive_folders` cache + lookup-before-create + lock.
    async fn ensure_folder_path(
        &self,
        repo: &dyn CloudRepository,
        segments: &[&str],
    ) -> ServerResult<String>;

    /// Create a new file in `folder_id`, or overwrite `existing_file_id` in place if provided
    /// (falling back to creating a new file if `existing_file_id` returns 404).
    /// Returns the Google Drive `file_id`.
    async fn upload_or_update_file(
        &self,
        folder_id: &str,
        file_name: &str,
        existing_file_id: Option<&str>,
        mime_type: &str,
        bytes: Vec<u8>,
    ) -> ServerResult<String>;

    /// Find a non-trashed file named `file_name` directly inside `folder_id` (used to reuse a file
    /// from an earlier, partially failed upload instead of creating a same-named duplicate).
    async fn find_file_in_folder(
        &self,
        folder_id: &str,
        file_name: &str,
    ) -> ServerResult<Option<String>>;

    /// Download raw file bytes from Google Drive by `file_id`.
    async fn download_file(&self, file_id: &str) -> ServerResult<(String, Vec<u8>)>;

    /// Permanently delete a file from Google Drive (404 treated as already deleted -> Ok).
    async fn delete_file(&self, file_id: &str) -> ServerResult<()>;

    /// List non-trashed files directly inside `folder_id`, sorted by name descending.
    async fn list_files_in_folder(&self, folder_id: &str) -> ServerResult<Vec<DriveFileMeta>>;
}
