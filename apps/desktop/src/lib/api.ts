import { invoke } from "@tauri-apps/api/core";

export interface FlagUpdatedAt {
  is_pinned?: string | null;
  is_starred?: string | null;
  review_excluded?: string | null;
  deleted_at?: string | null;
}

export interface Attachment {
  id: string;
  memo_id: string;
  mime_type: string;
  width: number;
  height: number;
  size_bytes: number;
  sha256: string;
  drive_file_id?: string | null;
  thumb_drive_file_id?: string | null;
  drive_rel_path: string;
  local_path?: string | null;
  local_thumb_path?: string | null;
  updated_at: string;
  server_updated_at?: string | null;
  deleted_at?: string | null;
}

export interface MemoSummary {
  id: string;
  content_preview: string;
  created_at: string;
  is_deleted: boolean;
  is_purged: boolean;
}

export type MemoSource = "manual" | "ai" | "api" | "excerpt";

export type MemoSortOrder =
  | "created_desc"
  | "created_asc"
  | "updated_desc"
  | "updated_asc";

export interface MemoDetail {
  id: string;
  content: string;
  content_hash: string;
  tags: string[];
  referenced_ids: string[];
  annotation_of?: string | null;
  attachment_ids: string[];
  is_pinned: boolean;
  is_starred: boolean;
  review_excluded: boolean;
  flag_updated_at: FlagUpdatedAt;
  last_reviewed_at?: string | null;
  created_at: string;
  updated_at: string;
  server_updated_at?: string | null;
  deleted_at?: string | null;
  purged_at?: string | null;
  source: MemoSource;
  attachments: Attachment[];
  annotation_parent?: MemoSummary | null;
  annotations: MemoSummary[];
  references: MemoSummary[];
  backlinks: MemoSummary[];
}

export interface CreateMemoInput {
  content: string;
  annotation_of?: string | null;
  attachment_ids?: string[];
  is_pinned?: boolean;
  is_starred?: boolean;
  source?: MemoSource;
}

export interface UpdateMemoInput {
  content?: string;
  add_attachment_ids?: string[];
  remove_attachment_ids?: string[];
  source?: MemoSource | null;
}

export type MemoViewFilter = "all" | "pinned_starred" | "trash";

export interface ListMemosQuery {
  view?: MemoViewFilter;
  tags?: string[];
  date?: string | null;
  date_from?: string | null;
  date_to?: string | null;
  has_attachments?: boolean | null;
  is_starred?: boolean | null;
  is_pinned?: boolean | null;
  source?: MemoSource | null;
  sort?: MemoSortOrder;
  search?: string | null;
  limit?: number;
  offset?: number;
}

export interface TagTreeNode {
  name: string;
  full_path: string;
  count: number;
  is_pinned: boolean;
  children: TagTreeNode[];
}

export interface OverviewStats {
  total_memos: number;
  total_tags: number;
  total_days: number;
  trash_count: number;
}

export interface HeatmapDay {
  date: string;
  count: number;
  char_count: number;
  level: number;
  dot_count: number;
}

export interface MonthStats {
  year: number;
  month: number;
  memo_count: number;
  char_count: number;
  active_days: number;
  days: HeatmapDay[];
}

export interface YearStats {
  year: number;
  memo_count: number;
  char_count: number;
  active_days: number;
  months: MonthStats[];
}

export interface CalendarStatsBundle {
  current_year: number;
  current_month: number;
  available_years: number[];
  years: YearStats[];
}

export interface ReviewRule {
  daily_count: number;
  range: string;
  tag_whitelist: string[];
  tag_blacklist: string[];
}

export interface DailyReviewItem {
  memo: MemoDetail;
  reason: "on_this_day" | "spaced_interval" | "long_unreviewed" | string;
  reviewed_today: boolean;
}

export interface DailyReviewResult {
  date: string;
  items: DailyReviewItem[];
}

