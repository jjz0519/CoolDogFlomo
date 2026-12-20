<script lang="ts">
  import { Sparkles, Check, EyeOff, Trash2, MessageSquarePlus, SlidersHorizontal } from "lucide-svelte";
  import {
    api,
    type Attachment,
    type DailyReviewResult,
    type MemoDetail,
    type MemoSource,
  } from "../lib/api";
  import type { EditorSnapshot } from "../lib/editor-utils";
  import MemoCard from "./MemoCard.svelte";
  import MemoEditor from "./MemoEditor.svelte";

  interface Props {
    review: DailyReviewResult | null;
    timezone: string;
    onOpenSettings: () => void;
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
    review,
    timezone,
    onOpenSettings,
    onTagClick,
    onJumpMemo,
    onOpenLightbox,
    onOpenFocus,
    onEditDirtyChange,
    onChanged,
    onToast,
  }: Props = $props();

  let annotatingId = $state<string | null>(null);

  function reasonLabel(reason: string): string {
    switch (reason) {
      case "on_this_day":
        return "历史上的今天";
      case "spaced_interval":
        return "间隔记忆节点";
      default:
        return "久未回看";
    }
  }

  async function markSeen(id: string) {
    try {
      await api.markReviewed(id);
      onToast("已标记今日已看");
      await onChanged();
    } catch (e) {
      onToast(`操作失败：${String(e)}`);
    }
  }

  async function excludeMemo(id: string) {
    try {
      await api.setReviewExcluded(id, true);
      onToast("已移出每日回顾");
      await onChanged();
    } catch (e) {
      onToast(`操作失败：${String(e)}`);
    }
  }

  async function trashMemo(id: string) {
    try {
      await api.softDeleteMemo(id);
      onToast("已移入回收站");
      await onChanged();
    } catch (e) {
      onToast(`删除失败：${String(e)}`);
    }
  }

  async function submitAnnotation(
    parentId: string,
    payload: { content: string; addedAttachmentIds: string[]; source: MemoSource }
  ) {
    await api.createMemo({
      content: payload.content,
      annotation_of: parentId,
      attachment_ids: payload.addedAttachmentIds,
      source: payload.source,
    });
    await api.markReviewed(parentId);
    annotatingId = null;
    onToast("已写下回顾批注");
    await onChanged();
  }
</script>

<div class="review-wrap">
  <div class="review-banner">
    <div>
      <h2><Sparkles size={18} /> 每日回顾 · {review?.date ?? ""}</h2>
      <p>同一天在固定时区下生成确定性回顾集，支持快速批注、不再回顾或熵减清理。</p>
    </div>
    <button type="button" class="rule-btn" onclick={onOpenSettings}>
      <SlidersHorizontal size={14} /> 回顾规则
    </button>
  </div>

  {#if !review || review.items.length === 0}
    <div class="empty-review">
      <Sparkles size={32} />
      <h3>今日暂无可回顾的历史卡片</h3>
      <p>今天新记的卡片会从明天起进入回顾池；多积累几天后这里会自动混排历史记忆。</p>
    </div>
  {:else}
    <div class="review-list">
      {#each review.items as item (item.memo.id)}
        <div class="review-item-wrap" class:reviewed={item.reviewed_today}>
          <div class="review-item-top">
            <span class="reason-tag">{reasonLabel(item.reason)}</span>
            {#if item.reviewed_today}
              <span class="seen-badge"><Check size={12} /> 今日已看</span>
            {/if}
          </div>

          <MemoCard
            memo={item.memo}
            {timezone}
            {onTagClick}
            {onJumpMemo}
            {onOpenLightbox}
            {onOpenFocus}
            {onEditDirtyChange}
            {onChanged}
            {onToast}
          />

          <div class="review-quick-bar">
            <button
              type="button"
              class="rq-btn primary"
              onclick={() => (annotatingId = annotatingId === item.memo.id ? null : item.memo.id)}
            >
              <MessageSquarePlus size={13} /> 写批注
            </button>
            {#if !item.reviewed_today}
              <button type="button" class="rq-btn" onclick={() => markSeen(item.memo.id)}>
                <Check size={13} /> 标记已看
              </button>
            {/if}
            <button type="button" class="rq-btn" onclick={() => excludeMemo(item.memo.id)}>
              <EyeOff size={13} /> 不再回顾
            </button>
            <button type="button" class="rq-btn danger" onclick={() => trashMemo(item.memo.id)}>
              <Trash2 size={13} /> 移入回收站
            </button>
          </div>

          {#if annotatingId === item.memo.id}
            <div class="review-ann-box">
              <MemoEditor
                placeholder="基于当下的视角补充一条新批注..."
                submitLabel="保存批注"
                showCancel={true}
                compact={true}
                autoFocus={true}
                {timezone}
                onSubmit={(p) => submitAnnotation(item.memo.id, p)}
                onCancel={() => (annotatingId = null)}
                {onToast}
              />
            </div>
          {/if}
        </div>
      {/each}
    </div>
  {/if}
</div>

<style>
  .review-wrap {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .review-banner {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    background: linear-gradient(135deg, #ffffff 0%, #f0fdf5 100%);
    border: 1px solid #d9f3e4;
    border-radius: var(--radius-lg);
    padding: 16px 20px;
  }

  .review-banner h2 {
    margin: 0 0 4px;
    font-size: calc(16px * var(--ui-scale));
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--accent-deep);
  }

  .review-banner p {
    margin: 0;
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-secondary);
  }

  .rule-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 8px;
    padding: 6px 12px;
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-secondary);
    flex-shrink: 0;
  }
  .rule-btn:hover {
    border-color: var(--accent);
    color: var(--accent-deep);
  }

  .empty-review {
    background: #fff;
    border: 1px dashed var(--border-light);
    border-radius: var(--radius-lg);
    padding: 48px 24px;
    text-align: center;
    color: var(--text-muted);
  }
  .empty-review h3 {
    margin: 10px 0 6px;
    font-size: calc(15px * var(--ui-scale));
    color: var(--text-primary);
  }
  .empty-review p {
    margin: 0;
    font-size: calc(13px * var(--ui-scale));
  }

  .review-list {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .review-item-wrap {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .review-item-wrap.reviewed {
    opacity: 0.82;
  }

  .review-item-top {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 4px;
  }

  .reason-tag {
    font-size: calc(11.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--accent-deep);
    background: var(--accent-soft);
    padding: 2px 8px;
    border-radius: 99px;
  }

  .seen-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
  }

  .review-quick-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 0 4px;
  }

  .rq-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 7px;
    padding: 4px 10px;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .rq-btn:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }
  .rq-btn.primary {
    border-color: rgba(48, 207, 121, 0.45);
    color: var(--accent-deep);
    background: var(--accent-soft);
  }
  .rq-btn.primary:hover {
    background: var(--accent-soft-hover);
  }
  .rq-btn.danger:hover {
    border-color: #fca5a5;
    color: var(--danger);
    background: var(--danger-soft);
  }

  .review-ann-box {
    margin-top: 4px;
  }
</style>
