<script lang="ts">
  import { onMount, onDestroy } from "svelte";
  import { Editor } from "@tiptap/core";
  import StarterKit from "@tiptap/starter-kit";
  import Highlight from "@tiptap/extension-highlight";
  import Link from "@tiptap/extension-link";
  import Placeholder from "@tiptap/extension-placeholder";
  import Table from "@tiptap/extension-table";
  import TableRow from "@tiptap/extension-table-row";
  import TaskList from "@tiptap/extension-task-list";
  import TaskItem from "@tiptap/extension-task-item";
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
    ListTodo,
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
    TextQuote,
    Minus,
    ChevronDown,
    Check,
    Maximize2,
    RotateCcw,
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
    countMemoCharacters,
    isValidMemoSource,
    loadDraftFromStorage,
    removeDraftFromStorage,
    type EditorSnapshot,
    type StoredDraft,
  } from "../lib/editor-utils";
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
    initialAddedAttachmentIds?: string[];
    initialRemovedAttachmentIds?: string[];
    initialReferences?: MemoSummary[];
    initialSource?: MemoSource;
    initialSourceMode?: boolean;
    draftKey?: string;
    isEditingExisting?: boolean;
    focusMode?: boolean;
    expandable?: boolean;
    autoFocus?: boolean;
    placeholder?: string;
    submitLabel?: string;
    showCancel?: boolean;
    showToolbar?: boolean;
    allowAttachments?: boolean;
    allowEmptySubmit?: boolean;
    compact?: boolean;
    timezone?: string;
    onSubmit?: (payload: {
      content: string;
      addedAttachmentIds: string[];
      removedAttachmentIds: string[];
      source: MemoSource;
    }) => Promise<void> | void;
    onChange?: (markdown: string) => void;
    onCancel?: () => void;
    onExpand?: (snapshot: EditorSnapshot) => void;
    onDirtyChange?: (dirty: boolean) => void;
    onCharCountChange?: (count: number) => void;
    onToast?: (msg: string) => void;
  }

  let {
    initialContent = "",
    initialAttachments = [],
    initialAddedAttachmentIds = [],
    initialRemovedAttachmentIds = [],
    initialReferences = [],
    initialSource = "manual",
    initialSourceMode = false,
    draftKey = undefined,
    isEditingExisting = false,
    focusMode = false,
    expandable = false,
    autoFocus = false,
    placeholder = "现在的想法是...",
    submitLabel = "发送",
    showCancel = false,
    showToolbar = true,
    allowAttachments = true,
    allowEmptySubmit = false,
    compact = false,
    timezone = undefined,
    onSubmit,
    onChange,
    onCancel,
    onExpand,
    onDirtyChange,
    onCharCountChange,
    onToast,
  }: Props = $props();

  const MEMO_SOURCE_OPTIONS: { value: MemoSource; label: string; shortLabel: string }[] = [
    { value: "manual", label: "手动创建", shortLabel: "手动" },
    { value: "excerpt", label: "摘录", shortLabel: "摘录" },
    { value: "ai", label: "AI", shortLabel: "AI" },
    { value: "api", label: "API", shortLabel: "API" },
  ];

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
  let charCount = $state(0);
  let dirtyState = $state(false);
  let restoredEditDraft = $state(false);
  let dirtyPromptOpen = $state(false);
  let preserveStagedOnDestroy = false;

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
  let activeTaskList = $state(false);
  let activeHeading = $state<0 | 1 | 2 | 3 | 4>(0);
  let activeBlockquote = $state(false);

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

  let currentSourceMeta = $derived(
    MEMO_SOURCE_OPTIONS.find((o) => o.value === memoSource) ?? MEMO_SOURCE_OPTIONS[0]
  );

  function selectMemoSource(next: MemoSource) {
    memoSource = next;
    sourceMenuOpen = false;
    updateDerivedMetrics();
    scheduleSaveDraft();
  }

  function loadStoredDraft(): StoredDraft | null {
    if (!draftKey) return null;
    const loaded = loadDraftFromStorage(draftKey);
    if (!loaded) return null;
    if (isEditingExisting) {
      const sameContent = loaded.content.trim() === initialContent.trim();
      const sameSource = (loaded.source ?? "manual") === initialSource;
      const noAdded = loaded.attachmentIds.length === 0;
      const noRemoved = (loaded.removedAttachmentIds ?? []).length === 0;
      if (sameContent && sameSource && noAdded && noRemoved) {
        return null;
      }
      return loaded;
    }
    if (
      loaded.content.trim().length > 0 ||
      loaded.attachmentIds.length > 0 ||
      (loaded.source && loaded.source !== "manual")
    ) {
      return loaded;
    }
    return null;
  }

  function getDraftMarkdown(): string {
    if (sourceMode) return rawMarkdown;
    if (!editor) return rawMarkdown;
    return tiptapDocToMarkdown(editor.getJSON());
  }

  function computeDirty(content?: string): boolean {
    const curContent = (content ?? getDraftMarkdown()).trim();
    if (isEditingExisting) {
      return (
        curContent !== initialContent.trim() ||
        memoSource !== initialSource ||
        addedAttachmentIds.length > 0 ||
        removedAttachmentIds.length > 0
      );
    }
    return (
      curContent.length > 0 ||
      addedAttachmentIds.length > 0 ||
      memoSource !== initialSource
    );
  }

  function updateDerivedMetrics(content?: string) {
    const md = content ?? getDraftMarkdown();
    const nextCount = countMemoCharacters(md);
    if (nextCount !== charCount) {
      charCount = nextCount;
      onCharCountChange?.(nextCount);
    }
    const nextDirty = computeDirty(md);
    if (nextDirty !== dirtyState) {
      dirtyState = nextDirty;
      onDirtyChange?.(nextDirty);
    }
  }

  export function isDirty(): boolean {
    return computeDirty();
  }

  export function getSnapshot(): EditorSnapshot {
    return {
      content: getDraftMarkdown(),
      attachments: [...attachments],
      addedAttachmentIds: [...addedAttachmentIds],
      removedAttachmentIds: [...removedAttachmentIds],
      source: memoSource,
      sourceMode,
    };
  }

  export function applyExternalSnapshot(snapshot: EditorSnapshot) {
    rawMarkdown = snapshot.content;
    sourceMode = snapshot.sourceMode;
    memoSource = snapshot.source;
    attachments = [...snapshot.attachments];
    addedAttachmentIds = [...snapshot.addedAttachmentIds];
    removedAttachmentIds = [...snapshot.removedAttachmentIds];
    if (editor && !editor.isDestroyed) {
      editor.commands.setContent(markdownToTiptapDoc(snapshot.content, refMetaCache), false);
      void hydrateUnresolvedRefs(editor);
    }
    updateDerivedMetrics(snapshot.content);
    saveDraftNow();
  }

  export function resetToEmpty() {
    rawMarkdown = "";
    sourceMode = false;
    attachments = [];
    addedAttachmentIds = [];
    removedAttachmentIds = [];
    memoSource = "manual";
    sourceMenuOpen = false;
    restoredEditDraft = false;
    clearStoredDraft();
    editor?.commands.clearContent();
    closePopup();
    onChange?.("");
    updateDerivedMetrics("");
  }

  function clearStoredDraft() {
    if (draftTimer) {
      clearTimeout(draftTimer);
      draftTimer = null;
    }
    if (!draftKey) return;
    removeDraftFromStorage(draftKey);
  }

  export function saveDraftNow() {
    if (!draftKey) return;
    if (draftTimer) {
      clearTimeout(draftTimer);
      draftTimer = null;
    }
    const content = getDraftMarkdown();
    const attachmentIds = addedAttachmentIds;
    try {
      if (!computeDirty(content)) {
        removeDraftFromStorage(draftKey);
      } else {
        const payload: StoredDraft = {
          content,
          attachmentIds,
          removedAttachmentIds: isEditingExisting ? [...removedAttachmentIds] : undefined,
          source: memoSource,
          updatedAt: Date.now(),
        };
        localStorage.setItem(draftKey, JSON.stringify(payload));
      }
    } catch {
      // ignore storage quota errors
    }
  }

  function scheduleSaveDraft() {
    updateDerivedMetrics();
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
    activeTaskList = ed.isActive("taskList");
    activeBlockquote = ed.isActive("blockquote");
    if (ed.isActive("heading", { level: 1 })) activeHeading = 1;
    else if (ed.isActive("heading", { level: 2 })) activeHeading = 2;
    else if (ed.isActive("heading", { level: 3 })) activeHeading = 3;
    else if (ed.isActive("heading", { level: 4 })) activeHeading = 4;
    else activeHeading = 0;
    isInTable = ed.isActive("table");
  }

  function restoreSavedBaseline() {
    clearStoredDraft();
    restoredEditDraft = false;
    for (const id of addedAttachmentIds) {
      void api.cancelStagedAttachment(id).catch(() => {});
    }
    addedAttachmentIds = [];
    removedAttachmentIds = [];
    attachments = [...initialAttachments];
    memoSource = initialSource;
    rawMarkdown = initialContent;
    if (editor && !editor.isDestroyed) {
      editor.commands.setContent(markdownToTiptapDoc(initialContent, refMetaCache), false);
      void hydrateUnresolvedRefs(editor);
    }
    updateDerivedMetrics(initialContent);
    onToast?.("已还原为已保存版本");
  }

  onMount(() => {
    const hasExplicitDraftTransfer =
      initialAddedAttachmentIds.length > 0 ||
      initialRemovedAttachmentIds.length > 0 ||
      initialSourceMode;
    const shouldCheckDraft =
      Boolean(draftKey) &&
      !hasExplicitDraftTransfer &&
      (isEditingExisting || (!initialContent && initialAttachments.length === 0));
    const restoredDraft = shouldCheckDraft ? loadStoredDraft() : null;
    if (isEditingExisting && restoredDraft) {
      restoredEditDraft = true;
    }

    const startContent = restoredDraft ? restoredDraft.content : initialContent;
    rawMarkdown = startContent;
    sourceMode = initialSourceMode;
    memoSource = restoredDraft?.source ?? initialSource;

    const initialAddedSet = new Set(initialAddedAttachmentIds);
    const baseInitialAttachments = initialAttachments.filter((a) => !initialAddedSet.has(a.id));
    initialAttachmentIdSet = new Set(baseInitialAttachments.map((a) => a.id));

    const removedSet = new Set<string>([
      ...initialRemovedAttachmentIds,
      ...(restoredDraft?.removedAttachmentIds ?? []),
    ]);
    removedAttachmentIds = Array.from(removedSet);
    addedAttachmentIds = [...initialAddedAttachmentIds];
    attachments = initialAttachments.filter((a) => !removedSet.has(a.id));

    if (restoredDraft && restoredDraft.attachmentIds.length > 0) {
      void api
        .getStagedAttachments(restoredDraft.attachmentIds)
        .then((validAtts) => {
          if (isComponentDestroyed) return;
          if (validAtts.length > 0) {
            const existingIds = new Set(attachments.map((a) => a.id));
            const merged = validAtts.filter((a) => !existingIds.has(a.id));
            if (merged.length > 0) {
              attachments = [...attachments, ...merged];
              addedAttachmentIds = [...addedAttachmentIds, ...merged.map((a) => a.id)];
            }
          }
          if (validAtts.length !== restoredDraft.attachmentIds.length) {
            saveDraftNow();
          }
          updateDerivedMetrics();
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
          heading: { levels: [1, 2, 3, 4] },
        }),
        TaskList,
        TaskItem.configure({ nested: true }),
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
          // Ctrl+Shift+F expands into Focus Mode when available
          if (
            expandable &&
            onExpand &&
            (event.ctrlKey || event.metaKey) &&
            event.shiftKey &&
            event.key.toLowerCase() === "f"
          ) {
            event.preventDefault();
            triggerExpand();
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
          if (allowAttachments) {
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
        onChange?.(getDraftMarkdown());
        scheduleSaveDraft();
      },
      onSelectionUpdate: ({ editor: e }) => {
        syncToolbarState(e);
        scheduleAutocomplete(e);
      },
    });

    editor = ed;
    syncToolbarState(ed);
    updateDerivedMetrics(startContent);
    void hydrateUnresolvedRefs(ed);
    if (autoFocus && !sourceMode) {
      requestAnimationFrame(() => {
        if (!ed.isDestroyed) {
          ed.commands.focus("end");
        }
      });
    }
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
      if (!preserveStagedOnDestroy) {
        saveDraftNow();
      }
    } else if (!preserveStagedOnDestroy) {
      for (const id of addedAttachmentIds) {
        void api.cancelStagedAttachment(id).catch(() => {});
      }
    }
    onDirtyChange?.(false);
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
    if (
      lastNode &&
      (lastNode.type.name === "table" ||
        lastNode.type.name === "codeBlock" ||
        lastNode.type.name === "horizontalRule")
    ) {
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

  function triggerExpand() {
    if (!onExpand) return;
    preserveStagedOnDestroy = true;
    saveDraftNow();
    onExpand(getSnapshot());
  }

  function toggleHeading(level: 1 | 2 | 3) {
    editor?.chain().focus().toggleHeading({ level }).run();
  }

  function insertHorizontalRule() {
    if (sourceMode) {
      rawMarkdown += (rawMarkdown && !rawMarkdown.endsWith("\n") ? "\n\n" : "") + "---\n\n";
      scheduleSaveDraft();
      return;
    }
    editor?.chain().focus().setHorizontalRule().run();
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
    if (!allowAttachments) return;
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
    if (isSubmitting || !onSubmit) return;
    const content = getCurrentMarkdown();
    if (!allowEmptySubmit && !content && attachments.length === 0) return;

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
      restoredEditDraft = false;
      clearStoredDraft();
      // Reset if this is the top capture composer (not inline/modal/toolbar-less edit)
      if (showToolbar && !showCancel && !focusMode) {
        rawMarkdown = "";
        attachments = [];
        memoSource = "manual";
        sourceMenuOpen = false;
        editor?.commands.clearContent();
        closePopup();
        onChange?.("");
      }
      updateDerivedMetrics(!showToolbar || showCancel || focusMode ? content : "");
    } catch (e) {
      onToast?.(`保存失败：${String(e)}`);
    } finally {
      isSubmitting = false;
    }
  }

  export function requestCancel() {
    if (!computeDirty()) {
      void finishDiscardAndCancel();
      return;
    }
    dirtyPromptOpen = true;
  }

  async function finishDiscardAndCancel() {
    dirtyPromptOpen = false;
    preserveStagedOnDestroy = false;
    clearStoredDraft();
    const pendingIds = [...addedAttachmentIds];
    addedAttachmentIds = [];
    for (const id of pendingIds) {
      try {
        await api.cancelStagedAttachment(id);
      } catch {
        // ignore
      }
    }
    onDirtyChange?.(false);
    onCancel?.();
  }

  function keepDraftAndCancel() {
    dirtyPromptOpen = false;
    preserveStagedOnDestroy = true;
    saveDraftNow();
    onDirtyChange?.(false);
    onToast?.("已保留修改草稿，下次编辑将自动恢复");
    onCancel?.();
  }

  function handleSourceKeydown(e: KeyboardEvent) {
    if (e.isComposing || e.keyCode === 229) return;
    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
      e.preventDefault();
      void handleSubmit();
      return;
    }
    if (
      expandable &&
      onExpand &&
      (e.ctrlKey || e.metaKey) &&
      e.shiftKey &&
      e.key.toLowerCase() === "f"
    ) {
      e.preventDefault();
      triggerExpand();
    }
  }