export type HybridSearchMatchKind = "keyword" | "semantic" | "both";

export interface HybridSearchHit {
  memo: MemoDetail;
  match_kind: HybridSearchMatchKind;
  semantic_score?: number | null;
  rrf_score: number;
}

export interface HybridSearchResponse {
  hits: HybridSearchHit[];
  semantic_used: boolean;
  semantic_fallback_reason?: string | null;
  embedded_memo_count: number;
}

export type WalkCandidateSource = "semantic" | "random";

export interface WalkCandidate {
  memo: MemoDetail;
  source: WalkCandidateSource;
  similarity?: number | null;
}

export interface RandomWalkCandidatesResult {
  candidates: WalkCandidate[];
  used_semantic: boolean;
  exhausted: boolean;
}

export interface SettingsBundle {
  review_rule: ReviewRule;
  auto_launch: boolean;
  minimize_to_tray: boolean;
  sync_enabled: boolean;
  server_url: string;
  device_name: string;
  has_sync_token: boolean;
}

export interface SyncStatusSnapshot {
  status: "unconfigured" | "idle" | "syncing" | "synced" | "offline" | "error" | string;
  enabled: boolean;
  configured: boolean;
  last_sync_at?: string | null;
  last_error?: string | null;
  pending_count: number;
}

export const MAX_INPUT_IMAGE_BYTES = 25 * 1024 * 1024;

export interface SyncReport {
  pushed_mutations: number;
  uploaded_attachments: number;
  failed_uploads: number;
  upload_error?: string | null;
  pulled_memos: number;
  pulled_attachments: number;
  pulled_tags: number;
  pulled_settings: number;
  conflict_copies_created: number;
  server_records_applied: number;
  incomplete?: boolean;
}

