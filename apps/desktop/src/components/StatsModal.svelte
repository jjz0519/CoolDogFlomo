<script lang="ts">
  import { X, ChevronDown } from "lucide-svelte";
  import type { CalendarStatsBundle, HeatmapDay, MonthStats } from "../lib/api";

  interface Props {
    stats: CalendarStatsBundle | null;
    selectedDate: string | null;
    onSelectDate: (date: string) => void;
    onClose: () => void;
  }

  let { stats, selectedDate, onSelectDate, onClose }: Props = $props();

  type TabMode = "month" | "year";
  let mode = $state<TabMode>("month");
  let activeYear = $state<number>(new Date().getFullYear());

  $effect(() => {
    if (stats && !stats.available_years.includes(activeYear)) {
      activeYear = stats.current_year;
    }
  });

  const WEEKDAYS = ["一", "二", "三", "四", "五", "六", "日"];

  let currentYearStats = $derived.by(() => {
    if (!stats) return null;
    return stats.years.find((y) => y.year === activeYear) ?? stats.years[0] ?? null;
  });

  function buildMonthCells(m: MonthStats): Array<{ dayNum: number; day: HeatmapDay } | null> {
    if (m.days.length === 0) return [];
    const first = new Date(`${m.days[0].date}T12:00:00Z`);
    const offset = (first.getUTCDay() + 6) % 7; // Mon=0..Sun=6
    const out: Array<{ dayNum: number; day: HeatmapDay } | null> = Array(offset).fill(null);
    for (const day of m.days) {
      out.push({ dayNum: Number(day.date.slice(8, 10)), day });
    }
    return out;
  }

  function buildYearDays(year: number, months: MonthStats[]): Array<HeatmapDay | null> {
    // Chronological order Jan -> Dec for year overview
    const byMonth = [...months].sort((a, b) => a.month - b.month);
    const allDays: HeatmapDay[] = [];
    for (const m of byMonth) {
      allDays.push(...m.days);
    }
    if (allDays.length === 0) return [];
    const first = new Date(`${year}-01-01T12:00:00Z`);
    const offset = (first.getUTCDay() + 6) % 7;
    const padded: Array<HeatmapDay | null> = Array(offset).fill(null);
    for (const d of allDays) padded.push(d);
    return padded;
  }

  let currentYearMonthCells = $derived.by(() => {
    if (!currentYearStats) return [];
    return currentYearStats.months.map((m) => ({
      month: m,
      cells: buildMonthCells(m),
    }));
  });

  let yearViewRows = $derived.by(() => {
    if (!stats) return [];
    return stats.years.map((y) => ({
      yearStats: y,
      days: buildYearDays(y.year, y.months),
    }));
  });

  function pickDate(date: string) {
    onSelectDate(date);
    onClose();
  }

  function handleWindowKeydown(e: KeyboardEvent) {
    if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation();
      onClose();
    }
  }
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<!-- svelte-ignore a11y_click_events_have_key_events -->
<div
  class="stats-backdrop"
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  onclick={onClose}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="stats-modal" onclick={(e) => e.stopPropagation()}>
    <!-- Header matching Flomo "记录统计" -->
    <header class="stats-head">
      <div class="head-spacer"></div>
      <h3>记录统计</h3>
      <button type="button" class="close-btn" title="关闭 (Esc)" aria-label="关闭统计" onclick={onClose}>
        <X size={18} />
      </button>
    </header>

    <!-- Segmented Month / Year Toggle -->
    <div class="segment-wrap">
      <div class="segment-pill">
        <button
          type="button"
          class:active={mode === "month"}
          onclick={() => (mode = "month")}
        >
          月
        </button>
        <button
          type="button"
          class:active={mode === "year"}
          onclick={() => (mode = "year")}
        >
          年
        </button>
      </div>
    </div>

    <!-- Body -->
    <div class="stats-body">
      {#if !stats}
        <div class="loading-box">正在加载统计数据...</div>
      {:else if mode === "month" && currentYearStats}
        <div class="year-picker-row">
          <div class="year-select-wrap">
            <select bind:value={activeYear} aria-label="选择年份">
              {#each stats.available_years as y (y)}
                <option value={y}>{y}</option>
              {/each}
            </select>
            <ChevronDown size={15} class="year-chevron" />
          </div>
          <span class="year-summary">
            全年 {currentYearStats.memo_count} 笔记 · {currentYearStats.char_count} 字数 · {currentYearStats.active_days} 记录天数
          </span>
        </div>

        <div class="months-grid">
          {#each currentYearMonthCells as item (`${item.month.year}-${item.month.month}`)}
            {@const m = item.month}
            <section class="month-card">
              <div class="mc-title">{m.month} 月</div>
              <div class="mc-stats">
                <span>{m.memo_count} 笔记</span>
                <span class="sep">|</span>
                <span>{m.char_count} 字数</span>
                <span class="sep">|</span>
                <span>{m.active_days} 记录天数</span>
              </div>

              <div class="mc-weekdays">
                {#each WEEKDAYS as w (w)}
                  <span>{w}</span>
                {/each}
              </div>

              <div class="mc-days">
                {#each item.cells as cell, idx (idx)}
                  {#if cell}
                    <div class="mc-day-slot">
                      <span class="mc-day-num">{cell.dayNum}</span>
                      <button
                        type="button"
                        class="mc-square level-{cell.day.level}"
                        class:selected={selectedDate === cell.day.date}
                        title="{cell.day.date} · {cell.day.count} 条笔记"
                        aria-label="{cell.day.date} {cell.day.count} 条笔记"
                        onclick={() => pickDate(cell.day.date)}
                      ></button>
                    </div>
                  {:else}
                    <div class="mc-day-slot empty">
                      <span class="mc-day-num">&nbsp;</span>
                      <span class="mc-square spacer"></span>
                    </div>
                  {/if}
                {/each}
              </div>
            </section>
          {/each}
        </div>
      {:else}
        <!-- Year Mode -->
        <div class="years-list">
          {#each yearViewRows as row (row.yearStats.year)}
            {@const y = row.yearStats}
            {@const yearDays = row.days}
            <section class="year-card">
              <div class="yc-head">
                <span class="yc-title">{y.year} 年</span>
                <div class="mc-stats">
                  <span>{y.memo_count} 笔记</span>
                  <span class="sep">|</span>
                  <span>{y.char_count} 字数</span>
                  <span class="sep">|</span>
                  <span>{y.active_days} 记录天数</span>
                </div>
              </div>

              <div class="year-heatmap-scroll">
                <div class="year-heatmap-grid">
                  {#each yearDays as day, idx (idx)}
                    {#if day}
                      <button
                        type="button"
                        class="yh-cell level-{day.level}"
                        class:selected={selectedDate === day.date}
                        title="{day.date} · {day.count} 条笔记"
                        aria-label="{day.date} {day.count} 条笔记"
                        onclick={() => pickDate(day.date)}
                      ></button>
                    {:else}
                      <span class="yh-cell spacer"></span>
                    {/if}
                  {/each}
                </div>
              </div>
            </section>
          {/each}
        </div>
      {/if}
    </div>
  </div>
</div>

<style>
  .stats-backdrop {
    position: fixed;
    inset: 0;
    z-index: 950;
    background: rgba(15, 23, 42, 0.38);
    backdrop-filter: blur(3px);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 24px;
  }

  .stats-modal {
    width: 920px;
    max-width: 94vw;
    height: 84vh;
    max-height: 760px;
    background: #f7f8f9;
    border-radius: 16px;
    box-shadow: 0 24px 64px rgba(15, 23, 42, 0.22);
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .stats-head {
    display: grid;
    grid-template-columns: 36px 1fr 36px;
    align-items: center;
    padding: 16px 20px 8px;
  }

  .stats-head h3 {
    margin: 0;
    text-align: center;
    font-size: calc(16px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-primary);
  }

  .close-btn {
    border: none;
    background: transparent;
    width: 32px;
    height: 32px;
    border-radius: 8px;
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    justify-self: end;
  }
  .close-btn:hover {
    background: rgba(0, 0, 0, 0.06);
    color: var(--text-primary);
  }

  .segment-wrap {
    display: flex;
    justify-content: center;
    padding: 4px 20px 14px;
  }

  .segment-pill {
    display: grid;
    grid-template-columns: 1fr 1fr;
    background: #eceef1;
    padding: 3px;
    border-radius: 10px;
    width: 220px;
  }

  .segment-pill button {
    border: none;
    background: transparent;
    padding: 5px 0;
    border-radius: 8px;
    font-size: calc(13.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-secondary);
    transition: background 0.14s ease, color 0.14s ease, box-shadow 0.14s ease;
  }
  .segment-pill button.active {
    background: #ffffff;
    color: var(--text-primary);
    box-shadow: 0 1px 3px rgba(15, 23, 42, 0.08);
  }

  .stats-body {
    flex: 1;
    overflow-y: auto;
    padding: 0 26px 26px;
  }

  .loading-box {
    padding: 64px 0;
    text-align: center;
    color: var(--text-muted);
  }

  .year-picker-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 14px;
  }

  .year-select-wrap {
    position: relative;
    display: inline-flex;
    align-items: center;
  }

  .year-select-wrap select {
    appearance: none;
    border: none;
    background: transparent;
    font-size: calc(20px * var(--ui-scale));
    font-weight: 700;
    color: var(--text-primary);
    padding: 2px 24px 2px 4px;
    cursor: pointer;
    outline: none;
    border-radius: 6px;
  }
  .year-select-wrap select:hover {
    background: rgba(0, 0, 0, 0.05);
  }

  .year-select-wrap :global(.year-chevron) {
    position: absolute;
    right: 4px;
    pointer-events: none;
    color: var(--text-secondary);
  }

  .year-summary {
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-muted);
  }

  .months-grid {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 16px;
  }

  @media (max-width: 820px) {
    .months-grid {
      grid-template-columns: repeat(2, minmax(0, 1fr));
    }
  }

  .month-card {
    background: #ffffff;
    border: 1px solid #eef0f2;
    border-radius: 14px;
    padding: 16px 16px 18px;
    box-shadow: 0 1px 3px rgba(15, 23, 42, 0.03);
  }

  .mc-title {
    font-size: calc(17px * var(--ui-scale));
    font-weight: 700;
    color: var(--text-primary);
    margin-bottom: 4px;
  }

  .mc-stats {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
    margin-bottom: 12px;
    font-variant-numeric: tabular-nums;
  }

  .mc-stats .sep {
    color: #dcdfe4;
  }

  .mc-weekdays {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 5px;
    text-align: center;
    font-size: calc(11px * var(--ui-scale));
    color: var(--text-muted);
    margin-bottom: 6px;
  }

  .mc-days {
    display: grid;
    grid-template-columns: repeat(7, 1fr);
    gap: 6px 5px;
  }

  .mc-day-slot {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 3px;
  }

  .mc-day-num {
    font-size: min(calc(10.5px * var(--ui-scale)), 13px);
    line-height: 1.1;
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
  }

  .mc-square {
    width: 100%;
    aspect-ratio: 1 / 1;
    border-radius: 5px;
    border: none;
    padding: 0;
    display: block;
    transition: transform 0.12s ease, box-shadow 0.12s ease;
  }

  .mc-square.spacer {
    background: transparent;
    pointer-events: none;
  }

  .mc-square.level-0,
  .yh-cell.level-0 {
    background: #e9ecef;
  }
  .mc-square.level-1,
  .yh-cell.level-1 {
    background: #c1f3d7;
  }
  .mc-square.level-2,
  .yh-cell.level-2 {
    background: #48d688;
  }
  .mc-square.level-3,
  .yh-cell.level-3 {
    background: #179c54;
  }

  button.mc-square:hover,
  button.yh-cell:hover {
    transform: scale(1.14);
    z-index: 2;
  }

  button.mc-square.selected,
  button.yh-cell.selected {
    box-shadow: 0 0 0 2px #ffffff, 0 0 0 3.5px var(--accent-deep);
    z-index: 3;
  }

  /* Year Mode */
  .years-list {
    display: flex;
    flex-direction: column;
    gap: 16px;
  }

  .year-card {
    background: #ffffff;
    border: 1px solid #eef0f2;
    border-radius: 14px;
    padding: 18px 20px;
  }

  .yc-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 12px;
  }

  .yc-title {
    font-size: calc(17px * var(--ui-scale));
    font-weight: 700;
    color: var(--text-primary);
  }

  .yc-head .mc-stats {
    margin-bottom: 0;
  }

  .year-heatmap-scroll {
    overflow-x: auto;
    padding-bottom: 4px;
  }

  .year-heatmap-grid {
    display: grid;
    grid-template-rows: repeat(7, 13px);
    grid-auto-flow: column;
    grid-auto-columns: 13px;
    gap: 3px;
    width: max-content;
  }

  .yh-cell {
    width: 13px;
    height: 13px;
    border-radius: 3px;
    border: none;
    padding: 0;
    display: block;
  }
  .yh-cell.spacer {
    background: transparent;
    pointer-events: none;
  }
</style>
