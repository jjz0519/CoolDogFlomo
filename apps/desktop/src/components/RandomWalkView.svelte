<script lang="ts">
  import { Compass, Shuffle, Flag, Send, RotateCcw, RefreshCw, Sparkles } from "lucide-svelte";
  import {
    api,
    formatMemoTimestamp,
    type Attachment,
    type MemoDetail,
    type WalkCandidate,
  } from "../lib/api";
  import type { EditorSnapshot } from "../lib/editor-utils";
  import MemoCard from "./MemoCard.svelte";
  import MemoEditor from "./MemoEditor.svelte";

  interface Props {
    timezone: string;
    onTagClick: (tag: string) => void;
    onJumpMemo: (id: string) => void;
    onOpenLightbox: (attachments: Attachment[], index: number) => void;
    onOpenFocus?: (
      memo: MemoDetail,
      initialMode: "read" | "edit",
      snapshot?: EditorSnapshot
    ) => void;
    onEditDirtyChange?: (memoId: string, dirty: boolean) => void;
    onChanged: () => Promise<void> | void;
    onToast: (msg: string) => void;
  }

  let {
    timezone,
    onTagClick,
    onJumpMemo,
    onOpenLightbox,
    onOpenFocus,
    onEditDirtyChange,
    onChanged,
    onToast,
  }: Props = $props();

  let trail = $state<MemoDetail[]>([]);
  let candidates = $state<WalkCandidate[]>([]);
  let candidatesLoading = $state(false);
  let candidatesUsedSemantic = $state(false);
  let finished = $state(false);
  let exhausted = $state(false);
  let reflection = $state("");
  let reflectionEditorRef = $state<{ getSnapshot: () => EditorSnapshot } | null>(null);
  let loading = $state(false);
  let saving = $state(false);
  let candSeq = 0;
  // Cards already suggested at the current station: "换一批" excludes all of them, so repeated
  // presses keep surfacing new cards instead of alternating between two batches.
  let shownStationId: string | null = null;
  let shownAtStation = new Set<string>();

  let currentMemo = $derived(trail.length > 0 ? trail[trail.length - 1] : null);

  let uniqueTags = $derived.by(() => {
    const set = new Set<string>();
    for (const m of trail) {
      for (const t of m.tags) set.add(t);
    }
    return Array.from(set);
  });

  async function loadCandidates(refresh = false) {
    const cur = currentMemo;
    if (!cur) {
      candidates = [];
      candidatesUsedSemantic = false;
      return;
    }
    if (!refresh || shownStationId !== cur.id) {
      shownStationId = cur.id;
      shownAtStation = new Set();
    }
    const excludeIds = Array.from(shownAtStation);
    const seq = ++candSeq;
    candidatesLoading = true;
    try {
      const visitedIds = trail.map((m) => m.id);
      const res = await api.randomWalkCandidates(visitedIds, excludeIds, cur.id, 3);
      if (seq !== candSeq) return;
      for (const c of res.candidates) shownAtStation.add(c.memo.id);
      candidates = res.candidates;
      candidatesUsedSemantic = res.used_semantic;
      exhausted = res.exhausted;
    } catch (e) {
      if (seq !== candSeq) return;
      onToast(`灵感推荐加载失败：${String(e)}`);
    } finally {
      if (seq === candSeq) {
        candidatesLoading = false;
      }
    }
  }

  async function randomHop() {
    if (loading) return;
    loading = true;
    try {
      const visitedIds = trail.map((m) => m.id);
      const next = await api.randomWalkNext(visitedIds, currentMemo?.id ?? null);
      if (!next) {
        exhausted = true;
        candidates = [];
        onToast("已走完所有不重复的卡片");
      } else {
        if (!trail.some((m) => m.id === next.id)) {
          trail = [...trail, next];
        }
        exhausted = false;
        finished = false;
        await loadCandidates();
      }
    } catch (e) {
      onToast(`随机漫步加载失败：${String(e)}`);
    } finally {
      loading = false;
    }
  }

  async function chooseCandidate(cand: WalkCandidate) {
    if (loading) return;
    if (!trail.some((m) => m.id === cand.memo.id)) {
      trail = [...trail, cand.memo];
    }
    finished = false;
    exhausted = false;
    await loadCandidates();
  }

  async function refreshBatch() {
    if (candidatesLoading) return;
    await loadCandidates(true);
  }

  function restart() {
    if (loading) return;
    candSeq++;
    trail = [];
    candidates = [];
    candidatesUsedSemantic = false;
    finished = false;
    exhausted = false;
    reflection = "";
    void randomHop();
  }

  async function saveSummaryMemo() {
    if (saving || trail.length === 0) return;
    saving = true;
    try {
      const latestReflection = (reflectionEditorRef?.getSnapshot().content ?? reflection).trim();
      const refs = trail.map((m) => `- @memo:${m.id}`).join("\n");
      const body = [
        latestReflection ? latestReflection : "本次随机漫步的灵感串联：",
        "",
        `漫步轨迹（共 ${trail.length} 张卡片）：`,
        refs,
        "#随机漫步",
      ].join("\n");

      await api.createMemo({ content: body });
      onToast("已将漫步感悟保存为新卡片");
      await onChanged();
      reflection = "";
      finished = false;
      trail = [];
      candidates = [];
      candidatesUsedSemantic = false;
    } catch (e) {
      onToast(`保存失败：${String(e)}`);
    } finally {
      saving = false;
    }
  }

  async function handleCardUpdated(updated: MemoDetail) {
    trail = trail.map((m) => (m.id === updated.id ? updated : m));
    await onChanged();
  }

  async function handleCardChanged() {
    const cur = currentMemo;
    if (cur) {
      try {
        const fresh = await api.getMemo(cur.id);
        if (fresh.deleted_at || fresh.purged_at) {
          trail = trail.filter((m) => m.id !== cur.id);
        } else {
          trail = trail.map((m) => (m.id === cur.id ? fresh : m));
        }
      } catch {
        trail = trail.filter((m) => m.id !== cur.id);
      }
      await loadCandidates();
    }
    await onChanged();
  }

  function candidateSnippet(content: string): string {
    return content.replace(/\s+/g, " ").trim() || "(图片卡片)";
  }

  function formatSimilarity(sim?: number | null): string {
    if (sim == null) return "";
    const pct = Math.round(Math.max(0, Math.min(1, sim)) * 100);
    return ` · ${pct}%`;
  }
