<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { Editor } from "@tiptap/core";
  import StarterKit from "@tiptap/starter-kit";
  import Highlight from "@tiptap/extension-highlight";
  import Link from "@tiptap/extension-link";
  import Placeholder from "@tiptap/extension-placeholder";
  import Table from "@tiptap/extension-table";
  import TableRow from "@tiptap/extension-table-row";
  import {
    Hash,
    Image as ImageIcon,
    Bold,
    Italic,
    Strikethrough,
    Highlighter,
    Code,
    List,
    ListOrdered,
    Table as TableIcon,
    AtSign,
    FileCode2,
    Send,
    X,
    ArrowUpToLine,
    ArrowDownToLine,
    ArrowLeftToLine,
    ArrowRightToLine,
    Trash2,
    Rows3,
    Columns3,
    CornerDownLeft,
    Quote,
    ChevronDown,
    Check,
  } from "lucide-svelte";

  import {
    api,
    attachmentMediaUrl,
    formatMemoTimestamp,
    type Attachment,
    type MemoDetail,
    type MemoSource,
    type MemoSummary,
  } from "../lib/api";
  import {
    isSafeUrl,
    markdownToTiptapDoc,
    tiptapDocToMarkdown,
    type MemoRefMeta,
  } from "../lib/markdown";
  import { parseContent } from "../lib/syntax";
  import {
    MemoRefNode,
    SingleLineTableCell,
    SingleLineTableHeader,
    SyntaxHighlightExtension,
    TableSingleLineGuard,
    TrailingParagraphExtension,
  } from "../lib/tiptap-extensions";

  interface Props {
    initialContent?: string;
    initialAttachments?: Attachment[];
    initialReferences?: MemoSummary[];
    initialSource?: MemoSource;
    draftKey?: string;
    placeholder?: string;
    submitLabel?: string;
    showCancel?: boolean;
    compact?: boolean;
    timezone?: string;
    onSubmit: (payload: {
      content: string;
      addedAttachmentIds: string[];
      removedAttachmentIds: string[];
      source: MemoSource;
    }) => Promise<void> | void;
    onCancel?: () => void;
    onToast?: (msg: string) => void;
  }

  let {
    initialContent = "",
    initialAttachments = [],
    initialReferences = [],
    initialSource = "manual",
    draftKey = undefined,
    placeholder = "现在的想法是...",
    submitLabel = "发送",
    showCancel = false,
    compact = false,
    timezone = undefined,
    onSubmit,
    onCancel,
    onToast,
  }: Props = $props();

  const MEMO_SOURCE_OPTIONS: { value: MemoSource; label: string; shortLabel: string }[] = [
    { value: "manual", label: "手动创建", shortLabel: "手动" },
    { value: "excerpt", label: "摘录", shortLabel: "摘录" },
    { value: "ai", label: "AI", shortLabel: "AI" },
    { value: "api", label: "API", shortLabel: "API" },
  ];

  function isValidMemoSource(v: unknown): v is MemoSource {
    return v === "manual" || v === "excerpt" || v === "ai" || v === "api";
  }

  let editorEl = $state<HTMLDivElement | null>(null);
  let editor = $state<Editor | null>(null);
  let sourceMode = $state(false);
  let rawMarkdown = $state("");
  let memoSource = $state<MemoSource>("manual");
  let sourceMenuOpen = $state(false);
  let isSubmitting = $state(false);
  let isDragOver = $state(false);
  let showFormatBar = $state(false);
  let isInTable = $state(false);

  // Resizable editor height state (~30% of the 780px initial window height by default)
  const DEFAULT_EDITOR_HEIGHT = 234;
  const COMPACT_EDITOR_HEIGHT = 88;
  const MIN_EDITOR_HEIGHT = 80;
  const MAX_EDITOR_HEIGHT = 720;

  let customHeight = $state<number | null>(null);
  let editorHeight = $derived(
    customHeight ?? (compact ? COMPACT_EDITOR_HEIGHT : DEFAULT_EDITOR_HEIGHT)
  );
  let isResizing = $state(false);
  let resizeStartY = 0;
  let resizeStartHeight = DEFAULT_EDITOR_HEIGHT;

  // Active formatting flags
  let activeBold = $state(false);
  let activeItalic = $state(false);
  let activeStrike = $state(false);
  let activeHighlight = $state(false);
  let activeCode = $state(false);
  let activeBullet = $state(false);
  let activeOrdered = $state(false);

  // Attachments state
  let attachments = $state<Attachment[]>([]);
  let initialAttachmentIdSet = new Set<string>();
  let addedAttachmentIds = $state<string[]>([]);
  let removedAttachmentIds = $state<string[]>([]);
  let thumbFallbacks = $state<Record<string, string>>({});

  // Autocomplete popup state (`#` tags or `@` memo refs)
  type PopupKind = "tag" | "ref" | null;
  let popupKind = $state<PopupKind>(null);
  let popupQuery = $state("");
  let popupTriggerRange = $state<{ from: number; to: number } | null>(null);
  let tagSuggestions = $state<string[]>([]);
  let refSuggestions = $state<MemoDetail[]>([]);
  let popupIndex = $state(0);
  let popupPos = $state<{ top: number; left: number }>({ top: 44, left: 16 });
  let containerEl = $state<HTMLDivElement | null>(null);
  const refMetaCache = new Map<string, MemoRefMeta>();
  let autocompleteTimer: ReturnType<typeof setTimeout> | null = null;
  let autocompleteSeq = 0;
  let draftTimer: ReturnType<typeof setTimeout> | null = null;
  let isComponentDestroyed = false;

  interface StoredDraft {
    content: string;
    attachmentIds: string[];
    source?: MemoSource;
  }

  let currentSourceMeta = $derived(
    MEMO_SOURCE_OPTIONS.find((o) => o.value === memoSource) ?? MEMO_SOURCE_OPTIONS[0]
  );

  function selectMemoSource(next: MemoSource) {
    memoSource = next;
    sourceMenuOpen = false;
    scheduleSaveDraft();
  }

  function loadStoredDraft(): StoredDraft | null {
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
          ? parsed.attachmentIds.filter((id): id is string => typeof id === "string" && id.length > 0)
          : [];
        const source = isValidMemoSource(parsed.source) ? parsed.source : "manual";
        if (content.trim().length > 0 || attachmentIds.length > 0 || source !== "manual") {
          return { content, attachmentIds, source };
        }
      }
    } catch {
      // Fallback if a legacy raw string was stored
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

  function getDraftMarkdown(): string {
    if (sourceMode) return rawMarkdown;
    if (!editor) return rawMarkdown;
    return tiptapDocToMarkdown(editor.getJSON());
  }

  function clearStoredDraft() {
    if (draftTimer) {
      clearTimeout(draftTimer);
      draftTimer = null;
    }
    if (!draftKey) return;
    try {
      localStorage.removeItem(draftKey);
    } catch {
      // ignore
    }
  }

  function saveDraftNow() {
    if (!draftKey) return;
    if (draftTimer) {
      clearTimeout(draftTimer);
      draftTimer = null;
    }
    const content = getDraftMarkdown();
    const attachmentIds = addedAttachmentIds;
    try {
      if (content.trim().length === 0 && attachmentIds.length === 0 && memoSource === "manual") {
        localStorage.removeItem(draftKey);
      } else {
        const payload: StoredDraft = { content, attachmentIds, source: memoSource };
        localStorage.setItem(draftKey, JSON.stringify(payload));
      }
    } catch {
      // ignore storage quota errors
    }
  }

  function scheduleSaveDraft() {
    if (!draftKey) return;
    if (draftTimer) clearTimeout(draftTimer);
    draftTimer = setTimeout(() => {
      draftTimer = null;
      saveDraftNow();
    }, 200);
  }

  function handleWindowBeforeUnload() {
    saveDraftNow();
  }

  function shortDateLabel(isoUtc: string): string {
    if (!isoUtc) return "";
    const full = formatMemoTimestamp(isoUtc, timezone);
    // Show "MM-DD" for current year, "YYYY-MM-DD" for earlier years
    const curYear = String(new Date().getFullYear());
    const datePart = full.slice(0, 10);
    return datePart.startsWith(`${curYear}-`) ? datePart.slice(5) : datePart;
  }

  function makeRefPreview(content: string): string {
    const clean = content
      .replace(/@memo:[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26}/g, "[引用]")
      .replace(/\s+/g, " ")
      .trim();
    if (!clean) return "图片卡片";
    return clean.length > 26 ? `${clean.slice(0, 26)}…` : clean;
  }

  async function hydrateUnresolvedRefs(ed: Editor) {
    const missingIds = new Set<string>();
    ed.state.doc.descendants((node) => {
      if (node.type.name === "memoRef") {
        const id = String(node.attrs.id ?? "").toUpperCase();
        const hasPreview = Boolean(node.attrs.preview) || Boolean(node.attrs.deleted);
        if (id && !hasPreview) {
          missingIds.add(id);
        }
      }
      return true;
    });
    if (missingIds.size === 0) return;

    const toFetch = Array.from(missingIds).filter((id) => !refMetaCache.has(id));
    if (toFetch.length > 0) {
      await Promise.all(
        toFetch.map(async (id) => {
          try {
            const detail = await api.getMemo(id);
            const isDel = Boolean(detail.deleted_at || detail.purged_at);
            refMetaCache.set(id, {
              date: shortDateLabel(detail.created_at),
              preview: isDel ? "原卡片已删除" : makeRefPreview(detail.content),
              deleted: isDel,
            });
          } catch {
            refMetaCache.set(id, {
              date: "",
              preview: "原卡片已删除",
              deleted: true,
            });
          }
        })
      );
    }

    if (ed.isDestroyed) return;

    // Apply resolved metadata without polluting undo history
    const { state, view } = ed;
    let tr = state.tr;
    let modified = false;
    state.doc.descendants((node, pos) => {
      if (node.type.name === "memoRef") {
        const id = String(node.attrs.id ?? "").toUpperCase();
        const meta = refMetaCache.get(id);
        if (meta && (!node.attrs.preview || node.attrs.deleted !== Boolean(meta.deleted))) {
          tr = tr.setNodeMarkup(pos, undefined, {
            ...node.attrs,
            id,
            date: meta.date ?? "",
            preview: meta.preview,
            deleted: Boolean(meta.deleted),
          });
          modified = true;
        }
      }
      return true;
    });
    if (modified) {
      tr.setMeta("addToHistory", false);
      view.dispatch(tr);
    }
  }

  function syncToolbarState(ed: Editor) {
    activeBold = ed.isActive("bold");
    activeItalic = ed.isActive("italic");
    activeStrike = ed.isActive("strike");
    activeHighlight = ed.isActive("highlight");
    activeCode = ed.isActive("code");
    activeBullet = ed.isActive("bulletList");
    activeOrdered = ed.isActive("orderedList");
    isInTable = ed.isActive("table");
  }

  onMount(() => {
    const restoredDraft = !initialContent && initialAttachments.length === 0 ? loadStoredDraft() : null;
    const startContent = restoredDraft ? restoredDraft.content : initialContent;
    rawMarkdown = startContent;
    memoSource = restoredDraft?.source ?? initialSource;
    attachments = [...initialAttachments];
    initialAttachmentIdSet = new Set(initialAttachments.map((a) => a.id));

    if (restoredDraft && restoredDraft.attachmentIds.length > 0) {
      void api
        .getStagedAttachments(restoredDraft.attachmentIds)
        .then((validAtts) => {
          if (isComponentDestroyed) return;
          if (validAtts.length > 0) {
            const existingIds = new Set(attachments.map((a) => a.id));
            const merged = validAtts.filter((a) => !existingIds.has(a.id));
            if (merged.length > 0) {
              attachments = [...merged, ...attachments];
              addedAttachmentIds = [...merged.map((a) => a.id), ...addedAttachmentIds];
            }
          }
          if (validAtts.length !== restoredDraft.attachmentIds.length) {
            saveDraftNow();
          }
        })
        .catch(() => {
          // ignore if staged attachment lookup fails
        });
    }

    if (draftKey) {
      window.addEventListener("beforeunload", handleWindowBeforeUnload);
      window.addEventListener("pagehide", handleWindowBeforeUnload);
    }

    for (const refItem of initialReferences) {
      const id = refItem.id.toUpperCase();
      const isDel = refItem.is_deleted || refItem.is_purged;
      refMetaCache.set(id, {
        date: shortDateLabel(refItem.created_at),
        preview: isDel ? "原卡片已删除" : makeRefPreview(refItem.content_preview),
        deleted: isDel,
      });
    }

    const ed = new Editor({
      element: editorEl!,
      extensions: [
        StarterKit.configure({
          heading: false,
          blockquote: false,
          horizontalRule: false,
        }),
        Highlight,
        Link.configure({
          autolink: true,
          openOnClick: false,
          linkOnPaste: true,
          isAllowedUri: (url) => isSafeUrl(url),
        }),
        Placeholder.configure({
          placeholder,
        }),
        Table.configure({
          resizable: false,
          allowTableNodeSelection: false,
        }),
        TableRow,
        SingleLineTableCell,
        SingleLineTableHeader,
        TableSingleLineGuard,
        TrailingParagraphExtension,
        MemoRefNode,
        SyntaxHighlightExtension,
      ],
      content: markdownToTiptapDoc(startContent, refMetaCache),
      editorProps: {
        handleKeyDown: (_view, event) => {
          if (event.isComposing || event.keyCode === 229) {
            return false;
          }
          // Ctrl+Enter submits immediately
          if ((event.ctrlKey || event.metaKey) && event.key === "Enter") {
            event.preventDefault();
            void handleSubmit();
            return true;
          }
          // Autocomplete keyboard navigation
          if (popupKind !== null) {
            const count = popupKind === "tag" ? tagSuggestions.length : refSuggestions.length;
            if (event.key === "Escape") {
              event.preventDefault();
              closePopup();
              return true;
            }
            if (event.key === "ArrowDown" && count > 0) {
              event.preventDefault();
              popupIndex = (popupIndex + 1) % count;
              return true;
            }
            if (event.key === "ArrowUp" && count > 0) {
              event.preventDefault();
              popupIndex = (popupIndex - 1 + count) % count;
              return true;
            }
            if ((event.key === "Enter" || event.key === "Tab") && count > 0) {
              event.preventDefault();
              if (popupKind === "tag") {
                applyTagSuggestion(tagSuggestions[popupIndex]);
              } else {
                applyRefSuggestion(refSuggestions[popupIndex]);
              }
              return true;
            }
          }
          return false;
        },
        handlePaste: (_view, event) => {
          const items = event.clipboardData?.items;
          if (!items) return false;
          const imageFiles: File[] = [];
          for (const item of items) {
            if (item.type.startsWith("image/")) {
              const f = item.getAsFile();
              if (f) imageFiles.push(f);
            }
          }
          if (imageFiles.length > 0) {
            event.preventDefault();
            void stageFiles(imageFiles);
            return true;
          }
          // Convert pasted `@memo:<26-char ULID>` outside code/URLs straight into rich memoRef chips,
          // preserving newlines as separate paragraphs.
          const pastedText = event.clipboardData?.getData("text/plain") ?? "";
          if (
            pastedText &&
            !ed.isActive("codeBlock") &&
            !ed.isActive("code") &&
            pastedText.includes("@memo:")
          ) {
            const parsed = parseContent(pastedText);
            if (parsed.refSpans.length > 0) {
              event.preventDefault();
              const normalizedText = pastedText.replace(/\r\n/g, "\n");
              const lines = normalizedText.split("\n");
              const makeLineNodes = (line: string) => {
                const lineParsed = parseContent(line);
                if (lineParsed.refSpans.length === 0) {
                  return line ? [{ type: "text", text: line }] : [];
                }
                const out: Array<Record<string, unknown>> = [];
                let cursor = 0;
                for (const span of lineParsed.refSpans) {
                  if (span.start > cursor) {
                    out.push({ type: "text", text: line.slice(cursor, span.start) });
                  }
                  const meta = refMetaCache.get(span.targetId);
                  out.push({
                    type: "memoRef",
                    attrs: {
                      id: span.targetId,
                      date: meta?.date ?? "",
                      preview: meta?.preview ?? "",
                      deleted: meta?.deleted ?? false,
                    },
                  });
                  cursor = span.end;
                }
                if (cursor < line.length) {
                  out.push({ type: "text", text: line.slice(cursor) });
                }
                return out;
              };

              if (lines.length === 1) {
                ed.chain().focus().insertContent(makeLineNodes(lines[0])).run();
              } else {
                const paragraphs = lines.map((line) => {
                  const content = makeLineNodes(line);
                  return content.length > 0
                    ? { type: "paragraph", content }
                    : { type: "paragraph" };
                });
                ed.chain().focus().insertContent(paragraphs).run();
              }
              void hydrateUnresolvedRefs(ed);
              return true;
            }
          }
          return false;
        },
        handleClick: (_view, _pos, event) => {
          if (event.ctrlKey || event.metaKey) {
            const target = event.target as HTMLElement | null;
            const anchor = target?.closest<HTMLAnchorElement>("a[href]");
            const href = anchor?.getAttribute("href");
            if (href && isSafeUrl(href) && href !== "#") {
              event.preventDefault();
              void api.openExternalUrl(href).catch((err) => {
                onToast?.(`无法打开链接：${String(err)}`);
              });
              return true;
            }
          }
          return false;
        },
      },
      onUpdate: ({ editor: e }) => {
        syncToolbarState(e);
        scheduleAutocomplete(e);
        scheduleSaveDraft();
      },
      onSelectionUpdate: ({ editor: e }) => {
        syncToolbarState(e);
        scheduleAutocomplete(e);
      },
    });

    editor = ed;
    syncToolbarState(ed);
    void hydrateUnresolvedRefs(ed);
  });

  onDestroy(() => {
    isComponentDestroyed = true;
    stopResize();
    if (autocompleteTimer) {
      clearTimeout(autocompleteTimer);
      autocompleteTimer = null;
    }
    autocompleteSeq++;
    if (draftKey) {
      window.removeEventListener("beforeunload", handleWindowBeforeUnload);
      window.removeEventListener("pagehide", handleWindowBeforeUnload);
      saveDraftNow();
    } else {
      for (const id of addedAttachmentIds) {
        void api.cancelStagedAttachment(id).catch(() => {});
      }
    }
    editor?.destroy();
  });

  function closePopup() {
    if (autocompleteTimer) {
      clearTimeout(autocompleteTimer);
      autocompleteTimer = null;
    }
    autocompleteSeq++;
    popupKind = null;
    popupQuery = "";
    popupTriggerRange = null;
    popupIndex = 0;
  }

  function scheduleAutocomplete(ed: Editor) {
    if (autocompleteTimer) clearTimeout(autocompleteTimer);
    autocompleteTimer = setTimeout(() => {
      autocompleteTimer = null;
      if (!ed.isDestroyed) {
        void detectAutocomplete(ed);
      }
    }, 100);
  }

  async function detectAutocomplete(ed: Editor) {
    if (sourceMode || ed.isDestroyed) {
      closePopup();
      return;
    }
    const reqSeq = ++autocompleteSeq;
    const { state, view } = ed;
    const { from, empty } = state.selection;
    if (!empty || ed.isActive("codeBlock") || ed.isActive("code")) {
      closePopup();
      return;
    }

    const resolvedFrom = state.selection.$from;
    const textBefore = resolvedFrom.parent.textBetween(
      0,
      resolvedFrom.parentOffset,
      "\ufffc",
      "\ufffc"
    );

    // Compute popup position relative to container
    const updatePopupCoords = () => {
      try {
        const coords = view.coordsAtPos(from);
        const box = containerEl?.getBoundingClientRect();
        if (box) {
          popupPos = {
            top: Math.max(32, coords.bottom - box.top + 6),
            left: Math.min(Math.max(12, coords.left - box.left), Math.max(12, box.width - 260)),
          };
        }
      } catch {
        // ignore
      }
    };

    // 1. Check `#tag` trigger
    const tagMatch = textBefore.match(/(^|[^A-Za-z0-9_#])#([\p{L}\p{N}/_-]*)$/u);
    if (tagMatch) {
      const prefix = tagMatch[2];
      const triggerFrom = from - prefix.length - 1;
      popupKind = "tag";
      popupQuery = prefix;
      popupTriggerRange = { from: triggerFrom, to: from };
      updatePopupCoords();
      try {
        const list = await api.suggestTags(prefix, 10);
        if (reqSeq !== autocompleteSeq || ed.isDestroyed) return;
        const normalized = prefix.replace(/\/+$/, "").replace(/\/+/g, "/");
        if (normalized && !list.includes(normalized)) {
          tagSuggestions = [normalized, ...list];
        } else {
          tagSuggestions = list;
        }
        popupIndex = 0;
      } catch {
        if (reqSeq !== autocompleteSeq) return;
        tagSuggestions = [];
      }
      return;
    }

    // 2. Check `@` memo reference trigger (skip if already complete `@memo:<26 chars>`)
    const refMatch = textBefore.match(/(^|[^A-Za-z0-9_])@([^\s@]{0,32})$/);
    if (refMatch && !/^memo:[0-9A-Za-z]{26}$/.test(refMatch[2])) {
      const query = refMatch[2];
      const triggerFrom = from - query.length - 1;
      popupKind = "ref";
      popupQuery = query;
      popupTriggerRange = { from: triggerFrom, to: from };
      updatePopupCoords();
      try {
        const found = await api.listMemos({
          view: "all",
          search: query.trim() ? query.trim() : null,
          limit: 8,
        });
        if (reqSeq !== autocompleteSeq || ed.isDestroyed) return;
        refSuggestions = found;
        popupIndex = 0;
      } catch {
        if (reqSeq !== autocompleteSeq) return;
        refSuggestions = [];
      }
      return;
    }

    closePopup();
  }

  function applyTagSuggestion(tag: string) {
    if (!editor || !popupTriggerRange) return;
    editor
      .chain()
      .focus()
      .deleteRange(popupTriggerRange)
      .insertContent(`#${tag} `)
      .run();
    closePopup();
  }

  function applyRefSuggestion(memo: MemoDetail) {
    if (!editor || !popupTriggerRange) return;
    const id = memo.id.toUpperCase();
    const date = shortDateLabel(memo.created_at);
    const preview = makeRefPreview(memo.content);
    refMetaCache.set(id, { date, preview, deleted: false });

    editor
      .chain()
      .focus()
      .deleteRange(popupTriggerRange)
      .insertContent([
        {
          type: "memoRef",
          attrs: { id, date, preview, deleted: false },
        },
        { type: "text", text: " " },
      ])
      .run();
    closePopup();
  }

  function toggleSourceMode() {
    if (!editor) return;
    if (!sourceMode) {
      rawMarkdown = tiptapDocToMarkdown(editor.getJSON());
      sourceMode = true;
      closePopup();
    } else {
      editor.commands.setContent(markdownToTiptapDoc(rawMarkdown, refMetaCache));
      sourceMode = false;
      editor.commands.focus("end");
      void hydrateUnresolvedRefs(editor);
    }
    scheduleSaveDraft();
  }

  function getCurrentMarkdown(): string {
    if (sourceMode) return rawMarkdown.trim();
    if (!editor) return "";
    return tiptapDocToMarkdown(editor.getJSON()).trim();
  }

  function insertTable() {
    if (sourceMode) {
      rawMarkdown +=
        (rawMarkdown && !rawMarkdown.endsWith("\n") ? "\n" : "") +
        "| 列 1 | 列 2 | 列 3 |\n| --- | --- | --- |\n|  |  |  |\n\n";
      scheduleSaveDraft();
      return;
    }
    if (editorHeight < 196) {
      customHeight = 196;
    }
    editor
      ?.chain()
      .focus()
      .insertTable({ rows: 2, cols: 3, withHeaderRow: true })
      .run();
  }

  function exitTableToBelow() {
    if (!editor) return;
    const { state } = editor;
    const lastNode = state.doc.lastChild;
    if (lastNode && (lastNode.type.name === "table" || lastNode.type.name === "codeBlock")) {
      const endPos = state.doc.content.size;
      editor
        .chain()
        .focus()
        .insertContentAt(endPos, { type: "paragraph" })
        .focus("end")
        .run();
    } else {
      editor.commands.focus("end");
    }
  }

  function handleEditorSurfaceMouseDown(e: MouseEvent) {
    if (!editor || sourceMode) return;
    const target = e.target as HTMLElement | null;
    if (!target) return;
    // If clicking directly on the empty container or below the last block in ProseMirror,
    // place cursor at the trailing paragraph so users can always type after tables/code blocks.
    const pm = editorEl?.querySelector(".ProseMirror");
    if (!pm) return;
    const lastChild = pm.lastElementChild;
    const clickedEmptyWrapper = target === editorEl || target === pm;
    const clickedBelowLastBlock =
      lastChild !== null && e.clientY > lastChild.getBoundingClientRect().bottom;
    if (clickedEmptyWrapper || clickedBelowLastBlock) {
      e.preventDefault();
      exitTableToBelow();
    }
  }

  function startResize(e: PointerEvent) {
    e.preventDefault();
    isResizing = true;
    resizeStartY = e.clientY;
    resizeStartHeight = editorHeight;
    window.addEventListener("pointermove", onResizeMove);
    window.addEventListener("pointerup", stopResize);
  }

  function onResizeMove(e: PointerEvent) {
    if (!isResizing) return;
    const delta = e.clientY - resizeStartY;
    customHeight = Math.max(
      MIN_EDITOR_HEIGHT,
      Math.min(MAX_EDITOR_HEIGHT, Math.round(resizeStartHeight + delta))
    );
  }

  function stopResize() {
    isResizing = false;
    window.removeEventListener("pointermove", onResizeMove);
    window.removeEventListener("pointerup", stopResize);
  }

  function resetResizeHeight() {
    customHeight = null;
  }

  function triggerHash() {
    if (sourceMode) {
      rawMarkdown += " #";
      scheduleSaveDraft();
      return;
    }
    editor?.chain().focus().insertContent("#").run();
  }

  function triggerAtRef() {
    if (sourceMode) {
      rawMarkdown += " @";
      scheduleSaveDraft();
      return;
    }
    editor?.chain().focus().insertContent("@").run();
  }

  async function pickImageFiles() {
    try {
      const staged = await api.pickAndStageAttachments();
      if (staged.length > 0) {
        attachments = [...attachments, ...staged];
        addedAttachmentIds = [...addedAttachmentIds, ...staged.map((a) => a.id)];
        saveDraftNow();
      }
    } catch (e) {
      onToast?.(`添加图片失败：${String(e)}`);
    }
  }

  async function stageFiles(files: File[]) {
    for (const file of files) {
      if (!file.type.startsWith("image/")) continue;
      try {
        const buf = await file.arrayBuffer();
        const att = await api.stageAttachmentBytes(buf);
        attachments = [...attachments, att];
        addedAttachmentIds = [...addedAttachmentIds, att.id];
        saveDraftNow();
      } catch (e) {
        onToast?.(`添加图片失败：${String(e)}`);
      }
    }
  }

  async function removeAttachment(att: Attachment) {
    attachments = attachments.filter((a) => a.id !== att.id);
    if (initialAttachmentIdSet.has(att.id)) {
      removedAttachmentIds = [...removedAttachmentIds, att.id];
    } else {
      addedAttachmentIds = addedAttachmentIds.filter((id) => id !== att.id);
      saveDraftNow();
      try {
        await api.cancelStagedAttachment(att.id);
      } catch {
        // ignore
      }
    }
  }

  function handleDrop(e: DragEvent) {
    e.preventDefault();
    isDragOver = false;
    const files = Array.from(e.dataTransfer?.files ?? []).filter((f) =>
      f.type.startsWith("image/")
    );
    if (files.length > 0) {
      void stageFiles(files);
    }
  }

  async function handleThumbError(att: Attachment) {
    if (thumbFallbacks[att.id]) return;
    try {
      thumbFallbacks[att.id] = await api.getAttachmentDataUrl(att.id, true);
    } catch {
      // ignore
    }
  }

  async function handleSubmit() {
    if (isSubmitting) return;
    const content = getCurrentMarkdown();
    if (!content && attachments.length === 0) return;

    isSubmitting = true;
    try {
      await onSubmit({
        content,
        addedAttachmentIds: [...addedAttachmentIds],
        removedAttachmentIds: [...removedAttachmentIds],
        source: memoSource,
      });
      // Mark staged attachments as committed so onDestroy does not cancel them.
      addedAttachmentIds = [];
      removedAttachmentIds = [];
      // Reset if this is the top capture composer (not inline edit)
      if (!showCancel) {
        rawMarkdown = "";
        attachments = [];
        memoSource = "manual";
        sourceMenuOpen = false;
        clearStoredDraft();
        editor?.commands.clearContent();
        closePopup();
      }
    } catch (e) {
      onToast?.(`保存失败：${String(e)}`);
    } finally {
      isSubmitting = false;
    }
  }

  async function handleCancel() {
    const pendingIds = [...addedAttachmentIds];
    addedAttachmentIds = [];
    for (const id of pendingIds) {
      try {
        await api.cancelStagedAttachment(id);
      } catch {
        // ignore
      }
    }
    onCancel?.();
  }

  function handleSourceKeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      void handleSubmit();
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === "Escape" && sourceMenuOpen) {
      e.preventDefault();
      e.stopPropagation();
      sourceMenuOpen = false;
    }
  }}
/>

<div
  bind:this={containerEl}
  class="editor-card"
  class:compact
  class:drag-over={isDragOver}
  role="region"
  aria-label="笔记编辑器"
  ondragover={(e) => {
    e.preventDefault();
    isDragOver = true;
  }}
  ondragleave={(e) => {
    if (!containerEl?.contains(e.relatedTarget as Node | null)) {
      isDragOver = false;
    }
  }}
  ondrop={handleDrop}
>
  <!-- Floating Table Row/Col Toolbar -->
  {#if isInTable && !sourceMode && editor}
    <div class="table-floating-bar">
      <span class="table-bar-label"><TableIcon size={12} /> 表格</span>
      <button type="button" title="上方插入行" onclick={() => editor?.chain().focus().addRowBefore().run()}>
        <ArrowUpToLine size={13} /> 行上
      </button>
      <button type="button" title="下方插入行" onclick={() => editor?.chain().focus().addRowAfter().run()}>
        <ArrowDownToLine size={13} /> 行下
      </button>
      <button type="button" title="左侧插入列" onclick={() => editor?.chain().focus().addColumnBefore().run()}>
        <ArrowLeftToLine size={13} /> 列左
      </button>
      <button type="button" title="右侧插入列" onclick={() => editor?.chain().focus().addColumnAfter().run()}>
        <ArrowRightToLine size={13} /> 列右
      </button>
      <span class="bar-sep"></span>
      <button type="button" class="danger" title="删除当前行" onclick={() => editor?.chain().focus().deleteRow().run()}>
        <Rows3 size={13} /> 删行
      </button>
      <button type="button" class="danger" title="删除当前列" onclick={() => editor?.chain().focus().deleteColumn().run()}>
        <Columns3 size={13} /> 删列
      </button>
      <button type="button" class="danger" title="删除整表" onclick={() => editor?.chain().focus().deleteTable().run()}>
        <Trash2 size={13} /> 删表
      </button>
      <span class="bar-sep"></span>
      <button type="button" title="跳到表格下方继续输入" onclick={exitTableToBelow}>
        <CornerDownLeft size={13} /> 表后输入
      </button>
    </div>
  {/if}

  <!-- Resizable editor surface -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="editor-body"
    class:hidden={sourceMode}
    style="height: {editorHeight}px"
    bind:this={editorEl}
    onmousedown={handleEditorSurfaceMouseDown}
  ></div>

  {#if sourceMode}
    <textarea
      class="source-textarea"
      style="height: {editorHeight}px"
      bind:value={rawMarkdown}
      {placeholder}
      oninput={scheduleSaveDraft}
      onkeydown={handleSourceKeydown}
    ></textarea>
  {/if}

  <!-- Vertical height drag-resize handle -->
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <div
    class="resize-handle"
    class:resizing={isResizing}
    title="上下拖拽调节输入框高度（双击重置）"
    onpointerdown={startResize}
    ondblclick={resetResizeHeight}
  >
    <span class="resize-grip"></span>
  </div>

  <!-- Autocomplete Popup (`#` Tag or `@` Memo Ref) -->
  {#if popupKind === "tag" && tagSuggestions.length > 0}
    <div class="autocomplete-popup" style="top: {popupPos.top}px; left: {popupPos.left}px;">
      <div class="popup-header">选择或新建标签</div>
      {#each tagSuggestions as tag, idx (tag)}
        <button
          type="button"
          class="popup-item"
          class:selected={idx === popupIndex}
          onmousedown={(e) => {
            e.preventDefault();
            applyTagSuggestion(tag);
          }}
        >
          <span class="popup-tag-hash">#</span>
          <span class="popup-tag-text">{tag}</span>
        </button>
      {/each}
    </div>
  {:else if popupKind === "ref"}
    <div class="autocomplete-popup ref-popup" style="top: {popupPos.top}px; left: {popupPos.left}px;">
      <div class="popup-header">引用历史卡片</div>
      {#if refSuggestions.length === 0}
        <div class="popup-empty">无匹配历史卡片</div>
      {:else}
        {#each refSuggestions as memo, idx (memo.id)}
          <button
            type="button"
            class="popup-item ref-item"
            class:selected={idx === popupIndex}
            onmousedown={(e) => {
              e.preventDefault();
              applyRefSuggestion(memo);
            }}
          >
            <span class="ref-date">{formatMemoTimestamp(memo.created_at, timezone)}</span>
            <span class="ref-preview">{memo.content.replace(/\s+/g, " ").slice(0, 60)}</span>
          </button>
        {/each}
      {/if}
    </div>
  {/if}

  <!-- Staged / Attached Image Thumbnails -->
  {#if attachments.length > 0}
    <div class="attachment-strip">
      {#each attachments as att (att.id)}
        <div class="thumb-item">
          <img
            src={thumbFallbacks[att.id] ?? attachmentMediaUrl(att.id, true)}
            alt="附件预览"
            onerror={() => handleThumbError(att)}
          />
          <button
            type="button"
            class="thumb-remove"
            title="移除图片"
            onclick={() => removeAttachment(att)}
          >
            <X size={12} />
          </button>
        </div>
      {/each}
    </div>
  {/if}

  <!-- Collapsible Aa format sub-bar -->
  {#if showFormatBar && !sourceMode && editor}
    <div class="format-subbar">
      <button
        type="button"
        class="tool-btn"
        class:active={activeBold}
        title="加粗 (Ctrl+B)"
        onclick={() => editor?.chain().focus().toggleBold().run()}
      >
        <Bold size={14} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeItalic}
        title="斜体 (Ctrl+I)"
        onclick={() => editor?.chain().focus().toggleItalic().run()}
      >
        <Italic size={14} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeStrike}
        title="删除线"
        onclick={() => editor?.chain().focus().toggleStrike().run()}
      >
        <Strikethrough size={14} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeHighlight}
        title="高亮 (==text==)"
        onclick={() => editor?.chain().focus().toggleHighlight().run()}
      >
        <Highlighter size={14} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeCode}
        title="行内代码"
        onclick={() => editor?.chain().focus().toggleCode().run()}
      >
        <Code size={14} />
      </button>
      <button
        type="button"
        class="tool-btn text-btn"
        title="代码块"
        onclick={() => editor?.chain().focus().toggleCodeBlock().run()}
      >
        {"```"}
      </button>
    </div>
  {/if}

  <!-- Bottom Toolbar (DESIGN.md 2.8) -->
  <div class="editor-toolbar">
    <div class="toolbar-left">
      <button type="button" class="tool-btn" title="插入标签 (#)" aria-label="插入标签" onclick={triggerHash}>
        <Hash size={15} />
      </button>
      <button type="button" class="tool-btn" title="添加图片（支持拖拽 / 粘贴截图）" aria-label="添加图片" onclick={pickImageFiles}>
        <ImageIcon size={15} />
      </button>

      <span class="tool-divider"></span>

      <button
        type="button"
        class="tool-btn text-btn"
        class:active={showFormatBar}
        title="文字格式 (加粗/斜体/删除线/高亮/代码)"
        aria-label="文字格式"
        disabled={sourceMode}
        onclick={() => (showFormatBar = !showFormatBar)}
      >
        Aa
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeBullet}
        title="无序列表"
        aria-label="无序列表"
        disabled={sourceMode}
        onclick={() => editor?.chain().focus().toggleBulletList().run()}
      >
        <List size={15} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeOrdered}
        title="有序列表"
        aria-label="有序列表"
        disabled={sourceMode}
        onclick={() => editor?.chain().focus().toggleOrderedList().run()}
      >
        <ListOrdered size={15} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={isInTable}
        title="插入极简表格 (3×2)"
        aria-label="插入表格"
        onclick={insertTable}
      >
        <TableIcon size={15} />
      </button>

      <span class="tool-divider"></span>

      <button type="button" class="tool-btn" title="引用历史卡片 (@)" aria-label="引用历史卡片" onclick={triggerAtRef}>
        <AtSign size={15} />
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={sourceMode}
        title={sourceMode ? "切回即时渲染模式" : "切换纯文本 Markdown 源码模式"}
        aria-label="切换 Markdown 源码模式"
        onclick={toggleSourceMode}
      >
        <FileCode2 size={15} />
      </button>
    </div>

    <div class="toolbar-right">
      <div class="source-picker-wrap">
        <button
          type="button"
          class="source-picker-btn"
          class:highlighted={memoSource !== "manual"}
          title={`设置笔记来源（当前：${currentSourceMeta.label}）`}
          aria-label="设置笔记来源"
          aria-expanded={sourceMenuOpen}
          onclick={() => (sourceMenuOpen = !sourceMenuOpen)}
        >
          <Quote size={12} />
          <span>{memoSource === "manual" ? "来源" : currentSourceMeta.shortLabel}</span>
          <ChevronDown size={11} />
        </button>

        {#if sourceMenuOpen}
          <div
            class="source-backdrop"
            role="presentation"
            onclick={() => (sourceMenuOpen = false)}
          ></div>
          <div class="source-menu" role="menu" aria-label="选择笔记来源">
            <div class="source-menu-title">笔记来源</div>
            {#each MEMO_SOURCE_OPTIONS as opt (opt.value)}
              <button
                type="button"
                class="source-menu-item"
                class:selected={memoSource === opt.value}
                role="menuitemradio"
                aria-checked={memoSource === opt.value}
                onclick={() => selectMemoSource(opt.value)}
              >
                <span>{opt.label}</span>
                {#if memoSource === opt.value}
                  <Check size={13} />
                {/if}
              </button>
            {/each}
          </div>
        {/if}
      </div>

      {#if showCancel}
        <button type="button" class="cancel-btn" onclick={handleCancel}>取消</button>
      {/if}
      <button
        type="button"
        class="send-btn"
        disabled={isSubmitting}
        title="Ctrl+Enter 快速发送"
        onclick={handleSubmit}
      >
        <Send size={13} />
        <span>{submitLabel}</span>
      </button>
    </div>
  </div>
</div>

<style>
  .editor-card {
    position: relative;
    background: var(--bg-card);
    border: 1.5px solid var(--border-card);
    border-radius: var(--radius-lg);
    padding: 14px 16px 10px;
    box-shadow: var(--shadow-card);
    transition: border-color 0.16s ease, box-shadow 0.16s ease;
  }

  .editor-card:focus-within {
    border-color: var(--accent);
    box-shadow: 0 0 0 3px rgba(48, 207, 121, 0.1);
  }

  .editor-card.drag-over {
    border-color: var(--accent-strong);
    background: #f5fdf8;
  }

  .editor-card.compact {
    padding: 10px 12px 8px;
  }

  .editor-body {
    overflow-y: auto;
    padding-right: 4px;
    cursor: text;
  }

  .editor-body.hidden {
    display: none;
  }

  .source-textarea {
    width: 100%;
    border: none;
    outline: none;
    resize: none;
    font-family: var(--font-mono);
    font-size: calc(var(--memo-font-size) * 0.93);
    line-height: 1.65;
    background: #fafbfc;
    border-radius: 6px;
    padding: 8px 10px;
    overflow-y: auto;
  }

  .resize-handle {
    height: 10px;
    margin: 4px -4px -2px;
    display: flex;
    align-items: center;
    justify-content: center;
    cursor: ns-resize;
    user-select: none;
    touch-action: none;
  }

  .resize-grip {
    width: 34px;
    height: 3px;
    border-radius: 99px;
    background: #e1e5e9;
    transition: background 0.14s ease, width 0.14s ease;
  }

  .resize-handle:hover .resize-grip,
  .resize-handle.resizing .resize-grip {
    width: 52px;
    background: var(--accent);
  }

  .table-floating-bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 4px;
    padding: 5px 8px;
    margin-bottom: 8px;
    background: #f6f8fa;
    border: 1px solid var(--border-light);
    border-radius: 8px;
    font-size: calc(12px * var(--ui-scale));
  }

  .table-bar-label {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--text-muted);
    font-weight: 500;
    margin-right: 4px;
  }

  .table-floating-bar button {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    border: none;
    background: #fff;
    border: 1px solid var(--border-light);
    border-radius: 5px;
    padding: 2px 7px;
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-secondary);
  }
  .table-floating-bar button:hover {
    border-color: var(--accent);
    color: var(--accent-deep);
    background: var(--accent-soft);
  }
  .table-floating-bar button.danger:hover {
    border-color: #fca5a5;
    color: var(--danger);
    background: var(--danger-soft);
  }

  .bar-sep {
    width: 1px;
    height: 14px;
    background: var(--border-light);
    margin: 0 2px;
  }

  .autocomplete-popup {
    position: absolute;
    z-index: 40;
    min-width: 200px;
    max-width: 300px;
    max-height: 240px;
    overflow-y: auto;
    background: #fff;
    border-radius: 10px;
    box-shadow: var(--shadow-popover);
    padding: 4px;
  }

  .ref-popup {
    min-width: 280px;
    max-width: 360px;
  }

  .popup-header {
    font-size: calc(11px * var(--ui-scale));
    color: var(--text-muted);
    padding: 4px 8px;
    border-bottom: 1px solid #f2f4f6;
    margin-bottom: 2px;
  }

  .popup-empty {
    padding: 10px;
    text-align: center;
    color: var(--text-muted);
    font-size: calc(12.5px * var(--ui-scale));
  }

  .popup-item {
    width: 100%;
    text-align: left;
    border: none;
    background: transparent;
    padding: 6px 8px;
    border-radius: 6px;
    display: flex;
    align-items: center;
    gap: 4px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-primary);
  }
  .popup-item.selected,
  .popup-item:hover {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }

  .popup-tag-hash {
    color: var(--accent-strong);
    font-weight: 600;
  }

  .popup-item.ref-item {
    flex-direction: column;
    align-items: flex-start;
    gap: 1px;
  }

  .ref-date {
    font-size: calc(11px * var(--ui-scale));
    color: var(--text-muted);
  }

  .ref-preview {
    font-size: calc(12.5px * var(--ui-scale));
    width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .attachment-strip {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px dashed var(--border-light);
  }

  .thumb-item {
    position: relative;
    width: 68px;
    height: 68px;
    border-radius: 8px;
    overflow: hidden;
    border: 1px solid var(--border-light);
    background: #f3f4f6;
  }

  .thumb-item img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .thumb-remove {
    position: absolute;
    top: 3px;
    right: 3px;
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: none;
    background: rgba(15, 23, 42, 0.68);
    color: #fff;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0;
  }
  .thumb-remove:hover {
    background: var(--danger);
  }

  .format-subbar {
    display: flex;
    align-items: center;
    gap: 3px;
    margin-top: 8px;
    padding: 4px 6px;
    background: #f8f9fa;
    border-radius: 7px;
    width: fit-content;
  }

  .editor-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-top: 10px;
    padding-top: 8px;
    border-top: 1px solid #f2f3f5;
    gap: 8px;
  }

  .toolbar-left {
    display: flex;
    align-items: center;
    gap: 2px;
    flex-wrap: wrap;
  }

  .tool-divider {
    width: 1px;
    height: 15px;
    background: var(--border-light);
    margin: 0 5px;
  }

  .tool-btn {
    border: none;
    background: transparent;
    height: 28px;
    min-width: 28px;
    padding: 0 6px;
    border-radius: 6px;
    color: var(--text-secondary);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    transition: background 0.12s ease, color 0.12s ease;
  }
  .tool-btn:hover:not(:disabled) {
    background: var(--bg-hover);
    color: var(--text-primary);
  }
  .tool-btn.active {
    background: var(--accent-soft);
    color: var(--accent-deep);
  }
  .tool-btn:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }

  .tool-btn.text-btn {
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 600;
  }

  .toolbar-right {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .source-picker-wrap {
    position: relative;
  }

  .source-picker-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 28px;
    padding: 0 8px;
    border: 1px solid var(--border-light);
    border-radius: 7px;
    background: #fff;
    color: var(--text-secondary);
    font-size: calc(12px * var(--ui-scale));
    white-space: nowrap;
    transition: background 0.12s ease, border-color 0.12s ease, color 0.12s ease;
  }
  .source-picker-btn:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }
  .source-picker-btn.highlighted {
    background: var(--accent-soft);
    border-color: rgba(48, 207, 121, 0.45);
    color: var(--accent-deep);
    font-weight: 500;
  }

  .source-backdrop {
    position: fixed;
    inset: 0;
    z-index: 40;
  }

  .source-menu {
    position: absolute;
    right: 0;
    bottom: calc(100% + 6px);
    z-index: 41;
    min-width: 136px;
    padding: 5px;
    border-radius: 10px;
    background: #fff;
    border: 1px solid var(--border-light);
    box-shadow: 0 10px 28px rgba(15, 23, 42, 0.14);
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .source-menu-title {
    padding: 4px 8px 3px;
    font-size: calc(11px * var(--ui-scale));
    font-weight: 600;
    color: var(--text-muted);
  }

  .source-menu-item {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    width: 100%;
    border: none;
    background: transparent;
    padding: 6px 8px;
    border-radius: 6px;
    font-size: calc(12.5px * var(--ui-scale));
    color: var(--text-primary);
    text-align: left;
  }
  .source-menu-item:hover {
    background: var(--bg-subtle);
  }
  .source-menu-item.selected {
    background: var(--accent-soft);
    color: var(--accent-deep);
    font-weight: 500;
  }

  .cancel-btn {
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    border-radius: 7px;
    padding: 4px 12px;
    font-size: calc(13px * var(--ui-scale));
  }
  .cancel-btn:hover {
    background: var(--bg-subtle);
  }

  .send-btn {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    border: none;
    background: var(--accent);
    color: #fff;
    font-weight: 600;
    font-size: calc(13px * var(--ui-scale));
    padding: 5px 14px;
    border-radius: 7px;
    transition: background 0.15s ease, transform 0.1s ease;
  }
  .send-btn:hover:not(:disabled) {
    background: var(--accent-strong);
  }
  .send-btn:active:not(:disabled) {
    transform: translateY(0.5px);
  }
  .send-btn:disabled {
    opacity: 0.6;
  }
</style>
