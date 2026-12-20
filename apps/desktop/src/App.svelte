<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { confirm } from "@tauri-apps/plugin-dialog";
  import {
    Search,
    SlidersHorizontal,
    X,
    Star,
    Image as ImageIcon,
    Trash2,
    Calendar,
    Hash,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ArrowUpDown,
    Filter,
    Check,
  } from "lucide-svelte";

  import {
    api,
    formatBucketDate,
    getLocalDisplayTimezone,
    type Attachment,
    type CalendarStatsBundle,
    type DailyReviewResult,
    type MemoDetail,
    type MemoSortOrder,
    type MemoSource,
    type MonthStats,
    type OverviewStats,
    type SettingsBundle,
    type SyncReport,
    type SyncStatusSnapshot,
    type TagTreeNode,
  } from "./lib/api";
  import {
    loadExpandedTagPaths,
    remapExpandedTagPaths,
    saveExpandedTagPaths,
    toggleExpandedTagPath,
  } from "./lib/tag-tree";
  import Sidebar, { type NavView } from "./components/Sidebar.svelte";
  import MemoEditor from "./components/MemoEditor.svelte";
  import MemoCard from "./components/MemoCard.svelte";
  import Lightbox from "./components/Lightbox.svelte";
  import SearchModal from "./components/SearchModal.svelte";
  import DailyReviewView from "./components/DailyReviewView.svelte";
  import RandomWalkView from "./components/RandomWalkView.svelte";
  import SettingsModal from "./components/SettingsModal.svelte";
  import StatsModal from "./components/StatsModal.svelte";
  import FocusMemoModal, { type FocusModalMode } from "./components/FocusMemoModal.svelte";
  import type { EditorSnapshot } from "./lib/editor-utils";

  const SORT_OPTIONS: { value: MemoSortOrder; label: string }[] = [
    { value: "created_desc", label: "创建时间，从新到旧" },
    { value: "created_asc", label: "创建时间，从旧到新" },
    { value: "updated_desc", label: "更新时间，从新到旧" },
    { value: "updated_asc", label: "更新时间，从旧到新" },
  ];

  const SOURCE_OPTIONS: { value: MemoSource | null; label: string }[] = [
    { value: null, label: "全部" },
    { value: "ai", label: "AI" },
    { value: "api", label: "API" },
    { value: "excerpt", label: "摘录" },
    { value: "manual", label: "手动创建" },
  ];

  function loadSavedSortOrder(): MemoSortOrder {
    try {
      const saved = localStorage.getItem("cooldog.sortOrder");
      if (
        saved === "created_desc" ||
        saved === "created_asc" ||
        saved === "updated_desc" ||
        saved === "updated_asc"
      ) {
        return saved;
      }
    } catch {
      // ignore
    }
    return "created_desc";
  }

  const SIDEBAR_DEFAULT_WIDTH = 268;
  const SIDEBAR_MIN_WIDTH = 200;
  const SIDEBAR_MAX_WIDTH = 520;
  const MIN_WORKSPACE_WIDTH = 480;
  const SIDEBAR_WIDTH_STORAGE_KEY = "cooldog.sidebarWidth";
  const SIDEBAR_COLLAPSED_STORAGE_KEY = "cooldog.sidebarCollapsed";

  function loadSavedSidebarCollapsed(): boolean {
    try {
      return localStorage.getItem(SIDEBAR_COLLAPSED_STORAGE_KEY) === "1";
    } catch {
      // ignore
    }
    return false;
  }

  function saveSidebarCollapsed(collapsed: boolean) {
    try {
      localStorage.setItem(SIDEBAR_COLLAPSED_STORAGE_KEY, collapsed ? "1" : "0");
    } catch {
      // ignore
    }
  }

  function loadSavedSidebarWidth(): number {
    try {
      const raw = localStorage.getItem(SIDEBAR_WIDTH_STORAGE_KEY);
      if (raw !== null) {
        const parsed = Number(raw);
        if (Number.isFinite(parsed)) {
          return Math.round(
            Math.max(SIDEBAR_MIN_WIDTH, Math.min(SIDEBAR_MAX_WIDTH, parsed))
          );
        }
      }
    } catch {
      // ignore
    }
    return SIDEBAR_DEFAULT_WIDTH;
  }

  function saveSidebarWidth(width: number) {
    try {
      localStorage.setItem(SIDEBAR_WIDTH_STORAGE_KEY, String(Math.round(width)));
    } catch {
      // ignore
    }
  }

  const PAGE_SIZE = 50;

  let viewportWidth = $state(typeof window !== "undefined" ? window.innerWidth : 1180);
  let sidebarWidth = $state<number>(loadSavedSidebarWidth());
  let sidebarCollapsed = $state<boolean>(loadSavedSidebarCollapsed());
  let isResizingSidebar = $state(false);
  let resizeStartX = 0;
  let resizeStartWidth = SIDEBAR_DEFAULT_WIDTH;

  let maxSidebarWidth = $derived(
    Math.max(
      SIDEBAR_MIN_WIDTH,
      Math.min(SIDEBAR_MAX_WIDTH, viewportWidth - MIN_WORKSPACE_WIDTH)
    )
  );
  let effectiveSidebarWidth = $derived(
    Math.max(SIDEBAR_MIN_WIDTH, Math.min(maxSidebarWidth, sidebarWidth))
  );

  let activeView = $state<NavView>("all");
  let loadedView = $state<NavView>("all");
  let selectedTags = $state<string[]>([]);
  let selectedDate = $state<string | null>(null);
  let filterStarred = $state(false);
  let filterHasImages = $state(false);
  let filterSource = $state<MemoSource | null>(null);
  let sortOrder = $state<MemoSortOrder>(loadSavedSortOrder());
  let filterMenuOpen = $state(false);
  let titleMenuOpen = $state(false);
  let activeSubmenu = $state<"sort" | "source" | null>(null);
  let highlightKeyword = $state("");
  let focusedMemoId = $state<string | null>(null);

  let memos = $state<MemoDetail[]>([]);
  let hasMore = $state(false);
  let loadingMore = $state(false);
  let pinnedJumpId = $state<string | null>(null);
  let viewRequestSeq = 0;
  let focusTimer: ReturnType<typeof setTimeout> | null = null;
  let renameInputEl = $state<HTMLInputElement | null>(null);
  let stats = $state<OverviewStats>({
    total_memos: 0,
    total_tags: 0,
    total_days: 0,
    trash_count: 0,
  });
  let monthHeatmap = $state<MonthStats | null>(null);
  let viewedMonth = $state<{ year: number; month: number } | null>(null);
  let currentMonthAnchor = $state<{ year: number; month: number } | null>(null);
  let monthHeatmapSeq = 0;
  let calendarStats = $state<CalendarStatsBundle | null>(null);
  let tagTree = $state<TagTreeNode[]>([]);
  let expandedTagPaths = $state<string[]>(loadExpandedTagPaths());
  let dailyReview = $state<DailyReviewResult | null>(null);
  let settings = $state<SettingsBundle>({
    review_rule: {
      daily_count: 6,
      range: "all",
      tag_whitelist: [],
      tag_blacklist: [],
    },
    auto_launch: false,
    minimize_to_tray: false,
    sync_enabled: false,
    server_url: "",
    device_name: "",
    has_sync_token: false,
  });
  // Card times are shown in the device's own timezone; bucketing is fixed to Pacific/Auckland in core-rs.
  const displayTimezone = getLocalDisplayTimezone();
  let syncStatus = $state<SyncStatusSnapshot>({
    status: "unconfigured",
    enabled: false,
    configured: false,
    last_sync_at: null,
    last_error: null,
    pending_count: 0,
  });

  // Modals & Lightbox & Rename dialog & Focus reader/editor
  let searchOpen = $state(false);
  let settingsOpen = $state(false);
  let statsModalOpen = $state(false);
  let lightboxState = $state<{ attachments: Attachment[]; index: number } | null>(null);
  let renameState = $state<{ oldPath: string; newPath: string } | null>(null);
  let focusModalState = $state<{
    mode: FocusModalMode;
    memo?: MemoDetail | null;
    initialSnapshot?: EditorSnapshot | null;
    highlightKeyword?: string;
  } | null>(null);
  let openingMemoRef = false;
  let captureEditorRef = $state<{
    getSnapshot: () => EditorSnapshot;
    applyExternalSnapshot: (snapshot: EditorSnapshot) => void;
    resetToEmpty: () => void;
  } | null>(null);
  let dirtyInlineEditIds = $state<string[]>([]);
  let toastMsg = $state<string | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | null = null;

  function handleEditDirtyChange(memoId: string, dirty: boolean) {
    if (dirty) {
      if (!dirtyInlineEditIds.includes(memoId)) {
        dirtyInlineEditIds = [...dirtyInlineEditIds, memoId];
      }
    } else if (dirtyInlineEditIds.includes(memoId)) {
      dirtyInlineEditIds = dirtyInlineEditIds.filter((id) => id !== memoId);
    }
  }

  async function confirmLeaveDirtyInlineEdits(): Promise<boolean> {
    if (dirtyInlineEditIds.length === 0) return true;
    const ok = await confirm(
      "当前有卡片处于未保存的编辑状态。切换视图后会收起行内编辑框（修改草稿已自动暂存，下次编辑可恢复），确定继续切换吗？",
      { title: "存在未保存编辑", kind: "warning" }
    );
    if (ok) {
      dirtyInlineEditIds = [];
    }
    return ok;
  }

  function openFocusCapture(snapshot?: EditorSnapshot) {
    const snap = snapshot ?? captureEditorRef?.getSnapshot() ?? null;
    focusModalState = {
      mode: "capture",
      memo: null,
      initialSnapshot: snap,
    };
  }

  function openFocusMemo(
    memo: MemoDetail,
    initialMode: "read" | "edit",
    snapshot?: EditorSnapshot,
    modalHighlightKeyword?: string
  ) {
    focusModalState = {
      mode: initialMode,
      memo,
      initialSnapshot: snapshot ?? null,
      highlightKeyword: modalHighlightKeyword,
    };
  }

  function handleFocusModalClose(captureSnapshot?: EditorSnapshot) {
    const wasCapture = focusModalState?.mode === "capture";
    focusModalState = null;
    if (wasCapture && captureSnapshot) {
      if (
        !captureSnapshot.content &&
        captureSnapshot.attachments.length === 0 &&
        captureSnapshot.source === "manual"
      ) {
        captureEditorRef?.resetToEmpty();
      } else {
        captureEditorRef?.applyExternalSnapshot(captureSnapshot);
      }
    }
  }

  function showToast(msg: string) {
    toastMsg = msg;
    if (toastTimer) clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      toastMsg = null;
    }, 2400);
  }

  function clampSidebarWidth(width: number): number {
    return Math.round(Math.max(SIDEBAR_MIN_WIDTH, Math.min(maxSidebarWidth, width)));
  }

  function handleWindowResize() {
    viewportWidth = window.innerWidth;
  }

  function handleSidebarResizeMove(e: PointerEvent) {
    if (!isResizingSidebar) return;
    sidebarWidth = clampSidebarWidth(resizeStartWidth + (e.clientX - resizeStartX));
  }

  function stopSidebarResize(persist = true) {
    if (!isResizingSidebar) return;
    isResizingSidebar = false;
    window.removeEventListener("pointermove", handleSidebarResizeMove);
    window.removeEventListener("pointerup", handleSidebarResizeEnd);
    window.removeEventListener("pointercancel", handleSidebarResizeEnd);
    window.removeEventListener("blur", handleSidebarResizeEnd);
    document.body.style.cursor = "";
    if (persist) {
      saveSidebarWidth(effectiveSidebarWidth);
    }
  }

  function handleSidebarResizeEnd() {
    stopSidebarResize(true);
  }

  function handleSidebarResizeStart(e: PointerEvent) {
    if (e.button !== 0) return;
    e.preventDefault();
    resizeStartX = e.clientX;
    resizeStartWidth = effectiveSidebarWidth;
    isResizingSidebar = true;
    document.body.style.cursor = "col-resize";
    window.addEventListener("pointermove", handleSidebarResizeMove);
    window.addEventListener("pointerup", handleSidebarResizeEnd);
    window.addEventListener("pointercancel", handleSidebarResizeEnd);
    window.addEventListener("blur", handleSidebarResizeEnd);
  }

  function resetSidebarWidth() {
    sidebarWidth = clampSidebarWidth(SIDEBAR_DEFAULT_WIDTH);
    saveSidebarWidth(sidebarWidth);
  }

  function toggleSidebar() {
    if (isResizingSidebar) {
      stopSidebarResize(false);
    }
    sidebarCollapsed = !sidebarCollapsed;
    saveSidebarCollapsed(sidebarCollapsed);
  }

  function handleSidebarResizerKeydown(e: KeyboardEvent) {
    const step = e.shiftKey ? 24 : 12;
    if (e.key === "ArrowLeft") {
      e.preventDefault();
      sidebarWidth = clampSidebarWidth(effectiveSidebarWidth - step);
      saveSidebarWidth(sidebarWidth);
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      sidebarWidth = clampSidebarWidth(effectiveSidebarWidth + step);
      saveSidebarWidth(sidebarWidth);
    } else if (e.key === "Home") {
      e.preventDefault();
      sidebarWidth = SIDEBAR_MIN_WIDTH;
      saveSidebarWidth(sidebarWidth);
    } else if (e.key === "End") {
      e.preventDefault();
      sidebarWidth = maxSidebarWidth;
      saveSidebarWidth(sidebarWidth);
    } else if (e.key === "Enter" || e.key === " ") {
      e.preventDefault();
      resetSidebarWidth();
    }
  }

  onDestroy(() => {
    stopSidebarResize(false);
    if (toastTimer) clearTimeout(toastTimer);
    if (focusTimer) clearTimeout(focusTimer);
  });

  let flatTags = $derived.by(() => {
    const out: string[] = [];
    const walk = (nodes: TagTreeNode[]) => {
      for (const n of nodes) {
        out.push(n.full_path);
        walk(n.children);
      }
    };
    walk(tagTree);
    return out;
  });

  let viewTitle = $derived.by(() => {
    switch (activeView) {
      case "pinned_starred":
        return "置顶与星标";
      case "daily_review":
        return "每日回顾";
      case "random_walk":
        return "随机漫步";
      case "trash":
        return "回收站";
      default:
        return "全部笔记";
    }
  });

  let supportsTitleMenu = $derived(
    activeView === "all" || activeView === "pinned_starred"
  );

  let currentSortLabel = $derived(
    SORT_OPTIONS.find((o) => o.value === sortOrder)?.label ?? "创建时间，从新到旧"
  );

  let currentSourceLabel = $derived(
    SOURCE_OPTIONS.find((o) => o.value === filterSource)?.label ?? "全部"
  );

  let hasActiveFilters = $derived(
    selectedTags.length > 0 ||
      selectedDate !== null ||
      filterStarred ||
      filterHasImages ||
      filterSource !== null ||
      highlightKeyword.length > 0
  );

  let isCurrentMonth = $derived(
    viewedMonth === null ||
      (currentMonthAnchor !== null &&
        viewedMonth.year === currentMonthAnchor.year &&
        viewedMonth.month === currentMonthAnchor.month)
  );

  async function loadMonthHeatmap(target: { year: number; month: number } | null) {
    const reqSeq = ++monthHeatmapSeq;
    try {
      const mh = target
        ? await api.getMonthHeatmap(target.year, target.month)
        : await api.getCurrentMonthHeatmap();
      if (reqSeq !== monthHeatmapSeq) return;
      monthHeatmap = mh;
      if (!target) {
        currentMonthAnchor = { year: mh.year, month: mh.month };
      }
    } catch (e) {
      if (reqSeq === monthHeatmapSeq) {
        showToast(`加载月份日历失败：${String(e)}`);
      }
    }
  }

  function handleStepMonth(delta: number) {
    const base =
      viewedMonth ??
      (monthHeatmap
        ? { year: monthHeatmap.year, month: monthHeatmap.month }
        : currentMonthAnchor);
    if (!base) return;
    const totalMonths = base.year * 12 + (base.month - 1) + delta;
    const nextYear = Math.floor(totalMonths / 12);
    const nextMonth = (((totalMonths % 12) + 12) % 12) + 1;
    if (nextYear < 1970 || nextYear > 9999) return;

    if (
      currentMonthAnchor &&
      nextYear === currentMonthAnchor.year &&
      nextMonth === currentMonthAnchor.month
    ) {
      viewedMonth = null;
      void loadMonthHeatmap(null);
    } else {
      const target = { year: nextYear, month: nextMonth };
      viewedMonth = target;
      void loadMonthHeatmap(target);
    }
  }

  function handleResetMonth() {
    viewedMonth = null;
    void loadMonthHeatmap(null);
  }

  async function refreshSidebarMeta(includeSettings = false) {
    const monthReqSeq = ++monthHeatmapSeq;
    const targetMonth = viewedMonth;
    const tasks = [
      api.getOverviewStats(),
      targetMonth
        ? api.getMonthHeatmap(targetMonth.year, targetMonth.month)
        : api.getCurrentMonthHeatmap(),
      api.getTagTree(),
      api.getSyncStatus(),
    ] as const;
    const [ov, mh, tree, syncSnap] = await Promise.all(tasks);
    stats = ov;
    if (monthReqSeq === monthHeatmapSeq) {
      monthHeatmap = mh;
      if (!targetMonth) {
        currentMonthAnchor = { year: mh.year, month: mh.month };
      }
    }
    tagTree = tree;
    syncStatus = syncSnap;
    if (includeSettings) {
      settings = await api.getSettingsBundle();
    }
    if (statsModalOpen) {
      calendarStats = await api.getCalendarStats();
    }
  }

  async function loadAll(includeSettings = true) {
    try {
      await Promise.all([refreshSidebarMeta(includeSettings), loadCurrentViewData()]);
    } catch (e) {
      showToast(`数据加载失败：${String(e)}`);
    }
  }

  async function handleTriggerSync() {
    try {
      const report = await api.triggerSyncNow();
      if (report.failed_uploads > 0) {
        showToast(
          `同步完成，但 ${report.failed_uploads} 张图片上传失败：${report.upload_error ?? "未知错误"}`
        );
      } else if (report.conflict_copies_created > 0) {
        showToast(`同步完成：检测到冲突并生成 ${report.conflict_copies_created} 条冲突副本`);
      } else if (report.incomplete) {
        showToast("已同步本批次变更，云端仍有更多数据，点击可继续拉取");
      } else if (
        report.pushed_mutations > 0 ||
        report.pulled_memos > 0 ||
        report.uploaded_attachments > 0
      ) {
        showToast(
          `同步完成（推送 ${report.pushed_mutations}，拉取 ${report.pulled_memos}，上传图片 ${report.uploaded_attachments}）`
        );
      } else {
        showToast("已是最新状态");
      }
      await loadAll(false);
    } catch (e) {
      showToast(`同步失败：${String(e)}`);
    }
  }

  async function openStatsModal() {
    statsModalOpen = true;
    try {
      calendarStats = await api.getCalendarStats();
    } catch (e) {
      showToast(`统计数据加载失败：${String(e)}`);
    }
  }

  async function openSettings() {
    settingsOpen = true;
    try {
      settings = await api.getSettingsBundle();
    } catch {
      // Keep last known settings if refresh fails
    }
  }

  function buildListQuery(viewParam: "all" | "pinned_starred" | "trash", offset: number) {
    return {
      view: viewParam,
      tags: selectedTags,
      date: selectedDate,
      is_starred: filterStarred ? true : null,
      has_attachments: filterHasImages ? true : null,
      source: filterSource,
      sort: sortOrder,
      search: highlightKeyword || null,
      limit: PAGE_SIZE + 1,
      offset,
    };
  }

  async function loadCurrentViewData() {
    const reqSeq = ++viewRequestSeq;
    const targetView = activeView;
    pinnedJumpId = null;

    if (targetView === "daily_review") {
      try {
        const res = await api.getDailyReview();
        if (reqSeq !== viewRequestSeq) return;
        dailyReview = res;
        loadedView = targetView;
      } catch (e) {
        if (reqSeq === viewRequestSeq) showToast(`加载每日回顾失败：${String(e)}`);
      }
      return;
    }
    if (targetView === "random_walk") {
      loadedView = targetView;
      return;
    }

    const viewParam =
      targetView === "trash"
        ? "trash"
        : targetView === "pinned_starred"
          ? "pinned_starred"
          : "all";

    try {
      const rows = await api.listMemos(buildListQuery(viewParam, 0));
      if (reqSeq !== viewRequestSeq) return;
      hasMore = rows.length > PAGE_SIZE;
      memos = hasMore ? rows.slice(0, PAGE_SIZE) : rows;
      loadedView = targetView;
    } catch (e) {
      if (reqSeq === viewRequestSeq) showToast(`加载笔记失败：${String(e)}`);
    }
  }

  async function loadMoreMemos() {
    if (loadingMore || !hasMore) return;
    const reqSeq = viewRequestSeq;
    const targetView = activeView;
    if (targetView === "daily_review" || targetView === "random_walk") return;

    const viewParam =
      targetView === "trash"
        ? "trash"
        : targetView === "pinned_starred"
          ? "pinned_starred"
          : "all";

    // Offset counts real stream rows (excluding any prepended out-of-page jump target).
    const offset = Math.max(0, memos.length - (pinnedJumpId ? 1 : 0));
    loadingMore = true;
    try {
      const rows = await api.listMemos(buildListQuery(viewParam, offset));
      if (reqSeq !== viewRequestSeq) return;
      const nextHasMore = rows.length > PAGE_SIZE;
      const page = nextHasMore ? rows.slice(0, PAGE_SIZE) : rows;
      const existing = new Set(memos.map((m) => m.id));
      const appended = page.filter((m) => !existing.has(m.id));
      memos = [...memos, ...appended];
      hasMore = nextHasMore;
    } catch (e) {
      showToast(`加载更多失败：${String(e)}`);
    } finally {
      loadingMore = false;
    }
  }

  async function handleMemoUpdated(updated: MemoDetail) {
    // If filters/sort could change inclusion or ordering (e.g., unstar in starred filter or pin toggle),
    // refresh the current list cleanly; otherwise patch in place for instant zero-flicker updates.
    const existing = memos.find((m) => m.id === updated.id);
    const orderingOrFilterChanged =
      !existing ||
      existing.is_pinned !== updated.is_pinned ||
      (filterStarred && !updated.is_starred) ||
      (filterSource !== null && existing.source !== updated.source) ||
      (activeView === "pinned_starred" && !updated.is_pinned && !updated.is_starred) ||
      sortOrder === "updated_desc" ||
      sortOrder === "updated_asc";

    if (orderingOrFilterChanged) {
      await Promise.all([refreshSidebarMeta(false), loadCurrentViewData()]);
    } else {
      memos = memos.map((m) => (m.id === updated.id ? updated : m));
      await refreshSidebarMeta(false);
    }
  }

  function handleSelectSort(next: MemoSortOrder) {
    sortOrder = next;
    try {
      localStorage.setItem("cooldog.sortOrder", next);
    } catch {
      // ignore
    }
    titleMenuOpen = false;
    activeSubmenu = null;
    void loadCurrentViewData();
  }

  function handleSelectSource(next: MemoSource | null) {
    filterSource = next;
    titleMenuOpen = false;
    activeSubmenu = null;
    void loadCurrentViewData();
  }

  function closeTitleMenu() {
    titleMenuOpen = false;
    activeSubmenu = null;
  }

  onMount(() => {
    void loadAll(true);
    let active = true;
    let unlistenState: (() => void) | null = null;
    let unlistenData: (() => void) | null = null;
    let unlistenExternal: (() => void) | null = null;

    void listen<SyncStatusSnapshot>("sync-state-changed", (event) => {
      syncStatus = event.payload;
    }).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlistenState = fn;
      }
    });

    void listen<SyncReport>("sync-data-updated", (event) => {
      const report = event.payload;
      if (report.conflict_copies_created > 0) {
        showToast(`检测到内容冲突，已生成 ${report.conflict_copies_created} 条冲突副本`);
      }
      void loadAll(!settingsOpen);
    }).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlistenData = fn;
      }
    });

    void listen("cooldog://external-write", () => {
      void loadAll(!settingsOpen);
    }).then((fn) => {
      if (!active) {
        fn();
      } else {
        unlistenExternal = fn;
      }
    });

    return () => {
      active = false;
      unlistenState?.();
      unlistenData?.();
      unlistenExternal?.();
    };
  });

  function handleGlobalKeydown(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "k") {
      if (settingsOpen || statsModalOpen || lightboxState || renameState || focusModalState) return;
      e.preventDefault();
      searchOpen = !searchOpen;
    } else if (
      !e.isComposing &&
      (e.ctrlKey || e.metaKey) &&
      e.shiftKey &&
      !e.altKey &&
      e.key.toLowerCase() === "f"
    ) {
      if (settingsOpen || statsModalOpen || lightboxState || renameState || focusModalState) return;
      if (activeView === "all") {
        e.preventDefault();
        openFocusCapture();
      }
    } else if (
      !e.isComposing &&
      (e.ctrlKey || e.metaKey) &&
      !e.shiftKey &&
      !e.altKey &&
      (e.key === "\\" || e.code === "Backslash")
    ) {
      if (settingsOpen || statsModalOpen || lightboxState || renameState || focusModalState) return;
      e.preventDefault();
      toggleSidebar();
    } else if (e.key === "Escape") {
      if (focusModalState) return;
      if (renameState) {
        e.preventDefault();
        renameState = null;
        return;
      }
      if (titleMenuOpen) closeTitleMenu();
      if (filterMenuOpen) filterMenuOpen = false;
    }
  }

  function openRenameModal(path: string) {
    renameState = { oldPath: path, newPath: path };
    void tick().then(() => {
      renameInputEl?.focus();
      renameInputEl?.select();
    });
  }

  async function handleSelectView(view: NavView) {
    if (!(await confirmLeaveDirtyInlineEdits())) return;
    const switchingTrashBoundary =
      (activeView === "trash") !== (view === "trash");
    activeView = view;
    if (switchingTrashBoundary) {
      memos = [];
      hasMore = false;
    }
    selectedTags = [];
    selectedDate = null;
    filterStarred = false;
    filterHasImages = false;
    filterSource = null;
    highlightKeyword = "";
    closeTitleMenu();
    void loadCurrentViewData();
  }

  function syncHeatmapForDate(date: string) {
    const match = /^(\d{4})-(\d{2})-\d{2}$/.exec(date);
    if (!match) return;
    const y = Number(match[1]);
    const mo = Number(match[2]);
    if (!monthHeatmap || monthHeatmap.year !== y || monthHeatmap.month !== mo) {
      if (
        currentMonthAnchor &&
        currentMonthAnchor.year === y &&
        currentMonthAnchor.month === mo
      ) {
        viewedMonth = null;
        void loadMonthHeatmap(null);
      } else {
        const target = { year: y, month: mo };
        viewedMonth = target;
        void loadMonthHeatmap(target);
      }
    }
  }

  async function handleSelectDate(date: string | null) {
    if (!(await confirmLeaveDirtyInlineEdits())) return;
    selectedDate = date;
    if (date) {
      syncHeatmapForDate(date);
      if (activeView === "daily_review" || activeView === "random_walk" || activeView === "trash") {
        activeView = "all";
      }
    }
    void loadCurrentViewData();
  }

  async function handleSelectTag(path: string, multi: boolean) {
    if (!(await confirmLeaveDirtyInlineEdits())) return;
    if (activeView === "daily_review" || activeView === "random_walk" || activeView === "trash") {
      activeView = "all";
    }
    if (multi) {
      if (selectedTags.includes(path)) {
        selectedTags = selectedTags.filter((t) => t !== path);
      } else {
        selectedTags = [...selectedTags, path];
      }
    } else {
      if (selectedTags.length === 1 && selectedTags[0] === path) {
        selectedTags = [];
      } else {
        selectedTags = [path];
      }
    }
    void loadCurrentViewData();
  }

  function clearAllFilters() {
    selectedTags = [];
    selectedDate = null;
    filterStarred = false;
    filterHasImages = false;
    filterSource = null;
    highlightKeyword = "";
    void loadCurrentViewData();
  }

  async function handleCreateMemo(payload: {
    content: string;
    addedAttachmentIds: string[];
    removedAttachmentIds: string[];
    source: MemoSource;
  }) {
    await api.createMemo({
      content: payload.content,
      attachment_ids: payload.addedAttachmentIds,
      source: payload.source,
    });
    showToast("已记录卡片");
    await loadAll(false);
  }

  function handleToggleTagExpand(path: string) {
    expandedTagPaths = toggleExpandedTagPath(expandedTagPaths, path);
    saveExpandedTagPaths(expandedTagPaths);
  }

  async function handleToggleTagPin(path: string) {
    try {
      const pinned = await api.toggleTagPin(path);
      showToast(pinned ? `已置顶 #${path}` : `已取消置顶 #${path}`);
      tagTree = await api.getTagTree();
    } catch (e) {
      showToast(`标签操作失败：${String(e)}`);
    }
  }

  async function handleConfirmRenameTag() {
    if (!renameState) return;
    const oldP = renameState.oldPath.trim();
    const newP = renameState.newPath.trim().replace(/^#+/, "");
    if (!newP || newP === oldP) {
      renameState = null;
      return;
    }
    try {
      const updated = await api.renameTag(oldP, newP);
      selectedTags = selectedTags.map((t) =>
        t === oldP ? newP : t.startsWith(`${oldP}/`) ? `${newP}${t.slice(oldP.length)}` : t
      );
      const nextExpanded = remapExpandedTagPaths(expandedTagPaths, oldP, newP);
      if (
        nextExpanded.length !== expandedTagPaths.length ||
        nextExpanded.some((path, idx) => path !== expandedTagPaths[idx])
      ) {
        expandedTagPaths = nextExpanded;
        saveExpandedTagPaths(expandedTagPaths);
      }
      showToast(`已重命名标签，更新了 ${updated} 张卡片`);
      renameState = null;
      await loadAll(true);
    } catch (e) {
      showToast(`重命名失败：${String(e)}`);
    }
  }

  async function handleCleanEmptyTags() {
    try {
      const removed = await api.cleanEmptyTags();
      showToast(removed > 0 ? `已清理 ${removed} 个空标签` : "当前没有空标签");
      tagTree = await api.getTagTree();
    } catch (e) {
      showToast(`清理失败：${String(e)}`);
    }
  }

  async function handleEmptyTrash() {
    const confirmed = await confirm(
      "确定要彻底清空回收站吗？所有已删除的卡片与图片都将被永久清除且无法恢复。",
      { title: "清空回收站", kind: "warning" }
    );
    if (!confirmed) return;
    try {
      const count = await api.emptyTrash();
      showToast(`已彻底清空回收站 (${count} 张卡片)`);
      await loadAll(false);
    } catch (e) {
      showToast(`清空回收站失败：${String(e)}`);
    }
  }

  async function focusAndScrollToMemoCard(id: string) {
    focusedMemoId = id;
    await tick();
    requestAnimationFrame(() => {
      const el = document.getElementById(`memo-${id}`);
      if (!el) return;
      const rect = el.getBoundingClientRect();
      const isFar = Math.abs(rect.top - window.innerHeight * 0.4) > window.innerHeight * 2.5;
      el.scrollIntoView({ behavior: isFar ? "auto" : "smooth", block: "center" });
    });
    if (focusTimer) clearTimeout(focusTimer);
    focusTimer = setTimeout(() => {
      if (focusedMemoId === id) focusedMemoId = null;
    }, 2600);
  }

  /**
   * Open a referenced memo instantly in the immersive Focus Reader modal (O(1) lookup),
   * preserving the current view, active filters, and scroll position.
   */
  async function handleOpenMemoRef(id: string) {
    if (openingMemoRef) return;
    openingMemoRef = true;
    try {
      const target = await api.getMemo(id);
      if (target.purged_at) {
        showToast("目标卡片已彻底删除");
        return;
      }
      if (target.deleted_at) {
        showToast("目标卡片位于回收站中");
        return;
      }
      openFocusMemo(target, "read");
    } catch {
      showToast("未找到目标卡片");
    } finally {
      openingMemoRef = false;
    }
  }

  /**
   * Locate a memo in the timeline stream without long scrolling or out-of-order prepending:
   * - Fast path: if already in the current loaded stream, jump directly to it.
   * - Otherwise: filter to its calendar day (`Pacific/Auckland` bucket date) and highlight it
   *   in its authentic same-day context.
   */
  async function handleLocateMemoInStream(id: string) {
    let target: MemoDetail;
    try {
      target = await api.getMemo(id);
    } catch {
      showToast("未找到目标卡片");
      return;
    }
    if (target.purged_at) {
      showToast("目标卡片已彻底删除");
      return;
    }

    const isTrash = Boolean(target.deleted_at);
    const inMatchingView = isTrash
      ? activeView === "trash"
      : activeView === "all" || activeView === "pinned_starred";

    if (inMatchingView && memos.some((m) => m.id === id)) {
      await focusAndScrollToMemoCard(id);
      return;
    }

    if (!(await confirmLeaveDirtyInlineEdits())) return;

    const switchingTrashBoundary = (activeView === "trash") !== isTrash;
    if (switchingTrashBoundary) {
      memos = [];
      hasMore = false;
    }

    const bucketDate = !isTrash ? formatBucketDate(target.created_at) : null;
    activeView = isTrash ? "trash" : "all";
    selectedTags = [];
    selectedDate = bucketDate;
    filterStarred = false;
    filterHasImages = false;
    filterSource = null;
    highlightKeyword = "";

    if (bucketDate) {
      syncHeatmapForDate(bucketDate);
    }

    await loadCurrentViewData();

    // Handle unusually busy days or large trash lists cleanly
    let extraPages = 0;
    while (!memos.some((m) => m.id === id) && hasMore && extraPages < 5) {
      extraPages += 1;
      await loadMoreMemos();
    }

    if (!memos.some((m) => m.id === id)) {
      memos = [target, ...memos];
      pinnedJumpId = target.id;
    }

    await focusAndScrollToMemoCard(id);
    if (bucketDate) {
      showToast(`已定位到 ${bucketDate} 的卡片流`);
    } else if (isTrash) {
      showToast("已定位到回收站");
    }
  }

  function handleSearchSelect(memo: MemoDetail, kw: string) {
    searchOpen = false;
    openFocusMemo(memo, "read", undefined, kw);
  }
</script>

<svelte:window onkeydown={handleGlobalKeydown} onresize={handleWindowResize} />

<div class="app-shell" class:resizing={isResizingSidebar}>
  <div
    class="sidebar-shell"
    class:collapsed={sidebarCollapsed}
    style="width: {sidebarCollapsed ? 0 : effectiveSidebarWidth}px"
    aria-hidden={sidebarCollapsed}
    inert={sidebarCollapsed ? true : undefined}
  >
    <Sidebar
      width={effectiveSidebarWidth}
      {activeView}
      {stats}
      {monthHeatmap}
      {isCurrentMonth}
      {tagTree}
      {expandedTagPaths}
      {selectedTags}
      {selectedDate}
      {syncStatus}
      onSelectView={handleSelectView}
      onSelectDate={handleSelectDate}
      onStepMonth={handleStepMonth}
      onResetMonth={handleResetMonth}
      onSelectTag={handleSelectTag}
      onToggleTagExpand={handleToggleTagExpand}
      onToggleTagPin={handleToggleTagPin}
      onRenameTag={openRenameModal}
      onCleanEmptyTags={handleCleanEmptyTags}
      onOpenSettings={openSettings}
      onOpenStatsModal={openStatsModal}
      onTriggerSync={handleTriggerSync}
    />
  </div>

  {#if !sidebarCollapsed}
    <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
    <!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
    <div
      class="sidebar-resizer"
      class:active={isResizingSidebar}
      role="separator"
      aria-orientation="vertical"
      aria-label="调整左侧栏宽度"
      aria-valuemin={SIDEBAR_MIN_WIDTH}
      aria-valuemax={maxSidebarWidth}
      aria-valuenow={effectiveSidebarWidth}
      tabindex="0"
      title="拖动调整侧栏宽度（双击恢复默认）"
      onpointerdown={handleSidebarResizeStart}
      ondblclick={resetSidebarWidth}
      onkeydown={handleSidebarResizerKeydown}
    >
      <button
        type="button"
        class="divider-toggle-btn"
        title="隐藏左侧栏 (Ctrl+\)"
        aria-label="隐藏左侧栏"
        onpointerdown={(e) => e.stopPropagation()}
        ondblclick={(e) => e.stopPropagation()}
        onclick={(e) => {
          e.stopPropagation();
          toggleSidebar();
        }}
      >
        <ChevronLeft size={14} strokeWidth={2.3} />
      </button>
    </div>
  {:else}
    <div class="sidebar-collapsed-edge">
      <button
        type="button"
        class="divider-toggle-btn collapsed-toggle-btn"
        title="展开左侧栏 (Ctrl+\)"
        aria-label="展开左侧栏"
        onclick={toggleSidebar}
      >
        <ChevronRight size={14} strokeWidth={2.3} />
      </button>
    </div>
  {/if}

  <main class="workspace">
    <!-- Top Workspace Header -->
    <header class="topbar">
      <div class="topbar-left">
        {#if supportsTitleMenu}
          <div class="title-menu-wrap">
            <button
              type="button"
              class="title-menu-trigger"
              class:open={titleMenuOpen}
              onclick={() => {
                titleMenuOpen = !titleMenuOpen;
                if (!titleMenuOpen) activeSubmenu = null;
              }}
            >
              <h1 class="view-title">{viewTitle}</h1>
              <ChevronDown size={15} class="title-chevron" />
            </button>

            {#if titleMenuOpen}
              <div
                class="popover-backdrop"
                role="presentation"
                onclick={closeTitleMenu}
              ></div>
              <div class="title-menu-popover">
                <div
                  class="menu-item-wrap"
                  role="presentation"
                  onmouseenter={() => (activeSubmenu = "sort")}
                >
                  <button
                    type="button"
                    class="title-menu-item"
                    class:active={activeSubmenu === "sort"}
                    onclick={() =>
                      (activeSubmenu = activeSubmenu === "sort" ? null : "sort")
                    }
                  >
                    <span class="menu-item-icon"><ArrowUpDown size={15} /></span>
                    <span class="menu-item-text">
                      <span class="menu-item-label">排序方式</span>
                      <span class="menu-item-sub">{currentSortLabel}</span>
                    </span>
                    <ChevronRight size={14} class="menu-item-arrow" />
                  </button>

                  {#if activeSubmenu === "sort"}
                    <div class="title-submenu">
                      {#each SORT_OPTIONS as opt (opt.value)}
                        <button
                          type="button"
                          class="submenu-item"
                          class:selected={sortOrder === opt.value}
                          onclick={() => handleSelectSort(opt.value)}
                        >
                          <span>{opt.label}</span>
                          {#if sortOrder === opt.value}
                            <Check size={14} class="submenu-check" />
                          {/if}
                        </button>
                      {/each}
                    </div>
                  {/if}
                </div>

                <div
                  class="menu-item-wrap"
                  role="presentation"
                  onmouseenter={() => (activeSubmenu = "source")}
                >
                  <button
                    type="button"
                    class="title-menu-item"
                    class:active={activeSubmenu === "source"}
                    onclick={() =>
                      (activeSubmenu =
                        activeSubmenu === "source" ? null : "source")
                    }
                  >
                    <span class="menu-item-icon"><Filter size={15} /></span>
                    <span class="menu-item-text">
                      <span class="menu-item-label">笔记来源</span>
                      <span class="menu-item-sub">{currentSourceLabel}</span>
                    </span>
                    <ChevronRight size={14} class="menu-item-arrow" />
                  </button>

                  {#if activeSubmenu === "source"}
                    <div class="title-submenu">
                      {#each SOURCE_OPTIONS as opt (opt.label)}
                        <button
                          type="button"
                          class="submenu-item"
                          class:selected={filterSource === opt.value}
                          onclick={() => handleSelectSource(opt.value)}
                        >
                          <span>{opt.label}</span>
                          {#if filterSource === opt.value}
                            <Check size={14} class="submenu-check" />
                          {/if}
                        </button>
                      {/each}
                    </div>
                  {/if}
                </div>
              </div>
            {/if}
          </div>
        {:else}
          <h1 class="view-title">{viewTitle}</h1>
        {/if}

        {#if hasActiveFilters}
          <div class="active-chips">
            {#each selectedTags as tag (tag)}
              <span class="chip">
                <Hash size={11} /> {tag}
                <button
                  type="button"
                  aria-label={`移除标签筛选 ${tag}`}
                  onclick={() => {
                    selectedTags = selectedTags.filter((t) => t !== tag);
                    void loadCurrentViewData();
                  }}
                >
                  <X size={11} />
                </button>
              </span>
            {/each}

            {#if selectedDate}
              <span class="chip">
                <Calendar size={11} /> {selectedDate}
                <button type="button" aria-label="移除日期筛选" onclick={() => handleSelectDate(null)}>
                  <X size={11} />
                </button>
              </span>
            {/if}

            {#if filterStarred}
              <span class="chip">
                <Star size={11} /> 星标
                <button
                  type="button"
                  aria-label="移除星标筛选"
                  onclick={() => {
                    filterStarred = false;
                    void loadCurrentViewData();
                  }}
                >
                  <X size={11} />
                </button>
              </span>
            {/if}

            {#if filterHasImages}
              <span class="chip">
                <ImageIcon size={11} /> 含图
                <button
                  type="button"
                  aria-label="移除含图筛选"
                  onclick={() => {
                    filterHasImages = false;
                    void loadCurrentViewData();
                  }}
                >
                  <X size={11} />
                </button>
              </span>
            {/if}

            {#if filterSource !== null}
              <span class="chip">
                <Filter size={11} /> {currentSourceLabel}
                <button
                  type="button"
                  aria-label="移除来源筛选"
                  onclick={() => {
                    filterSource = null;
                    void loadCurrentViewData();
                  }}
                >
                  <X size={11} />
                </button>
              </span>
            {/if}

            {#if highlightKeyword}
              <span class="chip">
                搜索: {highlightKeyword}
                <button
                  type="button"
                  aria-label="清除搜索关键词"
                  onclick={() => {
                    highlightKeyword = "";
                    void loadCurrentViewData();
                  }}
                >
                  <X size={11} />
                </button>
              </span>
            {/if}

            <button type="button" class="clear-chips-btn" onclick={clearAllFilters}>
              清除筛选
            </button>
          </div>
        {/if}
      </div>

      <div class="topbar-right">
        <button type="button" class="search-trigger" onclick={() => (searchOpen = true)}>
          <Search size={14} />
          <span>搜索笔记...</span>
          <kbd>Ctrl+K</kbd>
        </button>

        {#if activeView === "all" || activeView === "pinned_starred"}
          <div class="filter-menu-wrap">
            <button
              type="button"
              class="filter-btn"
              class:active={filterStarred || filterHasImages}
              onclick={() => (filterMenuOpen = !filterMenuOpen)}
            >
              <SlidersHorizontal size={14} /> 筛选
            </button>

            {#if filterMenuOpen}
              <div
                class="popover-backdrop"
                role="presentation"
                onclick={() => (filterMenuOpen = false)}
              ></div>
              <div class="filter-popover">
                <button
                  type="button"
                  class:checked={filterStarred}
                  onclick={() => {
                    filterStarred = !filterStarred;
                    void loadCurrentViewData();
                  }}
                >
                  <Star size={13} /> 仅看星标收藏
                </button>
                <button
                  type="button"
                  class:checked={filterHasImages}
                  onclick={() => {
                    filterHasImages = !filterHasImages;
                    void loadCurrentViewData();
                  }}
                >
                  <ImageIcon size={13} /> 仅看含图片卡片
                </button>
              </div>
            {/if}
          </div>
        {/if}

        {#if activeView === "trash" && memos.length > 0}
          <button type="button" class="empty-trash-btn" onclick={handleEmptyTrash}>
            <Trash2 size={14} /> 清空回收站
          </button>
        {/if}
      </div>
    </header>

    <!-- Scrollable Main Content Column -->
    <div class="content-scroll">
      <div class="content-column">
        <!-- Keep Quick Capture mounted (hidden when in other views) so drafts are never lost -->
        <section
          class="capture-section"
          hidden={activeView !== "all"}
        >
          <MemoEditor
            bind:this={captureEditorRef}
            draftKey="cooldog.captureDraft"
            expandable={true}
            placeholder="现在的想法是..."
            timezone={displayTimezone}
            onSubmit={handleCreateMemo}
            onExpand={openFocusCapture}
            onToast={showToast}
          />
        </section>

        {#if activeView === "daily_review"}
          <DailyReviewView
            review={dailyReview}
            timezone={displayTimezone}
            onOpenSettings={openSettings}
            onTagClick={(tag) => void handleSelectTag(tag, false)}
            onJumpMemo={handleOpenMemoRef}
            onOpenLightbox={(attachments, index) => (lightboxState = { attachments, index })}
            onOpenFocus={openFocusMemo}
            onEditDirtyChange={handleEditDirtyChange}
            onChanged={() => loadAll(false)}
            onToast={showToast}
          />
        {:else if activeView === "random_walk"}
          <RandomWalkView
            timezone={displayTimezone}
            onTagClick={(tag) => void handleSelectTag(tag, false)}
            onJumpMemo={handleOpenMemoRef}
            onOpenLightbox={(attachments, index) => (lightboxState = { attachments, index })}
            onOpenFocus={openFocusMemo}
            onEditDirtyChange={handleEditDirtyChange}
            onChanged={() => loadAll(false)}
            onToast={showToast}
          />
        {:else}
          {#if activeView === "trash"}
            <div class="trash-notice">
              回收站中的卡片将保留 30 天，到期自动彻底清空；恢复后标签与反向链接将立即还原。
            </div>
          {/if}

          <!-- Memo Stream -->
          <section class="stream-section">
            {#if memos.length === 0}
              <div class="empty-stream">
                {#if activeView === "trash"}
                  <p>回收站是空的</p>
                {:else if hasActiveFilters}
                  <p>当前筛选条件下没有匹配的卡片</p>
                  <button type="button" class="reset-btn" onclick={clearAllFilters}>查看全部笔记</button>
                {:else if activeView === "pinned_starred"}
                  <p>还没有置顶或星标的卡片</p>
                {:else}
                  <p>还没有任何卡片，在上方写下第一条想法吧 ✨</p>
                {/if}
              </div>
            {:else}
              {#each memos as memo (memo.id)}
                <MemoCard
                  {memo}
                  timezone={displayTimezone}
                  isTrash={loadedView === "trash"}
                  {highlightKeyword}
                  focused={focusedMemoId === memo.id}
                  onTagClick={(tag) => void handleSelectTag(tag, false)}
                  onJumpMemo={handleOpenMemoRef}
                  onOpenLightbox={(attachments, index) => (lightboxState = { attachments, index })}
                  onOpenFocus={openFocusMemo}
                  onEditDirtyChange={handleEditDirtyChange}
                  onChanged={() => loadAll(false)}
                  onMemoUpdated={handleMemoUpdated}
                  onToast={showToast}
                />
              {/each}

              {#if hasMore}
                <div class="load-more-row">
                  <button
                    type="button"
                    class="load-more-btn"
                    disabled={loadingMore}
                    onclick={loadMoreMemos}
                  >
                    {loadingMore ? "加载中..." : "加载更多卡片"}
                  </button>
                </div>
              {/if}
            {/if}
          </section>
        {/if}
      </div>
    </div>
  </main>
</div>

<!-- Ctrl+K Search Modal -->
{#if searchOpen}
  <SearchModal
    timezone={displayTimezone}
    availableTags={flatTags}
    onClose={() => (searchOpen = false)}
    onSelectMemo={handleSearchSelect}
  />
{/if}

<!-- Settings Modal -->
{#if settingsOpen}
  <SettingsModal
    {settings}
    {syncStatus}
    onClose={() => (settingsOpen = false)}
    onSaved={loadAll}
    onDesktopPrefChanged={(patch) => {
      if (patch.auto_launch !== undefined) settings.auto_launch = patch.auto_launch;
      if (patch.minimize_to_tray !== undefined) settings.minimize_to_tray = patch.minimize_to_tray;
    }}
    onSyncStatusChanged={(snap) => (syncStatus = snap)}
    onToast={showToast}
  />
{/if}

<!-- All Months / Years Calendar Stats Modal -->
{#if statsModalOpen}
  <StatsModal
    stats={calendarStats}
    {selectedDate}
    onSelectDate={(date) => handleSelectDate(date)}
    onClose={() => (statsModalOpen = false)}
  />
{/if}

<!-- Fullscreen Image Lightbox -->
{#if lightboxState}
  <Lightbox
    attachments={lightboxState.attachments}
    initialIndex={lightboxState.index}
    onClose={() => (lightboxState = null)}
  />
{/if}

<!-- Focus Write / Immersive Read Overlay -->
{#if focusModalState}
  <FocusMemoModal
    mode={focusModalState.mode}
    memo={focusModalState.memo ?? null}
    initialSnapshot={focusModalState.initialSnapshot ?? null}
    timezone={displayTimezone}
    highlightKeyword={focusModalState.highlightKeyword ?? highlightKeyword}
    onClose={handleFocusModalClose}
    onCaptureSubmitted={handleCreateMemo}
    onMemoUpdated={handleMemoUpdated}
    onChanged={() => loadAll(false)}
    onTagClick={(tag) => void handleSelectTag(tag, false)}
    onLocateInStream={(id) => void handleLocateMemoInStream(id)}
    onOpenLightbox={(attachments, index) => (lightboxState = { attachments, index })}
    onToast={showToast}
  />
{/if}

<!-- Tag Rename Modal -->
{#if renameState}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="rename-backdrop"
    role="dialog"
    aria-modal="true"
    tabindex="-1"
    onclick={() => (renameState = null)}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="rename-modal" onclick={(e) => e.stopPropagation()}>
      <h3>重命名标签</h3>
      <p>将批量更新关联卡片正文中的 <code>#{renameState.oldPath}</code> 及子标签，并同步迁移置顶状态与回顾规则。</p>
      <input
        bind:this={renameInputEl}
        type="text"
        bind:value={renameState.newPath}
        placeholder="输入新的标签路径"
        onkeydown={(e) => {
          if (e.isComposing || e.keyCode === 229) return;
          if (e.key === "Enter") void handleConfirmRenameTag();
        }}
      />
      <div class="rename-actions">
        <button type="button" class="btn-sec" onclick={() => (renameState = null)}>取消</button>
        <button type="button" class="btn-pri" onclick={handleConfirmRenameTag}>确认重命名</button>
      </div>
    </div>
  </div>
{/if}

<!-- Toast Feedback -->
{#if toastMsg}
  <div class="toast" role="status" aria-live="polite">{toastMsg}</div>
{/if}

<style>
  .app-shell {
    display: flex;
    height: 100vh;
    width: 100vw;
    overflow: hidden;
    background: var(--bg-canvas);
  }

  .app-shell.resizing {
    user-select: none;
    cursor: col-resize;
  }

  .sidebar-shell {
    flex-shrink: 0;
    height: 100%;
    overflow: hidden;
    transition: width 0.18s ease;
  }

  .app-shell.resizing .sidebar-shell {
    transition: none;
  }

  .sidebar-resizer {
    position: relative;
    width: 10px;
    margin-left: -5px;
    margin-right: -5px;
    flex-shrink: 0;
    cursor: col-resize;
    z-index: 55;
    touch-action: none;
    outline: none;
    overflow: visible;
  }

  .sidebar-resizer::after {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: 4px;
    width: 2px;
    background: transparent;
    transition: background-color 0.14s ease;
  }

  .sidebar-resizer:hover::after,
  .sidebar-resizer:focus-visible::after,
  .sidebar-resizer.active::after {
    background: var(--accent);
  }

  .sidebar-collapsed-edge {
    position: fixed;
    left: 0;
    top: 54px;
    bottom: 0;
    width: 22px;
    z-index: 56;
  }

  .divider-toggle-btn {
    position: absolute;
    top: 50%;
    left: 50%;
    transform: translate(-50%, -50%) scale(0.92);
    width: 22px;
    height: 48px;
    padding: 0;
    border-radius: 999px;
    border: 1px solid #dfe3e8;
    background: #ffffff;
    color: var(--text-secondary);
    box-shadow: 0 2px 10px rgba(15, 23, 42, 0.1);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    z-index: 58;
    opacity: 0;
    pointer-events: none;
    transition:
      opacity 0.16s ease,
      transform 0.16s ease,
      background-color 0.14s ease,
      border-color 0.14s ease,
      color 0.14s ease;
  }

  .collapsed-toggle-btn {
    top: calc(50vh - 54px);
    left: 14px;
  }

  .sidebar-resizer:hover .divider-toggle-btn,
  .sidebar-resizer:focus-within .divider-toggle-btn,
  .sidebar-collapsed-edge:hover .divider-toggle-btn,
  .sidebar-collapsed-edge:focus-within .divider-toggle-btn {
    opacity: 1;
    pointer-events: auto;
    transform: translate(-50%, -50%) scale(1);
  }

  .sidebar-resizer.active .divider-toggle-btn {
    opacity: 0;
    pointer-events: none;
  }

  .divider-toggle-btn:hover {
    background: var(--accent-soft);
    border-color: var(--accent);
    color: var(--accent-deep);
  }

  .workspace {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .topbar {
    position: relative;
    z-index: 50;
    min-height: 54px;
    flex-shrink: 0;
    padding: 8px 24px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    border-bottom: 1px solid var(--border-light);
    background: rgba(245, 246, 247, 0.9);
    backdrop-filter: blur(8px);
  }

  .topbar-left {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
    flex: 1;
    overflow: visible;
  }

  .title-menu-wrap {
    position: relative;
    flex-shrink: 0;
  }

  .title-menu-trigger {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: none;
    background: transparent;
    padding: 4px 8px 4px 6px;
    margin-left: -6px;
    border-radius: 8px;
    color: var(--text-primary);
    transition: background-color 0.14s ease;
  }
  .title-menu-trigger:hover,
  .title-menu-trigger.open {
    background: rgba(15, 23, 42, 0.055);
  }
  .title-menu-trigger :global(.title-chevron) {
    color: var(--text-secondary);
    transition: transform 0.16s ease;
  }
  .title-menu-trigger.open :global(.title-chevron) {
    transform: rotate(180deg);
  }

  .title-menu-popover {
    position: absolute;
    top: calc(100% + 6px);
    left: 0;
    z-index: 62;
    width: 214px;
    background: #fff;
    border-radius: 12px;
    border: 1px solid rgba(15, 23, 42, 0.06);
    box-shadow: var(--shadow-popover);
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .menu-item-wrap {
    position: relative;
  }

  .title-menu-item {
    width: 100%;
    border: none;
    background: transparent;
    border-radius: 8px;
    padding: 8px 10px;
    display: flex;
    align-items: center;
    gap: 10px;
    text-align: left;
    color: var(--text-primary);
    transition: background-color 0.12s ease;
  }
  .title-menu-item:hover,
  .title-menu-item.active {
    background: var(--bg-subtle);
  }

  .menu-item-icon {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-secondary);
    flex-shrink: 0;
  }

  .menu-item-text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
    flex: 1;
  }

  .menu-item-label {
    font-size: calc(13.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-primary);
    line-height: 1.25;
  }

  .menu-item-sub {
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
    line-height: 1.2;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .title-menu-item :global(.menu-item-arrow) {
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .title-submenu {
    position: absolute;
    top: -6px;
    left: calc(100% + 8px);
    z-index: 63;
    min-width: 196px;
    background: #fff;
    border-radius: 12px;
    border: 1px solid rgba(15, 23, 42, 0.06);
    box-shadow: var(--shadow-popover);
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .title-submenu::before {
    content: "";
    position: absolute;
    top: 0;
    bottom: 0;
    left: -12px;
    width: 12px;
  }

  .submenu-item {
    width: 100%;
    border: none;
    background: transparent;
    border-radius: 8px;
    padding: 8px 12px;
    font-size: calc(13.5px * var(--ui-scale));
    color: var(--text-primary);
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    text-align: left;
    white-space: nowrap;
    transition: background-color 0.12s ease;
  }
  .submenu-item:hover {
    background: var(--bg-subtle);
  }
  .submenu-item.selected {
    font-weight: 500;
  }
  .submenu-item :global(.submenu-check) {
    color: var(--accent);
    flex-shrink: 0;
  }

  .view-title {
    margin: 0;
    font-size: calc(16px * var(--ui-scale));
    font-weight: 700;
    color: var(--text-primary);
    white-space: nowrap;
  }

  .active-chips {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow-x: auto;
    padding: 2px 0;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: calc(12px * var(--ui-scale));
    background: var(--accent-soft);
    color: var(--accent-deep);
    padding: 2px 8px;
    border-radius: 99px;
    font-weight: 500;
    white-space: nowrap;
  }

  .chip button {
    border: none;
    background: transparent;
    padding: 0;
    display: inline-flex;
    color: var(--accent-deep);
    opacity: 0.7;
  }
  .chip button:hover {
    opacity: 1;
  }

  .clear-chips-btn {
    border: none;
    background: transparent;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-muted);
    white-space: nowrap;
    padding: 2px 6px;
  }
  .clear-chips-btn:hover {
    color: var(--text-primary);
  }

  .topbar-right {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-shrink: 0;
  }

  .search-trigger {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 8px;
    padding: 5px 10px;
    color: var(--text-muted);
    font-size: calc(13px * var(--ui-scale));
    min-width: 196px;
    transition: border-color 0.14s ease;
  }
  .search-trigger:hover {
    border-color: var(--accent);
    color: var(--text-secondary);
  }
  .search-trigger kbd {
    margin-left: auto;
    font-family: var(--font-mono);
    font-size: calc(11px * var(--ui-scale));
    padding: 1px 5px;
    background: var(--bg-subtle);
    border-radius: 4px;
    color: var(--text-muted);
  }

  .filter-menu-wrap {
    position: relative;
  }

  .filter-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 8px;
    padding: 5px 10px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .filter-btn:hover,
  .filter-btn.active {
    border-color: var(--accent);
    color: var(--accent-deep);
    background: var(--accent-soft);
  }

  .popover-backdrop {
    position: fixed;
    inset: 0;
    z-index: 60;
  }

  .filter-popover {
    position: absolute;
    top: 36px;
    right: 0;
    z-index: 61;
    width: 220px;
    background: #fff;
    border-radius: 10px;
    box-shadow: var(--shadow-popover);
    padding: 6px;
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .filter-popover button {
    border: none;
    background: transparent;
    text-align: left;
    padding: 7px 10px;
    border-radius: 6px;
    font-size: calc(13px * var(--ui-scale));
    display: flex;
    align-items: center;
    gap: 7px;
    color: var(--text-primary);
  }
  .filter-popover button:hover {
    background: var(--bg-subtle);
  }
  .filter-popover button.checked {
    background: var(--accent-soft);
    color: var(--accent-deep);
    font-weight: 500;
  }

  .empty-trash-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid #fca5a5;
    background: var(--danger-soft);
    color: var(--danger);
    border-radius: 8px;
    padding: 5px 12px;
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 500;
  }

  .content-scroll {
    flex: 1;
    overflow-y: auto;
    padding: 16px 24px 48px;
  }

  .content-column {
    width: 100%;
    max-width: var(--content-max-width);
    margin: 0 auto;
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .trash-notice {
    font-size: calc(12.5px * var(--ui-scale));
    color: #92400e;
    background: #fffbeb;
    border: 1px solid #fde68a;
    border-radius: 10px;
    padding: 10px 14px;
  }

  .stream-section {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }

  .load-more-row {
    display: flex;
    justify-content: center;
    padding: 8px 0 4px;
  }

  .load-more-btn {
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 8px;
    padding: 7px 18px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-secondary);
    transition: border-color 0.14s ease, color 0.14s ease;
  }
  .load-more-btn:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent-deep);
  }
  .load-more-btn:disabled {
    opacity: 0.6;
  }

  .empty-stream {
    text-align: center;
    padding: 56px 20px;
    color: var(--text-muted);
  }
  .empty-stream p {
    margin: 0 0 12px;
  }

  .reset-btn {
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 8px;
    padding: 6px 14px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .reset-btn:hover {
    border-color: var(--accent);
    color: var(--accent-deep);
  }

  .rename-backdrop {
    position: fixed;
    inset: 0;
    z-index: 960;
    background: rgba(15, 23, 42, 0.36);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .rename-modal {
    width: 400px;
    max-width: 90vw;
    background: #fff;
    border-radius: 12px;
    padding: 18px 20px;
    box-shadow: var(--shadow-popover);
  }
  .rename-modal h3 {
    margin: 0 0 6px;
    font-size: calc(15px * var(--ui-scale));
  }
  .rename-modal p {
    margin: 0 0 12px;
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .rename-modal input {
    width: 100%;
    border: 1px solid var(--border-light);
    border-radius: 8px;
    padding: 8px 10px;
    font-size: calc(13.5px * var(--ui-scale));
    outline: none;
    margin-bottom: 14px;
  }
  .rename-modal input:focus {
    border-color: var(--accent);
  }
  .rename-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
  .btn-sec {
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 7px;
    padding: 6px 13px;
    font-size: calc(13px * var(--ui-scale));
  }
  .btn-pri {
    border: none;
    background: var(--accent);
    color: #fff;
    font-weight: 600;
    border-radius: 7px;
    padding: 6px 14px;
    font-size: calc(13px * var(--ui-scale));
  }

  .toast {
    position: fixed;
    bottom: 24px;
    left: 50%;
    transform: translateX(-50%);
    z-index: 1200;
    background: rgba(24, 28, 35, 0.9);
    color: #fff;
    padding: 8px 16px;
    border-radius: 99px;
    font-size: calc(13px * var(--ui-scale));
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.22);
    pointer-events: none;
  }
</style>
