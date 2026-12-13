use std::sync::Mutex;

use core_rs::{
    parse_content, CoolDogStore, CoreError, CreateMemoInput, HeatmapDay, ListMemosQuery, Memo,
    MemoDetail, MemoViewFilter, OverviewStats, TagTreeNode, UpdateMemoInput,
};
use thiserror::Error;

uniffi::setup_scaffolding!();

#[derive(Debug, Error, uniffi::Error)]
pub enum FfiError {
    #[error("Database error: {msg}")]
    Database { msg: String },
    #[error("Not found: {msg}")]
    NotFound { msg: String },
    #[error("Invalid argument: {msg}")]
    InvalidArgument { msg: String },
    #[error("Internal error: {msg}")]
    Internal { msg: String },
}

impl From<CoreError> for FfiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::Database(e) => FfiError::Database { msg: e.to_string() },
            CoreError::NotFound(msg) => FfiError::NotFound { msg },
            CoreError::InvalidArgument(msg) => {
                FfiError::InvalidArgument { msg }
            }
            other => FfiError::Internal {
                msg: other.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMemo {
    pub id: String,
    pub content: String,
    pub content_hash: String,
    pub tags: Vec<String>,
    pub referenced_ids: Vec<String>,
    pub annotation_of: Option<String>,
    pub is_pinned: bool,
    pub is_starred: bool,
    pub created_at: String,
    pub updated_at: String,
    pub deleted_at: Option<String>,
}

impl From<Memo> for FfiMemo {
    fn from(m: Memo) -> Self {
        Self {
            id: m.id,
            content: m.content,
            content_hash: m.content_hash,
            tags: m.tags,
            referenced_ids: m.referenced_ids,
            annotation_of: m.annotation_of,
            is_pinned: m.is_pinned,
            is_starred: m.is_starred,
            created_at: m.created_at,
            updated_at: m.updated_at,
            deleted_at: m.deleted_at,
        }
    }
}

impl From<MemoDetail> for FfiMemo {
    fn from(d: MemoDetail) -> Self {
        Self::from(d.memo)
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiTagNode {
    pub name: String,
    pub full_path: String,
    pub count: u32,
    pub is_pinned: bool,
    pub children: Vec<FfiTagNode>,
}

impl From<TagTreeNode> for FfiTagNode {
    fn from(n: TagTreeNode) -> Self {
        Self {
            name: n.name,
            full_path: n.full_path,
            count: n.count,
            is_pinned: n.is_pinned,
            children: n.children.into_iter().map(FfiTagNode::from).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiOverviewStats {
    pub total_memos: u32,
    pub total_tags: u32,
    pub total_days: u32,
    pub trash_count: u32,
}

impl From<OverviewStats> for FfiOverviewStats {
    fn from(s: OverviewStats) -> Self {
        Self {
            total_memos: s.total_memos,
            total_tags: s.total_tags,
            total_days: s.total_days,
            trash_count: s.trash_count,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiHeatmapDay {
    pub date: String,
    pub count: u32,
    pub level: u8,
}

impl From<HeatmapDay> for FfiHeatmapDay {
    fn from(h: HeatmapDay) -> Self {
        Self {
            date: h.date,
            count: h.count,
            level: h.level,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiParseResult {
    pub tags: Vec<String>,
    pub explicit_tags: Vec<String>,
    pub referenced_ids: Vec<String>,
}

#[uniffi::export]
pub fn parse_memo_syntax(content: String) -> FfiParseResult {
    let parsed = parse_content(&content);
    FfiParseResult {
        tags: parsed.tags,
        explicit_tags: parsed.explicit_tags,
        referenced_ids: parsed.referenced_ids,
    }
}

#[derive(uniffi::Object)]
pub struct CoolDogClient {
    store: Mutex<CoolDogStore>,
}

#[uniffi::export]
impl CoolDogClient {
    #[uniffi::constructor]
    pub fn open(data_dir: String) -> Result<Self, FfiError> {
        let store = CoolDogStore::open(data_dir)?;
        Ok(Self {
            store: Mutex::new(store),
        })
    }

    pub fn create_memo(
        &self,
        content: String,
        annotation_of: Option<String>,
    ) -> Result<FfiMemo, FfiError> {
        let guard = self.lock_store()?;
        let detail = guard.create_memo(CreateMemoInput {
            content,
            annotation_of,
            ..Default::default()
        })?;
        Ok(detail.into())
    }

    pub fn get_memo(&self, id: String) -> Result<FfiMemo, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_memo(&id)?.into())
    }

    pub fn list_memos(
        &self,
        tag: Option<String>,
        search: Option<String>,
        date: Option<String>,
        limit: u32,
    ) -> Result<Vec<FfiMemo>, FfiError> {
        let guard = self.lock_store()?;
        let tags = tag.into_iter().collect();
        let list = guard.list_memos_light(&ListMemosQuery {
            view: MemoViewFilter::All,
            tags,
            date,
            search,
            limit: Some(limit.clamp(1, 500)),
            ..Default::default()
        })?;
        Ok(list.into_iter().map(FfiMemo::from).collect())
    }

    pub fn update_memo(&self, id: String, content: String) -> Result<FfiMemo, FfiError> {
        let guard = self.lock_store()?;
        let detail = guard.update_memo(
            &id,
            UpdateMemoInput {
                content: Some(content),
                ..Default::default()
            },
        )?;
        Ok(detail.into())
    }

    pub fn soft_delete_memo(&self, id: String) -> Result<(), FfiError> {
        let guard = self.lock_store()?;
        guard.soft_delete_memo(&id)?;
        Ok(())
    }

    pub fn restore_memo(&self, id: String) -> Result<FfiMemo, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.restore_memo(&id)?.into())
    }

    pub fn purge_memo(&self, id: String) -> Result<(), FfiError> {
        let guard = self.lock_store()?;
        guard.purge_memo(&id)?;
        Ok(())
    }

    pub fn toggle_pin(&self, id: String) -> Result<FfiMemo, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.toggle_pin(&id)?.into())
    }

    pub fn toggle_star(&self, id: String) -> Result<FfiMemo, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.toggle_star(&id)?.into())
    }

    pub fn get_tag_tree(&self) -> Result<Vec<FfiTagNode>, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard
            .get_tag_tree()?
            .into_iter()
            .map(FfiTagNode::from)
            .collect())
    }

    pub fn get_overview_stats(&self) -> Result<FfiOverviewStats, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_overview_stats()?.into())
    }

    pub fn get_heatmap(&self, days: u32) -> Result<Vec<FfiHeatmapDay>, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard
            .get_heatmap(days)?
            .into_iter()
            .map(FfiHeatmapDay::from)
            .collect())
    }
}

impl CoolDogClient {
    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, CoolDogStore>, FfiError> {
        self.store.lock().map_err(|_| FfiError::Internal {
            msg: "store mutex poisoned".into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn uniffi_crud_smoke() {
        let dir = TempDir::new().unwrap();
        let client = CoolDogClient::open(dir.path().to_string_lossy().to_string()).unwrap();

        let created = client
            .create_memo("Android UniFFI 冒烟测试 #移动/安卓".into(), None)
            .unwrap();
        assert_eq!(created.tags, vec!["移动", "移动/安卓"]);

        let fetched = client.get_memo(created.id.clone()).unwrap();
        assert_eq!(fetched.content, created.content);

        let listed = client
            .list_memos(Some("移动".into()), Some("冒烟".into()), None, 50)
            .unwrap();
        assert_eq!(listed.len(), 1);

        let updated = client
            .update_memo(created.id.clone(), "更新后的内容 #移动/安卓".into())
            .unwrap();
        assert!(updated.content.contains("更新后的内容"));

        client.soft_delete_memo(created.id.clone()).unwrap();
        let listed_after_del = client.list_memos(None, None, None, 50).unwrap();
        assert!(listed_after_del.is_empty());

        client.purge_memo(created.id).unwrap();
    }
}
