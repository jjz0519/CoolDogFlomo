use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use core_rs::{
    parse_content, process_and_save_image, sanitize_image_mime, validate_safe_id,
    validate_server_url, Attachment, CalendarStatsBundle, CoolDogStore, CoreError,
    CreateMemoInput, DailyReviewItem, DailyReviewResult, HeatmapDay, HybridSearchHit,
    HybridSearchMatchKind, HybridSearchResponse, ListMemosQuery, MemoDetail, MemoSortOrder,
    MemoSource, MemoSummary, MemoViewFilter, MonthStats, OverviewStats, RandomWalkCandidatesResult,
    ReviewRule, SyncClient, SyncClientConfig, SyncReport, TagTreeNode, UpdateMemoInput,
    WalkCandidate, WalkCandidateSource, YearStats, BUCKET_TIMEZONE,
};
use thiserror::Error;
use tokio::runtime::{Builder as TokioBuilder, Runtime};

uniffi::setup_scaffolding!();

static SHARED_RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn shared_runtime() -> Result<&'static Runtime, FfiError> {
    let init = SHARED_RUNTIME.get_or_init(|| {
        TokioBuilder::new_multi_thread()
            .worker_threads(2)
            .thread_name("cooldog-ffi-rt")
            .enable_all()
            .build()
            .map_err(|e| format!("failed to initialize async runtime: {e}"))
    });
    match init {
        Ok(rt) => Ok(rt),
        Err(msg) => Err(FfiError::Internal { msg: msg.clone() }),
    }
}

#[derive(Debug, Error, uniffi::Error)]
pub enum FfiError {
    #[error("Database error: {msg}")]
    Database { msg: String },
    #[error("Not found: {msg}")]
    NotFound { msg: String },
    #[error("Invalid argument: {msg}")]
    InvalidArgument { msg: String },
    #[error("Sync error: {msg}")]
    Sync { msg: String },
    #[error("Internal error: {msg}")]
    Internal { msg: String },
}

