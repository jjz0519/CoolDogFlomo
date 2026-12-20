<script lang="ts">
  import { onDestroy, tick } from "svelte";
  import {
    ArrowLeft,
    Check,
    Copy,
    CornerDownRight,
    LocateFixed,
    MessageSquarePlus,
    Pencil,
    Pin,
    Star,
    X,
  } from "lucide-svelte";

  import {
    api,
    attachmentMediaUrl,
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

  export type FocusModalMode = "capture" | "read" | "edit";

  interface Props {
    mode: FocusModalMode;
    memo?: MemoDetail | null;
    initialSnapshot?: EditorSnapshot | null;
    timezone: string;
    highlightKeyword?: string;
    onClose: (captureSnapshot?: EditorSnapshot) => void;
    onCaptureSubmitted?: (payload: {
      content: string;
      addedAttachmentIds: string[];
      removedAttachmentIds: string[];
      source: MemoSource;
    }) => Promise<void> | void;
    onMemoUpdated?: (updated: MemoDetail) => Promise<void> | void;
    onChanged?: () => Promise<void> | void;
    onTagClick: (tag: string) => void;
    onLocateInStream: (id: string) => void;
    onOpenLightbox: (attachments: Attachment[], index: number) => void;
    onToast: (msg: string) => void;
  }

  let {
    mode: initialMode,
    memo: initialMemo = null,
    initialSnapshot = null,
    timezone,
    highlightKeyword = "",
    onClose,
    onCaptureSubmitted,
    onMemoUpdated,
    onChanged,
    onTagClick,
    onLocateInStream,
    onOpenLightbox,
    onToast,
  }: Props = $props();

  let currentMode = $state<FocusModalMode>("read");
  let currentMemo = $state<MemoDetail | null>(null);
  let editSnapshot = $state<EditorSnapshot | null>(null);
  let historyStack = $state<MemoDetail[]>([]);
  let readScrollEl = $state<HTMLDivElement | null>(null);
  let loadingTarget = $state(false);
  let annotating = $state(false);
  let copied = $state(false);
  let copiedTimer: ReturnType<typeof setTimeout> | null = null;
  let thumbFallbacks = $state<Record<string, string>>({});
  let editorDirty = $state(false);
  let liveCharCount = $state(0);
  let editorRef = $state<{
    requestCancel: () => void;
    getSnapshot: () => EditorSnapshot;
    isDirty: () => boolean;
    saveDraftNow: () => void;
  } | null>(null);

  // Initialize state from props once on creation (modal is conditionally mounted per open session)
  let initialized = false;
  $effect(() => {
    if (initialized) return;
    initialized = true;
    currentMode = initialMode;
    currentMemo = initialMemo;
    editSnapshot = initialSnapshot;
    if (initialMode === "capture") {
      liveCharCount = countMemoCharacters(initialSnapshot?.content ?? "");
    } else if (initialMemo) {
      liveCharCount = countMemoCharacters(initialSnapshot?.content ?? initialMemo.content);
    }
  });

  onDestroy(() => {
    if (copiedTimer) clearTimeout(copiedTimer);
  });

  const SOURCE_LABELS: Record<string, string> = {
    ai: "AI",
    api: "API",
    excerpt: "摘录",
  };

  let sourceBadge = $derived(
    currentMemo?.source && currentMemo.source !== "manual"
      ? (SOURCE_LABELS[currentMemo.source] ?? null)
      : null
  );

  let timeTitle = $derived(
    currentMemo?.updated_at && currentMemo.updated_at !== currentMemo.created_at
      ? `更新于 ${formatMemoTimestamp(currentMemo.updated_at, timezone)}`
      : undefined
  );

  let readCharCount = $derived(currentMemo ? countMemoCharacters(currentMemo.content) : 0);

  let renderedHtml = $derived(
    currentMemo
      ? renderMemoCardHtml(currentMemo.content, currentMemo.references, highlightKeyword)
      : ""
  );

  let hasConnections = $derived(
    Boolean(
      currentMemo &&
        (currentMemo.annotations.length > 0 ||
          currentMemo.references.length > 0 ||
          currentMemo.backlinks.length > 0)
    )
  );

  let isDeletedMemo = $derived(
    Boolean(currentMemo && (currentMemo.deleted_at || currentMemo.purged_at))
  );

  let prevHistoryTooltip = $derived.by(() => {
    if (historyStack.length === 0) return "";
    const prev = historyStack[historyStack.length - 1];
    const snippet = prev.content
      .replace(/@memo:[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26}/g, "引用")
      .replace(/\s+/g, " ")
      .trim()
      .slice(0, 28);
    return snippet ? `返回上一张：${snippet} (Alt+←)` : "返回上一张卡片 (Alt+←)";
  });

  async function resetReaderScroll() {
    await tick();
    if (readScrollEl) {
      readScrollEl.scrollTop = 0;
    }
  }

  function closeCapturePreservingDraft() {
    const snap = editorRef?.getSnapshot();
    editorRef?.saveDraftNow();
    onClose(snap);
  }

  function handleRequestClose() {
    if (currentMode === "capture") {
      closeCapturePreservingDraft();
      return;
    }
    if (currentMode === "edit") {
      editorRef?.requestCancel();
      return;
    }
    onClose();
  }

  function handleEditCancelCompleted() {
    editSnapshot = null;
    editorDirty = false;
    if (initialMode === "edit" && historyStack.length === 0) {
      onClose();
    } else {
      currentMode = "read";
    }
  }

  function enterEditMode() {
    if (!currentMemo || isDeletedMemo) return;
    annotating = false;
    editSnapshot = null;
    currentMode = "edit";
  }

  async function navigateToMemoInReader(targetId: string) {
    if (!currentMemo || targetId === currentMemo.id || loadingTarget) return;
    loadingTarget = true;
    try {
      const target = await api.getMemo(targetId);
      if (target.purged_at) {
        onToast("目标卡片已彻底删除");
        return;
      }
      if (target.deleted_at) {
        onToast("目标卡片位于回收站中");
        return;
      }
      historyStack = [...historyStack, currentMemo];
      currentMemo = target;
      annotating = false;
      currentMode = "read";
      void resetReaderScroll();
    } catch {
      onToast("未找到目标卡片");
    } finally {
      loadingTarget = false;
    }
  }

  function goBackInHistory() {
    if (historyStack.length === 0) return;
    const prev = historyStack[historyStack.length - 1];
    historyStack = historyStack.slice(0, -1);
    currentMemo = prev;
    annotating = false;
    currentMode = "read";
    void resetReaderScroll();
  }

  function handleWindowKeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      if (annotating) {
        annotating = false;
        return;
      }
      handleRequestClose();
      return;
    }
    if (currentMode === "read" && !annotating) {
      if (e.altKey && e.key === "ArrowLeft" && historyStack.length > 0) {
        e.preventDefault();
        goBackInHistory();
        return;
      }
      const activeTag = (document.activeElement?.tagName ?? "").toLowerCase();
      const inEditable =
        activeTag === "input" ||
        activeTag === "textarea" ||
        (document.activeElement as HTMLElement | null)?.isContentEditable;
      if (
        !inEditable &&
        !e.ctrlKey &&
        !e.metaKey &&
        !e.altKey &&
        e.key.toLowerCase() === "e" &&
        !isDeletedMemo
      ) {
        e.preventDefault();
        enterEditMode();
      }
    }
  }

  function handleBodyClick(e: MouseEvent) {
    const target = e.target as HTMLElement | null;
    if (!target) return;
    const tagBtn = target.closest<HTMLElement>("[data-tag]");
    if (tagBtn?.dataset.tag) {
      e.preventDefault();
      onClose();
      onTagClick(tagBtn.dataset.tag);
      return;
    }
    const refBtn = target.closest<HTMLElement>("[data-memo-ref]");
    if (refBtn?.dataset.memoRef && !refBtn.classList.contains("deleted")) {
      e.preventDefault();
      void navigateToMemoInReader(refBtn.dataset.memoRef);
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
    }
  }

  async function handleCaptureSubmit(payload: {
    content: string;
    addedAttachmentIds: string[];
    removedAttachmentIds: string[];
    source: MemoSource;
  }) {
    await onCaptureSubmitted?.(payload);
    onClose({
      content: "",
      attachments: [],
      addedAttachmentIds: [],
      removedAttachmentIds: [],
      source: "manual",
      sourceMode: false,
    });
  }

  async function handleSaveEdit(payload: {
    content: string;
    addedAttachmentIds: string[];
    removedAttachmentIds: string[];
    source: MemoSource;
  }) {
    if (!currentMemo) return;
    const updated = await api.updateMemo(currentMemo.id, {
      content: payload.content,
      add_attachment_ids: payload.addedAttachmentIds,
      remove_attachment_ids: payload.removedAttachmentIds,
      source: payload.source,
    });
    currentMemo = updated;
    editSnapshot = null;
    editorDirty = false;
    currentMode = "read";
    onToast("已保存修改");
    await onMemoUpdated?.(updated);
  }

  async function handleTogglePin() {
    if (!currentMemo || isDeletedMemo) return;
    try {
      const updated = await api.togglePin(currentMemo.id);
      currentMemo = updated;
      await onMemoUpdated?.(updated);
    } catch (e) {
      onToast(`操作失败：${String(e)}`);
    }
  }

  async function handleToggleStar() {
    if (!currentMemo || isDeletedMemo) return;
    try {
      const updated = await api.toggleStar(currentMemo.id);
      currentMemo = updated;
      await onMemoUpdated?.(updated);
    } catch (e) {
      onToast(`操作失败：${String(e)}`);
    }
  }

  async function handleCopy() {
    if (!currentMemo) return;
    try {
      await navigator.clipboard.writeText(currentMemo.content);
      copied = true;
      onToast("已复制纯文本");
      if (copiedTimer) clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = false), 1500);
    } catch {
      onToast("复制失败");
    }
  }

  async function handleCreateAnnotation(payload: {
    content: string;
    addedAttachmentIds: string[];
    removedAttachmentIds: string[];
    source: MemoSource;
  }) {
    if (!currentMemo) return;
    await api.createMemo({
      content: payload.content,
      annotation_of: currentMemo.id,
      attachment_ids: payload.addedAttachmentIds,
      source: payload.source,
    });
    annotating = false;
    onToast("已添加批注");
    try {
      const refreshed = await api.getMemo(currentMemo.id);
      currentMemo = refreshed;
    } catch {
      // fallback to full refresh below
    }
    await onChanged?.();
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

<svelte:window onkeydown={handleWindowKeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  class="focus-backdrop"
  role="dialog"
  aria-modal="true"
  aria-label={currentMode === "capture" ? "专注写作" : currentMode === "edit" ? "专注编辑" : "沉浸阅读"}
  tabindex="-1"
  onclick={handleRequestClose}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="focus-sheet" onclick={(e) => e.stopPropagation()}>
    <!-- Sticky minimal top bar -->
    <header class="focus-header">
      <div class="focus-header-left">
        {#if currentMode === "read" && historyStack.length > 0}
          <button
            type="button"
            class="back-btn"
            title={prevHistoryTooltip}
            onclick={goBackInHistory}
          >
            <ArrowLeft size={14} /> 返回{#if historyStack.length > 1} ({historyStack.length}){/if}
          </button>
        {/if}

        {#if currentMode === "capture"}
          <span class="focus-title">专注写作</span>
          {#if liveCharCount > 0}
            <span class="focus-meta-muted">· {liveCharCount.toLocaleString()} 字</span>
          {/if}
          <span class="focus-meta-muted">· 草稿自动保存</span>
        {:else if currentMode === "edit" && currentMemo}
          <span class="focus-title">专注编辑</span>
          <span class="focus-meta-muted" title={timeTitle}>
            {formatMemoTimestamp(currentMemo.created_at, timezone)}
          </span>
          {#if editorDirty}
            <span class="dirty-dot" title="有未保存修改">未保存</span>
          {/if}
        {:else if currentMemo}
          <span class="focus-time" title={timeTitle}>
            {formatMemoTimestamp(currentMemo.created_at, timezone)}
          </span>
          {#if readCharCount > 0}
            <span class="focus-meta-muted">· 约 {readCharCount.toLocaleString()} 字</span>
          {/if}
          {#if sourceBadge}
            <span class="badge source-badge">{sourceBadge}</span>
          {/if}
          {#if currentMemo.is_pinned && !isDeletedMemo}
            <span class="badge pin-badge"><Pin size={11} /> 置顶</span>
          {/if}
        {/if}
      </div>

      <div class="focus-header-right">
        {#if currentMode === "read" && currentMemo}
          {#if !isDeletedMemo}
            <button
              type="button"
              class="hdr-btn"
              class:starred={currentMemo.is_starred}
              title={currentMemo.is_starred ? "取消星标" : "星标收藏"}
              aria-label="星标收藏"
              onclick={handleToggleStar}
            >
              <Star size={15} fill={currentMemo.is_starred ? "currentColor" : "none"} />
            </button>
            <button
              type="button"
              class="hdr-btn"
              class:active={currentMemo.is_pinned}
              title={currentMemo.is_pinned ? "取消置顶" : "置顶卡片"}
              aria-label="置顶卡片"
              onclick={handleTogglePin}
            >
              <Pin size={15} />
            </button>
            <button
              type="button"
              class="hdr-btn"
              class:active={annotating}
              title="写批注"
              aria-label="写批注"
              onclick={() => (annotating = !annotating)}
            >
              <MessageSquarePlus size={15} />
            </button>
            <button
              type="button"
              class="hdr-text-btn primary"
              title="切换至专注编辑 (E)"
              onclick={enterEditMode}
            >
              <Pencil size={13} /> 编辑
            </button>
          {/if}
          <button
            type="button"
            class="hdr-btn"
            title="定位到当天卡片流"
            aria-label="定位到当天卡片流"
            onclick={() => {
              const id = currentMemo?.id;
              onClose();
              if (id) onLocateInStream(id);
            }}
          >
            <LocateFixed size={15} />
          </button>
          <button
            type="button"
            class="hdr-btn"
            title="复制纯文本"
            aria-label="复制纯文本"
            onclick={handleCopy}
          >
            {#if copied}<Check size={15} />{:else}<Copy size={15} />{/if}
          </button>
        {/if}

        <button
          type="button"
          class="hdr-btn close"
          title={currentMode === "capture" ? "缩回速记框 (Esc)" : "关闭 (Esc)"}
          aria-label="关闭"
          onclick={handleRequestClose}
        >
          <X size={16} />
        </button>
      </div>
    </header>

    <!-- Main Stage -->
    {#if currentMode === "capture"}
      <div class="focus-editor-stage">
        <MemoEditor
          bind:this={editorRef}
          initialContent={editSnapshot?.content ?? ""}
          initialAttachments={editSnapshot?.attachments ?? []}
          initialAddedAttachmentIds={editSnapshot?.addedAttachmentIds ?? []}
          initialSource={editSnapshot?.source ?? "manual"}
          initialSourceMode={editSnapshot?.sourceMode ?? false}
          draftKey="cooldog.captureDraft"
          focusMode={true}
          autoFocus={true}
          placeholder="静下心来写下完整的思考...（支持 # 标题、> 引用、--- 分割线、- [ ] 任务清单）"
          submitLabel="发送"
          {timezone}
          onSubmit={handleCaptureSubmit}
          onCharCountChange={(n) => (liveCharCount = n)}
          {onToast}
        />
      </div>
    {:else if currentMode === "edit" && currentMemo}
      <div class="focus-editor-stage">
        <MemoEditor
          bind:this={editorRef}
          initialContent={editSnapshot?.content ?? currentMemo.content}
          initialAttachments={editSnapshot?.attachments ?? currentMemo.attachments}
          initialAddedAttachmentIds={editSnapshot?.addedAttachmentIds ?? []}
          initialRemovedAttachmentIds={editSnapshot?.removedAttachmentIds ?? []}
          initialReferences={currentMemo.references}
          initialSource={editSnapshot?.source ?? currentMemo.source}
          initialSourceMode={editSnapshot?.sourceMode ?? false}
          draftKey={editDraftStorageKey(currentMemo.id)}
          isEditingExisting={true}
          focusMode={true}
          autoFocus={true}
          showCancel={true}
          submitLabel="保存"
          {timezone}
          onSubmit={handleSaveEdit}
          onCancel={handleEditCancelCompleted}
          onDirtyChange={(d) => (editorDirty = d)}
          onCharCountChange={(n) => (liveCharCount = n)}
          {onToast}
        />
      </div>
    {:else if currentMemo}
      <div class="focus-read-scroll" bind:this={readScrollEl}>
        <div class="focus-read-inner">
          {#if currentMemo.annotation_parent}
            <button
              type="button"
              class="annotation-parent-bar"
              class:deleted={currentMemo.annotation_parent.is_deleted ||
                currentMemo.annotation_parent.is_purged}
              disabled={currentMemo.annotation_parent.is_deleted ||
                currentMemo.annotation_parent.is_purged}
              onclick={() =>
                currentMemo?.annotation_parent &&
                void navigateToMemoInReader(currentMemo.annotation_parent.id)}
            >
              <CornerDownRight size={13} />
              <span class="ap-label">批注自</span>
              <span class="ap-text">{currentMemo.annotation_parent.content_preview}</span>
            </button>
          {/if}

          <!-- svelte-ignore a11y_click_events_have_key_events -->
          <!-- svelte-ignore a11y_no_static_element_interactions -->
          <div class="memo-markdown focus-markdown" onclick={handleBodyClick}>
            {@html renderedHtml}
          </div>

          {#if currentMemo.attachments.length > 0}
            <div class="focus-attachments">
              {#each currentMemo.attachments as att, idx (att.id)}
                <button
                  type="button"
                  class="focus-thumb-btn"
                  style="aspect-ratio: {attachmentAspectRatio(att)}"
                  onclick={() => currentMemo && onOpenLightbox(currentMemo.attachments, idx)}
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

          {#if hasConnections || annotating}
            <section class="focus-connections">
              {#if currentMemo.annotations.length > 0}
                <div class="conn-group">
                  <div class="conn-title">批注 ({currentMemo.annotations.length})</div>
                  {#each currentMemo.annotations as item (item.id)}
                    <button
                      type="button"
                      class="conn-item"
                      onclick={() => void navigateToMemoInReader(item.id)}
                    >
                      <span class="conn-date">{formatMemoTimestamp(item.created_at, timezone)}</span>
                      <span class="conn-preview">{item.content_preview}</span>
                    </button>
                  {/each}
                </div>
              {/if}

              {#if currentMemo.references.length > 0}
                <div class="conn-group">
                  <div class="conn-title">引用了 ({currentMemo.references.length})</div>
                  {#each currentMemo.references as item (item.id)}
                    <button
                      type="button"
                      class="conn-item"
                      class:deleted={item.is_deleted || item.is_purged}
                      disabled={item.is_deleted || item.is_purged}
                      onclick={() => void navigateToMemoInReader(item.id)}
                    >
                      {#if item.created_at}
                        <span class="conn-date">{formatMemoTimestamp(item.created_at, timezone)}</span>
                      {/if}
                      <span class="conn-preview">{item.content_preview}</span>
                    </button>
                  {/each}
                </div>
              {/if}

              {#if currentMemo.backlinks.length > 0}
                <div class="conn-group">
                  <div class="conn-title">被以下卡片引用 ({currentMemo.backlinks.length})</div>
                  {#each currentMemo.backlinks as item (item.id)}
                    <button
                      type="button"
                      class="conn-item"
                      onclick={() => void navigateToMemoInReader(item.id)}
                    >
                      <span class="conn-date">{formatMemoTimestamp(item.created_at, timezone)}</span>
                      <span class="conn-preview">{item.content_preview}</span>
                    </button>
                  {/each}
                </div>
              {/if}

              {#if annotating && !isDeletedMemo}
                <div class="focus-ann-composer">
                  <div class="conn-title">为这张卡片添加新批注</div>
                  <MemoEditor
                    placeholder="基于当下视角写下补充或反思..."
                    submitLabel="发送批注"
                    showCancel={true}
                    compact={true}
                    autoFocus={true}
                    {timezone}
                    onSubmit={handleCreateAnnotation}
                    onCancel={() => (annotating = false)}
                    {onToast}
                  />
                </div>
              {/if}
            </section>
          {:else if !isDeletedMemo}
            <div class="focus-footer-cta">
              <button
                type="button"
                class="footer-ann-btn"
                onclick={() => (annotating = true)}
              >
                <MessageSquarePlus size={14} /> 顺手写一条批注...
              </button>
            </div>
          {/if}
        </div>
      </div>
    {/if}
  </div>
</div>

<style>
  .focus-backdrop {
    position: fixed;
    inset: 0;
    z-index: 860;
    background: rgba(15, 23, 42, 0.34);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 20px 28px;
    animation: focusFadeIn 0.14s ease-out;
  }

  @keyframes focusFadeIn {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  .focus-sheet {
    width: min(1280px, 90vw);
    height: min(90vh, 940px);
    background: #ffffff;
    border-radius: 16px;
    border: 1px solid rgba(15, 23, 42, 0.08);
    box-shadow: 0 24px 64px rgba(15, 23, 42, 0.2);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .focus-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 50px;
    padding: 8px 18px 8px 22px;
    border-bottom: 1px solid var(--border-light);
    background: #fcfcfd;
    flex-shrink: 0;
  }

  .focus-header-left {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    flex-wrap: wrap;
  }

  .back-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    border-radius: 7px;
    padding: 3px 9px;
    font-size: calc(12px * var(--ui-scale));
    font-weight: 500;
  }
  .back-btn:hover {
    border-color: var(--accent);
    color: var(--accent-deep);
    background: var(--accent-soft);
  }

  .focus-title {
    font-size: calc(14px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-primary);
  }

  .focus-time {
    font-size: calc(13.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-secondary);
    font-variant-numeric: tabular-nums;
  }

  .focus-meta-muted {
    font-size: calc(12px * var(--ui-scale));
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .dirty-dot {
    font-size: calc(11px * var(--ui-scale));
    padding: 1px 7px;
    border-radius: 99px;
    background: #fffbeb;
    color: #b45309;
    border: 1px solid #fde68a;
    font-weight: 500;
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

  .focus-header-right {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .hdr-btn {
    width: 30px;
    height: 30px;
    border-radius: 7px;
    border: none;
    background: transparent;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: background 0.12s ease, color 0.12s ease;
  }
  .hdr-btn:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }
  .hdr-btn.starred {
    color: var(--warning);
  }
  .hdr-btn.active {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }
  .hdr-btn.close {
    margin-left: 4px;
  }

  .hdr-text-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    height: 30px;
    padding: 0 11px;
    border-radius: 7px;
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-primary);
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 500;
    margin: 0 2px;
  }
  .hdr-text-btn.primary {
    border-color: rgba(48, 207, 121, 0.45);
    background: var(--accent-soft);
    color: var(--accent-deep);
  }
  .hdr-text-btn.primary:hover {
    background: var(--accent-soft-hover);
  }

  .focus-editor-stage {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: 20px 38px 14px;
    width: 100%;
    margin: 0 auto;
  }

  .focus-read-scroll {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 28px 38px 42px;
  }

  .focus-read-inner {
    width: 100%;
    margin: 0 auto;
  }

  .focus-markdown {
    line-height: 1.8;
  }

  .annotation-parent-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    text-align: left;
    border: none;
    background: #f6f8fa;
    border-left: 3px solid var(--accent);
    border-radius: 0 7px 7px 0;
    padding: 7px 11px;
    margin-bottom: 16px;
    font-size: calc(12.5px * var(--ui-scale));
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

  .focus-attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 10px;
    margin-top: 20px;
    padding-top: 16px;
    border-top: 1px solid #f2f4f6;
  }

  .focus-thumb-btn {
    border: 1px solid var(--border-light);
    background: #f3f4f6;
    border-radius: 9px;
    overflow: hidden;
    padding: 0;
    height: 148px;
    max-width: 260px;
    transition: transform 0.14s ease, box-shadow 0.14s ease;
  }
  .focus-thumb-btn:hover {
    transform: translateY(-1px);
    box-shadow: 0 6px 16px rgba(15, 23, 42, 0.12);
  }
  .focus-thumb-btn img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .focus-connections {
    margin-top: 26px;
    padding-top: 18px;
    border-top: 1px solid var(--border-light);
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .conn-group {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .conn-title {
    font-size: calc(12px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-muted);
  }

  .conn-item {
    border: 1px solid #eceef0;
    background: #fafbfc;
    border-radius: 8px;
    padding: 8px 11px;
    text-align: left;
    display: flex;
    align-items: center;
    gap: 10px;
    font-size: calc(13px * var(--ui-scale));
    transition: border-color 0.14s ease, background 0.14s ease;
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
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
    flex-shrink: 0;
    font-variant-numeric: tabular-nums;
  }

  .conn-preview {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .focus-ann-composer {
    margin-top: 6px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }

  .focus-footer-cta {
    margin-top: 28px;
    padding-top: 16px;
    border-top: 1px dashed var(--border-light);
  }

  .footer-ann-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    border: 1px solid var(--border-light);
    background: #fafbfc;
    color: var(--text-secondary);
    border-radius: 8px;
    padding: 7px 13px;
    font-size: calc(12.5px * var(--ui-scale));
  }
  .footer-ann-btn:hover {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent-deep);
  }
</style>
