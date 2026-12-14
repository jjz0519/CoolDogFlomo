use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FlagUpdatedAt {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_pinned: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_starred: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_excluded: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deleted_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Attachment {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoSummary {
    pub id: String,
    pub content_preview: String,
    pub created_at: String,
    pub is_deleted: bool,
    pub is_purged: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemoSource {
    #[default]
    Manual,
    Ai,
    Api,
    Excerpt,
}

impl MemoSource {
    pub fn as_str(&self) -> &'static str {
        match self {
            MemoSource::Manual => "manual",
            MemoSource::Ai => "ai",
            MemoSource::Api => "api",
            MemoSource::Excerpt => "excerpt",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "ai" => MemoSource::Ai,
            "api" => MemoSource::Api,
            "excerpt" => MemoSource::Excerpt,
            _ => MemoSource::Manual,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MemoSortOrder {
    #[default]
    CreatedDesc,
    CreatedAsc,
    UpdatedDesc,
    UpdatedAsc,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Memo {
    pub id: String,
    pub content: String,
    pub content_hash: String,
    /// Full expanded tag paths (including ancestors), e.g. ["工具", "工具/笔记"].
    pub tags: Vec<String>,
    /// Forward referenced memo IDs parsed from `@memo:<ULID>`.
    pub referenced_ids: Vec<String>,
    /// Parent memo ID if this memo is an annotation.
    pub annotation_of: Option<String>,
    /// Ordered attachment IDs.
    pub attachment_ids: Vec<String>,
    pub is_pinned: bool,
    pub is_starred: bool,
    pub review_excluded: bool,
    pub flag_updated_at: FlagUpdatedAt,
    pub last_reviewed_at: Option<String>,
    #[serde(default)]
    pub prev_reviewed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub server_updated_at: Option<String>,
    pub deleted_at: Option<String>,
    pub purged_at: Option<String>,
    #[serde(default)]
    pub source: MemoSource,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoDetail {
    #[serde(flatten)]
    pub memo: Memo,
    pub attachments: Vec<Attachment>,
    pub annotation_parent: Option<MemoSummary>,
    pub annotations: Vec<MemoSummary>,
    pub references: Vec<MemoSummary>,
    pub backlinks: Vec<MemoSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreateMemoInput {
    pub content: String,
    pub annotation_of: Option<String>,
    #[serde(default)]
    pub attachment_ids: Vec<String>,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_starred: bool,
    #[serde(default)]
    pub source: MemoSource,
    /// Optional explicit UTC timestamp (mainly for imports/tests).
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct UpdateMemoInput {
    pub content: Option<String>,
    #[serde(default)]
    pub add_attachment_ids: Vec<String>,
    #[serde(default)]
    pub remove_attachment_ids: Vec<String>,
    #[serde(default)]
    pub source: Option<MemoSource>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoViewFilter {
    #[default]
    All,
    PinnedStarred,
    Trash,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ListMemosQuery {
    #[serde(default)]
    pub view: MemoViewFilter,
    /// Multi-tag AND filter (matches memos containing ALL specified tags).
    #[serde(default)]
    pub tags: Vec<String>,
    /// Local calendar date filter `YYYY-MM-DD` (in the bucket timezone, Pacific/Auckland).
    pub date: Option<String>,
    /// Optional start local date `YYYY-MM-DD` (inclusive).
    pub date_from: Option<String>,
    /// Optional end local date `YYYY-MM-DD` (inclusive).
    pub date_to: Option<String>,
    pub has_attachments: Option<bool>,
    pub is_starred: Option<bool>,
    pub is_pinned: Option<bool>,
    pub source: Option<MemoSource>,
    #[serde(default)]
    pub sort: MemoSortOrder,
    /// Keyword search query (uses FTS5 trigram >=3 chars + LIKE <3 chars).
    pub search: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TagTreeNode {
    pub name: String,
    pub full_path: String,
    pub count: u32,
    pub is_pinned: bool,
    pub children: Vec<TagTreeNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OverviewStats {
    pub total_memos: u32,
    pub total_tags: u32,
    pub total_days: u32,
    pub trash_count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeatmapDay {
    /// Local calendar date `YYYY-MM-DD` in the bucket timezone (Pacific/Auckland).
    pub date: String,
    pub count: u32,
    /// Total non-whitespace character count across active memos on this day.
    #[serde(default)]
    pub char_count: u64,
    /// Legacy 4-level intensity: 0 (0), 1 (1-2), 2 (3-5), 3 (6+).
    pub level: u8,
    /// Dot intensity (0..=5) driven by both memo count and character count.
    #[serde(default)]
    pub dot_count: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonthStats {
    pub year: i32,
    /// 1..=12
    pub month: u32,
    pub memo_count: u32,
    pub char_count: u64,
    pub active_days: u32,
    pub days: Vec<HeatmapDay>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YearStats {
    pub year: i32,
    pub memo_count: u32,
    pub char_count: u64,
    pub active_days: u32,
    /// Months in descending order (e.g., current month..1 for current year, 12..1 for past years).
    pub months: Vec<MonthStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalendarStatsBundle {
    pub current_year: i32,
    pub current_month: u32,
    pub available_years: Vec<i32>,
    pub years: Vec<YearStats>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRule {
    pub daily_count: u32,
    /// "all", "1y", "6m", "3m", "30d"
    pub range: String,
    pub tag_whitelist: Vec<String>,
    pub tag_blacklist: Vec<String>,
}

impl Default for ReviewRule {
    fn default() -> Self {
        Self {
            daily_count: 6,
            range: "all".to_string(),
            tag_whitelist: Vec::new(),
            tag_blacklist: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyReviewItem {
    pub memo: MemoDetail,
    /// Pool reason: "on_this_day" | "spaced_interval" | "long_unreviewed"
    pub reason: String,
    pub reviewed_today: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DailyReviewResult {
    pub date: String,
    pub items: Vec<DailyReviewItem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HybridSearchMatchKind {
    Keyword,
    Semantic,
    Both,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HybridSearchHit {
    pub memo: MemoDetail,
    pub match_kind: HybridSearchMatchKind,
    pub semantic_score: Option<f32>,
    pub rrf_score: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HybridSearchResponse {
    pub hits: Vec<HybridSearchHit>,
    pub semantic_used: bool,
    pub semantic_fallback_reason: Option<String>,
    pub embedded_memo_count: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WalkCandidateSource {
    Semantic,
    Random,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WalkCandidate {
    pub memo: MemoDetail,
    pub source: WalkCandidateSource,
    pub similarity: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RandomWalkCandidatesResult {
    pub candidates: Vec<WalkCandidate>,
    pub used_semantic: bool,
    pub exhausted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncOutboxEntry {
    pub local_seq: i64,
    pub entity_type: String,
    pub entity_id: String,
    pub op_type: String,
    pub payload_json: String,
    pub base_content_hash: Option<String>,
    pub created_at: String,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn content_hash(content: &str) -> String {
    sha256_hex(content.as_bytes())
}

pub fn make_preview(content: &str, max_chars: usize) -> String {
    let single_line: String = content
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = single_line.chars();
    let preview: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{preview}…")
    } else {
        preview
    }
}
