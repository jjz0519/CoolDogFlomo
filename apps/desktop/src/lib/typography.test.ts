import { describe, expect, it } from "vitest";
import {
  buildCustomFontStack,
  DEFAULT_TYPOGRAPHY_PREFS,
  isDefaultTypographyPrefs,
  MEMO_FONT_SIZE_MAX,
  MEMO_FONT_SIZE_MIN,
  normalizeTypographyPrefs,
  resolveContentMaxWidth,
  resolveMemoFontFamily,
  UI_FONT_SIZE_MAX,
  UI_FONT_SIZE_MIN,
} from "./typography";

describe("typography preferences", () => {
  it("clamps UI and memo font sizes and falls back on invalid presets", () => {
    const normalized = normalizeTypographyPrefs({
      uiFontSize: 99,
      memoFontSize: 4,
      memoFontPreset: "nonexistent" as never,
      customMemoFont: "LXGW WenKai",
      contentWidth: "invalid" as never,
    });

    expect(normalized.uiFontSize).toBe(UI_FONT_SIZE_MAX);
    expect(normalized.memoFontSize).toBe(MEMO_FONT_SIZE_MIN);
    expect(normalized.memoFontPreset).toBe("system");
    expect(normalized.customMemoFont).toBe("LXGW WenKai");
    expect(normalized.contentWidth).toBe("reading");

    const lowUi = normalizeTypographyPrefs({ uiFontSize: 2, memoFontSize: 40 });
    expect(lowUi.uiFontSize).toBe(UI_FONT_SIZE_MIN);
    expect(lowUi.memoFontSize).toBe(MEMO_FONT_SIZE_MAX);
  });

  it("sanitizes custom font names and preserves generic keywords", () => {
    expect(buildCustomFontStack('LXGW WenKai, "MiSans"; color: red, serif')).toBe(
      '"LXGW WenKai", "MiSans color: red", serif, var(--font-sans)'
    );
    expect(buildCustomFontStack("   ")).toBe("var(--font-sans)");
    expect(resolveMemoFontFamily("custom", "HarmonyOS Sans SC")).toBe(
      '"HarmonyOS Sans SC", var(--font-sans)'
    );
    expect(resolveMemoFontFamily("kaiti", "")).toContain("LXGW WenKai");
    expect(resolveMemoFontFamily("system", "")).toBe("var(--font-sans)");
  });

  it("resolves reading width presets and detects default preferences accurately", () => {
    expect(resolveContentMaxWidth("reading")).toBe("780px");
    expect(resolveContentMaxWidth("wide")).toBe("1060px");
    expect(resolveContentMaxWidth("full")).toBe("100%");

    expect(isDefaultTypographyPrefs(DEFAULT_TYPOGRAPHY_PREFS)).toBe(true);
    expect(
      isDefaultTypographyPrefs({ ...DEFAULT_TYPOGRAPHY_PREFS, uiFontSize: 15 })
    ).toBe(false);
    expect(
      isDefaultTypographyPrefs({ ...DEFAULT_TYPOGRAPHY_PREFS, memoFontPreset: "serif" })
    ).toBe(false);
    expect(
      isDefaultTypographyPrefs({ ...DEFAULT_TYPOGRAPHY_PREFS, contentWidth: "full" })
    ).toBe(false);
  });
});
