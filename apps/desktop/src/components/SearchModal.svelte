<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { Search, X, Star, Image as ImageIcon, Calendar, Tag, Sparkles } from "lucide-svelte";
  import {
    api,
    formatMemoTimestamp,
    type HybridSearchHit,
    type ListMemosQuery,
    type MemoDetail,
  } from "../lib/api";

  interface Props {
    timezone: string;
    availableTags: string[];
    onClose: () => void;
    onSelectMemo: (memo: MemoDetail, keyword: string) => void;
  }

  let { timezone, availableTags, onClose, onSelectMemo }: Props = $props();

  let inputEl = $state<HTMLInputElement | null>(null);
  let resultsListEl = $state<HTMLDivElement | null>(null);
  let keyword = $state("");
  let filterTag = $state("");
  let filterStarred = $state(false);
  let filterHasImages = $state(false);
  let dateFrom = $state("");
  let dateTo = $state("");
  let hits = $state<HybridSearchHit[]>([]);
  let loading = $state(false);
  let semanticLoading = $state(false);
  let semanticUsed = $state(false);
  let fallbackReason = $state<string | null>(null);
  let embeddedMemoCount = $state(0);
  let activeIdx = $state(0);

  let kwTimer: ReturnType<typeof setTimeout> | null = null;
  let semTimer: ReturnType<typeof setTimeout> | null = null;
  let searchSeq = 0;

  onMount(() => {
    inputEl?.focus();
    triggerSearchNow();
  });

  onDestroy(() => {
    clearTimers();
    searchSeq++;
  });

  function clearTimers() {
    if (kwTimer) {
      clearTimeout(kwTimer);
      kwTimer = null;
    }
    if (semTimer) {
      clearTimeout(semTimer);
      semTimer = null;
    }
  }

  function buildQuery(): ListMemosQuery {
    return {
      view: "all",
      search: keyword.trim() ? keyword.trim() : null,
      tags: filterTag ? [filterTag] : [],
      is_starred: filterStarred ? true : null,
      has_attachments: filterHasImages ? true : null,
      date_from: dateFrom || null,
      date_to: dateTo || null,
      limit: 40,
    };
  }

  function scheduleSearch() {
    clearTimers();
    const seq = ++searchSeq;
    const hasKw = keyword.trim().length > 0;
    semanticUsed = false;
    fallbackReason = null;
    semanticLoading = false;

    // Track A: 100ms debounce for instant local FTS5 results
    kwTimer = setTimeout(() => {
      kwTimer = null;
      void runTrack(seq, false);
    }, 100);

    // Track B: 400ms debounce for hybrid semantic RRF fusion (non-empty query only)
    if (hasKw) {
      semTimer = setTimeout(() => {
        semTimer = null;
        void runTrack(seq, true);
      }, 400);
    }
  }

  function triggerSearchNow() {
    clearTimers();
    const seq = ++searchSeq;
    const hasKw = keyword.trim().length > 0;
    semanticUsed = false;
    fallbackReason = null;
    semanticLoading = false;

    void runTrack(seq, false);
    if (hasKw) {
      semTimer = setTimeout(() => {
        semTimer = null;
        void runTrack(seq, true);
      }, 400);
    }
  }

  async function runTrack(reqSeq: number, enableSemantic: boolean) {
    const query = buildQuery();
    if (enableSemantic) {
      semanticLoading = true;
    } else {
      loading = hits.length === 0;
    }

    try {
      const resp = await api.hybridSearch(query, enableSemantic);
      if (reqSeq !== searchSeq) return;
      hits = resp.hits;
      embeddedMemoCount = resp.embedded_memo_count;
      if (enableSemantic) {
        semanticUsed = resp.semantic_used;
        fallbackReason = resp.semantic_fallback_reason ?? null;
      }
      if (activeIdx >= hits.length) {
        activeIdx = 0;
      }
    } catch {
      if (reqSeq !== searchSeq) return;
      if (!enableSemantic) {
        hits = [];
      } else {
        semanticUsed = false;
        fallbackReason = "离线或云端暂不可用，已降级为本地 FTS5";
      }
    } finally {
      if (reqSeq === searchSeq) {
        if (enableSemantic) {
          semanticLoading = false;
        } else {
          loading = false;
        }
      }
    }
  }

  function scrollActiveIntoView() {
    void tick().then(() => {
      const activeEl = resultsListEl?.querySelector<HTMLElement>(".result-row.active");
      activeEl?.scrollIntoView({ block: "nearest" });
    });
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
      return;
    }
    const target = e.target as HTMLElement | null;
    const isFilterControl =
      target instanceof HTMLSelectElement ||
      (target instanceof HTMLInputElement && target.type === "date");

    if (e.key === "ArrowDown" && !isFilterControl && hits.length > 0) {
      e.preventDefault();
      activeIdx = (activeIdx + 1) % hits.length;
      scrollActiveIntoView();
    } else if (e.key === "ArrowUp" && !isFilterControl && hits.length > 0) {
      e.preventDefault();
      activeIdx = (activeIdx - 1 + hits.length) % hits.length;
      scrollActiveIntoView();
    } else if (e.key === "Enter" && !isFilterControl && hits[activeIdx]) {
      e.preventDefault();
      onSelectMemo(hits[activeIdx].memo, keyword.trim());
    }
  }

  function snippet(content: string): string {
    return content.replace(/\s+/g, " ").trim().slice(0, 140);
  }

  function matchBadgeLabel(hit: HybridSearchHit): string {
    if (hit.match_kind === "both") return "混合";
    if (hit.match_kind === "semantic") {
      const pct =
        hit.semantic_score != null
          ? ` ${Math.round(Math.max(0, Math.min(1, hit.semantic_score)) * 100)}%`
          : "";
      return `语义${pct}`;
    }
    return "关键词";
  }

  let statusPillLabel = $derived.by(() => {
    if (!keyword.trim()) return "本地 FTS5";
    if (semanticLoading) return "语义融合中...";
    if (semanticUsed) return "混合检索";
    return "本地 FTS5";
  });

  let footerStatusText = $derived.by(() => {
    const countText = `共 ${hits.length} 条结果`;
    if (!keyword.trim()) {
      return embeddedMemoCount > 0
        ? `${countText} · 已本地索引 ${embeddedMemoCount} 条向量`
        : `${countText} · 输入关键词开启混合语义检索`;
    }
    if (semanticLoading) {
      return `${countText} · 正在请求语义重排...`;
    }
    if (semanticUsed) {
      return `${countText} · 混合检索（FTS5 + 语义 · ${embeddedMemoCount} 条向量）`;
    }
    if (fallbackReason) {
      return `${countText} · ${fallbackReason}`;
    }
    return `${countText} · 本地 FTS5`;
  });
