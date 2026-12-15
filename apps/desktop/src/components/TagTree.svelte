<script lang="ts">
  import { ChevronDown, ChevronRight, Pin, Pencil, Hash } from "lucide-svelte";
  import type { TagTreeNode } from "../lib/api";
  import TagTree from "./TagTree.svelte";

  interface Props {
    nodes: TagTreeNode[];
    selectedTags: string[];
    expandedPaths: ReadonlySet<string>;
    depth?: number;
    forceExpand?: boolean;
    onSelectTag: (path: string, multi: boolean) => void;
    onToggleExpand: (path: string) => void;
    onTogglePin: (path: string) => void;
    onRenameTag: (path: string) => void;
  }

  let {
    nodes,
    selectedTags,
    expandedPaths,
    depth = 0,
    forceExpand = false,
    onSelectTag,
    onToggleExpand,
    onTogglePin,
    onRenameTag,
  }: Props = $props();

  function isExpanded(path: string): boolean {
    return forceExpand || expandedPaths.has(path);
  }

  function toggleExpand(path: string, e: MouseEvent) {
    e.stopPropagation();
    if (forceExpand) return;
    onToggleExpand(path);
  }
</script>

<div class="tag-tree-list">
  {#each nodes as node (node.full_path)}
    {@const hasChildren = node.children.length > 0}
    {@const isOpen = isExpanded(node.full_path)}
    {@const isActive = selectedTags.includes(node.full_path)}

    <div
      class="tag-row"
      class:active={isActive}
      style="padding-left: {8 + depth * 14}px"
    >
      {#if hasChildren}
        <button
          type="button"
          class="expand-btn"
          aria-label="展开或折叠子标签"
          aria-expanded={isOpen}
          onclick={(e) => toggleExpand(node.full_path, e)}
        >
          {#if isOpen}
            <ChevronDown size={14} />
          {:else}
            <ChevronRight size={14} />
          {/if}
        </button>
      {:else}
        <span class="expand-spacer"></span>
      {/if}

      <button
        type="button"
        class="tag-main-btn"
        title="#{node.full_path}"
        onclick={(e) => onSelectTag(node.full_path, e.ctrlKey || e.metaKey || e.shiftKey)}
      >
        <span class="tag-hash"><Hash size={14} /></span>
        <span class="tag-name">{node.name}</span>
        {#if node.is_pinned}
          <span class="pinned-dot" title="已置顶"><Pin size={12} /></span>
        {/if}
      </button>

      <span class="tag-count">{node.count}</span>

      <div class="tag-actions">
        <button
          type="button"
          class="mini-action"
          title={node.is_pinned ? "取消置顶" : "置顶标签"}
          aria-label={node.is_pinned ? `取消置顶 ${node.full_path}` : `置顶标签 ${node.full_path}`}
          onclick={(e) => {
            e.stopPropagation();
            onTogglePin(node.full_path);
          }}
        >
          <Pin size={13} />
        </button>
        <button
          type="button"
          class="mini-action"
          title="重命名标签"
          aria-label={`重命名标签 ${node.full_path}`}
          onclick={(e) => {
            e.stopPropagation();
            onRenameTag(node.full_path);
          }}
        >
          <Pencil size={13} />
        </button>
      </div>
    </div>

    {#if hasChildren && isOpen}
      <TagTree
        nodes={node.children}
        {selectedTags}
        {expandedPaths}
        depth={depth + 1}
        {forceExpand}
        {onSelectTag}
        {onToggleExpand}
        {onTogglePin}
        {onRenameTag}
      />
    {/if}
  {/each}
</div>

<style>
  .tag-tree-list {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .tag-row {
    display: flex;
    align-items: center;
    gap: 5px;
    min-height: calc(34px * var(--ui-scale));
    padding-top: 4px;
    padding-bottom: 4px;
    padding-right: 8px;
    border-radius: 7px;
    color: var(--text-secondary);
    cursor: pointer;
    position: relative;
    user-select: none;
    transition: background 0.12s ease, color 0.12s ease;
  }

  .tag-row:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .tag-row.active {
    background: var(--bg-active);
    color: var(--accent-deep);
    font-weight: 500;
  }

  .expand-btn {
    width: 18px;
    height: 18px;
    border: none;
    background: transparent;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    color: var(--text-muted);
    border-radius: 4px;
    flex-shrink: 0;
  }
  .expand-btn:hover {
    background: rgba(0, 0, 0, 0.06);
    color: var(--text-primary);
  }

  .expand-spacer {
    width: 18px;
    flex-shrink: 0;
  }

  .tag-main-btn {
    flex: 1;
    min-width: 0;
    height: 100%;
    border: none;
    background: transparent;
    padding: 0;
    color: inherit;
    font: inherit;
    display: flex;
    align-items: center;
    gap: 4px;
    text-align: left;
  }

  .tag-hash {
    display: inline-flex;
    color: var(--text-muted);
    flex-shrink: 0;
  }
  .tag-row.active .tag-hash {
    color: var(--accent-strong);
  }

  .tag-name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: calc(14.5px * var(--ui-scale));
  }

  .pinned-dot {
    color: var(--accent-strong);
    display: inline-flex;
    flex-shrink: 0;
  }

  .tag-count {
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
  }

  .tag-actions {
    display: none;
    align-items: center;
    gap: 2px;
    flex-shrink: 0;
  }

  .tag-row:hover .tag-actions,
  .tag-row:focus-within .tag-actions {
    display: flex;
  }
  .tag-row:hover .tag-count,
  .tag-row:focus-within .tag-count {
    display: none;
  }

  .mini-action {
    border: none;
    background: transparent;
    width: 24px;
    height: 24px;
    border-radius: 5px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
    padding: 0;
  }
  .mini-action:hover {
    background: rgba(0, 0, 0, 0.08);
    color: var(--text-primary);
  }
</style>