</script>

<svelte:window
  onkeydown={(e) => {
    if (e.key === "Escape") {
      if (dirtyPromptOpen) {
        e.preventDefault();
        e.stopPropagation();
        dirtyPromptOpen = false;
        return;
      }
      if (sourceMenuOpen) {
        e.preventDefault();
        e.stopPropagation();
        sourceMenuOpen = false;
      }
    }
  }}
/>

<div
  bind:this={containerEl}
  class="editor-card"
  class:compact
  class:no-toolbar={!showToolbar}
  class:focus-mode={focusMode}
  class:drag-over={isDragOver}
  role="region"
  aria-label="笔记编辑器"
  ondragover={(e) => {
    if (!allowAttachments) return;
    e.preventDefault();
    isDragOver = true;
  }}
  ondragleave={(e) => {
    if (!allowAttachments) return;
    if (!containerEl?.contains(e.relatedTarget as Node | null)) {
      isDragOver = false;
    }
  }}
  ondrop={handleDrop}
>
  {#if restoredEditDraft}
    <div class="draft-restored-bar">
      <span>已恢复上次未保存的草稿</span>
      <button type="button" class="draft-revert-btn" onclick={restoreSavedBaseline}>
        <RotateCcw size={12} /> 还原为已保存版本
      </button>
    </div>
  {/if}

  {#if expandable && onExpand && !focusMode}
    <button
      type="button"
      class="expand-focus-btn"
      title="放大至专注写作 (Ctrl+Shift+F)"
      aria-label="放大至专注写作"
      onclick={triggerExpand}
    >
      <Maximize2 size={14} />
    </button>
  {/if}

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
    class:focus-body={focusMode}
    class:auto-height={!showToolbar && !focusMode}
    style={focusMode || !showToolbar ? undefined : `height: ${editorHeight}px`}
    bind:this={editorEl}
    onmousedown={handleEditorSurfaceMouseDown}
  ></div>

  {#if sourceMode}
    <textarea
      class="source-textarea"
      class:focus-body={focusMode}
      style={focusMode ? undefined : `height: ${editorHeight}px`}
      bind:value={rawMarkdown}
      {placeholder}
      oninput={() => {
        onChange?.(rawMarkdown);
        scheduleSaveDraft();
      }}
      onkeydown={handleSourceKeydown}
    ></textarea>
  {/if}

  {#if !focusMode && showToolbar}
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
  {/if}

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
  {#if showToolbar && showFormatBar && !sourceMode && editor}
    <div class="format-subbar">
      <button
        type="button"
        class="tool-btn text-btn"
        class:active={activeHeading === 1}
        title="一级标题 (# 空格)"
        onclick={() => toggleHeading(1)}
      >
        H1
      </button>
      <button
        type="button"
        class="tool-btn text-btn"
        class:active={activeHeading === 2}
        title="二级标题 (## 空格)"
        onclick={() => toggleHeading(2)}
      >
        H2
      </button>
      <button
        type="button"
        class="tool-btn text-btn"
        class:active={activeHeading === 3}
        title="三级标题 (### 空格)"
        onclick={() => toggleHeading(3)}
      >
        H3
      </button>
      <button
        type="button"
        class="tool-btn"
        class:active={activeBlockquote}
        title="引用块 (> 空格)"
        onclick={() => editor?.chain().focus().toggleBlockquote().run()}
      >
        <TextQuote size={14} />
      </button>
      <button
        type="button"
        class="tool-btn"
        title="分割线 (---)"
        onclick={insertHorizontalRule}
      >
        <Minus size={14} />
      </button>

      <span class="tool-divider"></span>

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
  {#if showToolbar}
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
        class:active={activeTaskList}
        title="任务清单 (- [ ] )"
        aria-label="任务清单"
        disabled={sourceMode}
        onclick={() => editor?.chain().focus().toggleTaskList().run()}
      >
        <ListTodo size={15} />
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
      {#if charCount > 0 && (focusMode || charCount >= 200)}
        <span class="char-count" title="当前正文字符数（不含空白）">{charCount.toLocaleString()} 字</span>
      {/if}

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
        <button type="button" class="cancel-btn" onclick={requestCancel}>取消</button>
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
  {/if}
</div>

{#if dirtyPromptOpen}
  <!-- svelte-ignore a11y_click_events_have_key_events -->
  <div
    class="dirty-backdrop"
    role="dialog"
    aria-modal="true"
    tabindex="-1"
    onclick={() => (dirtyPromptOpen = false)}
  >
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="dirty-modal" onclick={(e) => e.stopPropagation()}>
      <h4>有未保存的修改</h4>
      <p>
        {#if isEditingExisting}
          你可以保留修改草稿（下次打开该卡片编辑时自动恢复），或放弃本次改动。
        {:else}
          关闭后将丢弃本次尚未发送的内容。
        {/if}
      </p>
      <div class="dirty-actions">
        <button type="button" class="dirty-btn" onclick={() => (dirtyPromptOpen = false)}>
          继续编辑
        </button>
        {#if isEditingExisting && draftKey}
          <button type="button" class="dirty-btn accent" onclick={keepDraftAndCancel}>
            保留草稿关闭
          </button>
        {/if}
        <button type="button" class="dirty-btn danger" onclick={finishDiscardAndCancel}>
          放弃修改
        </button>
      </div>
    </div>
  </div>
{/if}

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

  .editor-card.no-toolbar {
    padding: 10px 12px;
    border-width: 1px;
    border-radius: 8px;
    box-shadow: none;
  }

  .editor-card.no-toolbar .editor-body {
    padding-right: 4px;
  }

  .editor-card.no-toolbar :global(.ProseMirror) {
    padding-bottom: 6px;
  }

  .editor-body.auto-height {
    min-height: 82px;
    max-height: 260px;
  }

  .editor-card.focus-mode {
    border: none;
    border-radius: 0;
    box-shadow: none;
    padding: 0;
    background: transparent;
    display: flex;
    flex-direction: column;
    flex: 1;
    min-height: 0;
    height: 100%;
  }

  .editor-card.focus-mode:focus-within {
    border-color: transparent;
    box-shadow: none;
  }

  .draft-restored-bar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 10px;
    padding: 6px 11px;
    margin-bottom: 10px;
    border-radius: 8px;
    background: #fffbeb;
    border: 1px solid #fde68a;
    color: #92400e;
    font-size: calc(12px * var(--ui-scale));
  }

  .draft-revert-btn {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    border: 1px solid #fcd34d;
    background: #fff;
    color: #92400e;
    border-radius: 6px;
    padding: 2px 8px;
    font-size: calc(11.5px * var(--ui-scale));
    font-weight: 500;
  }
  .draft-revert-btn:hover {
    background: #fef3c7;
  }

  .expand-focus-btn {
    position: absolute;
    top: 10px;
    right: 10px;
    z-index: 6;
    width: 28px;
    height: 28px;
    border-radius: 7px;
    border: 1px solid transparent;
    background: rgba(255, 255, 255, 0.86);
    color: var(--text-muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    opacity: 0.55;
    transition: opacity 0.14s ease, background 0.14s ease, color 0.14s ease, border-color 0.14s ease;
  }
  .editor-card:hover .expand-focus-btn,
  .editor-card:focus-within .expand-focus-btn {
    opacity: 1;
  }
  .expand-focus-btn:hover {
    background: var(--accent-soft);
    border-color: rgba(48, 207, 121, 0.35);
    color: var(--accent-deep);
  }

  .editor-body {
    overflow-y: auto;
    padding-right: 28px;
    cursor: text;
  }

  .editor-body.focus-body {
    flex: 1;
    min-height: 0;
    padding: 4px 8px 24px 0;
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
    padding: 8px 32px 8px 10px;
    overflow-y: auto;
  }

  .source-textarea.focus-body {
    flex: 1;
    min-height: 0;
    padding: 12px 14px;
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
    flex-wrap: wrap;
    gap: 3px;
    margin-top: 8px;
    padding: 4px 6px;
    background: #f8f9fa;
    border-radius: 7px;
    width: fit-content;
    max-width: 100%;
  }

  .char-count {
    font-size: calc(11.5px * var(--ui-scale));
    color: var(--text-muted);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
  }

  .dirty-backdrop {
    position: fixed;
    inset: 0;
    z-index: 1100;
    background: rgba(15, 23, 42, 0.38);
    backdrop-filter: blur(2px);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .dirty-modal {
    width: 390px;
    max-width: 92vw;
    background: #fff;
    border-radius: 12px;
    padding: 18px 20px;
    box-shadow: var(--shadow-popover);
  }
  .dirty-modal h4 {
    margin: 0 0 6px;
    font-size: calc(15px * var(--ui-scale));
    color: var(--text-primary);
  }
  .dirty-modal p {
    margin: 0 0 16px;
    font-size: calc(13px * var(--ui-scale));
    color: var(--text-secondary);
    line-height: 1.55;
  }
  .dirty-actions {
    display: flex;
    justify-content: flex-end;
    flex-wrap: wrap;
    gap: 8px;
  }
  .dirty-btn {
    border: 1px solid var(--border-light);
    background: #fff;
    color: var(--text-secondary);
    border-radius: 7px;
    padding: 6px 12px;
    font-size: calc(12.5px * var(--ui-scale));
    font-weight: 500;
  }
  .dirty-btn:hover {
    background: var(--bg-subtle);
    color: var(--text-primary);
  }
  .dirty-btn.accent {
    border-color: rgba(48, 207, 121, 0.45);
    background: var(--accent-soft);
    color: var(--accent-deep);
  }
  .dirty-btn.accent:hover {
    background: var(--accent-soft-hover);
  }
  .dirty-btn.danger {
    border-color: #fca5a5;
    background: var(--danger-soft);
    color: var(--danger);
  }
  .dirty-btn.danger:hover {
    background: #fee2e2;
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
