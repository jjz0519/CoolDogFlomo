<script lang="ts">
  import { tick } from "svelte";
  import {
    FileText,
    Star,
    Sparkles,
    Compass,
    Trash2,
    Settings,
    Eraser,
    Search,
    X,
    WifiOff,
    RefreshCw,
    Cloud,
    AlertCircle,
  } from "lucide-svelte";
  import {
    formatMemoTimestamp,
    type MonthStats,
    type OverviewStats,
    type SyncStatusSnapshot,
    type TagTreeNode,
  } from "../lib/api";
  import { filterTagTree, findFirstMatchedTag } from "../lib/tag-tree";
  import Heatmap from "./Heatmap.svelte";
  import TagTree from "./TagTree.svelte";

  export type NavView = "all" | "pinned_starred" | "daily_review" | "random_walk" | "trash";

  interface Props {
    width?: number;
    activeView: NavView;
    stats: OverviewStats;
    monthHeatmap: MonthStats | null;
    isCurrentMonth?: boolean;
    tagTree: TagTreeNode[];
    expandedTagPaths: string[];
    selectedTags: string[];
    selectedDate: string | null;
    syncStatus: SyncStatusSnapshot;
    onSelectView: (view: NavView) => void;
    onSelectDate: (date: string | null) => void;
    onStepMonth: (delta: number) => void;
    onResetMonth: () => void;
    onSelectTag: (path: string, multi: boolean) => void;
    onToggleTagExpand: (path: string) => void;
    onToggleTagPin: (path: string) => void;
    onRenameTag: (path: string) => void;
    onCleanEmptyTags: () => void;
    onOpenSettings: () => void;
    onOpenStatsModal: () => void;
    onTriggerSync: () => void;
  }

  let {
    width = 268,
    activeView,
    stats,
    monthHeatmap,
    isCurrentMonth = true,
    tagTree,
    expandedTagPaths,
    selectedTags,
    selectedDate,
    syncStatus,
    onSelectView,
    onSelectDate,
    onStepMonth,
    onResetMonth,
    onSelectTag,
    onToggleTagExpand,
    onToggleTagPin,
    onRenameTag,
    onCleanEmptyTags,
    onOpenSettings,
    onOpenStatsModal,
    onTriggerSync,
  }: Props = $props();

  let tagSearchOpen = $state(false);
  let tagSearchQuery = $state("");
  let tagSearchInputEl = $state<HTMLInputElement | null>(null);

  let hasTagQuery = $derived(tagSearchQuery.trim().replace(/^#+/, "").length > 0);
  let filteredTagTree = $derived(filterTagTree(tagTree, tagSearchQuery));
  let expandedTagSet = $derived(new Set(expandedTagPaths));

  async function toggleTagSearch() {
    if (tagSearchOpen) {
      tagSearchOpen = false;
      tagSearchQuery = "";
      return;
    }
    tagSearchOpen = true;
    await tick();
    tagSearchInputEl?.focus();
    tagSearchInputEl?.select();
  }

  function handleClearOrCloseTagSearch() {
    if (tagSearchQuery) {
      tagSearchQuery = "";
      tagSearchInputEl?.focus();
    } else {
      tagSearchOpen = false;
    }
  }

  function handleTagSearchKeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      tagSearchQuery = "";
      tagSearchOpen = false;
    } else if (e.key === "Enter" && hasTagQuery) {
      const hit = findFirstMatchedTag(filteredTagTree, tagSearchQuery);
      if (hit) {
        e.preventDefault();
        onSelectTag(hit.full_path, e.ctrlKey || e.metaKey || e.shiftKey);
      }
    }
  }

  let syncTooltip = $derived.by(() => {
    if (syncStatus.status === "unconfigured") {
      return "仅本地存储（点击配置云端同步）";
    }
    if (syncStatus.status === "syncing") {
      return "正在增量同步...";
    }
    if (syncStatus.status === "offline") {
      return `网络不可用，待同步 ${syncStatus.pending_count} 条（点击重试）`;
    }
    if (syncStatus.status === "error") {
      return `同步异常：${syncStatus.last_error ?? "未知错误"}（点击重试）`;
    }
    const last = syncStatus.last_sync_at
      ? `上次同步：${formatMemoTimestamp(syncStatus.last_sync_at)}`
      : "已就绪";
    return syncStatus.pending_count > 0
      ? `${last} · 待推送 ${syncStatus.pending_count} 条（点击立即同步）`
      : `${last}（点击立即同步）`;
  });

  function handleSyncPillClick() {
    if (syncStatus.status === "unconfigured") {
      onOpenSettings();
    } else if (syncStatus.status !== "syncing") {
      onTriggerSync();
    }
  }
