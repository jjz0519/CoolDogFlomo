export type MemoFontPresetId =
  | "system"
  | "yahei"
  | "pingfang"
  | "serif"
  | "kaiti"
  | "fangsong"
  | "mono"
  | "custom";

export interface MemoFontPresetOption {
  id: MemoFontPresetId;
  label: string;
  stack: string;
}

export type ContentWidthPresetId = "reading" | "wide" | "full";

export interface ContentWidthOption {
  id: ContentWidthPresetId;
  label: string;
  desc: string;
  cssValue: string;
}

export interface TypographyPrefs {
  uiFontSize: number;
  memoFontSize: number;
  memoFontPreset: MemoFontPresetId;
  customMemoFont: string;
  contentWidth: ContentWidthPresetId;
}

export const UI_FONT_SIZE_MIN = 12;
export const UI_FONT_SIZE_MAX = 18;
export const UI_FONT_SIZE_DEFAULT = 14;

export const MEMO_FONT_SIZE_MIN = 12;
export const MEMO_FONT_SIZE_MAX = 22;
export const MEMO_FONT_SIZE_DEFAULT = 14;

const STORAGE_KEY = "cooldog.typography";

export const DEFAULT_TYPOGRAPHY_PREFS: TypographyPrefs = {
  uiFontSize: UI_FONT_SIZE_DEFAULT,
  memoFontSize: MEMO_FONT_SIZE_DEFAULT,
  memoFontPreset: "system",
  customMemoFont: "",
  contentWidth: "reading",
};

export const CONTENT_WIDTH_PRESETS: readonly ContentWidthOption[] = [
  {
    id: "reading",
    label: "舒适阅读",
    desc: "780px 居中，适合长文浏览与写作",
    cssValue: "780px",
  },
  {
    id: "wide",
    label: "宽屏",
    desc: "1060px 居中，兼顾宽表格与代码块",
    cssValue: "1060px",
  },
  {
    id: "full",
    label: "铺满窗口",
    desc: "占满右侧全部工作区宽度",
    cssValue: "100%",
  },
] as const;

export const MEMO_FONT_PRESETS: readonly MemoFontPresetOption[] = [
  {
    id: "system",
    label: "系统默认（无衬线）",
    stack: "var(--font-sans)",
  },
  {
    id: "yahei",
    label: "微软雅黑",
    stack: '"Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", sans-serif',
  },
  {
    id: "pingfang",
    label: "思源黑体 / 苹方",
    stack: '"PingFang SC", "Source Han Sans SC", "Noto Sans SC", "Microsoft YaHei UI", sans-serif',
  },
  {
    id: "serif",
    label: "宋体 / 衬线阅读体",
    stack: '"Source Han Serif SC", "Noto Serif SC", "Songti SC", "SimSun", "STSong", Georgia, serif',
  },
  {
    id: "kaiti",
    label: "楷体 / 霞鹜文楷",
    stack: '"LXGW WenKai", "LXGW WenKai Screen", "Kaiti SC", "KaiTi", "STKaiti", "BiauKai", Georgia, serif',
  },
  {
    id: "fangsong",
    label: "仿宋",
    stack: '"FangSong", "STFangsong", "SimSun", Georgia, serif',
  },
  {
    id: "mono",
    label: "等宽字体",
    stack: '"JetBrains Mono", "Cascadia Code", Consolas, "Sarasa Mono SC", "Microsoft YaHei UI", monospace',
  },
  {
    id: "custom",
    label: "自定义字体...",
    stack: "var(--font-sans)",
  },
] as const;

const GENERIC_FAMILIES = new Set([
  "serif",
  "sans-serif",
  "monospace",
  "cursive",
  "fantasy",
  "system-ui",
  "ui-sans-serif",
  "ui-serif",
  "ui-monospace",
  "ui-rounded",
]);

function clampInt(val: unknown, min: number, max: number, fallback: number): number {
  const num = typeof val === "number" ? val : Number(val);
  if (!Number.isFinite(num)) return fallback;
  return Math.round(Math.max(min, Math.min(max, num)));
}

function isValidPresetId(val: unknown): val is MemoFontPresetId {
  return typeof val === "string" && MEMO_FONT_PRESETS.some((p) => p.id === val);
}

function isValidContentWidth(val: unknown): val is ContentWidthPresetId {
  return typeof val === "string" && CONTENT_WIDTH_PRESETS.some((p) => p.id === val);
}