export const api = {
  createMemo: (input: CreateMemoInput) =>
    invoke<MemoDetail>("create_memo", {
      input: {
        content: input.content,
        annotation_of: input.annotation_of ?? null,
        attachment_ids: input.attachment_ids ?? [],
        is_pinned: input.is_pinned ?? false,
        is_starred: input.is_starred ?? false,
        source: input.source ?? "manual",
      },
    }),

  updateMemo: (id: string, input: UpdateMemoInput) =>
    invoke<MemoDetail>("update_memo", {
      id,
      input: {
        content: input.content ?? null,
        add_attachment_ids: input.add_attachment_ids ?? [],
        remove_attachment_ids: input.remove_attachment_ids ?? [],
        source: input.source ?? null,
      },
    }),

  getMemo: (id: string) => invoke<MemoDetail>("get_memo", { id }),

  listMemos: (query: ListMemosQuery = {}) =>
    invoke<MemoDetail[]>("list_memos", {
      query: {
        view: query.view ?? "all",
        tags: query.tags ?? [],
        date: query.date ?? null,
        date_from: query.date_from ?? null,
        date_to: query.date_to ?? null,
        has_attachments: query.has_attachments ?? null,
        is_starred: query.is_starred ?? null,
        is_pinned: query.is_pinned ?? null,
        source: query.source ?? null,
        sort: query.sort ?? "created_desc",
        search: query.search ?? null,
        limit: query.limit ?? 200,
        offset: query.offset ?? 0,
      },
    }),

  hybridSearch: (query: ListMemosQuery = {}, enableSemantic = false) =>
    invoke<HybridSearchResponse>("hybrid_search", {
      query: {
        view: query.view ?? "all",
        tags: query.tags ?? [],
        date: query.date ?? null,
        date_from: query.date_from ?? null,
        date_to: query.date_to ?? null,
        has_attachments: query.has_attachments ?? null,
        is_starred: query.is_starred ?? null,
        is_pinned: query.is_pinned ?? null,
        source: query.source ?? null,
        sort: query.sort ?? "created_desc",
        search: query.search ?? null,
        limit: query.limit ?? 40,
        offset: query.offset ?? 0,
      },
      enableSemantic,
    }),

  togglePin: (id: string) => invoke<MemoDetail>("toggle_pin", { id }),
  toggleStar: (id: string) => invoke<MemoDetail>("toggle_star", { id }),
  setReviewExcluded: (id: string, excluded: boolean) =>
    invoke<MemoDetail>("set_review_excluded", { id, excluded }),
  markReviewed: (id: string) => invoke<MemoDetail>("mark_reviewed", { id }),

  softDeleteMemo: (id: string) => invoke<void>("soft_delete_memo", { id }),
  restoreMemo: (id: string) => invoke<MemoDetail>("restore_memo", { id }),
  purgeMemo: (id: string) => invoke<void>("purge_memo", { id }),
  emptyTrash: () => invoke<number>("empty_trash"),

  stageAttachmentBytes: (data: ArrayBuffer | Uint8Array) => {
    const bytes = data instanceof Uint8Array ? data : new Uint8Array(data);
    if (bytes.byteLength === 0) {
      return Promise.reject(new Error("图片数据为空"));
    }
    if (bytes.byteLength > MAX_INPUT_IMAGE_BYTES) {
      return Promise.reject(new Error("图片体积超过 25 MiB 限制"));
    }
    return invoke<Attachment>("stage_attachment_bytes", bytes);
  },
  pickAndStageAttachments: () =>
    invoke<Attachment[]>("pick_and_stage_attachments"),
  cancelStagedAttachment: (id: string) =>
    invoke<void>("cancel_staged_attachment", { id }),
  getStagedAttachments: (ids: string[]) =>
    invoke<Attachment[]>("get_staged_attachments", { ids }),
  getAttachmentDataUrl: (id: string, thumb = false) =>
    invoke<string>("get_attachment_data_url", { id, thumb }),
  openExternalUrl: (url: string) =>
    invoke<void>("open_external_url", { url }),

  getTagTree: () => invoke<TagTreeNode[]>("get_tag_tree"),
  suggestTags: (prefix: string, limit = 15) =>
    invoke<string[]>("suggest_tags", { prefix, limit }),
  toggleTagPin: (path: string) => invoke<boolean>("toggle_tag_pin", { path }),
  renameTag: (oldPath: string, newPath: string) =>
    invoke<number>("rename_tag", { oldPath, newPath }),
  cleanEmptyTags: () => invoke<number>("clean_empty_tags"),

  getOverviewStats: () => invoke<OverviewStats>("get_overview_stats"),
  getHeatmap: (days = 91) => invoke<HeatmapDay[]>("get_heatmap", { days }),
  getCurrentMonthHeatmap: () => invoke<MonthStats>("get_current_month_heatmap"),
  getMonthHeatmap: (year: number, month: number) =>
    invoke<MonthStats>("get_month_heatmap", { year, month }),
  getCalendarStats: () => invoke<CalendarStatsBundle>("get_calendar_stats"),

  getDailyReview: () => invoke<DailyReviewResult>("get_daily_review"),
  randomWalkNext: (visitedIds: string[], currentId?: string | null) =>
    invoke<MemoDetail | null>("random_walk_next", {
      visitedIds,
      currentId: currentId ?? null,
    }),
  randomWalkCandidates: (
    visitedIds: string[],
    excludeIds: string[],
    currentId?: string | null,
    count = 3
  ) =>
    invoke<RandomWalkCandidatesResult>("random_walk_candidates", {
      visitedIds,
      excludeIds,
      currentId: currentId ?? null,
      count,
    }),

  getSettingsBundle: () => invoke<SettingsBundle>("get_settings_bundle"),
  setReviewRule: (rule: ReviewRule) => invoke<void>("set_review_rule", { rule }),
  setAutoLaunch: (enabled: boolean) =>
    invoke<boolean>("set_auto_launch_enabled", { enabled }),
  setMinimizeToTray: (enabled: boolean) =>
    invoke<boolean>("set_minimize_to_tray", { enabled }),

  getSyncStatus: () => invoke<SyncStatusSnapshot>("get_sync_status"),
  saveSyncConfig: (params: {
    syncEnabled: boolean;
    serverUrl: string;
    deviceName: string;
    masterToken?: string | null;
  }) =>
    invoke<SyncStatusSnapshot>("save_sync_config", {
      syncEnabled: params.syncEnabled,
      serverUrl: params.serverUrl,
      deviceName: params.deviceName,
      masterToken: params.masterToken ?? null,
    }),
  clearSyncToken: () => invoke<SyncStatusSnapshot>("clear_sync_token"),
  testSyncConnection: (params: {
    serverUrl: string;
    masterToken?: string | null;
    deviceName?: string | null;
  }) =>
    invoke<void>("test_sync_connection", {
      serverUrl: params.serverUrl,
      masterToken: params.masterToken ?? null,
      deviceName: params.deviceName ?? null,
    }),
  triggerSyncNow: () => invoke<SyncReport>("trigger_sync_now"),
  triggerFocusSync: () => invoke<void>("trigger_focus_sync"),
  resetSyncCursors: () => invoke<SyncReport>("reset_sync_cursors"),
};

