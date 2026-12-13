import { describe, expect, it } from "vitest";
import type { TagTreeNode } from "./api";
import { filterTagTree, findFirstMatchedTag } from "./tag-tree";

const SAMPLE_TREE: TagTreeNode[] = [
  {
    name: "学习",
    full_path: "学习",
    count: 5,
    is_pinned: true,
    children: [
      {
        name: "Rust",
        full_path: "学习/Rust",
        count: 3,
        is_pinned: false,
        children: [
          {
            name: "异步",
            full_path: "学习/Rust/异步",
            count: 2,
            is_pinned: false,
            children: [],
          },
        ],
      },
      {
        name: "Svelte",
        full_path: "学习/Svelte",
        count: 2,
        is_pinned: false,
        children: [],
      },
    ],
  },
  {
    name: "生活",
    full_path: "生活",
    count: 4,
    is_pinned: false,
    children: [
      {
        name: "读书",
        full_path: "生活/读书",
        count: 4,
        is_pinned: false,
        children: [],
      },
    ],
  },
];

describe("filterTagTree", () => {
  it("returns original nodes when query is empty", () => {
    expect(filterTagTree(SAMPLE_TREE, "")).toBe(SAMPLE_TREE);
    expect(filterTagTree(SAMPLE_TREE, "   ")).toBe(SAMPLE_TREE);
  });

  it("matches nested child tags case-insensitively and preserves ancestor chain", () => {
    const filtered = filterTagTree(SAMPLE_TREE, "rust");
    expect(filtered).toHaveLength(1);
    expect(filtered[0].full_path).toBe("学习");
    expect(filtered[0].children).toHaveLength(1);
    expect(filtered[0].children[0].full_path).toBe("学习/Rust");
    // Descendants under the matched node are kept intact
    expect(filtered[0].children[0].children[0].full_path).toBe("学习/Rust/异步");
  });

  it("strips leading hash prefix in search query", () => {
    const filtered = filterTagTree(SAMPLE_TREE, "#读书");
    expect(filtered).toHaveLength(1);
    expect(filtered[0].full_path).toBe("生活");
    expect(filtered[0].children.map((c) => c.full_path)).toEqual(["生活/读书"]);
  });

  it("returns empty list when no tag matches", () => {
    expect(filterTagTree(SAMPLE_TREE, "不存在")).toEqual([]);
  });
});

describe("findFirstMatchedTag", () => {
  it("skips non-matching ancestor and returns matching child", () => {
    const filtered = filterTagTree(SAMPLE_TREE, "svelte");
    const hit = findFirstMatchedTag(filtered, "svelte");
    expect(hit?.full_path).toBe("学习/Svelte");
  });

  it("prefers exact full_path match over broader matches", () => {
    const filtered = filterTagTree(SAMPLE_TREE, "学习/rust");
    const hit = findFirstMatchedTag(filtered, "学习/rust");
    expect(hit?.full_path).toBe("学习/Rust");
  });
});