export function resolveContentMaxWidth(preset: ContentWidthPresetId): string {
  return CONTENT_WIDTH_PRESETS.find((p) => p.id === preset)?.cssValue ?? "780px";
}

/**
 * Sanitize a user-supplied font family list (e.g. `LXGW WenKai, MiSans`) into a safe CSS
 * `font-family` value with `var(--font-sans)` fallback.
 */
export function buildCustomFontStack(raw: string): string {
  const parts = raw
    .split(",")
    .map((segment) =>
      segment
        .replace(/[\u0000-\u001f\u007f"'\\;{}()]/g, "")
        .replace(/\s+/g, " ")
        .trim()
    )
    .filter(Boolean)
    .slice(0, 6);

  if (parts.length === 0) {
    return "var(--font-sans)";
  }

  const formatted = parts.map((name) =>
    GENERIC_FAMILIES.has(name.toLowerCase()) ? name.toLowerCase() : `"${name}"`
  );
  return `${formatted.join(", ")}, var(--font-sans)`;
}

export function resolveMemoFontFamily(
  preset: MemoFontPresetId,
  customMemoFont: string
): string {
  if (preset === "custom") {
    return buildCustomFontStack(customMemoFont);
  }
  return MEMO_FONT_PRESETS.find((p) => p.id === preset)?.stack ?? "var(--font-sans)";
}

export function normalizeTypographyPrefs(input: Partial<TypographyPrefs> | null | undefined): TypographyPrefs {
  if (!input || typeof input !== "object") {
    return { ...DEFAULT_TYPOGRAPHY_PREFS };
  }
  return {
    uiFontSize: clampInt(input.uiFontSize, UI_FONT_SIZE_MIN, UI_FONT_SIZE_MAX, UI_FONT_SIZE_DEFAULT),
    memoFontSize: clampInt(
      input.memoFontSize,
      MEMO_FONT_SIZE_MIN,
      MEMO_FONT_SIZE_MAX,
      MEMO_FONT_SIZE_DEFAULT
    ),
    memoFontPreset: isValidPresetId(input.memoFontPreset)
      ? input.memoFontPreset
      : DEFAULT_TYPOGRAPHY_PREFS.memoFontPreset,
    customMemoFont: typeof input.customMemoFont === "string" ? input.customMemoFont.slice(0, 120) : "",
    contentWidth: isValidContentWidth(input.contentWidth)
      ? input.contentWidth
      : DEFAULT_TYPOGRAPHY_PREFS.contentWidth,
  };
}

export function isDefaultTypographyPrefs(prefs: TypographyPrefs): boolean {
  return (
    prefs.uiFontSize === DEFAULT_TYPOGRAPHY_PREFS.uiFontSize &&
    prefs.memoFontSize === DEFAULT_TYPOGRAPHY_PREFS.memoFontSize &&
    prefs.memoFontPreset === DEFAULT_TYPOGRAPHY_PREFS.memoFontPreset &&
    prefs.customMemoFont.trim() === "" &&
    prefs.contentWidth === DEFAULT_TYPOGRAPHY_PREFS.contentWidth
  );
}

export function loadTypographyPrefs(): TypographyPrefs {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (!raw) return { ...DEFAULT_TYPOGRAPHY_PREFS };
    return normalizeTypographyPrefs(JSON.parse(raw) as Partial<TypographyPrefs>);
  } catch {
    return { ...DEFAULT_TYPOGRAPHY_PREFS };
  }
}

export function saveTypographyPrefs(prefs: TypographyPrefs): TypographyPrefs {
  const normalized = normalizeTypographyPrefs(prefs);
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(normalized));
  } catch {
    // ignore storage quota / private mode failures
  }
  return normalized;
}

export function applyTypographyPrefs(prefs: TypographyPrefs): void {
  if (typeof document === "undefined") return;
  const normalized = normalizeTypographyPrefs(prefs);
  const root = document.documentElement;
  const uiScale = normalized.uiFontSize / UI_FONT_SIZE_DEFAULT;
  root.style.setProperty("--ui-font-size", `${normalized.uiFontSize}px`);
  root.style.setProperty("--ui-scale", uiScale.toFixed(4));
  root.style.setProperty("--memo-font-size", `${normalized.memoFontSize}px`);
  root.style.setProperty(
    "--memo-font-family",
    resolveMemoFontFamily(normalized.memoFontPreset, normalized.customMemoFont)
  );
  root.style.setProperty(
    "--content-max-width",
    resolveContentMaxWidth(normalized.contentWidth)
  );
}
