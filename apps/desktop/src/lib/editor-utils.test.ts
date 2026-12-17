import { describe, expect, it } from "vitest";
import {
  countMemoCharacters,
  editDraftStorageKey,
  isValidMemoSource,
} from "./editor-utils";

describe("editor-utils", () => {
  it("counts meaningful non-whitespace characters without inflating @memo ULIDs", () => {
    expect(countMemoCharacters("")).toBe(0);
    expect(countMemoCharacters("   \n\t  ")).toBe(0);
    expect(countMemoCharacters("你好 世界\nabc")).toBe(7);
    expect(
      countMemoCharacters("参考 @memo:01ARZ3NDEKTSV4RRFFQ69G5FAV 结论")
    ).toBe(5);
  });

  it("formats edit draft keys and validates memo sources", () => {
    expect(editDraftStorageKey("01ARZ3NDEKTSV4RRFFQ69G5FAV")).toBe(
      "cooldog.editDraft.01ARZ3NDEKTSV4RRFFQ69G5FAV"
    );
    expect(isValidMemoSource("manual")).toBe(true);
    expect(isValidMemoSource("excerpt")).toBe(true);
    expect(isValidMemoSource("ai")).toBe(true);
    expect(isValidMemoSource("api")).toBe(true);
    expect(isValidMemoSource("other")).toBe(false);
    expect(isValidMemoSource(null)).toBe(false);
  });
});
