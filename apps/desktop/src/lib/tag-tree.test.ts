import { describe, expect, it } from "vitest";
import type { TagTreeNode } from "./api";
import {
  EXPANDED_TAGS_STORAGE_KEY,
  filterTagTree,
  findFirstMatchedTag,
  loadExpandedTagPaths,
  remapExpandedTagPaths,
  saveExpandedTagPaths,
  toggleExpandedTagPath,
} from "./tag-tree";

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

function createMemoryStorage(initial: Record<string, string> = {}) {
  const store = new Map<string, string>(Object.entries(initial));
  return {
    getItem: (key: string) => store.get(key) ?? null,
    setItem: (key: string, value: string) => {
      store.set(key, value);
    },
  };
}

describe("expanded tag persistence", () => {
  it("defaults to all collapsed (empty list) when nothing is saved", () => {
    const storage = createMemoryStorage();
    expect(loadExpandedTagPaths(storage)).toEqual([]);
  });

  it("saves and restores expanded tag paths across sessions", () => {
    const storage = createMemoryStorage();
    saveExpandedTagPaths(["学习", "学习/Rust", "学习", "  "], storage);
    expect(loadExpandedTagPaths(storage)).toEqual(["学习", "学习/Rust"]);
  });

  it("handles invalid or corrupted storage values gracefully", () => {
    const badJson = createMemoryStorage({ [EXPANDED_TAGS_STORAGE_KEY]: "{not-json" });
    expect(loadExpandedTagPaths(badJson)).toEqual([]);

    const nonArray = createMemoryStorage({ [EXPANDED_TAGS_STORAGE_KEY]: JSON.stringify({ a: true }) });
    expect(loadExpandedTagPaths(nonArray)).toEqual([]);

    const mixed = createMemoryStorage({
      [EXPANDED_TAGS_STORAGE_KEY]: JSON.stringify(["学习", 123, "", null, "生活/读书", "学习"]),
    });
    expect(loadExpandedTagPaths(mixed)).toEqual(["学习", "生活/读书"]);
  });

  it("toggles individual tag paths without losing child expanded states", () => {
    const openedParent = toggleExpandedTagPath([], "学习");
    expect(openedParent).toEqual(["学习"]);

    const openedChild = toggleExpandedTagPath(openedParent, "学习/Rust");
    expect(openedChild).toEqual(["学习", "学习/Rust"]);

    const collapsedParent = toggleExpandedTagPath(openedChild, "学习");
    expect(collapsedParent).toEqual(["学习/Rust"]);

    const reopenedParent = toggleExpandedTagPath(collapsedParent, "学习");
    expect(reopenedParent).toEqual(["学习/Rust", "学习"]);
  });

  it("remaps renamed tag paths and their descendant paths", () => {
    expect(
      remapExpandedTagPaths(["学习", "学习/Rust", "学习/Rust/异步", "生活", "学习法"], "学习", "笔记")
    ).toEqual(["笔记", "笔记/Rust", "笔记/Rust/异步", "生活", "学习法"]);
  });
});
