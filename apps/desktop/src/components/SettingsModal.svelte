<script lang="ts">
  import { X, Save, Cloud, RefreshCw, KeyRound, CheckCircle2, RotateCcw } from "lucide-svelte";
  import { api, type SettingsBundle, type SyncStatusSnapshot } from "../lib/api";
  import {
    applyTypographyPrefs,
    CONTENT_WIDTH_PRESETS,
    DEFAULT_TYPOGRAPHY_PREFS,
    isDefaultTypographyPrefs,
    loadTypographyPrefs,
    MEMO_FONT_PRESETS,
    MEMO_FONT_SIZE_MAX,
    MEMO_FONT_SIZE_MIN,
    resolveMemoFontFamily,
    saveTypographyPrefs,
    UI_FONT_SIZE_MAX,
    UI_FONT_SIZE_MIN,
    type ContentWidthPresetId,
    type MemoFontPresetId,
    type TypographyPrefs,
  } from "../lib/typography";

  interface Props {
    settings: SettingsBundle;
    syncStatus: SyncStatusSnapshot;
    onClose: () => void;
    onSaved: () => Promise<void> | void;
    onDesktopPrefChanged?: (patch: { auto_launch?: boolean; minimize_to_tray?: boolean }) => void;
    onSyncStatusChanged?: (snap: SyncStatusSnapshot) => void;
    onToast: (msg: string) => void;
  }

  let {
    settings,
    syncStatus,
    onClose,
    onSaved,
    onDesktopPrefChanged,
    onSyncStatusChanged,
    onToast,
  }: Props = $props();

  let dailyCount = $state(6);
  let range = $state("all");
  let whitelistText = $state("");
  let blacklistText = $state("");
  let autoLaunch = $state(false);
  let minimizeToTray = $state(false);
  let typography = $state<TypographyPrefs>(loadTypographyPrefs());
  let syncEnabled = $state(false);
  let serverUrl = $state("");
  let deviceName = $state("");
  let masterTokenInput = $state("");
  let hasSyncToken = $state(false);
  let testingSync = $state(false);
  let syncingNow = $state(false);
  let repullingCloud = $state(false);
  let testSuccessMsg = $state("");
  let togglingAutoLaunch = $state(false);
  let togglingTray = $state(false);
  let saving = $state(false);
  let dirty = $state(false);
  let errorMsg = $state("");

  // Sync review & sync form fields from settings only while the user has no unsaved edits,
  // so background sync refreshes or manual "Sync Now" never wipe in-progress edits.
  $effect(() => {
    const nextRule = settings.review_rule;
    const nextSyncEnabled = settings.sync_enabled;
    const nextServerUrl = settings.server_url;
    const nextDeviceName = settings.device_name;
    const nextHasToken = settings.has_sync_token;
    if (!dirty) {
      dailyCount = nextRule.daily_count;
      range = nextRule.range;
      whitelistText = nextRule.tag_whitelist.join(", ");
      blacklistText = nextRule.tag_blacklist.join(", ");
      syncEnabled = nextSyncEnabled;
      serverUrl = nextServerUrl;
      deviceName = nextDeviceName;
      hasSyncToken = nextHasToken;
    }
  });

  $effect(() => {
    autoLaunch = settings.auto_launch;
  });

  $effect(() => {
    minimizeToTray = settings.minimize_to_tray;
  });

  let isDefaultTypography = $derived(isDefaultTypographyPrefs(typography));
  let previewMemoFontFamily = $derived(
    resolveMemoFontFamily(typography.memoFontPreset, typography.customMemoFont)
  );

  function updateTypography(patch: Partial<TypographyPrefs>) {
    const next = saveTypographyPrefs({ ...typography, ...patch });
    typography = next;
    applyTypographyPrefs(next);
  }

  function resetTypography() {
    const next = saveTypographyPrefs({ ...DEFAULT_TYPOGRAPHY_PREFS });
    typography = next;
    applyTypographyPrefs(next);
    onToast("已恢复默认字体与字号");
  }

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

  async function handleTestConnection() {
    if (testingSync) return;
    testingSync = true;
    errorMsg = "";
    testSuccessMsg = "";
    try {
      await api.testSyncConnection({
        serverUrl: serverUrl.trim(),
        masterToken: masterTokenInput.trim() || null,
        deviceName: deviceName.trim() || null,
      });
      testSuccessMsg = "连接成功！服务器与密钥均有效。";
    } catch (e) {
      errorMsg = String(e);
    } finally {
      testingSync = false;
    }
  }

  async function handleClearToken() {
    errorMsg = "";
    testSuccessMsg = "";
    try {
      const snap = await api.clearSyncToken();
      hasSyncToken = false;
      syncEnabled = false;
      masterTokenInput = "";
      onSyncStatusChanged?.(snap);
      onToast("已从系统凭据管理器移除密钥");
    } catch (e) {
      errorMsg = String(e);
    }
  }

  async function handleSyncNow() {
    if (syncingNow || repullingCloud) return;
    syncingNow = true;
    errorMsg = "";
    try {
      const report = await api.triggerSyncNow();
      onToast(
        `同步完成：推送 ${report.pushed_mutations}，拉取 ${report.pulled_memos} 条卡片`
      );
      await onSaved();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      syncingNow = false;
    }
  }

  async function handleRepullCloud() {
    if (syncingNow || repullingCloud) return;
    repullingCloud = true;
    errorMsg = "";
    try {
      const report = await api.resetSyncCursors();
      onToast(`已重新拉取云端数据：共同步 ${report.pulled_memos} 条卡片及语义向量`);
      await onSaved();
    } catch (e) {
      errorMsg = String(e);
    } finally {
      repullingCloud = false;
    }
  }

  async function save() {
    if (saving) return;
    saving = true;
    errorMsg = "";
    let reviewSaved = false;
    try {
      await api.setReviewRule({
        daily_count: Math.max(1, Math.min(50, Number(dailyCount) || 6)),
        range,
        tag_whitelist: splitTags(whitelistText),
        tag_blacklist: splitTags(blacklistText),
      });
      reviewSaved = true;
      const snap = await api.saveSyncConfig({
        syncEnabled,
        serverUrl: serverUrl.trim(),
        deviceName: deviceName.trim(),
        masterToken: masterTokenInput.trim() || null,
      });
      if (masterTokenInput.trim()) {
        hasSyncToken = true;
        masterTokenInput = "";
      }
      dirty = false;
      onSyncStatusChanged?.(snap);
      onToast("设置已保存");
      await onSaved();
      onClose();
    } catch (e) {
      errorMsg = reviewSaved
        ? `回顾规则已保存，但云同步配置保存失败：${String(e)}`
        : String(e);
      if (reviewSaved) {
        void onSaved();
      }
    } finally {
      saving = false;
    }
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
  class="modal-backdrop"
  role="dialog"
  aria-modal="true"
  tabindex="-1"
  onclick={onClose}
>
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div class="settings-modal" onclick={(e) => e.stopPropagation()}>
    <div class="modal-head">
      <h3>应用设置</h3>
      <button type="button" class="close-btn" aria-label="关闭设置" onclick={onClose}><X size={16} /></button>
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

      <div class="section-group">
        <div class="section-head-row">
          <div class="section-title">外观与字体</div>
          <button
            type="button"
            class="reset-typo-btn"
            disabled={isDefaultTypography}
            onclick={resetTypography}
          >
            <RotateCcw size={11} /> 恢复默认
          </button>
        </div>

        <div class="typo-card">
          <div class="slider-field">
            <div class="slider-header">
              <label for="ui-font-size">UI 字号</label>
              <span class="size-value">{typography.uiFontSize} px</span>
            </div>
            <div class="slider-control">
              <button
                type="button"
                class="step-btn"
                aria-label="减小 UI 字号"
                disabled={typography.uiFontSize <= UI_FONT_SIZE_MIN}
                onclick={() => updateTypography({ uiFontSize: typography.uiFontSize - 1 })}
              >
                −
              </button>
              <input
                id="ui-font-size"
                type="range"
                min={UI_FONT_SIZE_MIN}
                max={UI_FONT_SIZE_MAX}
                step="1"
                value={typography.uiFontSize}
                oninput={(e) =>
                  updateTypography({ uiFontSize: Number(e.currentTarget.value) })
                }
              />
              <button
                type="button"
                class="step-btn"
                aria-label="增大 UI 字号"
                disabled={typography.uiFontSize >= UI_FONT_SIZE_MAX}
                onclick={() => updateTypography({ uiFontSize: typography.uiFontSize + 1 })}
              >
                +
              </button>
            </div>
          </div>

          <div class="slider-field">
            <div class="slider-header">
              <label for="memo-font-size">笔记字号</label>
              <span class="size-value">{typography.memoFontSize} px</span>
            </div>
            <div class="slider-control">
              <button
                type="button"
                class="step-btn"
                aria-label="减小笔记字号"
                disabled={typography.memoFontSize <= MEMO_FONT_SIZE_MIN}
                onclick={() => updateTypography({ memoFontSize: typography.memoFontSize - 1 })}
              >
                −
              </button>
              <input
                id="memo-font-size"
                type="range"
                min={MEMO_FONT_SIZE_MIN}
                max={MEMO_FONT_SIZE_MAX}
                step="1"
                value={typography.memoFontSize}
                oninput={(e) =>
                  updateTypography({ memoFontSize: Number(e.currentTarget.value) })
                }
              />
              <button
                type="button"
                class="step-btn"
                aria-label="增大笔记字号"
                disabled={typography.memoFontSize >= MEMO_FONT_SIZE_MAX}
                onclick={() => updateTypography({ memoFontSize: typography.memoFontSize + 1 })}
              >
                +
              </button>
            </div>
          </div>

          <div class="field">
            <label for="memo-font-family">笔记字体</label>
            <select
              id="memo-font-family"
              value={typography.memoFontPreset}
              onchange={(e) =>
                updateTypography({
                  memoFontPreset: e.currentTarget.value as MemoFontPresetId,
                })
              }
            >
              {#each MEMO_FONT_PRESETS as preset (preset.id)}
                <option value={preset.id}>{preset.label}</option>
              {/each}
            </select>
          </div>

          {#if typography.memoFontPreset === "custom"}
            <div class="field">
              <label for="custom-memo-font">自定义系统字体名（多个字体可用英文逗号分隔）</label>
              <input
                id="custom-memo-font"
                type="text"
                value={typography.customMemoFont}
                placeholder="例如：LXGW WenKai, HarmonyOS Sans SC, Georgia"
                oninput={(e) => updateTypography({ customMemoFont: e.currentTarget.value })}
              />
            </div>
          {/if}

          <div class="field">
            <span class="field-label">内容列宽度</span>
            <div class="width-segmented" role="radiogroup" aria-label="内容列宽度">
              {#each CONTENT_WIDTH_PRESETS as opt (opt.id)}
                <button
                  type="button"
                  role="radio"
                  aria-checked={typography.contentWidth === opt.id}
                  class="width-opt-btn"
                  class:active={typography.contentWidth === opt.id}
                  title={opt.desc}
                  onclick={() => updateTypography({ contentWidth: opt.id as ContentWidthPresetId })}
                >
                  <span class="width-opt-label">{opt.label}</span>
                  <span class="width-opt-sub">{opt.id === "full" ? "100%" : opt.cssValue}</span>
                </button>
              {/each}
            </div>
          </div>

          <div
            class="typo-preview"
            style="font-family: {previewMemoFontFamily}; font-size: {typography.memoFontSize}px;"
          >
            记录此刻的灵感与思考，让零散想法逐渐生长。<span class="memo-tag-chip">#随笔/阅读</span> CoolDogFlomo 2026
          </div>
        </div>
      </div>

      <hr />

      <div class="section-group">
        <div class="section-title">云端同步（GCP Cloud Run + Google Drive）</div>

        <div class="toggle-row">
          <div class="toggle-meta">
            <span class="toggle-title">启用后台增量同步</span>
            <span class="toggle-desc">
              编辑后防抖 2 秒自动推送，切回窗口与每 5 分钟静默拉取；断网自动排队缓存
            </span>
          </div>
          <button
            type="button"
            class="switch"
            class:checked={syncEnabled}
            role="switch"
            aria-checked={syncEnabled}
            aria-label="启用后台增量同步"
            onclick={() => {
              syncEnabled = !syncEnabled;
              dirty = true;
            }}
          >
            <span class="switch-thumb"></span>
          </button>
        </div>

        <div class="field">
          <label for="sync-url">Cloud Run 服务地址</label>
          <input
            id="sync-url"
            type="url"
            bind:value={serverUrl}
            oninput={() => (dirty = true)}
            placeholder="https://cooldog-server-xxxx.run.app"
          />
        </div>

        <div class="field">
          <label for="sync-token">
            MASTER_API_TOKEN（存入系统凭据管理器）
            {#if hasSyncToken}
              <span class="token-badge"><KeyRound size={11} /> 已保存</span>
            {/if}
          </label>
          <div class="token-row">
            <input
              id="sync-token"
              type="password"
              bind:value={masterTokenInput}
              oninput={() => (dirty = true)}
              placeholder={hasSyncToken ? "留空保持已保存密钥，或输入新密钥覆盖" : "粘贴 256-bit MASTER_API_TOKEN"}
            />
            {#if hasSyncToken}
              <button type="button" class="btn-subtle-danger" onclick={handleClearToken}>
                清除密钥
              </button>
            {/if}
          </div>
        </div>

        <div class="field">
          <label for="sync-device">当前设备名称（用于冲突副本来源标记）</label>
          <input
            id="sync-device"
            type="text"
            bind:value={deviceName}
            oninput={() => (dirty = true)}
            placeholder="Windows Desktop"
          />
        </div>

        <div class="sync-actions-row">
          <button
            type="button"
            class="btn-secondary"
            disabled={testingSync || !serverUrl.trim()}
            onclick={handleTestConnection}
          >
            <Cloud size={13} /> {testingSync ? "测试中..." : "测试连接"}
          </button>
          <button
            type="button"
            class="btn-secondary"
            disabled={syncingNow || repullingCloud || !syncStatus.configured}
            onclick={handleSyncNow}
          >
            <RefreshCw size={13} /> {syncingNow ? "同步中..." : "立即同步"}
          </button>
          <button
            type="button"
            class="btn-secondary"
            title="重置拉取游标并从云端重新拉取全部卡片与语义向量（不重推本地数据）"
            disabled={syncingNow || repullingCloud || !syncStatus.configured}
            onclick={handleRepullCloud}
          >
            <RotateCcw size={13} /> {repullingCloud ? "拉取中..." : "重新拉取云端"}
          </button>
          {#if syncStatus.pending_count > 0}
            <span class="sync-meta-hint">待推送：{syncStatus.pending_count} 条</span>
          {/if}
        </div>

        {#if testSuccessMsg}
          <div class="ok-box"><CheckCircle2 size={13} /> {testSuccessMsg}</div>
        {/if}
      </div>

      <hr />

      <div class="field-row">
        <div class="field">
          <label for="review-count">每日回顾条数</label>
          <input
            id="review-count"
            type="number"
            min="1"
            max="50"
            bind:value={dailyCount}
            oninput={() => (dirty = true)}
          />
        </div>
        <div class="field">
          <label for="review-range">回顾时间范围</label>
          <select id="review-range" bind:value={range} onchange={() => (dirty = true)}>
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
        <input
          id="wl"
          type="text"
          bind:value={whitelistText}
          oninput={() => (dirty = true)}
          placeholder="例如：思考, 读书/笔记"
        />
      </div>

      <div class="field">
        <label for="bl">回顾标签黑名单（排除这些标签，逗号分隔）</label>
        <input
          id="bl"
          type="text"
          bind:value={blacklistText}
          oninput={() => (dirty = true)}
          placeholder="例如：订阅, 临时"
        />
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
    font-size: calc(15px * var(--ui-scale));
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

  .section-head-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .section-title {
    font-size: calc(12px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-muted);
    letter-spacing: 0.02em;
  }

  .reset-typo-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: none;
    background: transparent;
    padding: 2px 6px;
    border-radius: 5px;
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
    transition: background-color 0.12s ease, color 0.12s ease;
  }
  .reset-typo-btn:hover:not(:disabled) {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }
  .reset-typo-btn:disabled {
    opacity: 0.45;
    cursor: default;
  }

  .typo-card {
    display: flex;
    flex-direction: column;
    gap: 12px;
    padding: 12px;
    border-radius: 10px;
    background: #f9fafb;
    border: 1px solid var(--border-light);
  }

  .slider-field {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .slider-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .slider-header label {
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-secondary);
  }

  .size-value {
    font-size: calc(12px * var(--ui-scale));
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    color: var(--accent-deep);
    background: var(--accent-soft);
    padding: 1px 7px;
    border-radius: 99px;
  }

  .slider-control {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .slider-control input[type="range"] {
    flex: 1;
    accent-color: var(--accent);
    cursor: pointer;
    margin: 0;
  }

  .step-btn {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    font-size: calc(14px * var(--ui-scale));
    line-height: 1;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    padding: 0;
  }
  .step-btn:hover:not(:disabled) {
    border-color: var(--accent);
    color: var(--accent-deep);
  }
  .step-btn:disabled {
    opacity: 0.4;
    cursor: default;
  }

  .typo-preview {
    padding: 10px 12px;
    border-radius: 8px;
    background: #fff;
    border: 1px solid var(--border-card);
    color: var(--text-primary);
    line-height: 1.7;
    word-break: break-word;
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
    font-size: calc(13.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-primary);
    line-height: 1.35;
  }

  .toggle-desc {
    font-size: calc(11.5px * var(--ui-scale));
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
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 500;
    color: var(--text-secondary);
  }

  .field input,
  .field select {
    border: 1px solid var(--border-light);
    border-radius: 7px;
    padding: 7px 10px;
    font-size: calc(13px * var(--ui-scale));
    outline: none;
    background: #fff;
  }
  .field input:focus,
  .field select:focus {
    border-color: var(--accent);
  }

  .field-label {
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-secondary);
    font-weight: 500;
  }

  .width-segmented {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 6px;
  }

  .width-opt-btn {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 1px;
    padding: 7px 8px;
    border-radius: 8px;
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    transition: border-color 0.14s ease, background-color 0.14s ease, color 0.14s ease;
  }
  .width-opt-btn:hover {
    border-color: #cfd5dc;
    color: var(--text-primary);
  }
  .width-opt-btn.active {
    border-color: var(--accent);
    background: var(--accent-soft);
    color: var(--accent-deep);
  }

  .width-opt-label {
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 600;
    line-height: 1.3;
  }

  .width-opt-sub {
    font-size: calc(11px * var(--ui-scale));
    opacity: 0.78;
    font-variant-numeric: tabular-nums;
  }

  .field-row {
    display: flex;
    gap: 10px;
  }

  .err-box {
    background: var(--danger-soft);
    color: var(--danger);
    padding: 8px 10px;
    border-radius: 7px;
    font-size: calc(12.5px * var(--ui-scale));
  }

  .ok-box {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    background: #e6f6ee;
    color: #16794c;
    padding: 7px 10px;
    border-radius: 7px;
    font-size: calc(12.5px * var(--ui-scale));
  }

  .token-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    margin-left: 6px;
    padding: 1px 6px;
    border-radius: 99px;
    background: #e6f6ee;
    color: #16794c;
    font-size: calc(11px * var(--ui-scale));
    font-weight: 500;
  }

  .token-row {
    display: flex;
    gap: 8px;
  }
  .token-row input {
    flex: 1;
    min-width: 0;
  }

  .btn-subtle-danger {
    border: 1px solid #fecaca;
    background: #fff5f5;
    color: #b91c1c;
    border-radius: 7px;
    padding: 0 10px;
    font-size: calc(12px * var(--ui-scale));
    white-space: nowrap;
  }
  .btn-subtle-danger:hover {
    background: #fee2e2;
  }

  .sync-actions-row {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
  }
  .sync-actions-row .btn-secondary {
    display: inline-flex;
    align-items: center;
    gap: 5px;
  }
  .sync-meta-hint {
    margin-left: auto;
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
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
    font-size: calc(13px * var(--ui-scale));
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
    font-size: calc(13px * var(--ui-scale));
  }
  .btn-primary:hover:not(:disabled) {
    background: var(--accent-strong);
  }
</style>
