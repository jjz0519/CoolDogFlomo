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

  function getBucketToday(): string {
    try {
      const parts = new Intl.DateTimeFormat("en-CA", {
        timeZone: "Pacific/Auckland",
        year: "numeric",
        month: "2-digit",
        day: "2-digit",
      }).formatToParts(new Date());
      const y = parts.find((p) => p.type === "year")?.value;
      const m = parts.find((p) => p.type === "month")?.value;
      const d = parts.find((p) => p.type === "day")?.value;
      if (y && m && d) return `${y}-${m}-${d}`;
    } catch {
      // fallback to local calendar date
    }
    const now = new Date();
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, "0");
    const d = String(now.getDate()).padStart(2, "0");
    return `${y}-${m}-${d}`;
  }

  let todayDate = $derived.by(() => {
    void monthStats;
    return getBucketToday();
  });

  function resolveDotCount(item: HeatmapDay): number {
    if (typeof item.dot_count === "number" && Number.isFinite(item.dot_count)) {
      return Math.max(0, Math.min(5, Math.floor(item.dot_count)));
    }
    if (item.count <= 0) return 0;
    const byCount =
      item.count >= 7 ? 5 : item.count >= 5 ? 4 : item.count >= 3 ? 3 : item.count;
    const chars = item.char_count ?? 0;
    const byChars =
      chars >= 1000 ? 5 : chars >= 500 ? 4 : chars >= 250 ? 3 : chars >= 100 ? 2 : 1;
    return Math.max(byCount, byChars);
  }

  let cells = $derived.by(() => {
    if (!monthStats || monthStats.days.length === 0) {
      return [] as Array<{ dayNum: number; item: HeatmapDay; dots: number } | null>;
    }
    const firstDate = new Date(`${monthStats.days[0].date}T12:00:00Z`);
    // Monday = 0 ... Sunday = 6
    const offset = (firstDate.getUTCDay() + 6) % 7;
    const out: Array<{ dayNum: number; item: HeatmapDay; dots: number } | null> =
      Array(offset).fill(null);
    for (const item of monthStats.days) {
      out.push({
        dayNum: Number(item.date.slice(8, 10)),
        item,
        dots: resolveDotCount(item),
      });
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
          class="day-cell"
          class:has-notes={cell.item.count > 0}
          class:today={cell.item.date === todayDate}
          class:selected={selectedDate === cell.item.date}
          title="{cell.item.date} · {cell.item.count} 条笔记{cell.item.char_count > 0 ? ` · ${cell.item.char_count} 字` : ''}"
          aria-label="{cell.item.date} {cell.item.count} 条笔记"
          onclick={() => handleCellClick(cell.item)}
        >
          <span class="day-num">{cell.dayNum}</span>
          <span class="day-dots" aria-hidden="true">
            {#each Array(cell.dots) as _, dotIdx (dotIdx)}
              <span class="day-dot"></span>
            {/each}
          </span>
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
    gap: 2px;
    text-align: center;
    font-size: min(calc(11px * var(--ui-scale)), 13px);
    color: var(--text-muted);
    margin-bottom: 4px;
  }

  .day-grid {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 3px 2px;
    justify-items: center;
  }

  .day-cell {
    width: 100%;
    max-width: 34px;
    aspect-ratio: 1 / 1;
    border-radius: 50%;
    border: none;
    background: transparent;
    padding: 0;
    font-variant-numeric: tabular-nums;
    display: inline-flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 2px;
    transition: background-color 0.12s ease, box-shadow 0.12s ease, transform 0.12s ease;
  }

  .day-cell.spacer {
    background: transparent;
    pointer-events: none;
  }

  .day-num {
    font-size: min(calc(13.5px * var(--ui-scale)), 15.5px);
    line-height: 1.08;
    font-weight: 500;
    color: #848b96;
  }

  .day-cell.has-notes .day-num {
    color: var(--text-primary);
    font-weight: 600;
  }

  .day-cell.today {
    background: rgba(48, 207, 121, 0.18);
  }

  .day-cell.today .day-num {
    color: var(--accent-deep);
    font-weight: 700;
  }

  .day-dots {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 1.5px;
    height: 4px;
    min-height: 4px;
    line-height: 1;
  }

  .day-dot {
    width: 3px;
    height: 3px;
    border-radius: 50%;
    background: var(--accent-strong);
    flex-shrink: 0;
  }

  button.day-cell:hover {
    background: var(--bg-hover);
    z-index: 2;
  }

  button.day-cell.today:hover {
    background: rgba(48, 207, 121, 0.28);
  }

  button.day-cell.selected {
    background: rgba(48, 207, 121, 0.14);
    box-shadow: inset 0 0 0 1.5px var(--accent-deep);
    z-index: 3;
  }

  button.day-cell.today.selected {
    background: rgba(48, 207, 121, 0.24);
  }

  button.day-cell.selected .day-num {
    color: var(--accent-deep);
    font-weight: 700;
  }
</style>