</script>

<aside class="sidebar" style="width: {width}px">
  <!-- Brand Header -->
  <div class="brand-row">
    <div class="brand-left">
      <img class="brand-icon" src="/favicon.png" alt="CoolDogFlomo" />
      <span class="brand-title" title="CoolDogFlomo">CoolDogFlomo</span>
    </div>
    <div class="brand-right">
      <button
        type="button"
        class="sync-pill"
        class:sync-ok={syncStatus.status === "synced" || syncStatus.status === "idle"}
        class:sync-busy={syncStatus.status === "syncing"}
        class:sync-offline={syncStatus.status === "offline"}
        class:sync-err={syncStatus.status === "error"}
        title={syncTooltip}
        onclick={handleSyncPillClick}
      >
        {#if syncStatus.status === "unconfigured"}
          <WifiOff size={11} /> 本地
        {:else if syncStatus.status === "syncing"}
          <RefreshCw size={11} class="spin" /> 同步中
        {:else if syncStatus.status === "offline"}
          <WifiOff size={11} /> 离线{#if syncStatus.pending_count > 0}({syncStatus.pending_count}){/if}
        {:else if syncStatus.status === "error"}
          <AlertCircle size={11} /> 异常
        {:else}
          <Cloud size={11} /> 已同步{#if syncStatus.pending_count > 0}({syncStatus.pending_count}){/if}
        {/if}
      </button>
      <button type="button" class="gear-btn" title="设置" aria-label="应用设置" onclick={onOpenSettings}>
        <Settings size={15} />
      </button>
    </div>
  </div>

  <!-- Unified Scrollable Body (matches mobile drawer) -->
  <div class="sidebar-scroll">
    <!-- 3-Item Overview Stats -->
    <div class="stats-row">
      <div class="stat-cell">
        <div class="stat-num">{stats.total_memos}</div>
        <div class="stat-label">笔记</div>
      </div>
      <div class="stat-cell">
        <div class="stat-num">{stats.total_tags}</div>
        <div class="stat-label">标签</div>
      </div>
      <button
        type="button"
        class="stat-cell stat-clickable"
        title="点击查看所有月份与年度记录统计"
        onclick={onOpenStatsModal}
      >
        <div class="stat-num">{stats.total_days}</div>
        <div class="stat-label">天</div>
      </button>
    </div>

    <!-- Monthly Calendar Heatmap -->
    <div class="heatmap-box">
      <Heatmap
        monthStats={monthHeatmap}
        {selectedDate}
        {isCurrentMonth}
        {onSelectDate}
        {onStepMonth}
        onResetToCurrentMonth={onResetMonth}
        onOpenAllStats={onOpenStatsModal}
      />
    </div>

    <!-- Core Views Navigation -->
    <nav class="nav-list">
      <button
        type="button"
        class="nav-item primary-nav"
        class:active={activeView === "all" && selectedTags.length === 0 && !selectedDate}
        onclick={() => onSelectView("all")}
      >
        <FileText size={18} strokeWidth={2.1} />
        <span>全部笔记</span>
      </button>
      <button
        type="button"
        class="nav-item primary-nav"
        class:active={activeView === "pinned_starred"}
        onclick={() => onSelectView("pinned_starred")}
      >
        <Star size={18} strokeWidth={2.1} />
        <span>置顶与星标</span>
      </button>
      <button
        type="button"
        class="nav-item primary-nav"
        class:active={activeView === "daily_review"}
        onclick={() => onSelectView("daily_review")}
      >
        <Sparkles size={18} strokeWidth={2.1} />
        <span>每日回顾</span>
      </button>
      <button
        type="button"
        class="nav-item primary-nav"
        class:active={activeView === "random_walk"}
        onclick={() => onSelectView("random_walk")}
      >
        <Compass size={18} strokeWidth={2.1} />
        <span>随机漫步</span>
      </button>
    </nav>

    <!-- Tag Tree -->
    <div class="tags-section">
      <div class="tags-header">
        <span>全部标签</span>
        <div class="tags-header-actions">
          <button
            type="button"
            class="tag-search-btn"
            class:active={tagSearchOpen || hasTagQuery}
            title={tagSearchOpen ? "关闭标签搜索" : "搜索标签"}
            aria-label="搜索标签"
            aria-expanded={tagSearchOpen}
            onclick={toggleTagSearch}
          >
            <Search size={13} />
          </button>
          <button
            type="button"
            class="clean-tags-btn"
            title="清理无卡片的空标签"
            onclick={onCleanEmptyTags}
          >
            <Eraser size={13} /> 清理空标签
          </button>
        </div>
      </div>

      {#if tagSearchOpen}
        <div class="tag-search-box">
          <span class="tag-search-icon"><Search size={13} /></span>
          <input
            bind:this={tagSearchInputEl}
            type="text"
            class="tag-search-input"
            bind:value={tagSearchQuery}
            placeholder="搜索标签..."
            aria-label="搜索标签"
            onkeydown={handleTagSearchKeydown}
          />
          <button
            type="button"
            class="tag-search-clear"
            title={tagSearchQuery ? "清空搜索" : "关闭搜索"}
            aria-label={tagSearchQuery ? "清空搜索" : "关闭搜索"}
            onclick={handleClearOrCloseTagSearch}
          >
            <X size={13} />
          </button>
        </div>
      {/if}

      <div class="tags-list-wrap">
        {#if tagTree.length === 0}
          <div class="no-tags">输入 #标签 自动创建</div>
        {:else if filteredTagTree.length === 0}
          <div class="no-tags">未找到匹配的标签</div>
        {:else}
          <TagTree
            nodes={filteredTagTree}
            {selectedTags}
            expandedPaths={expandedTagSet}
            forceExpand={hasTagQuery}
            {onSelectTag}
            onToggleExpand={onToggleTagExpand}
            onTogglePin={onToggleTagPin}
            {onRenameTag}
          />
        {/if}
      </div>
    </div>
  </div>

  <!-- Footer Trash -->
  <div class="sidebar-footer">
    <button
      type="button"
      class="nav-item trash-nav"
      class:active={activeView === "trash"}
      onclick={() => onSelectView("trash")}
    >
      <Trash2 size={15} />
      <span>回收站</span>
      {#if stats.trash_count > 0}
        <span class="trash-count">{stats.trash_count}</span>
      {/if}
    </button>
  </div>
</aside>

<style>
  .sidebar {
    width: 268px;
    min-width: 200px;
    flex-shrink: 0;
    height: 100%;
    background: var(--bg-sidebar);
    border-right: 1px solid var(--border-light);
    display: flex;
    flex-direction: column;
    padding: 14px 12px 10px;
    user-select: none;
    overflow: hidden;
  }

  .sidebar-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding-right: 2px;
  }

  .brand-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 2px 2px 10px;
  }

  .brand-left {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    overflow: hidden;
  }

  .brand-icon {
    width: 20px;
    height: 20px;
    flex-shrink: 0;
    display: block;
    object-fit: contain;
    filter: drop-shadow(0 1px 2px rgba(15, 23, 42, 0.14));
  }

  .brand-title {
    font-size: calc(14.5px * var(--ui-scale));
    font-weight: 700;
    letter-spacing: -0.02em;
    color: var(--text-primary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .brand-right {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .sync-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: none;
    font-size: calc(11px * var(--ui-scale));
    line-height: 1.2;
    white-space: nowrap;
    flex-shrink: 0;
    color: var(--text-muted);
    background: #e9ecef;
    padding: 3px 8px;
    border-radius: 99px;
    cursor: pointer;
    transition: background 0.14s ease, color 0.14s ease;
  }
  .sync-pill :global(svg) {
    flex-shrink: 0;
  }
  .sync-pill:hover {
    filter: brightness(0.96);
  }
  .sync-pill.sync-ok {
    background: #e6f6ee;
    color: #16794c;
  }
  .sync-pill.sync-busy {
    background: #e8f1ff;
    color: #1d5fd1;
  }
  .sync-pill.sync-offline {
    background: #fef3c7;
    color: #92400e;
  }
  .sync-pill.sync-err {
    background: #fee2e2;
    color: #b91c1c;
  }
  .sync-pill :global(.spin) {
    animation: cooldog-spin 1s linear infinite;
  }
  @keyframes cooldog-spin {
    from { transform: rotate(0deg); }
    to { transform: rotate(360deg); }
  }

  .gear-btn {
    border: none;
    background: transparent;
    width: 26px;
    height: 26px;
    border-radius: 6px;
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .gear-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .stats-row {
    display: grid;
    grid-template-columns: repeat(3, 1fr);
    padding: 6px 4px 10px;
    text-align: center;
  }

  .stat-cell {
    padding: 4px 2px;
    border-radius: 8px;
  }

  .stat-clickable {
    border: none;
    background: transparent;
    transition: background 0.14s ease;
  }
  .stat-clickable:hover {
    background: var(--bg-hover);
  }
  .stat-clickable:hover .stat-num,
  .stat-clickable:hover .stat-label {
    color: var(--accent-deep);
  }

  .stat-num {
    font-size: calc(19px * var(--ui-scale));
    font-weight: 700;
    color: var(--text-primary);
    line-height: 1.25;
    font-variant-numeric: tabular-nums;
  }

  .stat-label {
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
    margin-top: 1px;
  }

  .heatmap-box {
    padding: 4px 4px 10px;
    border-bottom: 1px solid var(--border-light);
    margin-bottom: 10px;
  }

  .nav-list {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding-bottom: 10px;
    margin-bottom: 10px;
    border-bottom: 1px solid var(--border-light);
  }

  .nav-item {
    display: flex;
    align-items: center;
    gap: 9px;
    min-width: 0;
    min-height: calc(34px * var(--ui-scale));
    padding: 5px 10px;
    border: none;
    background: transparent;
    border-radius: 8px;
    color: var(--text-secondary);
    font-size: calc(13.5px * var(--ui-scale));
    font-weight: 500;
    text-align: left;
    transition: background 0.12s ease, color 0.12s ease, box-shadow 0.12s ease;
  }

  .nav-item.primary-nav {
    min-height: calc(40px * var(--ui-scale));
    padding: 8px 12px;
    gap: 10px;
    border-radius: 10px;
    color: var(--text-primary);
    font-size: calc(15px * var(--ui-scale));
    font-weight: 600;
    letter-spacing: 0.01em;
  }

  .nav-item.primary-nav :global(svg) {
    color: #3f4752;
    transition: color 0.12s ease;
  }

  .nav-item :global(svg) {
    flex-shrink: 0;
  }

  .nav-item > span:not(.trash-count) {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .nav-item:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .nav-item.primary-nav:hover {
    background: rgba(15, 23, 42, 0.065);
    color: var(--text-primary);
  }

  .nav-item.primary-nav:hover :global(svg) {
    color: var(--text-primary);
  }

  .nav-item.active {
    background: var(--accent);
    color: #fff;
  }

  .nav-item.primary-nav.active {
    box-shadow: 0 2px 8px rgba(48, 207, 121, 0.28);
  }

  .nav-item.primary-nav.active :global(svg) {
    color: #fff;
  }

  .tags-section {
    display: flex;
    flex-direction: column;
    padding-bottom: 8px;
  }

  .tags-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    padding: 2px 8px 6px;
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-muted);
    white-space: nowrap;
  }

  .tags-header-actions {
    display: inline-flex;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .tag-search-btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    padding: 0;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-muted);
    flex-shrink: 0;
    transition: background-color 0.12s ease, color 0.12s ease;
  }
  .tag-search-btn:hover {
    background: var(--bg-hover);
    color: var(--text-secondary);
  }
  .tag-search-btn.active {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }

  .tag-search-box {
    display: flex;
    align-items: center;
    gap: 5px;
    margin: 0 4px 6px;
    padding: 4px 6px 4px 8px;
    background: #fff;
    border: 1px solid var(--border-light);
    border-radius: 7px;
    flex-shrink: 0;
    transition: border-color 0.14s ease, box-shadow 0.14s ease;
  }
  .tag-search-box:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 2px rgba(48, 207, 121, 0.12);
  }

  .tag-search-icon {
    display: inline-flex;
    align-items: center;
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .tag-search-input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: transparent;
    font-size: calc(13.5px * var(--ui-scale));
    color: var(--text-primary);
    line-height: 1.4;
    padding: 0;
  }
  .tag-search-input::placeholder {
    color: var(--text-muted);
  }

  .tag-search-clear {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-muted);
    flex-shrink: 0;
  }
  .tag-search-clear:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .clean-tags-btn {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border: none;
    background: transparent;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-muted);
    padding: 2px 5px;
    border-radius: 5px;
    white-space: nowrap;
    flex-shrink: 0;
  }
  .clean-tags-btn:hover {
    background: var(--bg-hover);
    color: var(--text-secondary);
  }

  .tags-list-wrap {
    padding-bottom: 4px;
  }

  .no-tags {
    padding: 12px 10px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-muted);
  }

  .sidebar-footer {
    padding-top: 8px;
    border-top: 1px solid var(--border-light);
    margin-top: 8px;
  }

  .trash-nav {
    width: 100%;
  }

  .trash-count {
    margin-left: auto;
    flex-shrink: 0;
    font-size: calc(12.5px * var(--ui-scale));
    background: rgba(0, 0, 0, 0.08);
    padding: 1px 7px;
    border-radius: 99px;
    font-variant-numeric: tabular-nums;
  }

  .nav-item.active .trash-count {
    background: rgba(255, 255, 255, 0.25);
  }
</style>