export function attachmentMediaUrl(id: string, thumb = false): string {
  const encodedId = encodeURIComponent(id);
  const query = thumb ? "?thumb=1" : "";
  // Tauri v2 maps custom protocols to `http://<scheme>.localhost` on Windows/Android
  // and `<scheme>://localhost` on macOS/Linux.
  const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
  const usesHttpScheme = /Windows|Android/i.test(ua);
  const base = usesHttpScheme
    ? "http://cooldog-media.localhost"
    : "cooldog-media://localhost";
  return `${base}/${encodedId}${query}`;
}

export function getLocalDisplayTimezone(): string {
  try {
    return Intl.DateTimeFormat().resolvedOptions().timeZone || "Pacific/Auckland";
  } catch {
    return "Pacific/Auckland";
  }
}

export const BUCKET_TIMEZONE = "Pacific/Auckland";

export function formatBucketDate(isoUtc?: string | null): string | null {
  if (!isoUtc) return null;
  try {
    const date = new Date(isoUtc);
    if (Number.isNaN(date.getTime())) return null;
    const parts = new Intl.DateTimeFormat("en-CA", {
      timeZone: BUCKET_TIMEZONE,
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
    }).formatToParts(date);
    const get = (t: string) => parts.find((p) => p.type === t)?.value;
    const y = get("year");
    const m = get("month");
    const d = get("day");
    if (!y || !m || !d) return null;
    return `${y}-${m}-${d}`;
  } catch {
    return null;
  }
}

export function formatMemoTimestamp(isoUtc: string, timezone?: string): string {
  if (!isoUtc) return "";
  try {
    const date = new Date(isoUtc);
    const options: Intl.DateTimeFormatOptions = {
      year: "numeric",
      month: "2-digit",
      day: "2-digit",
      hour: "2-digit",
      minute: "2-digit",
      hourCycle: "h23",
    };
    if (timezone) {
      options.timeZone = timezone;
    }
    const parts = new Intl.DateTimeFormat("zh-CN", options).formatToParts(date);
    const get = (t: string) => parts.find((p) => p.type === t)?.value ?? "00";
    return `${get("year")}-${get("month")}-${get("day")} ${get("hour")}:${get("minute")}`;
  } catch {
    return isoUtc.slice(0, 16).replace("T", " ");
  }
}

export function daysRemainingInTrash(deletedAt?: string | null): number {
  if (!deletedAt) return 30;
  const elapsedMs = Date.now() - new Date(deletedAt).getTime();
  const elapsedDays = Math.floor(elapsedMs / (1000 * 60 * 60 * 24));
  return Math.max(0, 30 - elapsedDays);
}
