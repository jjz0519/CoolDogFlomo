<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { Search, X, Star, Image as ImageIcon, Calendar, Tag } from "lucide-svelte";
  import { api, formatMemoTimestamp, type MemoDetail } from "../lib/api";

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
  let results = $state<MemoDetail[]>([]);
  let loading = $state(false);
  let activeIdx = $state(0);

  let timer: ReturnType<typeof setTimeout> | null = null;
  let searchSeq = 0;

  onMount(() => {
    inputEl?.focus();
    void runSearch();
  });

  onDestroy(() => {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    searchSeq++;
  });

  function scheduleSearch() {
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => {
      timer = null;
      void runSearch();
    }, 100);
  }

  async function runSearch() {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    const reqSeq = ++searchSeq;
    loading = true;
    try {
      const list = await api.listMemos({
        view: "all",
        search: keyword.trim() ? keyword.trim() : null,
        tags: filterTag ? [filterTag] : [],
        is_starred: filterStarred ? true : null,
        has_attachments: filterHasImages ? true : null,
        date_from: dateFrom || null,
        date_to: dateTo || null,
        limit: 40,
      });
      if (reqSeq !== searchSeq) return;
      results = list;
      activeIdx = 0;
    } catch {
      if (reqSeq !== searchSeq) return;
      results = [];
    } finally {
      if (reqSeq === searchSeq) {
        loading = false;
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

    if (e.key === "ArrowDown" && !isFilterControl && results.length > 0) {
      e.preventDefault();
      activeIdx = (activeIdx + 1) % results.length;
      scrollActiveIntoView();
    } else if (e.key === "ArrowUp" && !isFilterControl && results.length > 0) {
      e.preventDefault();
      activeIdx = (activeIdx - 1 + results.length) % results.length;
      scrollActiveIntoView();
    } else if (e.key === "Enter" && !isFilterControl && results[activeIdx]) {
      e.preventDefault();
      onSelectMemo(results[activeIdx], keyword.trim());
    }
  }

  function snippet(content: string): string {
    return content.replace(/\s+/g, " ").trim().slice(0, 140);
  }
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
        placeholder="搜索笔记关键词..."
        oninput={scheduleSearch}
      />
      <span class="mode-pill">本地 FTS5</span>
      <button type="button" class="close-btn" aria-label="关闭搜索" onclick={onClose}><X size={16} /></button>
    </div>

    <div class="filter-bar">
      <label class="filter-select">
        <Tag size={12} />
        <select bind:value={filterTag} onchange={() => void runSearch()}>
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
          void runSearch();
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
          void runSearch();
        }}
      >
        <ImageIcon size={12} /> 含图片
      </button>

      <div class="date-range">
        <Calendar size={12} />
        <input type="date" bind:value={dateFrom} onchange={() => void runSearch()} title="开始日期" />
        <span>~</span>
        <input type="date" bind:value={dateTo} onchange={() => void runSearch()} title="结束日期" />
      </div>
    </div>

    <div class="results-list" bind:this={resultsListEl}>
      {#if loading}
        <div class="empty-state">检索中...</div>
      {:else if results.length === 0}
        <div class="empty-state">没有找到匹配的卡片</div>
      {:else}
        {#each results as memo, idx (memo.id)}
          <button
            type="button"
            class="result-row"
            class:active={idx === activeIdx}
            onmouseenter={() => (activeIdx = idx)}
            onclick={() => onSelectMemo(memo, keyword.trim())}
          >
            <div class="res-top">
              <span class="res-time">{formatMemoTimestamp(memo.created_at, timezone)}</span>
              <div class="res-tags">
                {#each memo.tags.slice(0, 4) as t (t)}
                  <span class="res-tag">#{t}</span>
                {/each}
              </div>
            </div>
            <div class="res-body">{snippet(memo.content) || "(图片卡片)"}</div>
          </button>
        {/each}
      {/if}
    </div>

    <div class="modal-footer">
      <span>↑↓ 选择 · Enter 定位 · Esc 关闭</span>
      <span>共 {results.length} 条结果 · 离线模式（语义检索将于 Phase 3 接入）</span>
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
    width: 640px;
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
    font-size: calc(11px * var(--ui-scale));
    padding: 2px 7px;
    border-radius: 99px;
    background: var(--accent-soft);
    color: var(--accent-deep);
    font-weight: 500;
    white-space: nowrap;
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
    padding: 8px 16px;
    background: #fafbfc;
    border-top: 1px solid var(--border-light);
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
  }
</style>