impl From<CoreError> for FfiError {
    fn from(err: CoreError) -> Self {
        match err {
            CoreError::Database(e) => FfiError::Database { msg: e.to_string() },
            CoreError::NotFound(msg) => FfiError::NotFound { msg },
            CoreError::InvalidArgument(msg) => FfiError::InvalidArgument { msg },
            CoreError::Sync(msg) => FfiError::Sync { msg },
            other => FfiError::Internal {
                msg: other.to_string(),
            },
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAttachment {
    pub id: String,
    pub memo_id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub sha256: String,
    pub drive_file_id: Option<String>,
    pub thumb_drive_file_id: Option<String>,
    pub drive_rel_path: String,
    pub local_path: Option<String>,
    pub local_thumb_path: Option<String>,
    pub updated_at: String,
    pub server_updated_at: Option<String>,
    pub deleted_at: Option<String>,
}

impl From<Attachment> for FfiAttachment {
    fn from(a: Attachment) -> Self {
        Self {
            id: a.id,
            memo_id: a.memo_id,
            mime_type: a.mime_type,
            width: a.width,
            height: a.height,
            size_bytes: a.size_bytes,
            sha256: a.sha256,
            drive_file_id: a.drive_file_id,
            thumb_drive_file_id: a.thumb_drive_file_id,
            drive_rel_path: a.drive_rel_path,
            local_path: a.local_path,
            local_thumb_path: a.local_thumb_path,
            updated_at: a.updated_at,
            server_updated_at: a.server_updated_at,
            deleted_at: a.deleted_at,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMemoSummary {
    pub id: String,
    pub content_preview: String,
    pub created_at: String,
    pub is_deleted: bool,
    pub is_purged: bool,
}

impl From<MemoSummary> for FfiMemoSummary {
    fn from(s: MemoSummary) -> Self {
        Self {
            id: s.id,
            content_preview: s.content_preview,
            created_at: s.created_at,
            is_deleted: s.is_deleted,
            is_purged: s.is_purged,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMemoDetail {
    pub id: String,
    pub content: String,
    pub content_hash: String,
    pub tags: Vec<String>,
    pub referenced_ids: Vec<String>,
    pub annotation_of: Option<String>,
    pub attachment_ids: Vec<String>,
    pub is_pinned: bool,
    pub is_starred: bool,
    pub review_excluded: bool,
    pub last_reviewed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub server_updated_at: Option<String>,
    pub deleted_at: Option<String>,
    pub purged_at: Option<String>,
    pub source: String,
    pub attachments: Vec<FfiAttachment>,
    pub annotation_parent: Option<FfiMemoSummary>,
    pub annotations: Vec<FfiMemoSummary>,
    pub references: Vec<FfiMemoSummary>,
    pub backlinks: Vec<FfiMemoSummary>,
}

impl From<MemoDetail> for FfiMemoDetail {
    fn from(d: MemoDetail) -> Self {
        Self {
            id: d.memo.id,
            content: d.memo.content,
            content_hash: d.memo.content_hash,
            tags: d.memo.tags,
            referenced_ids: d.memo.referenced_ids,
            annotation_of: d.memo.annotation_of,
            attachment_ids: d.memo.attachment_ids,
            is_pinned: d.memo.is_pinned,
            is_starred: d.memo.is_starred,
            review_excluded: d.memo.review_excluded,
            last_reviewed_at: d.memo.last_reviewed_at,
            created_at: d.memo.created_at,
            updated_at: d.memo.updated_at,
            server_updated_at: d.memo.server_updated_at,
            deleted_at: d.memo.deleted_at,
            purged_at: d.memo.purged_at,
            source: d.memo.source.as_str().to_string(),
            attachments: d.attachments.into_iter().map(FfiAttachment::from).collect(),
            annotation_parent: d.annotation_parent.map(FfiMemoSummary::from),
            annotations: d.annotations.into_iter().map(FfiMemoSummary::from).collect(),
            references: d.references.into_iter().map(FfiMemoSummary::from).collect(),
            backlinks: d.backlinks.into_iter().map(FfiMemoSummary::from).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiListMemosQuery {
    /// `"all"` | `"pinned_starred"` | `"trash"`
    pub view: String,
    pub tags: Vec<String>,
    pub date: Option<String>,
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    pub has_attachments: Option<bool>,
    pub is_starred: Option<bool>,
    pub is_pinned: Option<bool>,
    /// `"created_desc"` | `"created_asc"` | `"updated_desc"` | `"updated_asc"`
    pub sort: String,
    pub search: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

impl From<FfiListMemosQuery> for ListMemosQuery {
    fn from(q: FfiListMemosQuery) -> Self {
        let view = match q.view.trim().to_ascii_lowercase().as_str() {
            "pinned_starred" => MemoViewFilter::PinnedStarred,
            "trash" => MemoViewFilter::Trash,
            _ => MemoViewFilter::All,
        };
        let sort = match q.sort.trim().to_ascii_lowercase().as_str() {
            "created_asc" => MemoSortOrder::CreatedAsc,
            "updated_desc" => MemoSortOrder::UpdatedDesc,
            "updated_asc" => MemoSortOrder::UpdatedAsc,
            _ => MemoSortOrder::CreatedDesc,
        };
        Self {
            view,
            tags: q.tags,
            date: q.date,
            date_from: q.date_from,
            date_to: q.date_to,
            has_attachments: q.has_attachments,
            is_starred: q.is_starred,
            is_pinned: q.is_pinned,
            source: None,
            sort,
            search: q.search,
            limit: q.limit.map(|l| l.clamp(1, 500)),
            offset: q.offset,
        }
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
    pub char_count: u64,
    pub level: u8,
    pub dot_count: u8,
}

impl From<HeatmapDay> for FfiHeatmapDay {
    fn from(h: HeatmapDay) -> Self {
        Self {
            date: h.date,
            count: h.count,
            char_count: h.char_count,
            level: h.level,
            dot_count: h.dot_count,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiMonthStats {
    pub year: i32,
    pub month: u32,
    pub memo_count: u32,
    pub char_count: u64,
    pub active_days: u32,
    pub days: Vec<FfiHeatmapDay>,
}

impl From<MonthStats> for FfiMonthStats {
    fn from(m: MonthStats) -> Self {
        Self {
            year: m.year,
            month: m.month,
            memo_count: m.memo_count,
            char_count: m.char_count,
            active_days: m.active_days,
            days: m.days.into_iter().map(FfiHeatmapDay::from).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiYearStats {
    pub year: i32,
    pub memo_count: u32,
    pub char_count: u64,
    pub active_days: u32,
    pub months: Vec<FfiMonthStats>,
}

impl From<YearStats> for FfiYearStats {
    fn from(y: YearStats) -> Self {
        Self {
            year: y.year,
            memo_count: y.memo_count,
            char_count: y.char_count,
            active_days: y.active_days,
            months: y.months.into_iter().map(FfiMonthStats::from).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiCalendarStatsBundle {
    pub current_year: i32,
    pub current_month: u32,
    pub available_years: Vec<i32>,
    pub years: Vec<FfiYearStats>,
}

impl From<CalendarStatsBundle> for FfiCalendarStatsBundle {
    fn from(b: CalendarStatsBundle) -> Self {
        Self {
            current_year: b.current_year,
            current_month: b.current_month,
            available_years: b.available_years,
            years: b.years.into_iter().map(FfiYearStats::from).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiReviewRule {
    pub daily_count: u32,
    pub range: String,
    pub tag_whitelist: Vec<String>,
    pub tag_blacklist: Vec<String>,
}

impl From<ReviewRule> for FfiReviewRule {
    fn from(r: ReviewRule) -> Self {
        Self {
            daily_count: r.daily_count,
            range: r.range,
            tag_whitelist: r.tag_whitelist,
            tag_blacklist: r.tag_blacklist,
        }
    }
}

impl From<FfiReviewRule> for ReviewRule {
    fn from(r: FfiReviewRule) -> Self {
        Self {
            daily_count: r.daily_count,
            range: r.range,
            tag_whitelist: r.tag_whitelist,
            tag_blacklist: r.tag_blacklist,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDailyReviewItem {
    pub memo: FfiMemoDetail,
    pub reason: String,
    pub reviewed_today: bool,
}

impl From<DailyReviewItem> for FfiDailyReviewItem {
    fn from(item: DailyReviewItem) -> Self {
        Self {
            memo: item.memo.into(),
            reason: item.reason,
            reviewed_today: item.reviewed_today,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiDailyReviewResult {
    pub date: String,
    pub items: Vec<FfiDailyReviewItem>,
}

impl From<DailyReviewResult> for FfiDailyReviewResult {
    fn from(r: DailyReviewResult) -> Self {
        Self {
            date: r.date,
            items: r.items.into_iter().map(FfiDailyReviewItem::from).collect(),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiHybridSearchHit {
    pub memo: FfiMemoDetail,
    /// `"keyword"` | `"semantic"` | `"both"`
    pub match_kind: String,
    pub semantic_score: Option<f32>,
    pub rrf_score: f32,
}

impl From<HybridSearchHit> for FfiHybridSearchHit {
    fn from(h: HybridSearchHit) -> Self {
        let match_kind = match h.match_kind {
            HybridSearchMatchKind::Keyword => "keyword",
            HybridSearchMatchKind::Semantic => "semantic",
            HybridSearchMatchKind::Both => "both",
        }
        .to_string();
        Self {
            memo: h.memo.into(),
            match_kind,
            semantic_score: h.semantic_score,
            rrf_score: h.rrf_score,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiHybridSearchResponse {
    pub hits: Vec<FfiHybridSearchHit>,
    pub semantic_used: bool,
    pub semantic_fallback_reason: Option<String>,
    pub embedded_memo_count: u32,
}

impl From<HybridSearchResponse> for FfiHybridSearchResponse {
    fn from(r: HybridSearchResponse) -> Self {
        Self {
            hits: r.hits.into_iter().map(FfiHybridSearchHit::from).collect(),
            semantic_used: r.semantic_used,
            semantic_fallback_reason: r.semantic_fallback_reason,
            embedded_memo_count: r.embedded_memo_count,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiWalkCandidate {
    pub memo: FfiMemoDetail,
    /// `"semantic"` | `"random"`
    pub source: String,
    pub similarity: Option<f32>,
}

impl From<WalkCandidate> for FfiWalkCandidate {
    fn from(c: WalkCandidate) -> Self {
        let source = match c.source {
            WalkCandidateSource::Semantic => "semantic",
            WalkCandidateSource::Random => "random",
        }
        .to_string();
        Self {
            memo: c.memo.into(),
            source,
            similarity: c.similarity,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiRandomWalkCandidatesResult {
    pub candidates: Vec<FfiWalkCandidate>,
    pub used_semantic: bool,
    pub exhausted: bool,
}

impl From<RandomWalkCandidatesResult> for FfiRandomWalkCandidatesResult {
    fn from(r: RandomWalkCandidatesResult) -> Self {
        Self {
            candidates: r.candidates.into_iter().map(FfiWalkCandidate::from).collect(),
            used_semantic: r.used_semantic,
            exhausted: r.exhausted,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiSyncReport {
    pub pushed_mutations: u64,
    pub uploaded_attachments: u64,
    pub failed_uploads: u64,
    pub upload_error: Option<String>,
    pub pulled_memos: u64,
    pub pulled_attachments: u64,
    pub pulled_tags: u64,
    pub pulled_settings: u64,
    pub conflict_copies_created: u64,
    pub server_records_applied: u64,
    pub incomplete: bool,
    pub has_remote_changes: bool,
}

impl From<SyncReport> for FfiSyncReport {
    fn from(r: SyncReport) -> Self {
        let has_remote_changes = r.has_remote_changes();
        Self {
            pushed_mutations: r.pushed_mutations as u64,
            uploaded_attachments: r.uploaded_attachments as u64,
            failed_uploads: r.failed_uploads as u64,
            upload_error: r.upload_error,
            pulled_memos: r.pulled_memos as u64,
            pulled_attachments: r.pulled_attachments as u64,
            pulled_tags: r.pulled_tags as u64,
            pulled_settings: r.pulled_settings as u64,
            conflict_copies_created: r.conflict_copies_created as u64,
            server_records_applied: r.server_records_applied as u64,
            incomplete: r.incomplete,
            has_remote_changes,
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct FfiAttachmentData {
    pub mime_type: String,
    pub bytes: Vec<u8>,
    pub is_fallback: bool,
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

#[uniffi::export]
pub fn validate_sync_server_url(raw: String) -> Result<String, FfiError> {
    Ok(validate_server_url(&raw)?)
}

#[uniffi::export]
pub fn test_sync_connection(
    server_url: String,
    master_token: String,
    device_name: String,
) -> Result<(), FfiError> {
    let client = SyncClient::new(SyncClientConfig {
        server_url,
        master_token,
        device_name,
    })?;
    let rt = shared_runtime()?;
    rt.block_on(client.test_connection())?;
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SyncClientCacheKey {
    server_url: String,
    master_token: String,
    device_name: String,
}

#[derive(uniffi::Object)]
pub struct CoolDogClient {
    store: Mutex<CoolDogStore>,
    attachments_dir: PathBuf,
    sync_cycle_lock: Mutex<()>,
    cached_sync_client: Mutex<Option<(SyncClientCacheKey, SyncClient)>>,
}

#[uniffi::export]
impl CoolDogClient {
    #[uniffi::constructor]
    pub fn open(data_dir: String) -> Result<Self, FfiError> {
        let store = CoolDogStore::open(data_dir)?;
        let attachments_dir = store.attachments_dir().to_path_buf();
        Ok(Self {
            store: Mutex::new(store),
            attachments_dir,
            sync_cycle_lock: Mutex::new(()),
            cached_sync_client: Mutex::new(None),
        })
    }

    // -------------------------------------------------------------------------
    // Memos CRUD & Flags
    // -------------------------------------------------------------------------

    pub fn create_memo(
        &self,
        content: String,
        annotation_of: Option<String>,
        attachment_ids: Vec<String>,
        source: Option<String>,
    ) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        let detail = guard.create_memo(CreateMemoInput {
            content,
            annotation_of,
            attachment_ids,
            source: source
                .as_deref()
                .map(MemoSource::from_str_lossy)
                .unwrap_or_default(),
            ..Default::default()
        })?;
        Ok(detail.into())
    }

    pub fn get_memo(&self, id: String) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_memo(&id)?.into())
    }

    pub fn list_memos(&self, query: FfiListMemosQuery) -> Result<Vec<FfiMemoDetail>, FfiError> {
        let guard = self.lock_store()?;
        let list = guard.list_memos(&query.into())?;
        Ok(list.into_iter().map(FfiMemoDetail::from).collect())
    }

    pub fn hybrid_search(
        &self,
        query: FfiListMemosQuery,
        server_url: Option<String>,
        master_token: Option<String>,
        device_name: Option<String>,
        enable_semantic: bool,
    ) -> Result<FfiHybridSearchResponse, FfiError> {
        let core_query: ListMemosQuery = query.into();
        let trimmed_kw = core_query
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(String::from);

        let mut fallback_reason: Option<String> = None;
        let mut query_vec: Option<Vec<u8>> = None;

        if enable_semantic
            && trimmed_kw.is_some()
            && !matches!(core_query.view, MemoViewFilter::Trash)
        {
            let embedded_count = {
                let guard = self.lock_store()?;
                guard.count_embedded_active_memos()?
            };
            if embedded_count == 0 {
                fallback_reason = Some("本地暂无卡片向量，等待同步回填".to_string());
            } else if let (Some(url), Some(token)) = (
                server_url.filter(|s| !s.trim().is_empty()),
                master_token.filter(|s| !s.trim().is_empty()),
            ) {
                let dev = device_name.unwrap_or_else(|| "Android".to_string());
                match self.get_or_create_sync_client(url, token, dev) {
                    Ok(client) => match shared_runtime() {
                        Ok(rt) => match rt.block_on(client.embed_query(trimmed_kw.as_deref().unwrap())) {
                            Ok(v) => query_vec = Some(v),
                            Err(_) => {
                                fallback_reason =
                                    Some("离线或云端暂不可用，已降级为本地 FTS5".to_string());
                            }
                        },
                        Err(_) => {
                            fallback_reason =
                                Some("本地网络运行时不可用，已降级为本地 FTS5".to_string());
                        }
                    },
                    Err(_) => {
                        fallback_reason = Some("同步配置无效，已降级为本地 FTS5".to_string());
                    }
                }
            } else {
                fallback_reason = Some("未启用云端同步，已降级为本地 FTS5".to_string());
            }
        }

        let guard = self.lock_store()?;
        let mut resp = guard.hybrid_search(&core_query, query_vec.as_deref())?;
        if !resp.semantic_used && resp.semantic_fallback_reason.is_none() {
            resp.semantic_fallback_reason = fallback_reason;
        }
        Ok(resp.into())
    }

    pub fn update_memo(
        &self,
        id: String,
        content: Option<String>,
        add_attachment_ids: Vec<String>,
        remove_attachment_ids: Vec<String>,
        source: Option<String>,
    ) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        let detail = guard.update_memo(
            &id,
            UpdateMemoInput {
                content,
                add_attachment_ids,
                remove_attachment_ids,
                source: source.as_deref().map(MemoSource::from_str_lossy),
            },
        )?;
        Ok(detail.into())
    }

    pub fn toggle_pin(&self, id: String) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.toggle_pin(&id)?.into())
    }

    pub fn toggle_star(&self, id: String) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.toggle_star(&id)?.into())
    }

    pub fn set_review_excluded(&self, id: String, excluded: bool) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.set_review_excluded(&id, excluded)?.into())
    }

    pub fn mark_reviewed(&self, id: String) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.mark_reviewed(&id)?.into())
    }

    pub fn soft_delete_memo(&self, id: String) -> Result<(), FfiError> {
        let guard = self.lock_store()?;
        guard.soft_delete_memo(&id)?;
        Ok(())
    }

    pub fn restore_memo(&self, id: String) -> Result<FfiMemoDetail, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.restore_memo(&id)?.into())
    }

    pub fn purge_memo(&self, id: String) -> Result<(), FfiError> {
        let guard = self.lock_store()?;
        guard.purge_memo(&id)?;
        Ok(())
    }

    pub fn empty_trash(&self) -> Result<u32, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.empty_trash()?)
    }

    // -------------------------------------------------------------------------
    // Attachments
    // -------------------------------------------------------------------------

    pub fn stage_attachment(&self, bytes: Vec<u8>) -> Result<FfiAttachment, FfiError> {
        // Decode, apply EXIF orientation, resize, and encode outside the SQLite mutex
        // so concurrent UI queries are never blocked by heavy image processing.
        let processed = process_and_save_image(&self.attachments_dir, &bytes, BUCKET_TIMEZONE)?;
        let main_path = processed.local_path.clone();
        let thumb_path = processed.local_thumb_path.clone();
        let guard = match self.lock_store() {
            Ok(g) => g,
            Err(e) => {
                let _ = fs::remove_file(&main_path);
                let _ = fs::remove_file(&thumb_path);
                return Err(e);
            }
        };
        match guard.record_staged_attachment(processed) {
            Ok(att) => Ok(att.into()),
            Err(e) => {
                let _ = fs::remove_file(&main_path);
                let _ = fs::remove_file(&thumb_path);
                Err(e.into())
            }
        }
    }

    pub fn cancel_staged_attachment(&self, id: String) -> Result<(), FfiError> {
        let guard = self.lock_store()?;
        guard.cancel_staged_attachment(&id)?;
        Ok(())
    }

    pub fn get_staged_attachments(&self, ids: Vec<String>) -> Result<Vec<FfiAttachment>, FfiError> {
        let guard = self.lock_store()?;
        let list = guard.get_staged_attachments(&ids)?;
        Ok(list.into_iter().map(FfiAttachment::from).collect())
    }

    pub fn read_attachment_bytes(
        &self,
        id: String,
        thumb: bool,
    ) -> Result<FfiAttachmentData, FfiError> {
        validate_safe_id(&id, "attachment_id")?;
        let guard = self.lock_store()?;
        let att = guard.get_attachment(&id)?;
        let exact = if thumb {
            att.local_thumb_path.is_some()
        } else {
            att.local_path.is_some()
        };
        let (mime, bytes) = guard.read_attachment_bytes(&id, thumb)?;
        Ok(FfiAttachmentData {
            mime_type: sanitize_image_mime(&mime),
            bytes,
            is_fallback: !exact,
        })
    }

    /// Read attachment bytes from local cache if exact variant is present; otherwise fetch on-demand
    /// from Cloud Run Drive proxy (when sync credentials are provided) and cache locally.
    pub fn ensure_attachment_bytes(
        &self,
        server_url: Option<String>,
        master_token: Option<String>,
        device_name: Option<String>,
        attachment_id: String,
        thumb: bool,
    ) -> Result<FfiAttachmentData, FfiError> {
        validate_safe_id(&attachment_id, "attachment_id")?;

        let (has_remote, has_exact) = {
            let guard = self.lock_store()?;
            let att = guard.get_attachment(&attachment_id)?;
            let exact = if thumb {
                att.local_thumb_path.is_some()
            } else {
                att.local_path.is_some()
            };
            if exact {
                if let Ok((mime, bytes)) = guard.read_attachment_bytes(&attachment_id, thumb) {
                    return Ok(FfiAttachmentData {
                        mime_type: sanitize_image_mime(&mime),
                        bytes,
                        is_fallback: false,
                    });
                }
            }
            let remote = if thumb {
                att.thumb_drive_file_id.is_some() || att.drive_file_id.is_some()
            } else {
                att.drive_file_id.is_some()
            };
            (remote, exact)
        };

        if has_remote && !has_exact {
            if let (Some(url), Some(token)) = (
                server_url.filter(|s| !s.trim().is_empty()),
                master_token.filter(|s| !s.trim().is_empty()),
            ) {
                let dev = device_name.unwrap_or_else(|| "Android".to_string());
                if let Ok(client) = self.get_or_create_sync_client(url, token, dev) {
                    if let Ok(rt) = shared_runtime() {
                        if let Ok((mime, bytes)) = rt.block_on(client.ensure_attachment_bytes(
                            &self.store,
                            &attachment_id,
                            thumb,
                        )) {
                            return Ok(FfiAttachmentData {
                                mime_type: sanitize_image_mime(&mime),
                                bytes,
                                is_fallback: false,
                            });
                        }
                    }
                }
            }
        }

        // Fallback to whichever local variant exists (e.g., thumbnail when offline).
        let guard = self.lock_store()?;
        let (mime, bytes) = guard.read_attachment_bytes(&attachment_id, thumb)?;
        Ok(FfiAttachmentData {
            mime_type: sanitize_image_mime(&mime),
            bytes,
            is_fallback: true,
        })
    }

    // -------------------------------------------------------------------------
    // Tags
    // -------------------------------------------------------------------------

    pub fn get_tag_tree(&self) -> Result<Vec<FfiTagNode>, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard
            .get_tag_tree()?
            .into_iter()
            .map(FfiTagNode::from)
            .collect())
    }

    pub fn suggest_tags(&self, prefix: String, limit: u32) -> Result<Vec<String>, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.suggest_tags(&prefix, limit.clamp(1, 50) as usize)?)
    }

    pub fn toggle_tag_pin(&self, path: String) -> Result<bool, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.toggle_tag_pin(&path)?)
    }

    pub fn rename_tag(&self, old_path: String, new_path: String) -> Result<u32, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.rename_tag(&old_path, &new_path)?)
    }

    pub fn clean_empty_tags(&self) -> Result<u32, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.clean_empty_tags()?)
    }

    // -------------------------------------------------------------------------
    // Stats & Heatmap
    // -------------------------------------------------------------------------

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

    pub fn get_current_month_heatmap(&self) -> Result<FfiMonthStats, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_current_month_heatmap()?.into())
    }

    pub fn get_month_heatmap(&self, year: i32, month: u32) -> Result<FfiMonthStats, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_month_heatmap(year, month)?.into())
    }

    pub fn get_calendar_stats(&self) -> Result<FfiCalendarStatsBundle, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_calendar_stats()?.into())
    }

    // -------------------------------------------------------------------------
    // Daily Review & Offline Random Walk
    // -------------------------------------------------------------------------

    pub fn get_daily_review(&self) -> Result<FfiDailyReviewResult, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_daily_review()?.into())
    }

    pub fn get_review_rule(&self) -> Result<FfiReviewRule, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard.get_review_rule()?.into())
    }

    pub fn set_review_rule(&self, rule: FfiReviewRule) -> Result<(), FfiError> {
        let guard = self.lock_store()?;
        guard.set_review_rule(&rule.into())?;
        Ok(())
    }

    pub fn random_walk_next(
        &self,
        visited_ids: Vec<String>,
        current_id: Option<String>,
    ) -> Result<Option<FfiMemoDetail>, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard
            .random_walk_next(&visited_ids, current_id.as_deref())?
            .map(FfiMemoDetail::from))
    }

    pub fn random_walk_candidates(
        &self,
        visited_ids: Vec<String>,
        exclude_ids: Vec<String>,
        current_id: Option<String>,
        count: u32,
    ) -> Result<FfiRandomWalkCandidatesResult, FfiError> {
        let guard = self.lock_store()?;
        Ok(guard
            .random_walk_candidates(&visited_ids, &exclude_ids, current_id.as_deref(), count)?
            .into())
    }

    // -------------------------------------------------------------------------
    // Phase 2 Sync Engine
    // -------------------------------------------------------------------------

    pub fn count_pending_sync(&self) -> Result<u64, FfiError> {
        let guard = self.lock_store()?;
        let outbox = guard.count_pending_outbox()?;
        let uploads = guard.count_pending_attachment_uploads()?;
        Ok(outbox.saturating_add(uploads))
    }

    pub fn prepare_full_resync(&self) -> Result<u32, FfiError> {
        let _sync_guard = self.lock_sync_cycle()?;
        let guard = self.lock_store()?;
        let enqueued = guard.prepare_full_resync()?;
        Ok(enqueued as u32)
    }

    pub fn reset_sync_cursors(&self) -> Result<(), FfiError> {
        let _sync_guard = self.lock_sync_cycle()?;
        let guard = self.lock_store()?;
        guard.reset_sync_cursors()?;
        Ok(())
    }

    pub fn sync_once(
        &self,
        server_url: String,
        master_token: String,
        device_name: String,
        pull_only: bool,
    ) -> Result<FfiSyncReport, FfiError> {
        let _sync_guard = self.lock_sync_cycle()?;
        let client = self.get_or_create_sync_client(server_url, master_token, device_name)?;
        let rt = shared_runtime()?;
        let report = if pull_only {
            rt.block_on(client.pull_only(&self.store))?
        } else {
            rt.block_on(client.sync_once(&self.store))?
        };
        Ok(report.into())
    }
}

impl CoolDogClient {
    fn lock_store(&self) -> Result<std::sync::MutexGuard<'_, CoolDogStore>, FfiError> {
        self.store.lock().map_err(|_| FfiError::Internal {
            msg: "store mutex poisoned".into(),
        })
    }

    fn lock_sync_cycle(&self) -> Result<std::sync::MutexGuard<'_, ()>, FfiError> {
        self.sync_cycle_lock.lock().map_err(|_| FfiError::Internal {
            msg: "sync lock poisoned".into(),
        })
    }

    fn get_or_create_sync_client(
        &self,
        server_url: String,
        master_token: String,
        device_name: String,
    ) -> Result<SyncClient, FfiError> {
        let key = SyncClientCacheKey {
            server_url: server_url.trim().to_string(),
            master_token: master_token.trim().to_string(),
            device_name: device_name.trim().to_string(),
        };
        if let Ok(guard) = self.cached_sync_client.lock() {
            if let Some((cached_key, cached_client)) = guard.as_ref() {
                if *cached_key == key {
                    return Ok(cached_client.clone());
                }
            }
        }
        let client = SyncClient::new(SyncClientConfig {
            server_url: key.server_url.clone(),
            master_token: key.master_token.clone(),
            device_name: key.device_name.clone(),
        })?;
        if let Ok(mut guard) = self.cached_sync_client.lock() {
            *guard = Some((key, client.clone()));
        }
        Ok(client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tempfile::TempDir;

    fn default_query() -> FfiListMemosQuery {
        FfiListMemosQuery {
            view: "all".into(),
            tags: vec![],
            date: None,
            date_from: None,
            date_to: None,
            has_attachments: None,
            is_starred: None,
            is_pinned: None,
            sort: "created_desc".into(),
            search: None,
            limit: Some(50),
            offset: None,
        }
    }

    #[test]
    fn uniffi_full_feature_smoke() {
        let dir = TempDir::new().unwrap();
        let client = CoolDogClient::open(dir.path().to_string_lossy().to_string()).unwrap();

        // Create tiny PNG image & stage attachment
        let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([48, 207, 121, 255]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut png_bytes), image::ImageFormat::Png)
            .unwrap();
        let staged = client.stage_attachment(png_bytes).unwrap();
        assert_eq!(staged.width, 4);
        assert_eq!(staged.height, 4);

        let created = client
            .create_memo(
                "Android UniFFI 完整功能测试 #移动/安卓".into(),
                None,
                vec![staged.id.clone()],
                Some("excerpt".into()),
            )
            .unwrap();
        assert_eq!(created.tags, vec!["移动", "移动/安卓"]);
        assert_eq!(created.attachments.len(), 1);
        assert_eq!(created.source, "excerpt");

        let updated_src = client
            .update_memo(
                created.id.clone(),
                None,
                vec![],
                vec![],
                Some("manual".into()),
            )
            .unwrap();
        assert_eq!(updated_src.source, "manual");

        // Annotation
        let ann = client
            .create_memo(
                "补充批注 #复盘".into(),
                Some(created.id.clone()),
                vec![],
                None,
            )
            .unwrap();
        assert_eq!(ann.annotation_of.as_deref(), Some(created.id.as_str()));

        let fetched = client.get_memo(created.id.clone()).unwrap();
        assert_eq!(fetched.annotations.len(), 1);

        // List with filter
        let mut q = default_query();
        q.tags = vec!["移动".into()];
        q.search = Some("完整功能".into());
        let listed = client.list_memos(q).unwrap();
        assert_eq!(listed.len(), 1);

        // Tag suggest, pin, rename
        let suggestions = client.suggest_tags("移动".into(), 10).unwrap();
        assert!(!suggestions.is_empty());
        assert!(client.toggle_tag_pin("移动".into()).unwrap());
        let renamed_count = client.rename_tag("移动/安卓".into(), "移动/Android".into()).unwrap();
        assert_eq!(renamed_count, 1);

        // Month heatmap & calendar stats
        let month = client.get_current_month_heatmap().unwrap();
        assert!(month.memo_count >= 2);
        let cal = client.get_calendar_stats().unwrap();
        assert!(!cal.years.is_empty());

        // Daily review & rule
        let mut rule = client.get_review_rule().unwrap();
        rule.daily_count = 8;
        client.set_review_rule(rule).unwrap();
        assert_eq!(client.get_review_rule().unwrap().daily_count, 8);
        let _review = client.get_daily_review().unwrap();

        // Random walk & candidates & hybrid search fallback
        let first_hop = client.random_walk_next(vec![], None).unwrap();
        assert!(first_hop.is_some());
        let first_id = first_hop.unwrap().id;
        let cands = client
            .random_walk_candidates(vec![first_id.clone()], vec![], Some(first_id), 3)
            .unwrap();
        assert!(!cands.exhausted);
        assert!(!cands.candidates.is_empty());

        let mut hq = default_query();
        hq.search = Some("完整功能".into());
        let hres = client
            .hybrid_search(hq, None, None, None, true)
            .unwrap();
        assert!(!hres.semantic_used);
        assert_eq!(hres.hits.len(), 1);

        // Pending sync count & cursor reset
        assert!(client.count_pending_sync().unwrap() > 0);
        client.reset_sync_cursors().unwrap();

        // Soft delete -> Trash view -> Restore -> Purge
        client.soft_delete_memo(created.id.clone()).unwrap();
        let mut trash_q = default_query();
        trash_q.view = "trash".into();
        let trashed = client.list_memos(trash_q).unwrap();
        assert_eq!(trashed.len(), 1);

        client.restore_memo(created.id.clone()).unwrap();
        client.purge_memo(created.id).unwrap();
        client.purge_memo(ann.id).unwrap();
    }
}
