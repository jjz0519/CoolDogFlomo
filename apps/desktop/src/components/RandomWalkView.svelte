<script lang="ts">
  import { Compass, Shuffle, Flag, Send, RotateCcw } from "lucide-svelte";
  import { api, formatMemoTimestamp, type Attachment, type MemoDetail } from "../lib/api";
  import MemoCard from "./MemoCard.svelte";

  interface Props {
    timezone: string;
    onTagClick: (tag: string) => void;
    onJumpMemo: (id: string) => void;
    onOpenLightbox: (attachments: Attachment[], index: number) => void;
    onChanged: () => Promise<void> | void;
    onToast: (msg: string) => void;
  }

  let {
    timezone,
    onTagClick,
    onJumpMemo,
    onOpenLightbox,
    onChanged,
    onToast,
  }: Props = $props();

  let trail = $state<MemoDetail[]>([]);
  let finished = $state(false);
  let exhausted = $state(false);
  let reflection = $state("");
  let loading = $state(false);
  let saving = $state(false);

  let currentMemo = $derived(trail.length > 0 ? trail[trail.length - 1] : null);

  let uniqueTags = $derived.by(() => {
    const set = new Set<string>();
    for (const m of trail) {
      for (const t of m.tags) set.add(t);
    }
    return Array.from(set);
  });

  async function nextHop() {
    if (loading) return;
    loading = true;
    try {
      const visitedIds = trail.map((m) => m.id);
      const next = await api.randomWalkNext(visitedIds, currentMemo?.id ?? null);
      if (!next) {
        exhausted = true;
        onToast("已走完所有不重复的卡片");
      } else {
        if (!trail.some((m) => m.id === next.id)) {
          trail = [...trail, next];
        }
        exhausted = false;
        finished = false;
      }
    } catch (e) {
      onToast(`随机漫步加载失败：${String(e)}`);
    } finally {
      loading = false;
    }
  }

  function restart() {
    if (loading) return;
    trail = [];
    finished = false;
    exhausted = false;
    reflection = "";
    void nextHop();
  }

  async function saveSummaryMemo() {
    if (saving || trail.length === 0) return;
    saving = true;
    try {
      const refs = trail.map((m) => `- @memo:${m.id}`).join("\n");
      const body = [
        reflection.trim() ? reflection.trim() : "本次随机漫步的灵感串联：",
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
    }
    await onChanged();
  }
</script>

<div class="walk-wrap">
  <div class="walk-header">
    <div>
      <h2><Compass size={18} /> 随机漫步</h2>
      <p>离线跨标签、跨日期随机游走（Phase 3 联网后将升级为云端语义近邻推荐）。</p>
    </div>

    <div class="walk-btns">
      {#if trail.length === 0}
        <button type="button" class="primary-btn" disabled={loading} onclick={nextHop}>
          <Shuffle size={14} /> 开始漫步
        </button>
      {:else if !finished}
        <button type="button" class="primary-btn" disabled={loading || exhausted} onclick={nextHop}>
          <Shuffle size={14} /> 下一站灵感
        </button>
        <button type="button" class="secondary-btn" onclick={() => (finished = true)}>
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
      <p>点击右上角「开始漫步」，系统会避开同一天和相同标签，为你挑选下一张历史卡片。</p>
      <button type="button" class="primary-btn" disabled={loading} onclick={nextHop}>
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

      <textarea
        bind:value={reflection}
        rows={3}
        placeholder="写下这次灵感碰撞带来的新思考（可选），一键存为带双向引用的新卡片..."
      ></textarea>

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
      onChanged={handleCardChanged}
      onMemoUpdated={handleCardUpdated}
      {onToast}
    />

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
  .secondary-btn:hover {
    background: var(--bg-subtle);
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

  .postcard textarea {
    width: 100%;
    border: 1px solid var(--border-light);
    border-radius: 8px;
    padding: 10px 12px;
    font-family: var(--memo-font-family);
    font-size: var(--memo-font-size);
    resize: vertical;
    outline: none;
  }
  .postcard textarea:focus {
    border-color: var(--accent);
  }

  .postcard-actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
  }
</style>
