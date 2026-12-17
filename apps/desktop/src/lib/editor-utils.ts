import type { Attachment, MemoSource } from "./api";

export interface EditorSnapshot {
  content: string;
  attachments: Attachment[];
  addedAttachmentIds: string[];
  removedAttachmentIds: string[];
  source: MemoSource;
  sourceMode: boolean;
}

export interface StoredDraft {
  content: string;
  attachmentIds: string[];
  removedAttachmentIds?: string[];
  source?: MemoSource;
  updatedAt?: number;
}

export function isValidMemoSource(v: unknown): v is MemoSource {
  return v === "manual" || v === "excerpt" || v === "ai" || v === "api";
}

export function editDraftStorageKey(memoId: string): string {
  return `cooldog.editDraft.${memoId}`;
}

export function loadDraftFromStorage(draftKey: string): StoredDraft | null {
  if (!draftKey) return null;
  try {
    const raw = localStorage.getItem(draftKey);
    if (!raw) return null;
    const parsed = JSON.parse(raw) as Partial<StoredDraft> | string;
    if (typeof parsed === "string") {
      return { content: parsed, attachmentIds: [] };
    }
    if (parsed && typeof parsed === "object") {
      const content = typeof parsed.content === "string" ? parsed.content : "";
      const attachmentIds = Array.isArray(parsed.attachmentIds)
        ? parsed.attachmentIds.filter(
            (id): id is string => typeof id === "string" && id.length > 0
          )
        : [];
      const removedAttachmentIds = Array.isArray(parsed.removedAttachmentIds)
        ? parsed.removedAttachmentIds.filter(
            (id): id is string => typeof id === "string" && id.length > 0
          )
        : [];
      const source = isValidMemoSource(parsed.source) ? parsed.source : "manual";
      const updatedAt = typeof parsed.updatedAt === "number" ? parsed.updatedAt : undefined;
      return { content, attachmentIds, removedAttachmentIds, source, updatedAt };
    }
  } catch {
    try {
      const raw = localStorage.getItem(draftKey);
      if (raw && raw.trim().length > 0) {
        return { content: raw, attachmentIds: [] };
      }
    } catch {
      // ignore
    }
  }
  return null;
}

export function removeDraftFromStorage(draftKey: string): void {
  if (!draftKey) return;
  try {
    localStorage.removeItem(draftKey);
  } catch {
    // ignore
  }
}

/**
 * Count meaningful non-whitespace characters for display (e.g. `约 1,280 字`),
 * replacing `@memo:<ULID>` references with a concise placeholder so raw IDs do not inflate length.
 */
export function countMemoCharacters(markdown: string): number {
  if (!markdown) return 0;
  const cleaned = markdown
    .replace(/@memo:[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26}/g, "引")
    .replace(/\s+/g, "");
  return Array.from(cleaned).length;
}
