import { describe, expect, it } from "vitest";
import { formatBucketDate } from "./api";

describe("formatBucketDate", () => {
  it("buckets UTC timestamps in Pacific/Auckland across NZST and NZDT", () => {
    // 2025-07-10T11:30:00Z is 2025-07-10 23:30 NZST (UTC+12)
    expect(formatBucketDate("2025-07-10T11:30:00Z")).toBe("2025-07-10");
    // 2025-07-10T12:30:00Z is 2025-07-11 00:30 NZST (UTC+12)
    expect(formatBucketDate("2025-07-10T12:30:00Z")).toBe("2025-07-11");
    // 2025-12-20T11:30:00Z is 2025-12-21 00:30 NZDT (UTC+13)
    expect(formatBucketDate("2025-12-20T11:30:00Z")).toBe("2025-12-21");
  });

  it("returns null for empty or invalid timestamps", () => {
    expect(formatBucketDate(null)).toBeNull();
    expect(formatBucketDate(undefined)).toBeNull();
    expect(formatBucketDate("")).toBeNull();
    expect(formatBucketDate("not-a-timestamp")).toBeNull();
  });
});
