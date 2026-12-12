<script lang="ts">
  import type { HeatmapDay } from "../lib/api";

  interface Props {
    days: HeatmapDay[];
    selectedDate: string | null;
    onSelectDate: (date: string | null) => void;
  }

  let { days, selectedDate, onSelectDate }: Props = $props();

  const MONTH_CN = [
    "一月", "二月", "三月", "四月", "五月", "六月",
    "七月", "八月", "九月", "十月", "十一月", "十二月",
  ];

  // Organize trailing days into week columns (Mon..Sun or Sun..Sat -> 7 rows)
  let columns = $derived.by(() => {
    if (days.length === 0) return [] as Array<Array<HeatmapDay | null>>;
    const firstDate = new Date(`${days[0].date}T12:00:00Z`);
    // Monday = 0 ... Sunday = 6
    const firstDow = (firstDate.getUTCDay() + 6) % 7;
    const padded: Array<HeatmapDay | null> = Array(firstDow).fill(null);
    for (const d of days) padded.push(d);
    while (padded.length % 7 !== 0) padded.push(null);

    const cols: Array<Array<HeatmapDay | null>> = [];
    for (let i = 0; i < padded.length; i += 7) {
      cols.push(padded.slice(i, i + 7));
    }
    return cols;
  });

  let monthLabels = $derived.by(() => {
    const labels: Array<{ colIndex: number; text: string }> = [];
    let lastMonth = -1;
    columns.forEach((col, colIndex) => {
      const firstValid = col.find((c) => c !== null);
      if (!firstValid) return;
      const month = Number(firstValid.date.slice(5, 7)) - 1;
      if (month !== lastMonth) {
        labels.push({ colIndex, text: MONTH_CN[month] ?? "" });
        lastMonth = month;
      }
    });
    // Keep at most 4 labels spaced cleanly
    if (labels.length > 4) {
      return labels.slice(-4);
    }
    return labels;
  });

  function handleCellClick(day: HeatmapDay | null) {
    if (!day) return;
    if (selectedDate === day.date) {
      onSelectDate(null);
    } else {
      onSelectDate(day.date);
    }
  }
</script>

<div class="heatmap-wrap">
  <div class="heatmap-grid" style="--cols: {columns.length}">
    {#each columns as col, ci (ci)}
      <div class="heatmap-col">
        {#each col as day, ri (ri)}
          {#if day}
            <button
              type="button"
              class="cell level-{day.level}"
              class:selected={selectedDate === day.date}
              title="{day.date} · {day.count} 条笔记"
              aria-label="{day.date} {day.count} 条笔记"
              onclick={() => handleCellClick(day)}
            ></button>
          {:else}
            <span class="cell empty"></span>
          {/if}
        {/each}
      </div>
    {/each}
  </div>

  {#if monthLabels.length > 0}
    <div class="month-row">
      {#each monthLabels as m (m.colIndex)}
        <span class="month-label">{m.text}</span>
      {/each}
    </div>
  {/if}
</div>

<style>
  .heatmap-wrap {
    padding: 4px 2px 6px;
    user-select: none;
  }

  .heatmap-grid {
    display: flex;
    gap: 3px;
    justify-content: space-between;
  }

  .heatmap-col {
    display: flex;
    flex-direction: column;
    gap: 3px;
    flex: 1;
  }

  .cell {
    width: 100%;
    aspect-ratio: 1 / 1;
    border-radius: 3px;
    border: none;
    padding: 0;
    display: block;
    transition: transform 0.12s ease, box-shadow 0.12s ease;
  }

  .cell.empty {
    background: transparent;
    pointer-events: none;
  }

  .cell.level-0 {
    background: #e9ecef;
  }
  .cell.level-1 {
    background: #a9ebc6;
  }
  .cell.level-2 {
    background: #44d385;
  }
  .cell.level-3 {
    background: #179c54;
  }

  button.cell:hover {
    transform: scale(1.18);
    z-index: 2;
  }

  button.cell.selected {
    box-shadow: 0 0 0 2px #ffffff, 0 0 0 3.5px var(--accent-deep);
    z-index: 3;
  }

  .month-row {
    display: flex;
    justify-content: space-between;
    margin-top: 6px;
    font-size: 11px;
    color: var(--text-muted);
    padding: 0 2px;
  }

  .month-label {
    white-space: nowrap;
  }
</style>
