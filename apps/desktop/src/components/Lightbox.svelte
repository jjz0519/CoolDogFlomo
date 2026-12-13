<script lang="ts">
  import { X, ZoomIn, ZoomOut, RotateCcw, ChevronLeft, ChevronRight } from "lucide-svelte";
  import { api, attachmentMediaUrl, type Attachment } from "../lib/api";

  interface Props {
    attachments: Attachment[];
    initialIndex: number;
    onClose: () => void;
  }

  let { attachments, initialIndex, onClose }: Props = $props();

  let index = $state(0);
  let scale = $state(1);
  let fallbackUrls = $state<Record<string, string>>({});

  $effect(() => {
    const maxIdx = Math.max(0, attachments.length - 1);
    index = Math.max(0, Math.min(initialIndex, maxIdx));
    scale = 1;
  });

  let current = $derived(attachments[index]);

  function prev() {
    if (attachments.length <= 1) return;
    index = (index - 1 + attachments.length) % attachments.length;
    scale = 1;
  }

  function next() {
    if (attachments.length <= 1) return;
    index = (index + 1) % attachments.length;
    scale = 1;
  }

  function zoomIn() {
    scale = Math.min(4, +(scale + 0.25).toFixed(2));
  }

  function zoomOut() {
    scale = Math.max(0.25, +(scale - 0.25).toFixed(2));
  }

  function handleWheel(e: WheelEvent) {
    e.preventDefault();
    if (e.deltaY < 0) zoomIn();
    else zoomOut();
  }

  function handleKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    } else if (e.key === "ArrowLeft") {
      e.preventDefault();
      e.stopPropagation();
      prev();
    } else if (e.key === "ArrowRight") {
      e.preventDefault();
      e.stopPropagation();
      next();
    } else if (e.key === "+" || e.key === "=") {
      e.preventDefault();
      zoomIn();
    } else if (e.key === "-") {
      e.preventDefault();
      zoomOut();
    }
  }

  async function handleImgError(att: Attachment) {
    if (fallbackUrls[att.id]) return;
    try {
      const dataUrl = await api.getAttachmentDataUrl(att.id, false);
      fallbackUrls[att.id] = dataUrl;
    } catch {
      // ignore
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if current}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="lightbox-backdrop"
    role="dialog"
    aria-modal="true"
    tabindex="-1"
    onclick={onClose}
    onwheel={handleWheel}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="lightbox-toolbar" onclick={(e) => e.stopPropagation()}>
      <span class="meta">
        {index + 1} / {attachments.length} · {current.width}×{current.height} · {Math.round(scale * 100)}%
      </span>
      <div class="tools">
        <button type="button" title="缩小" aria-label="缩小" onclick={zoomOut}><ZoomOut size={16} /></button>
        <button type="button" title="重置" aria-label="重置缩放" onclick={() => (scale = 1)}><RotateCcw size={15} /></button>
        <button type="button" title="放大" aria-label="放大" onclick={zoomIn}><ZoomIn size={16} /></button>
        <button type="button" title="关闭 (Esc)" aria-label="关闭预览" onclick={onClose}><X size={18} /></button>
      </div>
    </div>

    {#if attachments.length > 1}
      <button
        type="button"
        class="nav-btn prev"
        aria-label="上一张"
        onclick={(e) => {
          e.stopPropagation();
          prev();
        }}
      >
        <ChevronLeft size={24} />
      </button>
      <button
        type="button"
        class="nav-btn next"
        aria-label="下一张"
        onclick={(e) => {
          e.stopPropagation();
          next();
        }}
      >
        <ChevronRight size={24} />
      </button>
    {/if}

    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="img-stage" onclick={(e) => e.stopPropagation()}>
      <img
        src={fallbackUrls[current.id] ?? attachmentMediaUrl(current.id, false)}
        alt="附件大图"
        style="transform: scale({scale})"
        onerror={() => handleImgError(current)}
      />
    </div>
  </div>
{/if}

<style>
  .lightbox-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1000;
    background: rgba(15, 23, 42, 0.86);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .lightbox-toolbar {
    position: fixed;
    top: 16px;
    left: 50%;
    transform: translateX(-50%);
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 6px 14px;
    border-radius: 99px;
    background: rgba(25, 29, 36, 0.86);
    color: #fff;
    font-size: calc(12.5px * var(--ui-scale));
    z-index: 1002;
  }

  .tools {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .tools button {
    border: none;
    background: transparent;
    color: #e5e7eb;
    width: 28px;
    height: 28px;
    border-radius: 50%;
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  .tools button:hover {
    background: rgba(255, 255, 255, 0.16);
    color: #fff;
  }

  .nav-btn {
    position: fixed;
    top: 50%;
    transform: translateY(-50%);
    width: 44px;
    height: 44px;
    border-radius: 50%;
    border: none;
    background: rgba(255, 255, 255, 0.14);
    color: #fff;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    z-index: 1002;
  }
  .nav-btn:hover {
    background: rgba(255, 255, 255, 0.25);
  }
  .nav-btn.prev { left: 24px; }
  .nav-btn.next { right: 24px; }

  .img-stage {
    max-width: 90vw;
    max-height: 85vh;
    display: flex;
    align-items: center;
    justify-content: center;
    overflow: visible;
  }

  .img-stage img {
    max-width: 88vw;
    max-height: 82vh;
    object-fit: contain;
    border-radius: 8px;
    transition: transform 0.15s ease;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.45);
  }
</style>
