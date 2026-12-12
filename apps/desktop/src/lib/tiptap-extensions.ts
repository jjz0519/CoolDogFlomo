import { Extension } from "@tiptap/core";
import TableCell from "@tiptap/extension-table-cell";
import TableHeader from "@tiptap/extension-table-header";
import { Plugin, PluginKey } from "@tiptap/pm/state";
import { Decoration, DecorationSet } from "@tiptap/pm/view";
import { parseContent } from "./syntax";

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
 * Ensures there is always a clickable trailing paragraph after a `table` or `codeBlock`
 * at the end of the document, so the user can always click below a table or press Down to type.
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
          if (lastNode.type.name === "table" || lastNode.type.name === "codeBlock") {
            const paragraph = newState.schema.nodes.paragraph;
            if (!paragraph) return null;
            const endPos = newState.doc.content.size;
            return newState.tr.insert(endPos, paragraph.create());
          }
          return null;
        },
      }),
    ];
  },
});

const highlightPluginKey = new PluginKey("cooldogSyntaxHighlight");

/**
 * ProseMirror Decoration extension that highlights `#tags` and `@memo:<ULID>`
 * live in the editor using the exact same `parseContent` parser as core-rs.
 */
export const SyntaxHighlightExtension = Extension.create({
  name: "cooldogSyntaxHighlight",
  addProseMirrorPlugins() {
    return [
      new Plugin({
        key: highlightPluginKey,
        props: {
          decorations(state) {
            const decorations: Decoration[] = [];
            state.doc.descendants((node, pos) => {
              if (node.type.name === "codeBlock") {
                return false;
              }
              if (!node.isTextblock) return true;

              // Collect text segments with exact doc positions, skipping inline code marks
              let blockText = "";
              const posMap: number[] = [];
              node.forEach((child, offset) => {
                if (child.isText && child.text) {
                  const hasCodeMark = child.marks.some((m) => m.type.name === "code");
                  const hasLinkMark = child.marks.some((m) => m.type.name === "link");
                  const childStart = pos + 1 + offset;
                  for (let idx = 0; idx < child.text.length; idx++) {
                    // Replace code/link text with spaces so parser skips them identically
                    blockText += hasCodeMark || hasLinkMark ? " " : child.text[idx];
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
            return DecorationSet.create(state.doc, decorations);
          },
        },
      }),
    ];
  },
});
