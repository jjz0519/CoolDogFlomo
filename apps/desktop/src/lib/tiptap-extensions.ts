import { Extension, Node, mergeAttributes } from "@tiptap/core";
import TableCell from "@tiptap/extension-table-cell";
import TableHeader from "@tiptap/extension-table-header";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import { parseContent } from "./syntax";

/**
 * Inline atomic chip node for `@memo:<26-char ULID>` references inside the Tiptap editor.
 * Displays a compact date + summary chip instead of the raw ULID, while serializing cleanly
 * back to `@memo:<ULID>` in Markdown (DESIGN.md 2.3).
 */
export const MemoRefNode = Node.create({
  name: "memoRef",
  group: "inline",
  inline: true,
  atom: true,
  selectable: true,

  addAttributes() {
    return {
      id: { default: "", rendered: false },
      date: { default: "", rendered: false },
      preview: { default: "", rendered: false },
      deleted: { default: false, rendered: false },
    };
  },

  parseHTML() {
    return [
      {
        tag: "span[data-memo-ref]",
        getAttrs: (el) => {
          if (!(el instanceof HTMLElement)) return false;
          return {
            id: el.dataset.memoRef ?? "",
            date: el.dataset.memoDate ?? "",
            preview: el.dataset.memoPreview ?? "",
            deleted: el.dataset.memoDeleted === "true",
          };
        },
      },
    ];
  },

  renderHTML({ node, HTMLAttributes }) {
    const id = String(node.attrs.id ?? "");
    const date = String(node.attrs.date ?? "");
    const preview = String(node.attrs.preview ?? "");
    const deleted = Boolean(node.attrs.deleted);

    const displayText = deleted
      ? "原卡片已删除"
      : preview || (id ? `卡片 ${id.slice(-6)}` : "引用卡片");

    const titleText = deleted
      ? "原卡片已删除"
      : [date, preview].filter(Boolean).join(" · ") || `@memo:${id}`;

    const children: Array<string | [string, Record<string, string>, string]> = [
      ["span", { class: "emr-at" }, "@"],
    ];
    if (date && !deleted) {
      children.push(["span", { class: "emr-date" }, date]);
    }
    children.push(["span", { class: "emr-text" }, displayText]);

    return [
      "span",
      mergeAttributes(HTMLAttributes, {
        class: deleted ? "editor-memo-ref-chip deleted" : "editor-memo-ref-chip",
        "data-memo-ref": id,
        "data-memo-date": date,
        "data-memo-preview": preview,
        "data-memo-deleted": deleted ? "true" : "false",
        contenteditable: "false",
        title: titleText,
      }),
      ...children,
    ];
  },

  renderText({ node }) {
    const id = String(node.attrs.id ?? "");
    return id ? `@memo:${id}` : "";
  },
});

/**
 * Single-line GFM TableCell: restricts content to a single paragraph so cells
 * never contain newlines, nested lists, or multiple paragraphs (DESIGN.md 2.1).
 */
export const SingleLineTableCell = TableCell.extend({
  content: "paragraph",
});

export const SingleLineTableHeader = TableHeader.extend({
  content: "paragraph",
});

/**
 * Keyboard guard for tables: blocks Enter/Shift-Enter inside table cells so
 * cells remain strictly single-line for lossless GFM serialization.
 */
export const TableSingleLineGuard = Extension.create({
  name: "tableSingleLineGuard",
  priority: 1000,
  addKeyboardShortcuts() {
    const isInTable = () =>
      this.editor.isActive("tableCell") || this.editor.isActive("tableHeader");
    return {
      Enter: () => {
        if (isInTable()) {
          // Move to next cell on Enter for smooth spreadsheet-like entry
          this.editor.commands.goToNextCell();
          return true;
        }
        return false;
      },
      "Shift-Enter": () => {
        if (isInTable()) return true;
        return false;
      },
    };
  },
});

const trailingNodePluginKey = new PluginKey("cooldogTrailingParagraph");

/**
 * Ensures there is always a clickable trailing paragraph after a `table`, `codeBlock`,
 * or `horizontalRule` at the end of the document, so the user can always click below it
 * or press Down to keep typing.
 * (Trailing empty paragraphs are stripped automatically by `tiptapDocToMarkdown`.)
 */
export const TrailingParagraphExtension = Extension.create({
  name: "cooldogTrailingParagraph",
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: trailingNodePluginKey,
        appendTransaction(_transactions, _oldState, newState) {
          const lastNode = newState.doc.lastChild;
          if (!lastNode) return null;
          if (
            lastNode.type.name === "table" ||
            lastNode.type.name === "codeBlock" ||
            lastNode.type.name === "horizontalRule"
          ) {
            const paragraph = newState.schema.nodes.paragraph;
            if (!paragraph) return null;
            const endPos = newState.doc.content.size;
            return newState.tr
              .insert(endPos, paragraph.create())
              .setMeta("addToHistory", false);
          }
          return null;
        },
      }),
    ];
  },
});

const highlightPluginKey = new PluginKey("cooldogSyntaxHighlight");

function buildSyntaxDecorations(doc: Parameters<typeof DecorationSet.create>[0]): DecorationSet {
  const decorations: Decoration[] = [];
  doc.descendants((node, pos) => {
    if (node.type.name === "codeBlock") {
      return false;
    }
    if (!node.isTextblock) return true;

    // Collect text segments with exact doc positions, skipping only inline code marks
    // (link labels can legitimately contain tags/refs, matching core-rs/src/parser.rs).
    let blockText = "";
    const posMap: number[] = [];
    node.forEach((child, offset) => {
      if (child.isText && child.text) {
        const hasCodeMark = child.marks.some((m) => m.type.name === "code");
        const childStart = pos + 1 + offset;
        for (let idx = 0; idx < child.text.length; idx++) {
          blockText += hasCodeMark ? " " : child.text[idx];
          posMap.push(childStart + idx);
        }
      } else {
        blockText += " ";
        posMap.push(pos + 1 + offset);
      }
    });

    if (!blockText.includes("#") && !blockText.includes("@memo:")) {
      return false;
    }

    const parsed = parseContent(blockText);
    for (const span of parsed.tagSpans) {
      const from = posMap[span.start];
      const to = posMap[span.end - 1] + 1;
      if (from !== undefined && to !== undefined && to > from) {
        decorations.push(
          Decoration.inline(from, to, { class: "editor-tag-pill" })
        );
      }
    }
    for (const span of parsed.refSpans) {
      const from = posMap[span.start];
      const to = posMap[span.end - 1] + 1;
      if (from !== undefined && to !== undefined && to > from) {
        decorations.push(
          Decoration.inline(from, to, { class: "editor-ref-pill" })
        );
      }
    }
    return false;
  });
  return DecorationSet.create(doc, decorations);
}

/**
 * ProseMirror Decoration extension that highlights `#tags` and `@memo:<ULID>`
 * live in the editor using the exact same `parseContent` parser as core-rs.
 * Caches DecorationSet in plugin state so selection-only transactions do zero work.
 */
export const SyntaxHighlightExtension = Extension.create({
  name: "cooldogSyntaxHighlight",
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: highlightPluginKey,
        state: {
          init(_config, state) {
            return buildSyntaxDecorations(state.doc);
          },
          apply(tr, oldSet, _oldState, newState) {
            if (!tr.docChanged) return oldSet;
            return buildSyntaxDecorations(newState.doc);
          },
        },
        props: {
          decorations(state) {
            return highlightPluginKey.getState(state) as DecorationSet | undefined;
          },
        },
      }),
    ];
  },
});
