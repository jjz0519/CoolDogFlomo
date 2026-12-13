<script lang="ts">
  import { ChevronLeft, ChevronRight } from "lucide-svelte";
  import type { HeatmapDay, MonthStats } from "../lib/api";

  interface Props {
    monthStats: MonthStats | null;
    selectedDate: string | null;
    isCurrentMonth?: boolean;
    onSelectDate: (date: string | null) => void;
    onStepMonth: (delta: number) => void;
    onResetToCurrentMonth: () => void;
    onOpenAllStats: () => void;
  }

  let {
    monthStats,
    selectedDate,
    isCurrentMonth = true,
    onSelectDate,
    onStepMonth,
    onResetToCurrentMonth,
    onOpenAllStats,
  }: Props = $props();

  const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

  let cells = $derived.by(() => {
    if (!monthStats || monthStats.days.length === 0) {
      return [] as Array<{ dayNum: number; item: HeatmapDay } | null>;
    }
    const firstDate = new Date(`${monthStats.days[0].date}T12:00:00Z`);
    // Monday = 0 ... Sunday = 6
    const offset = (firstDate.getUTCDay() + 6) % 7;
    const out: Array<{ dayNum: number; item: HeatmapDay } | null> = Array(offset).fill(null);
    for (const item of monthStats.days) {
      out.push({ dayNum: Number(item.date.slice(8, 10)), item });
    }
    return out;
  });

  function handleCellClick(item: HeatmapDay) {
    if (selectedDate === item.date) {
      onSelectDate(null);
    } else {
      onSelectDate(item.date);
    }
  }
</script>

<div class="month-heatmap">
  <div class="mh-header">
    <div class="mh-left">
      {#if isCurrentMonth}
        <span class="mh-title">
          {#if monthStats}
            {monthStats.year}年{monthStats.month}月
          {:else}
            本月
          {/if}
        </span>
      {:else}
        <button
          type="button"
          class="mh-title mh-title-reset"
          title="点击回到本月"
          onclick={onResetToCurrentMonth}
        >
          {monthStats ? `${monthStats.year}年${monthStats.month}月` : "本月"}
        </button>
      {/if}

      <div class="mh-nav">
        <button
          type="button"
          class="mh-nav-btn"
          title="上个月"
          aria-label="上个月"
          onclick={() => onStepMonth(-1)}
        >
          <ChevronLeft size={13} />
        </button>
        <button
          type="button"
          class="mh-nav-btn"
          title="下个月"
          aria-label="下个月"
          onclick={() => onStepMonth(1)}
        >
          <ChevronRight size={13} />
        </button>
      </div>
    </div>

    <button type="button" class="mh-more" onclick={onOpenAllStats}>全部月份 ›</button>
  </div>

  <div class="weekday-row">
    {#each WEEKDAYS as w (w)}
      <span>{w}</span>
    {/each}
  </div>

  <div class="day-grid">
    {#each cells as cell, idx (idx)}
      {#if cell}
        <button
          type="button"
          class="day-cell level-{cell.item.level}"
          class:selected={selectedDate === cell.item.date}
          title="{cell.item.date} · {cell.item.count} 条笔记"
          aria-label="{cell.item.date} {cell.item.count} 条笔记"
          onclick={() => handleCellClick(cell.item)}
        >
          {cell.dayNum}
        </button>
      {:else}
        <span class="day-cell spacer"></span>
      {/if}
    {/each}
  </div>
</div>

<style>
  .month-heatmap {
    padding: 2px 2px 4px;
    user-select: none;
  }

  .mh-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 4px;
    margin-bottom: 6px;
    padding: 0 2px;
    white-space: nowrap;
  }

  .mh-left {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    min-width: 0;
  }

  .mh-title {
    font-size: calc(12px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-secondary);
  }

  .mh-title-reset {
    border: none;
    background: transparent;
    padding: 1px 3px;
    margin-left: -3px;
    border-radius: 4px;
    line-height: inherit;
    transition: background-color 0.12s ease, color 0.12s ease;
  }
  .mh-title-reset:hover {
    background: var(--bg-hover);
    color: var(--accent-deep);
  }

  .mh-nav {
    display: inline-flex;
    align-items: center;
    gap: 1px;
    opacity: 0;
    pointer-events: none;
    transition: opacity 0.14s ease;
  }

  .month-heatmap:hover .mh-nav,
  .month-heatmap:focus-within .mh-nav {
    opacity: 1;
    pointer-events: auto;
  }

  .mh-nav-btn {
    border: none;
    background: transparent;
    width: 18px;
    height: 18px;
    padding: 0;
    border-radius: 4px;
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: background-color 0.12s ease, color 0.12s ease;
  }
  .mh-nav-btn:hover {
    background: var(--bg-hover);
    color: var(--text-primary);
  }

  .mh-more {
    border: none;
    background: transparent;
    padding: 1px 4px;
    border-radius: 4px;
    font-size: calc(11px * var(--ui-scale));
    color: var(--text-muted);
    white-space: nowrap;
    flex-shrink: 0;
  }
  .mh-more:hover {
    background: var(--bg-hover);
    color: var(--accent-deep);
  }

  .weekday-row {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 4px;
    text-align: center;
    font-size: min(calc(10.5px * var(--ui-scale)), 13px);
    color: var(--text-muted);
    margin-bottom: 4px;
  }

  .day-grid {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 4px;
  }

  .day-cell {
    width: 100%;
    aspect-ratio: 1 / 1;
    max-height: 30px;
    border-radius: 5px;
    border: none;
    padding: 0;
    font-size: min(calc(10.5px * var(--ui-scale)), 13px);
    font-variant-numeric: tabular-nums;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: transform 0.12s ease, box-shadow 0.12s ease;
  }

  .day-cell.spacer {
    background: transparent;
    pointer-events: none;
  }

  .day-cell.level-0 {
    background: #ebedf0;
    color: #9ba1a8;
  }
  .day-cell.level-1 {
    background: #b7f2d0;
    color: #166534;
    font-weight: 500;
  }
  .day-cell.level-2 {
    background: #48d688;
    color: #0b4a26;
    font-weight: 600;
  }
  .day-cell.level-3 {
    background: #179c54;
    color: #ffffff;
    font-weight: 600;
  }

  button.day-cell:hover {
    transform: scale(1.1);
    z-index: 2;
  }

  button.day-cell.selected {
    box-shadow: 0 0 0 2px #ffffff, 0 0 0 3.5px var(--accent-deep);
    z-index: 3;
  }
</style>