</script>

<svelte:window onkeydown={handleKeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  class="modal-backdrop"
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  onclick={onClose}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="search-modal" onclick={(e) => e.stopPropagation()}>
    <div class="search-input-row">
      <Search size={18} class="search-ico" />
      <input
        bind:this={inputEl}
        type="text"
        bind:value={keyword}
        placeholder="搜索关键词或语义描述..."
        oninput={scheduleSearch}
      />
      <span class="mode-pill" class:hybrid={semanticUsed} class:loading={semanticLoading}>
        {#if semanticUsed}
          <Sparkles size={11} />
        {/if}
        {statusPillLabel}
      </span>
      <button type="button" class="close-btn" aria-label="关闭搜索" onclick={onClose}><X size={16} /></button>
    </div>

    <div class="filter-bar">
      <label class="filter-select">
        <Tag size={12} />
        <select bind:value={filterTag} onchange={triggerSearchNow}>
          <option value="">全部标签</option>
          {#each availableTags as t (t)}
            <option value={t}>#{t}</option>
          {/each}
        </select>
      </label>

      <button
        type="button"
        class="filter-pill"
        class:active={filterStarred}
        onclick={() => {
          filterStarred = !filterStarred;
          triggerSearchNow();
        }}
      >
        <Star size={12} /> 仅星标
      </button>

      <button
        type="button"
        class="filter-pill"
        class:active={filterHasImages}
        onclick={() => {
          filterHasImages = !filterHasImages;
          triggerSearchNow();
        }}
      >
        <ImageIcon size={12} /> 含图片
      </button>

      <div class="date-range">
        <Calendar size={12} />
        <input type="date" bind:value={dateFrom} onchange={triggerSearchNow} title="开始日期" />
        <span>~</span>
        <input type="date" bind:value={dateTo} onchange={triggerSearchNow} title="结束日期" />
      </div>
    </div>

    <div class="results-list" bind:this={resultsListEl}>
      {#if loading}
        <div class="empty-state">检索中...</div>
      {:else if hits.length === 0}
        <div class="empty-state">没有找到匹配的卡片</div>
      {:else}
        {#each hits as hit, idx (hit.memo.id)}
          <button
            type="button"
            class="result-row"
            class:active={idx === activeIdx}
            onmouseenter={() => (activeIdx = idx)}
            onclick={() => onSelectMemo(hit.memo, keyword.trim())}
          >
            <div class="res-top">
              <span class="res-time">{formatMemoTimestamp(hit.memo.created_at, timezone)}</span>
              <div class="res-meta-right">
                <div class="res-tags">
                  {#each hit.memo.tags.slice(0, 3) as t (t)}
                    <span class="res-tag">#{t}</span>
                  {/each}
                </div>
                {#if keyword.trim()}
                  <span
                    class="match-badge"
                    class:both={hit.match_kind === "both"}
                    class:semantic={hit.match_kind === "semantic"}
                  >
                    {matchBadgeLabel(hit)}
                  </span>
                {/if}
              </div>
            </div>
            <div class="res-body">{snippet(hit.memo.content) || "(图片卡片)"}</div>
          </button>
        {/each}
      {/if}
    </div>

    <div class="modal-footer">
      <span>↑↓ 选择 · Enter 定位 · Esc 关闭</span>
      <span class="footer-status">{footerStatusText}</span>
    </div>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 900;
    background: rgba(15, 23, 42, 0.36);
    backdrop-filter: blur(2px);
    display: flex;
    align-items: flex-start;
    justify-content: center;
    padding-top: 8vh;
  }

  .search-modal {
    width: 660px;
    max-width: 92vw;
    max-height: 76vh;
    background: #fff;
    border-radius: 14px;
    box-shadow: 0 24px 60px rgba(15, 23, 42, 0.2);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .search-input-row {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 14px 16px;
    border-bottom: 1px solid var(--border-light);
    color: var(--text-muted);
  }

  .search-input-row input {
    flex: 1;
    border: none;
    outline: none;
    font-size: calc(15px * var(--ui-scale));
    color: var(--text-primary);
  }

  .mode-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: calc(11px * var(--ui-scale));
    padding: 2px 8px;
    border-radius: 99px;
    background: var(--bg-subtle);
    color: var(--text-secondary);
    font-weight: 500;
    white-space: nowrap;
  }
  .mode-pill.hybrid {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }
  .mode-pill.loading {
    background: #eef2ff;
    color: #4338ca;
  }

  .close-btn {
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
  .close-btn:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }

  .filter-bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 8px 16px;
    background: #fafbfc;
    border-bottom: 1px solid var(--border-light);
  }

  .filter-select {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    background: #fff;
    border: 1px solid var(--border-light);
    border-radius: 6px;
    padding: 2px 6px;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .filter-select select {
    border: none;
    outline: none;
    background: transparent;
    font-size: calc(12px * var(--ui-scale));
    max-width: 140px;
  }

  .filter-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 6px;
    padding: 3px 8px;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .filter-pill.active {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent-deep);
    font-weight: 500;
  }

  .date-range {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-muted);
    margin-left: auto;
  }
  .date-range input {
    border: 1px solid var(--border-light);
    border-radius: 6px;
    padding: 2px 5px;
    font-size: calc(11.5px * var(--ui-scale));
    background: #fff;
  }

  .results-list {
    flex: 1;
    overflow-y: auto;
    padding: 8px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .empty-state {
    padding: 40px 16px;
    text-align: center;
    color: var(--text-muted);
  }

  .result-row {
    width: 100%;
    text-align: left;
    border: 1px solid transparent;
    background: transparent;
    border-radius: 8px;
    padding: 9px 12px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .result-row.active {
    background: var(--accent-soft);
    border-color: rgba(48, 207, 121, 0.35);
  }

  .res-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .res-meta-right {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .res-time {
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
  }

  .res-tags {
    display: flex;
    gap: 4px;
    flex-wrap: wrap;
  }

  .res-tag {
    font-size: calc(11px * var(--ui-scale));
    color: var(--accent-deep);
    background: rgba(48, 207, 121, 0.14);
    padding: 0 5px;
    border-radius: 4px;
  }

  .match-badge {
    font-size: calc(10.5px * var(--ui-scale));
    font-weight: 500;
    padding: 1px 6px;
    border-radius: 99px;
    background: #f1f5f9;
    color: #475569;
    white-space: nowrap;
  }
  .match-badge.both {
    background: rgba(48, 207, 121, 0.18);
    color: var(--accent-deep);
  }
  .match-badge.semantic {
    background: #eef2ff;
    color: #4338ca;
  }

  .res-body {
    font-family: var(--memo-font-family);
    font-size: calc(13.5px * var(--ui-scale));
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .modal-footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 8px 16px;
    background: #fafbfc;
    border-top: 1px solid var(--border-light);
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
  }

  .footer-status {
    text-align: right;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
