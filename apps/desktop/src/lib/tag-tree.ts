import type { TagTreeNode } from "./api";

export const EXPANDED_TAGS_STORAGE_KEY = "cooldog.expandedTags";

type StorageReader = Pick<Storage, "getItem">;
type StorageWriter = Pick<Storage, "setItem">;

function getDefaultStorage(): Storage | undefined {
  return typeof localStorage !== "undefined" ? localStorage : undefined;
}

/**
 * Loads the locally persisted list of expanded sidebar tag paths.
 * Returns an empty array by default so all tags start collapsed.
 */
export function loadExpandedTagPaths(storage: StorageReader | null | undefined = getDefaultStorage()): string[] {
  if (!storage) return [];
  try {
    const raw = storage.getItem(EXPANDED_TAGS_STORAGE_KEY);
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    const unique = new Set<string>();
    for (const item of parsed) {
      if (typeof item === "string") {
        const normalized = item.trim();
        if (normalized) unique.add(normalized);
      }
    }
    return [...unique];
  } catch {
    return [];
  }
}

/**
 * Persists the currently expanded sidebar tag paths to localStorage.
 */
export function saveExpandedTagPaths(
  paths: readonly string[],
  storage: StorageWriter | null | undefined = getDefaultStorage()
): void {
  if (!storage) return;
  try {
    const unique = Array.from(new Set(paths.map((p) => p.trim()).filter(Boolean)));
    storage.setItem(EXPANDED_TAGS_STORAGE_KEY, JSON.stringify(unique));
  } catch {
    // ignore storage errors
  }
}

/**
 * Toggles a single tag path in the expanded list while preserving other paths.
 */
export function toggleExpandedTagPath(paths: readonly string[], targetPath: string): string[] {
  const normalized = targetPath.trim();
  if (!normalized) return [...paths];
  const next = new Set(paths);
  if (next.has(normalized)) {
    next.delete(normalized);
  } else {
    next.add(normalized);
  }
  return [...next];
}

/**
 * Updates expanded tag paths when a tag (and its sub-tags) is renamed.
 */
export function remapExpandedTagPaths(
  paths: readonly string[],
  oldPath: string,
  newPath: string
): string[] {
  const oldNorm = oldPath.trim();
  const newNorm = newPath.trim();
  if (!oldNorm || !newNorm || oldNorm === newNorm) return [...paths];
  const next = new Set<string>();
  for (const path of paths) {
    if (path === oldNorm) {
      next.add(newNorm);
    } else if (path.startsWith(`${oldNorm}/`)) {
      next.add(`${newNorm}${path.slice(oldNorm.length)}`);
    } else {
      next.add(path);
    }
  }
  return [...next];
}

/**
 * Recursively filters a tag tree by case-insensitive substring match against
 * each node's `full_path` (which includes its own `name`), preserving parent
 * branches that contain matching descendants.
 */
export function filterTagTree(nodes: TagTreeNode[], rawQuery: string): TagTreeNode[] {
  const query = rawQuery.trim().replace(/^#+/, "").toLowerCase();
  if (!query) return nodes;

  const filterNodes = (list: TagTreeNode[]): TagTreeNode[] => {
    const out: TagTreeNode[] = [];
    for (const node of list) {
      const selfMatched = node.full_path.toLowerCase().includes(query);
      const filteredChildren = filterNodes(node.children);
      if (selfMatched || filteredChildren.length > 0) {
        out.push({
          ...node,
          children: selfMatched ? node.children : filteredChildren,
        });
      }
    }
    return out;
  };

  return filterNodes(nodes);
}

/**
 * Finds the best first matching tag node in a filtered tree for Enter-to-select:
 * prefers an exact `full_path` or `name` match, otherwise the first node whose
 * `full_path` directly matches the query (skipping non-matching ancestors).
 */
export function findFirstMatchedTag(nodes: TagTreeNode[], rawQuery: string): TagTreeNode | null {
  const query = rawQuery.trim().replace(/^#+/, "").toLowerCase();
  if (!query) return null;

  let firstDirectMatch: TagTreeNode | null = null;
  let exactNameMatch: TagTreeNode | null = null;

  const walk = (list: TagTreeNode[]): TagTreeNode | null => {
    for (const node of list) {
      const fullLower = node.full_path.toLowerCase();
      const nameLower = node.name.toLowerCase();
      if (fullLower === query) {
        return node;
      }
      if (!exactNameMatch && nameLower === query) {
        exactNameMatch = node;
      }
      if (!firstDirectMatch && fullLower.includes(query)) {
        firstDirectMatch = node;
      }
      const childHit = walk(node.children);
      if (childHit) return childHit;
    }
    return null;
  };

  return walk(nodes) ?? exactNameMatch ?? firstDirectMatch;
}
