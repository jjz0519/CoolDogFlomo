<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import { confirm } from "@tauri-apps/plugin-dialog";
  import {
    MoreHorizontal,
    Pin,
    Star,
    MessageSquarePlus,
    Pencil,
    Copy,
    Trash2,
    RotateCcw,
    Link2,
    CornerDownRight,
    ChevronDown,
    ChevronUp,
    ChevronRight,
    Check,
    Maximize2,
  } from "lucide-svelte";

  import {
    api,
    attachmentMediaUrl,
    daysRemainingInTrash,
    formatMemoTimestamp,
    type Attachment,
    type MemoDetail,
    type MemoSource,
  } from "../lib/api";
  import {
    countMemoCharacters,
    editDraftStorageKey,
    type EditorSnapshot,
  } from "../lib/editor-utils";
  import { isSafeUrl, renderMemoCardHtml } from "../lib/markdown";
  import MemoEditor from "./MemoEditor.svelte";

  interface Props {
    memo: MemoDetail;
    timezone: string;
    isTrash?: boolean;
    highlightKeyword?: string;
    focused?: boolean;
    collapsible?: boolean;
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
    onMemoUpdated?: (updated: MemoDetail) => Promise<void> | void;
    onToast: (msg: string) => void;
  }

  let {
    memo,
    timezone,
    isTrash = false,
    highlightKeyword = "",
    focused = false,
    collapsible = true,
    onTagClick,
    onJumpMemo,
    onOpenLightbox,
    onOpenFocus,
    onEditDirtyChange,
    onChanged,
    onMemoUpdated,
    onToast,
  }: Props = $props();

  const COLLAPSED_MAX_HEIGHT = 260;
  const COLLAPSE_THRESHOLD = 308;

  let menuOpen = $state(false);
  let editing = $state(false);
  let annotating = $state(false);
  let connectionsOpen = $state(false);
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | null = null;
  let thumbFallbacks = $state<Record<string, string>>({});
  let cardEl = $state<HTMLElement | null>(null);
  let bodyEl = $state<HTMLDivElement | null>(null);
  let expanded = $state(false);
  let isOverflowing = $state(false);
  let prevMemoId = $state<string | null>(null);

  let isCollapsed = $derived(collapsible && isOverflowing && !expanded);

  $effect(() => {
    if (memo.id !== prevMemoId) {
      prevMemoId = memo.id;
      expanded = false;
    }
  });

  $effect(() => {
    if (focused) {
      expanded = true;
    }
  });

  function measureBodyOverflow() {
    if (!collapsible || !bodyEl) {
      isOverflowing = false;
      return;
    }
    const contentHeight = Math.max(
      bodyEl.scrollHeight,
      bodyEl.getBoundingClientRect().height
    );
    isOverflowing = contentHeight > COLLAPSE_THRESHOLD;
  }

  $effect(() => {
    // Re-measure whenever rendered content, editing state, or collapsible mode changes
    void renderedHtml;
    const isEditing = editing;
    const canCollapse = collapsible;
    const el = bodyEl;

    if (!canCollapse || isEditing || !el) {
      isOverflowing = false;
      return;
    }

    measureBodyOverflow();

    if (typeof ResizeObserver === "undefined") {
      return;
    }

    const observer = new ResizeObserver(() => {
      measureBodyOverflow();
    });
    observer.observe(el);

    return () => {
      observer.disconnect();
    };
  });

  async function toggleExpanded() {
    const next = !expanded;
    expanded = next;
    if (!next && cardEl) {
      await tick();
      const rect = cardEl.getBoundingClientRect();
      if (rect.top < 64) {
        cardEl.scrollIntoView({ behavior: "smooth", block: "nearest" });
      }
    }
  }

  onDestroy(() => {
    if (copiedTimer) clearTimeout(copiedTimer);
    onEditDirtyChange?.(memo.id, false);
  });

  function startEdit() {
    menuOpen = false;
    // Long / collapsible overflowing cards jump directly into Focus Edit; short cards edit inline.
    if (isOverflowing && onOpenFocus) {
      onOpenFocus(memo, "edit");
    } else {
      editing = true;
    }
  }

  let charCount = $derived(countMemoCharacters(memo.content));

  const SOURCE_LABELS: Record<string, string> = {
    ai: "AI",
    api: "API",
    excerpt: "摘录",
  };

  let sourceBadge = $derived(
    memo.source && memo.source !== "manual"
      ? (SOURCE_LABELS[memo.source] ?? null)
      : null
  );

  let timeTitle = $derived(
    memo.updated_at && memo.updated_at !== memo.created_at
      ? `更新于 ${formatMemoTimestamp(memo.updated_at, timezone)}`
      : undefined
  );

  let renderedHtml = $derived(
    renderMemoCardHtml(memo.content, memo.references, highlightKeyword)
  );

  let connectionCount = $derived(
    memo.annotations.length + memo.references.length + memo.backlinks.length
  );

  function handleBodyClick(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    if (!target) return;
    const tagBtn = target.closest<HTMLElement>("[data-tag]");
    if (tagBtn?.dataset.tag) {
      e.preventDefault();
      onTagClick(tagBtn.dataset.tag);
      return;
    }
    const refBtn = target.closest<HTMLElement>("[data-memo-ref]");
    if (refBtn?.dataset.memoRef && !refBtn.classList.contains("deleted")) {
      e.preventDefault();
      onJumpMemo(refBtn.dataset.memoRef);
      return;
    }
    const anchor = target.closest<HTMLAnchorElement>("a[href]");
    if (anchor) {
      e.preventDefault();
      const href = anchor.getAttribute("href") ?? "";
      if (href && href !== "#" && isSafeUrl(href)) {
        void api.openExternalUrl(href).catch((err) => {
          onToast(`无法打开链接：${String(err)}`);
        });
      }
      return;
    }
    if (isCollapsed) {
      const selectedText = window.getSelection()?.toString() ?? "";
      if (selectedText.length === 0) {
        expanded = true;
      }
    }
  }

  async function notifyUpdated(updated: MemoDetail) {
    if (onMemoUpdated) {
      await onMemoUpdated(updated);
    } else {
      await onChanged();
    }
  }

  async function handleTogglePin() {
    menuOpen = false;
    try {
      const updated = await api.togglePin(memo.id);
      await notifyUpdated(updated);
    } catch (e) {
      onToast(`操作失败：${String(e)}`);
    }
  }

  async function handleToggleStar() {
    menuOpen = false;
    try {
      const updated = await api.toggleStar(memo.id);
      await notifyUpdated(updated);
    } catch (e) {
      onToast(`操作失败：${String(e)}`);
    }
  }

  async function handleCopy() {
    menuOpen = false;
    try {
      await navigator.clipboard.writeText(memo.content);
      copied = true;
      onToast("已复制纯文本");
      if (copiedTimer) clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = false), 1500);
    } catch {
      onToast("复制失败");
    }
  }

  async function handleCopyRefId() {
    menuOpen = false;
    try {
      await navigator.clipboard.writeText(`@memo:${memo.id}`);
      onToast("已复制卡片引用语法");
    } catch {
      onToast("复制失败");
    }
  }

  async function handleSoftDelete() {
    menuOpen = false;
    try {
      await api.softDeleteMemo(memo.id);
      onToast("已移入回收站");
      await onChanged();
    } catch (e) {
      onToast(`删除失败：${String(e)}`);
    }
  }

  async function handleRestore() {
    menuOpen = false;
    try {
      await api.restoreMemo(memo.id);
      onToast("已从回收站恢复");
      await onChanged();
    } catch (e) {
      onToast(`恢复失败：${String(e)}`);
    }
  }

  async function handlePurge() {
    menuOpen = false;
    const confirmed = await confirm("确定要彻底删除这张卡片吗？删除后将无法恢复。", {
      title: "彻底删除卡片",
      kind: "warning",
    });
    if (!confirmed) return;
    try {
      await api.purgeMemo(memo.id);
      onToast("已彻底删除卡片");
      await onChanged();
    } catch (e) {
      onToast(`彻底删除失败：${String(e)}`);
    }
  }

  async function handleSaveEdit(payload: {
    content: string;
    addedAttachmentIds: string[];
    removedAttachmentIds: string[];
    source: MemoSource;
  }) {
    const updated = await api.updateMemo(memo.id, {
      content: payload.content,
      add_attachment_ids: payload.addedAttachmentIds,
      remove_attachment_ids: payload.removedAttachmentIds,
      source: payload.source,
    });
    editing = false;
    onEditDirtyChange?.(memo.id, false);
    onToast("已保存修改");
    await notifyUpdated(updated);
  }

  async function handleCreateAnnotation(payload: {
    content: string;
    addedAttachmentIds: string[];
    removedAttachmentIds: string[];
    source: MemoSource;
  }) {
    await api.createMemo({
      content: payload.content,
      annotation_of: memo.id,
      attachment_ids: payload.addedAttachmentIds,
      source: payload.source,
    });
    annotating = false;
    connectionsOpen = true;
    onToast("已添加批注");
    await onChanged();
  }

  function attachmentAspectRatio(att: Attachment): number {
    if (att.width > 0 && att.height > 0) {
      return Math.max(0.6, Math.min(1.8, att.width / att.height));
    }
    return 1;
  }

  async function handleThumbError(att: Attachment) {
    if (thumbFallbacks[att.id]) return;
    try {
      thumbFallbacks[att.id] = await api.getAttachmentDataUrl(att.id, true);
    } catch {
      // ignore
    }
  }