</script>

<div class="walk-wrap">
  <div class="walk-header">
    <div>
      <h2><Compass size={18} /> 随机漫步</h2>
      <p>完全离线的本地语义近邻推荐，跨日期、跨标签串联沉睡的历史灵感。</p>
    </div>

    <div class="walk-btns">
      {#if trail.length === 0}
        <button type="button" class="primary-btn" disabled={loading} onclick={randomHop}>
          <Shuffle size={14} /> 开始漫步
        </button>
      {:else if !finished}
        <button type="button" class="secondary-btn" disabled={loading || exhausted} onclick={randomHop}>
          <Shuffle size={14} /> 随机跳一张
        </button>
        <button type="button" class="primary-btn" onclick={() => (finished = true)}>
          <Flag size={14} /> 结束并结算
        </button>
      {:else}
        <button type="button" class="secondary-btn" onclick={restart}>
          <RotateCcw size={14} /> 开启新一轮
        </button>
      {/if}
    </div>
  </div>

  {#if trail.length === 0}
    <div class="walk-empty">
      <Compass size={36} />
      <h3>打破分类盲区，偶遇被遗忘的思考</h3>
      <p>点击「开始漫步」，系统会避开同一天和相同标签，基于本地 256 维向量为你实时推荐语义相关的下一站。</p>
      <button type="button" class="primary-btn" disabled={loading} onclick={randomHop}>
        <Shuffle size={14} /> 立即出发
      </button>
    </div>
  {:else if finished}
    <div class="postcard">
      <div class="postcard-badge">漫步结算明信片</div>
      <h3>本次共游走 {trail.length} 张卡片 · 跨越 {uniqueTags.length} 个标签</h3>

      <div class="trail-timeline">
        {#each trail as step, idx (step.id)}
          <div class="trail-step">
            <span class="step-num">{idx + 1}</span>
            <span class="step-date">{formatMemoTimestamp(step.created_at, timezone)}</span>
            <span class="step-text">{step.content.replace(/\s+/g, " ").slice(0, 70)}</span>
          </div>
        {/each}
      </div>

      <div class="postcard-editor">
        <MemoEditor
          bind:this={reflectionEditorRef}
          initialContent={reflection}
          placeholder="写下这次灵感碰撞带来的新思考（可选），支持 Markdown，一键存为带双向引用的新卡片..."
          compact={true}
          showToolbar={false}
          allowAttachments={false}
          allowEmptySubmit={true}
          {timezone}
          onChange={(md) => (reflection = md)}
          onSubmit={() => saveSummaryMemo()}
          {onToast}
        />
      </div>

      <div class="postcard-actions">
        <button type="button" class="secondary-btn" onclick={() => (finished = false)}>继续漫步</button>
        <button type="button" class="primary-btn" disabled={saving} onclick={saveSummaryMemo}>
          <Send size={13} /> {saving ? "保存中..." : "保存感悟为新卡片"}
        </button>
      </div>
    </div>
  {:else if currentMemo}
    <div class="step-indicator">
      <span>第 {trail.length} 站</span>
      {#if exhausted}
        <span class="exhausted-tip">已遍历全部活跃卡片</span>
      {/if}
    </div>

    <MemoCard
      memo={currentMemo}
      {timezone}
      collapsible={false}
      {onTagClick}
      {onJumpMemo}
      {onOpenLightbox}
      {onOpenFocus}
      {onEditDirtyChange}
      onChanged={handleCardChanged}
      onMemoUpdated={handleCardUpdated}
      {onToast}
    />

    {#if !exhausted}
      <section class="candidates-section">
        <div class="candidates-header">
          <div class="candidates-title">
            <Sparkles size={14} />
            <span>下一站灵感推荐</span>
            <span class="candidates-sub">
              {candidatesUsedSemantic ? "本地向量语义近邻" : "跨日跨标签偶遇"}
            </span>
          </div>
          <div class="candidates-actions">
            <button
              type="button"
              class="ghost-btn"
              disabled={candidatesLoading || candidates.length === 0}
              onclick={refreshBatch}
            >
              <RefreshCw size={12} /> 换一批
            </button>
            <button
              type="button"
              class="ghost-btn"
              disabled={loading || exhausted}
              onclick={randomHop}
            >
              <Shuffle size={12} /> 随机跳一张
            </button>
          </div>
        </div>

        {#if candidatesLoading && candidates.length === 0}
          <div class="candidates-loading">正在计算下一站推荐...</div>
        {:else if candidates.length > 0}
          <div class="candidates-grid">
            {#each candidates as cand (cand.memo.id)}
              <button
                type="button"
                class="candidate-card"
                onclick={() => void chooseCandidate(cand)}
              >
                <div class="cand-top">
                  <span class="cand-date">{formatMemoTimestamp(cand.memo.created_at, timezone)}</span>
                  <span
                    class="cand-badge"
                    class:semantic={cand.source === "semantic"}
                  >
                    {#if cand.source === "semantic"}
                      语义关联{formatSimilarity(cand.similarity)}
                    {:else}
                      跨界偶遇
                    {/if}
                  </span>
                </div>
                <div class="cand-body">{candidateSnippet(cand.memo.content)}</div>
                {#if cand.memo.tags.length > 0}
                  <div class="cand-tags">
                    {#each cand.memo.tags.slice(0, 2) as t (t)}
                      <span class="cand-tag">#{t}</span>
                    {/each}
                  </div>
                {/if}
              </button>
            {/each}
          </div>
        {/if}
      </section>
    {/if}

    {#if trail.length > 1}
      <div class="trail-chips">
        <span class="trail-label">已走过：</span>
        {#each trail.slice(0, -1) as prev, idx (prev.id)}
          <button
            type="button"
            class="trail-chip"
            onclick={() => onJumpMemo(prev.id)}
          >
            #{idx + 1} {prev.content.replace(/\s+/g, " ").slice(0, 18)}
          </button>
        {/each}
      </div>
    {/if}
  {/if}
</div>

<style>
  .walk-wrap {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .walk-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    background: #fff;
    border: 1px solid var(--border-card);
    border-radius: var(--radius-lg);
    padding: 16px 20px;
  }

  .walk-header h2 {
    margin: 0 0 4px;
    font-size: calc(16px * var(--ui-scale));
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .walk-header p {
    margin: 0;
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-muted);
  }

  .walk-btns {
    display: flex;
    gap: 8px;
    flex-shrink: 0;
  }

  .primary-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: none;
    background: var(--accent);
    color: #fff;
    font-weight: 600;
    font-size: calc(13px * var(--ui-scale));
    padding: 7px 14px;
    border-radius: 8px;
  }
  .primary-btn:hover:not(:disabled) {
    background: var(--accent-strong);
  }
  .primary-btn:disabled {
    opacity: 0.5;
  }

  .secondary-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    font-size: calc(13px * var(--ui-scale));
    padding: 7px 12px;
    border-radius: 8px;
  }
  .secondary-btn:hover:not(:disabled) {
    background: var(--bg-subtle);
  }
  .secondary-btn:disabled {
    opacity: 0.5;
  }

  .walk-empty {
    background: #fff;
    border: 1px dashed var(--border-light);
    border-radius: var(--radius-lg);
    padding: 52px 24px;
    text-align: center;
    color: var(--text-muted);
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 10px;
  }
  .walk-empty h3 {
    margin: 0;
    font-size: calc(15px * var(--ui-scale));
    color: var(--text-primary);
  }
  .walk-empty p {
    margin: 0 0 8px;
    font-size: calc(13px * var(--ui-scale));
  }

  .step-indicator {
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-muted);
    padding: 0 4px;
  }

  .exhausted-tip {
    color: var(--accent-deep);
    background: var(--accent-soft);
    padding: 1px 8px;
    border-radius: 99px;
  }

  .candidates-section {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .candidates-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 0 4px;
  }

  .candidates-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: calc(13px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-primary);
  }

  .candidates-sub {
    font-size: calc(11.5px * var(--ui-scale));
    font-weight: 400;
    color: var(--text-muted);
  }

  .candidates-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .ghost-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    font-size: calc(12px * var(--ui-scale));
    padding: 4px 10px;
    border-radius: 7px;
  }
  .ghost-btn:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent-deep);
  }
  .ghost-btn:disabled {
    opacity: 0.5;
  }

  .candidates-loading {
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-muted);
    padding: 12px 4px;
  }

  .candidates-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: 10px;
  }

  .candidate-card {
    text-align: left;
    background: #fff;
    border: 1px solid var(--border-card);
    border-radius: 12px;
    padding: 12px 14px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    transition: border-color 0.15s ease, box-shadow 0.15s ease, transform 0.12s ease;
  }
  .candidate-card:hover {
    border-color: var(--accent);
    box-shadow: 0 6px 18px rgba(48, 207, 121, 0.12);
    transform: translateY(-1px);
  }

  .cand-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 6px;
  }

  .cand-date {
    font-size: calc(11px * var(--ui-scale));
    color: var(--text-muted);
  }

  .cand-badge {
    font-size: calc(10.5px * var(--ui-scale));
    font-weight: 500;
    padding: 1px 7px;
    border-radius: 99px;
    background: #f1f5f9;
    color: #475569;
    white-space: nowrap;
  }
  .cand-badge.semantic {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }

  .cand-body {
    font-family: var(--memo-font-family);
    font-size: calc(13px * var(--ui-scale));
    line-height: 1.5;
    color: var(--text-primary);
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
  }

  .cand-tags {
    display: flex;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: auto;
  }

  .cand-tag {
    font-size: calc(11px * var(--ui-scale));
    color: var(--accent-deep);
    background: rgba(48, 207, 121, 0.12);
    padding: 0 5px;
    border-radius: 4px;
  }

  .trail-chips {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 6px;
    padding: 4px;
  }

  .trail-label {
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-muted);
  }

  .trail-chip {
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 99px;
    padding: 3px 10px;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .trail-chip:hover {
    border-color: var(--accent);
    color: var(--accent-deep);
  }

  .postcard {
    background: linear-gradient(180deg, #ffffff 0%, #f5fdf8 100%);
    border: 1.5px solid #cdeed9;
    border-radius: 14px;
    padding: 22px 24px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .postcard-badge {
    width: fit-content;
    font-size: calc(11.5px * var(--ui-scale));
    font-weight: 600;
    color: var(--accent-deep);
    background: var(--accent-soft);
    padding: 3px 10px;
    border-radius: 99px;
  }

  .postcard h3 {
    margin: 0;
    font-size: calc(16px * var(--ui-scale));
  }

  .trail-timeline {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .trail-step {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: calc(12.5px * var(--ui-scale));
    background: #fff;
    border: 1px solid #eceef0;
    border-radius: 8px;
    padding: 6px 10px;
  }

  .step-num {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--accent-soft);
    color: var(--accent-deep);
    font-weight: 600;
    font-size: calc(11px * var(--ui-scale));
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
  }

  .step-date {
    color: var(--text-muted);
    font-size: calc(11.5px * var(--ui-scale));
    flex-shrink: 0;
  }

  .step-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .postcard-editor {
    width: 100%;
  }

  .postcard-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
