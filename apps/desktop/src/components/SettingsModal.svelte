<script lang="ts">
  import { X, Save } from "lucide-svelte";
  import { api, type SettingsBundle } from "../lib/api";

  interface Props {
    settings: SettingsBundle;
    onClose: () => void;
    onSaved: () => Promise<void> | void;
    onDesktopPrefChanged?: (patch: { auto_launch?: boolean; minimize_to_tray?: boolean }) => void;
    onToast: (msg: string) => void;
  }

  let { settings, onClose, onSaved, onDesktopPrefChanged, onToast }: Props = $props();

  const COMMON_TIMEZONES = [
    "Asia/Shanghai",
    "Asia/Tokyo",
    "Asia/Singapore",
    "Pacific/Auckland",
    "UTC",
    "Europe/London",
    "America/New_York",
    "America/Los_Angeles",
  ];

  let tzMode = $state<"system" | "custom">("system");
  let timezone = $state("");
  let dailyCount = $state(6);
  let range = $state("all");
  let whitelistText = $state("");
  let blacklistText = $state("");
  let autoLaunch = $state(false);
  let minimizeToTray = $state(false);
  let togglingAutoLaunch = $state(false);
  let togglingTray = $state(false);
  let saving = $state(false);
  let errorMsg = $state("");

  // Sync review/timezone form fields only when those specific settings change,
  // so toggling desktop switches doesn't wipe unsaved text edits.
  $effect(() => {
    tzMode = settings.using_system_timezone ? "system" : "custom";
    timezone = settings.timezone;
    dailyCount = settings.review_rule.daily_count;
    range = settings.review_rule.range;
    whitelistText = settings.review_rule.tag_whitelist.join(", ");
    blacklistText = settings.review_rule.tag_blacklist.join(", ");
  });

  $effect(() => {
    autoLaunch = settings.auto_launch;
  });

  $effect(() => {
    minimizeToTray = settings.minimize_to_tray;
  });

  function splitTags(s: string): string[] {
    return s
      .split(/[,，\n]/)
      .map((x) => x.trim().replace(/^#/, ""))
      .filter(Boolean);
  }

  async function toggleAutoLaunch() {
    if (togglingAutoLaunch) return;
    const next = !autoLaunch;
    togglingAutoLaunch = true;
    errorMsg = "";
    try {
      const actual = await api.setAutoLaunch(next);
      autoLaunch = actual;
      onDesktopPrefChanged?.({ auto_launch: actual });
      onToast(actual ? "已开启开机自动启动" : "已关闭开机自动启动");
    } catch (e) {
      errorMsg = String(e);
    } finally {
      togglingAutoLaunch = false;
    }
  }

  async function toggleMinimizeToTray() {
    if (togglingTray) return;
    const next = !minimizeToTray;
    togglingTray = true;
    errorMsg = "";
    try {
      const actual = await api.setMinimizeToTray(next);
      minimizeToTray = actual;
      onDesktopPrefChanged?.({ minimize_to_tray: actual });
      onToast(actual ? "已开启常驻任务栏" : "已关闭常驻任务栏");
    } catch (e) {
      errorMsg = String(e);
    } finally {
      togglingTray = false;
    }
  }

  async function save() {
    saving = true;
    errorMsg = "";
    try {
      await api.setTimezone(tzMode === "system" ? "system" : timezone.trim());
      await api.setReviewRule({
        daily_count: Math.max(1, Math.min(50, Number(dailyCount) || 6)),
        range,
        tag_whitelist: splitTags(whitelistText),
        tag_blacklist: splitTags(blacklistText),
      });
      onToast("设置已保存");
      await onSaved();
      onClose();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div
  class="modal-backdrop"
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  onclick={onClose}
  onkeydown={(e) => e.key === "Escape" && onClose()}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="settings-modal" onclick={(e) => e.stopPropagation()}>
    <div class="modal-head">
      <h3>应用设置</h3>
      <button type="button" class="close-btn" onclick={onClose}><X size={16} /></button>
    </div>

    <div class="modal-body">
      <div class="section-group">
        <div class="section-title">常规与窗口</div>

        <div class="toggle-row">
          <div class="toggle-meta">
            <span class="toggle-title">开机自动启动</span>
            <span class="toggle-desc">
              系统登录时自动运行 CoolDogFlomo{minimizeToTray ? "（将静默常驻在托盘）" : ""}
            </span>
          </div>
          <button
            type="button"
            class="switch"
            class:checked={autoLaunch}
            role="switch"
            aria-checked={autoLaunch}
            aria-label="开机自动启动"
            disabled={togglingAutoLaunch}
            onclick={toggleAutoLaunch}
          >
            <span class="switch-thumb"></span>
          </button>
        </div>

        <div class="toggle-row">
          <div class="toggle-meta">
            <span class="toggle-title">常驻任务栏</span>
            <span class="toggle-desc">关闭窗口时隐藏到系统托盘，点击托盘图标可随时唤起</span>
          </div>
          <button
            type="button"
            class="switch"
            class:checked={minimizeToTray}
            role="switch"
            aria-checked={minimizeToTray}
            aria-label="常驻任务栏"
            disabled={togglingTray}
            onclick={toggleMinimizeToTray}
          >
            <span class="switch-thumb"></span>
          </button>
        </div>
      </div>

      <hr />

      <div class="field">
        <label for="tz-mode">用户时区（决定热力图、每日回顾与归档分桶）</label>
        <select id="tz-mode" bind:value={tzMode}>
          <option value="system">跟随系统（当前：{settings.system_timezone}）</option>
          <option value="custom">手动指定 IANA 时区</option>
        </select>

        {#if tzMode === "custom"}
          <div class="tz-row">
            <select bind:value={timezone}>
              {#each COMMON_TIMEZONES as tz (tz)}
                <option value={tz}>{tz}</option>
              {/each}
              {#if !COMMON_TIMEZONES.includes(timezone)}
                <option value={timezone}>{timezone}</option>
              {/if}
            </select>
            <input type="text" bind:value={timezone} placeholder="IANA 时区，如 Asia/Shanghai" />
          </div>
        {/if}
      </div>

      <hr />

      <div class="field-row">
        <div class="field">
          <label for="review-count">每日回顾条数</label>
          <input id="review-count" type="number" min="1" max="50" bind:value={dailyCount} />
        </div>
        <div class="field">
          <label for="review-range">回顾时间范围</label>
          <select id="review-range" bind:value={range}>
            <option value="all">全部历史</option>
            <option value="1y">近 1 年</option>
            <option value="6m">近半年</option>
            <option value="3m">近 3 个月</option>
            <option value="30d">近 30 天</option>
          </select>
        </div>
      </div>

      <div class="field">
        <label for="wl">回顾标签白名单（留空表示不限，逗号分隔）</label>
        <input id="wl" type="text" bind:value={whitelistText} placeholder="例如：思考, 读书/笔记" />
      </div>

      <div class="field">
        <label for="bl">回顾标签黑名单（排除这些标签，逗号分隔）</label>
        <input id="bl" type="text" bind:value={blacklistText} placeholder="例如：订阅, 临时" />
      </div>

      {#if errorMsg}
        <div class="err-box">{errorMsg}</div>
      {/if}
    </div>

    <div class="modal-foot">
      <button type="button" class="btn-secondary" onclick={onClose}>取消</button>
      <button type="button" class="btn-primary" disabled={saving} onclick={save}>
        <Save size={14} /> 保存设置
      </button>
    </div>
  </div>
</div>

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    z-index: 950;
    background: rgba(15, 23, 42, 0.36);
    backdrop-filter: blur(2px);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .settings-modal {
    width: 480px;
    max-width: 92vw;
    max-height: 86vh;
    background: #fff;
    border-radius: 14px;
    box-shadow: 0 24px 60px rgba(15, 23, 42, 0.2);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .modal-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 14px 18px;
    border-bottom: 1px solid var(--border-light);
    flex-shrink: 0;
  }
  .modal-head h3 {
    margin: 0;
    font-size: 15px;
  }
  .close-btn {
    border: none;
    background: transparent;
    width: 28px;
    height: 28px;
    border-radius: 6px;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    color: var(--text-muted);
  }
  .close-btn:hover {
    background: var(--bg-subtle);
  }

  .modal-body {
    padding: 18px;
    display: flex;
    flex-direction: column;
    gap: 14px;
    overflow-y: auto;
    min-height: 0;
  }

  .modal-body hr {
    border: none;
    border-top: 1px solid var(--border-light);
    margin: 2px 0;
  }

  .section-group {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .section-title {
    font-size: 12px;
    font-weight: 600;
    color: var(--text-muted);
    letter-spacing: 0.02em;
  }

  .toggle-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 14px;
    padding: 9px 12px;
    border-radius: 9px;
    background: #f9fafb;
    border: 1px solid var(--border-light);
  }

  .toggle-meta {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .toggle-title {
    font-size: 13.5px;
    font-weight: 500;
    color: var(--text-primary);
    line-height: 1.35;
  }

  .toggle-desc {
    font-size: 11.5px;
    color: var(--text-muted);
    line-height: 1.4;
  }

  .switch {
    position: relative;
    width: 38px;
    height: 22px;
    flex-shrink: 0;
    border: none;
    border-radius: 999px;
    padding: 2px;
    background: #d0d5dd;
    display: inline-flex;
    align-items: center;
    transition: background-color 0.16s ease, opacity 0.16s ease;
  }

  .switch.checked {
    background: var(--accent);
  }

  .switch:disabled {
    opacity: 0.6;
    cursor: wait;
  }

  .switch:focus-visible {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }

  .switch-thumb {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    background: #fff;
    box-shadow: 0 1px 3px rgba(15, 23, 42, 0.22);
    transform: translateX(0);
    transition: transform 0.16s ease;
  }

  .switch.checked .switch-thumb {
    transform: translateX(16px);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: 1;
  }

  .field label {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--text-secondary);
  }

  .field input,
  .field select {
    border: 1px solid var(--border-light);
    border-radius: 7px;
    padding: 7px 10px;
    font-size: 13px;
    outline: none;
    background: #fff;
  }
  .field input:focus,
  .field select:focus {
    border-color: var(--accent);
  }

  .tz-row,
  .field-row {
    display: flex;
    gap: 10px;
  }

  .err-box {
    background: var(--danger-soft);
    color: var(--danger);
    padding: 8px 10px;
    border-radius: 7px;
    font-size: 12.5px;
  }

  .modal-foot {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    padding: 12px 18px;
    border-top: 1px solid var(--border-light);
    background: #fafbfc;
    flex-shrink: 0;
  }

  .btn-secondary {
    border: 1px solid var(--border-light);
    background: #fff;
    border-radius: 7px;
    padding: 6px 14px;
    font-size: 13px;
  }

  .btn-primary {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: none;
    background: var(--accent);
    color: #fff;
    font-weight: 600;
    border-radius: 7px;
    padding: 6px 14px;
    font-size: 13px;
  }
  .btn-primary:hover:not(:disabled) {
    background: var(--accent-strong);
  }
</style>