</script>

<article class="memo-card" class:focused id="memo-{memo.id}" bind:this={cardEl}>
  {#if editing}
    <MemoEditor
      initialContent={memo.content}
      initialAttachments={memo.attachments}
      initialReferences={memo.references}
      initialSource={memo.source}
      draftKey={editDraftStorageKey(memo.id)}
      isEditingExisting={true}
      expandable={Boolean(onOpenFocus)}
      autoFocus={true}
      submitLabel="保存"
      showCancel={true}
      {timezone}
      onSubmit={handleSaveEdit}
      onCancel={() => {
        editing = false;
        onEditDirtyChange?.(memo.id, false);
      }}
      onExpand={(snapshot) => {
        editing = false;
        onEditDirtyChange?.(memo.id, false);
        onOpenFocus?.(memo, "edit", snapshot);
      }}
      onDirtyChange={(dirty) => onEditDirtyChange?.(memo.id, dirty)}
      {onToast}
    />
  {:else}
    <!-- Header -->
    <div class="card-header">
      <div class="card-meta">
        <span class="card-time" title={timeTitle}
          >{formatMemoTimestamp(memo.created_at, timezone)}</span
        >
        {#if sourceBadge}
          <span class="badge source-badge">{sourceBadge}</span>
        {/if}
        {#if memo.is_pinned && !isTrash}
          <span class="badge pin-badge"><Pin size={11} /> 置顶</span>
        {/if}
        {#if isTrash}
          <span class="badge trash-badge">剩余 {daysRemainingInTrash(memo.deleted_at)} 天自动清空</span>
        {/if}
      </div>

      <div class="card-actions">
        {#if !isTrash}
          <button
            type="button"
            class="icon-btn"
            class:starred={memo.is_starred}
            title={memo.is_starred ? "取消星标" : "星标收藏"}
            aria-label={memo.is_starred ? "取消星标" : "星标收藏"}
            onclick={handleToggleStar}
          >
            <Star size={14} fill={memo.is_starred ? "currentColor" : "none"} />
          </button>

          <button
            type="button"
            class="icon-btn"
            title="写批注"
            aria-label="写批注"
            onclick={() => (annotating = !annotating)}
          >
            <MessageSquarePlus size={14} />
          </button>

          {#if onOpenFocus}
            <button
              type="button"
              class="icon-btn"
              title="沉浸阅读"
              aria-label="沉浸阅读"
              onclick={() => onOpenFocus?.(memo, "read")}
            >
              <Maximize2 size={13.5} />
            </button>
          {/if}

          <div class="menu-wrap">
            <button
              type="button"
              class="icon-btn"
              title="更多操作"
              aria-label="更多操作"
              onclick={() => (menuOpen = !menuOpen)}
            >
              <MoreHorizontal size={15} />
            </button>

            {#if menuOpen}
              <div
                class="dropdown-backdrop"
                role="presentation"
                onclick={() => (menuOpen = false)}
              ></div>
              <div class="dropdown-menu">
                <button
                  type="button"
                  onclick={startEdit}
                >
                  <Pencil size={13} /> 编辑
                </button>
                {#if onOpenFocus}
                  <button
                    type="button"
                    onclick={() => {
                      menuOpen = false;
                      onOpenFocus?.(memo, "read");
                    }}
                  >
                    <Maximize2 size={13} /> 沉浸阅读
                  </button>
                {/if}
                <button type="button" onclick={handleTogglePin}>
                  <Pin size={13} /> {memo.is_pinned ? "取消置顶" : "置顶卡片"}
                </button>
                <button type="button" onclick={handleToggleStar}>
                  <Star size={13} /> {memo.is_starred ? "取消星标" : "星标收藏"}
                </button>
                <button
                  type="button"
                  onclick={() => {
                    menuOpen = false;
                    annotating = true;
                  }}
                >
                  <MessageSquarePlus size={13} /> 添加批注
                </button>
                <button type="button" onclick={handleCopy}>
                  {#if copied}<Check size={13} />{:else}<Copy size={13} />{/if} 复制纯文本
                </button>
                <button type="button" onclick={handleCopyRefId}>
                  <Link2 size={13} /> 复制引用链接
                </button>
                <div class="menu-divider"></div>
                <button type="button" class="danger" onclick={handleSoftDelete}>
                  <Trash2 size={13} /> 移入回收站
                </button>
              </div>
            {/if}
          </div>
        {:else}
          <button type="button" class="trash-action restore" onclick={handleRestore}>
            <RotateCcw size={13} /> 恢复
          </button>
          <button type="button" class="trash-action purge" onclick={handlePurge}>
            <Trash2 size={13} /> 彻底删除
          </button>
        {/if}
      </div>
    </div>

    <!-- Annotation Parent Indicator -->
    {#if memo.annotation_parent}
      <button
        type="button"
        class="annotation-parent-bar"
        class:deleted={memo.annotation_parent.is_deleted || memo.annotation_parent.is_purged}
        disabled={memo.annotation_parent.is_deleted || memo.annotation_parent.is_purged}
        onclick={() => memo.annotation_parent && onJumpMemo(memo.annotation_parent.id)}
      >
        <CornerDownRight size={12} />
        <span class="ap-label">批注自</span>
        <span class="ap-text">{memo.annotation_parent.content_preview}</span>
      </button>
    {/if}

    <!-- Markdown Body -->
    <div
      class="memo-body-wrap"
      class:collapsed={isCollapsed}
      style={isCollapsed ? `max-height: ${COLLAPSED_MAX_HEIGHT}px` : undefined}
    >
      <!-- svelte-ignore a11y_click_events_have_key_events -->
      <!-- svelte-ignore a11y_no_static_element_interactions -->
      <div class="memo-markdown" bind:this={bodyEl} onclick={handleBodyClick}>
        {@html renderedHtml}
      </div>

      {#if isCollapsed}
        <button
          type="button"
          class="collapse-fade"
          aria-label="展开全文"
          onclick={() => (expanded = true)}
        ></button>
      {/if}
    </div>

    {#if collapsible && isOverflowing}
      <div class="expand-toggle-row">
        <button
          type="button"
          class="expand-toggle-btn"
          aria-expanded={expanded}
          onclick={toggleExpanded}
        >
          {#if expanded}
            <ChevronUp size={13} />
            <span>收起</span>
          {:else}
            <ChevronDown size={13} />
            <span>展开全文</span>
            {#if charCount > 0}
              <span class="expand-char-meta">· 约 {charCount.toLocaleString()} 字</span>
            {/if}
          {/if}
        </button>

        {#if onOpenFocus}
          <button
            type="button"
            class="focus-read-pill"
            onclick={() => onOpenFocus?.(memo, "read")}
          >
            <Maximize2 size={11.5} />
            <span>沉浸阅读</span>
          </button>
        {/if}
      </div>
    {/if}

    <!-- Image Attachments Grid (independent at bottom of card) -->
    {#if memo.attachments.length > 0}
      <div class="card-attachments">
        {#each memo.attachments as att, idx (att.id)}
          <button
            type="button"
            class="card-thumb-btn"
            style="aspect-ratio: {attachmentAspectRatio(att)}"
            onclick={() => onOpenLightbox(memo.attachments, idx)}
          >
            <img
              src={thumbFallbacks[att.id] ?? attachmentMediaUrl(att.id, true)}
              alt="图片附件"
              loading="lazy"
              onerror={() => handleThumbError(att)}
            />
          </button>
        {/each}
      </div>
    {/if}

    <!-- Connections Footer (Annotations / Forward Refs / Backlinks) -->
    {#if connectionCount > 0}
      <div class="connections-bar">
        <button
          type="button"
          class="connections-toggle"
          onclick={() => (connectionsOpen = !connectionsOpen)}
        >
          {#if connectionsOpen}
            <ChevronDown size={13} />
          {:else}
            <ChevronRight size={13} />
          {/if}
          <span>
            {#if memo.annotations.length > 0}批注 {memo.annotations.length}{/if}
            {#if memo.annotations.length > 0 && (memo.references.length > 0 || memo.backlinks.length > 0)} · {/if}
            {#if memo.references.length > 0}引用 {memo.references.length}{/if}
            {#if memo.references.length > 0 && memo.backlinks.length > 0} · {/if}
            {#if memo.backlinks.length > 0}被引用 {memo.backlinks.length}{/if}
          </span>
        </button>

        {#if connectionsOpen}
          <div class="connections-panel">
            {#if memo.annotations.length > 0}
              <div class="conn-group">
                <div class="conn-title">批注 ({memo.annotations.length})</div>
                {#each memo.annotations as item (item.id)}
                  <button type="button" class="conn-item" onclick={() => onJumpMemo(item.id)}>
                    <span class="conn-date">{formatMemoTimestamp(item.created_at, timezone)}</span>
                    <span class="conn-preview">{item.content_preview}</span>
                  </button>
                {/each}
              </div>
            {/if}

            {#if memo.references.length > 0}
              <div class="conn-group">
                <div class="conn-title">引用了 ({memo.references.length})</div>
                {#each memo.references as item (item.id)}
                  <button
                    type="button"
                    class="conn-item"
                    class:deleted={item.is_deleted || item.is_purged}
                    disabled={item.is_deleted || item.is_purged}
                    onclick={() => onJumpMemo(item.id)}
                  >
                    {#if item.created_at}
                      <span class="conn-date">{formatMemoTimestamp(item.created_at, timezone)}</span>
                    {/if}
                    <span class="conn-preview">{item.content_preview}</span>
                  </button>
                {/each}
              </div>
            {/if}

            {#if memo.backlinks.length > 0}
              <div class="conn-group">
                <div class="conn-title">被以下卡片引用 ({memo.backlinks.length})</div>
                {#each memo.backlinks as item (item.id)}
                  <button type="button" class="conn-item" onclick={() => onJumpMemo(item.id)}>
                    <span class="conn-date">{formatMemoTimestamp(item.created_at, timezone)}</span>
                    <span class="conn-preview">{item.content_preview}</span>
                  </button>
                {/each}
              </div>
            {/if}
          </div>
        {/if}
      </div>
    {/if}

    <!-- Inline Annotation Composer -->
    {#if annotating}
      <div class="inline-annotation-box">
        <div class="inline-ann-title">为这条卡片添加批注</div>
        <MemoEditor
          placeholder="写下你的新思考或补充..."
          submitLabel="发送批注"
          showCancel={true}
          compact={true}
          {timezone}
          onSubmit={handleCreateAnnotation}
          onCancel={() => (annotating = false)}
          {onToast}
        />
      </div>
    {/if}
  {/if}
</article>

<style>
  .memo-card {
    background: var(--bg-card);
    border: 1px solid var(--border-card);
    border-radius: var(--radius-lg);
    padding: 15px 18px;
    box-shadow: var(--shadow-card);
    transition: box-shadow 0.16s ease, border-color 0.2s ease;
  }

  .memo-card:hover {
    box-shadow: var(--shadow-card-hover);
  }

  .memo-card.focused {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px rgba(48, 207, 121, 0.18);
  }

  .card-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 8px;
    gap: 8px;
  }

  .card-meta {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .card-time {
    font-size: calc(14px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
  }

  .badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: calc(11px * var(--ui-scale));
    padding: 1px 6px;
    border-radius: 5px;
    font-weight: 500;
  }

  .pin-badge {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }

  .source-badge {
    background: var(--bg-subtle);
    color: var(--text-secondary);
  }

  .trash-badge {
    background: #fef3c7;
    color: #92400e;
  }

  .card-actions {
    display: flex;
    align-items: center;
    gap: 2px;
    opacity: 0.55;
    transition: opacity 0.14s ease;
  }

  .memo-card:hover .card-actions,
  .card-actions:focus-within {
    opacity: 1;
  }

  .icon-btn {
    border: none;
    background: transparent;
    width: 26px;
    height: 26px;
    border-radius: 6px;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0;
  }
  .icon-btn:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }
  .icon-btn.starred {
    color: var(--warning);
    opacity: 1;
  }

  .menu-wrap {
    position: relative;
  }

  .dropdown-backdrop {
    position: fixed;
    inset: 0;
    z-index: 30;
  }

  .dropdown-menu {
    position: absolute;
    top: 30px;
    right: 0;
    z-index: 31;
    width: 152px;
    background: #fff;
    border-radius: 10px;
    box-shadow: var(--shadow-popover);
    padding: 5px;
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .dropdown-menu button {
    border: none;
    background: transparent;
    text-align: left;
    padding: 7px 10px;
    border-radius: 6px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-primary);
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .dropdown-menu button:hover {
    background: var(--bg-subtle);
  }
  .dropdown-menu button.danger {
    color: var(--danger);
  }
  .dropdown-menu button.danger:hover {
    background: var(--danger-soft);
  }

  .menu-divider {
    height: 1px;
    background: var(--border-light);
    margin: 4px 2px;
  }

  .trash-action {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 6px;
    padding: 3px 9px;
    font-size: calc(12px * var(--ui-scale));
  }
  .trash-action.restore:hover {
    border-color: var(--accent);
    color: var(--accent-deep);
    background: var(--accent-soft);
  }
  .trash-action.purge {
    color: var(--danger);
  }
  .trash-action.purge:hover {
    border-color: #fca5a5;
    background: var(--danger-soft);
  }

  .annotation-parent-bar {
    display: flex;
    align-items: center;
    gap: 5px;
    width: 100%;
    text-align: left;
    border: none;
    background: #f6f8fa;
    border-left: 2.5px solid var(--accent);
    border-radius: 0 6px 6px 0;
    padding: 4px 9px;
    margin-bottom: 8px;
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .annotation-parent-bar:hover:not(:disabled) {
    background: var(--accent-soft);
  }
  .annotation-parent-bar.deleted {
    border-left-color: var(--text-muted);
    color: var(--text-muted);
    cursor: default;
  }
  .ap-label {
    font-weight: 600;
    flex-shrink: 0;
  }
  .ap-text {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .memo-body-wrap {
    position: relative;
  }

  .memo-body-wrap.collapsed {
    overflow: hidden;
  }

  .memo-body-wrap.collapsed .memo-markdown {
    cursor: pointer;
  }

  .collapse-fade {
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: 56px;
    border: none;
    padding: 0;
    background: linear-gradient(
      to bottom,
      rgba(255, 255, 255, 0) 0%,
      rgba(255, 255, 255, 0.84) 68%,
      var(--bg-card) 100%
    );
    cursor: pointer;
  }

  .expand-toggle-row {
    margin-top: 6px;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .expand-char-meta {
    color: var(--text-muted);
    font-weight: 400;
    font-size: calc(11.5px * var(--ui-scale));
    margin-left: 2px;
  }

  .focus-read-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border-light);
    background: #fafbfc;
    color: var(--text-secondary);
    font-size: calc(11.5px * var(--ui-scale));
    font-weight: 500;
    padding: 2px 9px;
    border-radius: 99px;
    transition: border-color 0.14s ease, background 0.14s ease, color 0.14s ease;
  }
  .focus-read-pill:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent-deep);
  }

  .expand-toggle-btn {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border: none;
    background: transparent;
    color: var(--accent-deep);
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 500;
    padding: 2px 7px 2px 4px;
    margin-left: -4px;
    border-radius: 6px;
    transition: background 0.14s ease, color 0.14s ease;
  }
  .expand-toggle-btn:hover {
    background: var(--accent-soft);
  }

  .card-attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
  }

  .card-thumb-btn {
    border: 1px solid var(--border-light);
    background: #f3f4f6;
    border-radius: 8px;
    overflow: hidden;
    padding: 0;
    height: 112px;
    max-width: 200px;
    transition: transform 0.14s ease, box-shadow 0.14s ease;
  }
  .card-thumb-btn:hover {
    transform: translateY(-1px);
    box-shadow: 0 4px 12px rgba(15, 23, 42, 0.1);
  }
  .card-thumb-btn img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .connections-bar {
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px solid #f2f4f6;
  }

  .connections-toggle {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: none;
    background: transparent;
    color: var(--text-muted);
    font-size: calc(12px * var(--ui-scale));
    padding: 2px 4px;
    border-radius: 5px;
  }
  .connections-toggle:hover {
    background: var(--bg-subtle);
    color: var(--text-secondary);
  }

  .connections-panel {
    margin-top: 6px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 8px 10px;
    background: #f9fafb;
    border-radius: 8px;
  }

  .conn-group {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  .conn-title {
    font-size: calc(11.5px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-muted);
  }

  .conn-item {
    border: none;
    background: #fff;
    border: 1px solid #eceef0;
    border-radius: 6px;
    padding: 5px 8px;
    text-align: left;
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: calc(12.5px * var(--ui-scale));
  }
  .conn-item:hover:not(:disabled) {
    border-color: var(--accent);
    background: var(--accent-soft);
  }
  .conn-item.deleted {
    color: var(--text-muted);
    text-decoration: line-through;
    cursor: default;
  }

  .conn-date {
    font-size: calc(11px * var(--ui-scale));
    color: var(--text-muted);
    flex-shrink: 0;
  }

  .conn-preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .inline-annotation-box {
    margin-top: 10px;
    padding-top: 10px;
    border-top: 1px dashed var(--border-light);
  }

  .inline-ann-title {
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-muted);
    margin-bottom: 6px;
  }
</style>
