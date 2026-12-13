import type { TagTreeNode } from "./api";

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
