import type { JSONContent } from "@tiptap/core";
import { Marked, type Tokens } from "marked";
import type { MemoSummary } from "./api";
import { parseContent } from "./syntax";

export interface MemoRefMeta {
  date?: string;
  preview: string;
  deleted?: boolean;
}

const INLINE_MEMO_REF_RE = /^@memo:([0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26})(?![A-Za-z0-9])/;

/**
 * Convert Markdown text into Tiptap ProseMirror JSONContent.
 * Preserves unsupported Markdown syntax (such as `# Heading` or `> quote`) as literal paragraph text
 * so round-trip editing never silently drops content (DESIGN.md 2.1).
 */
export function markdownToTiptapDoc(
  markdown: string,
  refMetaMap?: Map<string, MemoRefMeta>
): JSONContent {
  if (!markdown || !markdown.trim()) {
    return { type: "doc", content: [{ type: "paragraph" }] };
  }

  const lines = markdown.replace(/\r\n/g, "\n").split("\n");
  const blocks: JSONContent[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Blank lines become empty paragraphs so they survive the round trip back to Markdown.
    if (line.trim() === "") {
      blocks.push({ type: "paragraph" });
      i++;
      continue;
    }

    // 1. Fenced code block (``` or ~~~)
    const fenceMatch = line.match(/^ {0,3}(`{3,}|~{3,})(.*)$/);
    if (fenceMatch) {
      const fence = fenceMatch[1];
      const fenceChar = fence[0];
      const fenceLen = fence.length;
      const lang = fenceMatch[2].trim();
      const codeLines: string[] = [];
      i++;
      while (i < lines.length) {
        const closeRe = new RegExp(`^ {0,3}${fenceChar}{${fenceLen},}\\s*$`);
        if (closeRe.test(lines[i])) {
          i++;
          break;
        }
        codeLines.push(lines[i]);
        i++;
      }
      const codeText = codeLines.join("\n");
      blocks.push({
        type: "codeBlock",
        attrs: { language: lang || null },
        content: codeText ? [{ type: "text", text: codeText }] : [],
      });
      continue;
    }

    // 2. GFM Table: header row + separator row `| --- | --- |`
    if (
      i + 1 < lines.length &&
      isTableRow(line) &&
      isTableSeparator(lines[i + 1])
    ) {
      const headerCells = splitTableRow(line);
      const colCount = Math.max(headerCells.length, splitTableRow(lines[i + 1]).length);
      i += 2;
      const bodyRows: string[][] = [];
      while (i < lines.length && lines[i].trim() !== "" && isTableRow(lines[i])) {
        bodyRows.push(splitTableRow(lines[i]));
        i++;
      }

      const tableRows: JSONContent[] = [];
      tableRows.push({
        type: "tableRow",
        content: normalizeCells(headerCells, colCount).map((cell) => ({
          type: "tableHeader",
          content: [{ type: "paragraph", content: parseInlineMarkdown(cell, refMetaMap) }],
        })),
      });
      for (const row of bodyRows) {
        tableRows.push({
          type: "tableRow",
          content: normalizeCells(row, colCount).map((cell) => ({
            type: "tableCell",
            content: [{ type: "paragraph", content: parseInlineMarkdown(cell, refMetaMap) }],
          })),
        });
      }
      blocks.push({ type: "table", content: tableRows });
      continue;
    }

    // 3. Unordered list (- or * or + followed by space)
    if (/^[-*+]\s+/.test(line)) {
      const items: JSONContent[] = [];
      while (i < lines.length && /^[-*+]\s+/.test(lines[i])) {
        const text = lines[i].replace(/^[-*+]\s+/, "");
        items.push({
          type: "listItem",
          content: [{ type: "paragraph", content: parseInlineMarkdown(text, refMetaMap) }],
        });
        i++;
      }
      blocks.push({ type: "bulletList", content: items });
      continue;
    }

    // 4. Ordered list (`1. item`), keeping its start number
    if (/^\d+\.\s+/.test(line)) {
      const start = parseInt(line, 10);
      const items: JSONContent[] = [];
      while (i < lines.length && /^\d+\.\s+/.test(lines[i])) {
        const text = lines[i].replace(/^\d+\.\s+/, "");
        items.push({
          type: "listItem",
          content: [{ type: "paragraph", content: parseInlineMarkdown(text, refMetaMap) }],
        });
        i++;
      }
      blocks.push({
        type: "orderedList",
        attrs: start !== 1 ? { start } : undefined,
        content: items,
      });
      continue;
    }

    // 5. Paragraph (including preserved unknown syntax like `# Heading`, `> quote`, etc.)
    const inlineContent = parseInlineMarkdown(line, refMetaMap);
    blocks.push({
      type: "paragraph",
      content: inlineContent.length > 0 ? inlineContent : undefined,
    });
    i++;
  }

  return {
    type: "doc",
    content: blocks.length > 0 ? blocks : [{ type: "paragraph" }],
  };
}

function isTableRow(line: string): boolean {
  const trimmed = line.trim();
  return trimmed.includes("|") && !trimmed.startsWith("```");
}

function isTableSeparator(line: string): boolean {
  const trimmed = line.trim();
  if (!trimmed.includes("|")) return false;
  const cells = splitTableRow(trimmed);
  return cells.length > 0 && cells.every((c) => /^:?-{3,}:?$/.test(c.trim()));
}

function splitTableRow(line: string): string[] {
  let trimmed = line.trim();
  if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
  if (trimmed.endsWith("|")) trimmed = trimmed.slice(0, -1);
  // Split on unescaped pipes
  const cells: string[] = [];
  let cur = "";
  for (let idx = 0; idx < trimmed.length; idx++) {
    if (trimmed[idx] === "\\" && trimmed[idx + 1] === "|") {
      cur += "|";
      idx++;
    } else if (trimmed[idx] === "|") {
      cells.push(cur.trim());
      cur = "";
    } else {
      cur += trimmed[idx];
    }
  }
  cells.push(cur.trim());
  return cells;
}

function normalizeCells(cells: string[], colCount: number): string[] {
  const out = cells.slice(0, colCount);
  while (out.length < colCount) out.push("");
  return out;
}

/**
 * Parse inline Markdown (`code`, **bold**, *italic*, ~~strike~~, ==highlight==, [text](url), @memo:<ULID>)
 * into Tiptap inline JSONContent nodes.
 */
function parseInlineMarkdown(
  text: string,
  refMetaMap?: Map<string, MemoRefMeta>
): JSONContent[] {
  if (!text) return [];
  const nodes: JSONContent[] = [];

  const pushText = (value: string, marks?: Array<{ type: string; attrs?: Record<string, unknown> }>) => {
    if (!value) return;
    const node: JSONContent = { type: "text", text: value };
    if (marks && marks.length > 0) node.marks = marks;
    nodes.push(node);
  };

  let i = 0;
  let plainBuf = "";
  const flushPlain = () => {
    if (plainBuf) {
      pushText(plainBuf);
      plainBuf = "";
    }
  };

  while (i < text.length) {
    // 0. Memo reference chip: `@memo:<26-char ULID>`
    if (
      text[i] === "@" &&
      (i === 0 || !/[A-Za-z0-9_]/.test(text[i - 1]))
    ) {
      const m = text.slice(i).match(INLINE_MEMO_REF_RE);
      if (m) {
        flushPlain();
        const id = m[1].toUpperCase();
        const meta = refMetaMap?.get(id);
        nodes.push({
          type: "memoRef",
          attrs: {
            id,
            date: meta?.date ?? "",
            preview: meta?.preview ?? "",
            deleted: meta?.deleted ?? false,
          },
        });
        i += m[0].length;
        continue;
      }
    }
    // 1. Inline code: `...`
    if (text[i] === "`") {
      let ticks = 0;
      while (i + ticks < text.length && text[i + ticks] === "`") ticks++;
      const closeMarker = "`".repeat(ticks);
      const closeIdx = text.indexOf(closeMarker, i + ticks);
      if (closeIdx !== -1) {
        flushPlain();
        const inner = text.slice(i + ticks, closeIdx);
        pushText(inner, [{ type: "code" }]);
        i = closeIdx + ticks;
        continue;
      }
    }

    // 2. Markdown link: [label](url)
    if (text[i] === "[") {
      const mid = text.indexOf("](", i + 1);
      if (mid !== -1) {
        const end = text.indexOf(")", mid + 2);
        if (end !== -1) {
          const label = text.slice(i + 1, mid);
          const href = text.slice(mid + 2, end).trim();
          if (label && href) {
            flushPlain();
            pushText(label, [{ type: "link", attrs: { href, target: "_blank" } }]);
            i = end + 1;
            continue;
          }
        }
      }
    }

    // 3. Bold: **...** (must not start or end with whitespace)
    if (text.startsWith("**", i) && text[i + 2] && !/\s/.test(text[i + 2])) {
      const closeIdx = text.indexOf("**", i + 2);
      if (closeIdx > i + 2 && !/\s/.test(text[closeIdx - 1])) {
        flushPlain();
        pushText(text.slice(i + 2, closeIdx), [{ type: "bold" }]);
        i = closeIdx + 2;
        continue;
      }
    }

    // 4. Strikethrough: ~~...~~
    if (text.startsWith("~~", i) && text[i + 2] && !/\s/.test(text[i + 2])) {
      const closeIdx = text.indexOf("~~", i + 2);
      if (closeIdx > i + 2 && !/\s/.test(text[closeIdx - 1])) {
        flushPlain();
        pushText(text.slice(i + 2, closeIdx), [{ type: "strike" }]);
        i = closeIdx + 2;
        continue;
      }
    }

    // 5. Highlight: ==...==
    if (text.startsWith("==", i) && text[i + 2] && !/\s/.test(text[i + 2])) {
      const closeIdx = text.indexOf("==", i + 2);
      if (closeIdx > i + 2 && !/\s/.test(text[closeIdx - 1])) {
        flushPlain();
        pushText(text.slice(i + 2, closeIdx), [{ type: "highlight" }]);
        i = closeIdx + 2;
        continue;
      }
    }

    // 6. Italic: *...* (single star, not double, not surrounded by whitespace like `2 * 3 * 4`)
    if (text[i] === "*" && text[i + 1] !== "*" && text[i + 1] && !/\s/.test(text[i + 1])) {
      const closeIdx = text.indexOf("*", i + 1);
      if (closeIdx > i + 1 && !/\s/.test(text[closeIdx - 1])) {
        flushPlain();
        pushText(text.slice(i + 1, closeIdx), [{ type: "italic" }]);
        i = closeIdx + 1;
        continue;
      }
    }

    plainBuf += text[i];
    i++;
  }
  flushPlain();
  return nodes;
}

/**
 * Serialize a Tiptap ProseMirror JSONContent document back into clean GFM Markdown
 * (with `==highlight==` custom extension).
 */
export function tiptapDocToMarkdown(doc: JSONContent): string {
  const blocks = doc.content ?? [];
  const out: string[] = [];
  let prev: JSONContent | null = null;

  for (const node of blocks) {
    const serialized = serializeBlock(node);
    if (serialized === null) continue;
    if (prev && needsBlankLineBetween(prev, node)) {
      out.push("");
    }
    out.push(serialized);
    prev = node;
  }

  return out.join("\n").replace(/\n+$/, "");
}

/** Blocks that swallow directly following text (list item / blockquote lazy continuation, extra table row). */
const ABSORBING_BLOCKS = new Set(["bulletList", "orderedList", "table", "blockquote"]);

function isEmptyParagraph(node: JSONContent): boolean {
  return node.type === "paragraph" && (node.content ?? []).length === 0;
}

/**
 * Whether two adjacent blocks need a blank line between them so Markdown renders them as separate
 * blocks again. Fences, headings, quotes and lists interrupt the previous block on their own; plain
 * text, table rows and an ordered list not starting at 1 do not.
 */
function needsBlankLineBetween(prev: JSONContent, next: JSONContent): boolean {
  if (isEmptyParagraph(prev) || isEmptyParagraph(next)) return false;
  const lateOrderedList = next.type === "orderedList" && Number(next.attrs?.start ?? 1) !== 1;
  const absorbable = next.type === "paragraph" || next.type === "table" || lateOrderedList;
  if (!absorbable) return false;
  return ABSORBING_BLOCKS.has(prev.type ?? "") || (lateOrderedList && prev.type === "paragraph");
}

function serializeBlock(node: JSONContent): string | null {
  switch (node.type) {
    case "paragraph":
      return serializeInline(node.content ?? []);

    case "heading": {
      const level = Number(node.attrs?.level ?? 1);
      return `${"#".repeat(level)} ${serializeInline(node.content ?? [])}`;
    }

    case "blockquote": {
      const inner = (node.content ?? [])
        .map((c) => serializeBlock(c) ?? "")
        .join("\n")
        .split("\n")
        .map((line) => `> ${line}`)
        .join("\n");
      return inner;
    }

    case "bulletList": {
      const items = (node.content ?? []).map((item) => {
        const text = (item.content ?? [])
          .map((c) => serializeBlock(c) ?? "")
          .join(" ")
          .trim();
        return `- ${text}`;
      });
      return items.join("\n");
    }

    case "orderedList": {
      const start = Number(node.attrs?.start ?? 1);
      const items = (node.content ?? []).map((item, idx) => {
        const text = (item.content ?? [])
          .map((c) => serializeBlock(c) ?? "")
          .join(" ")
          .trim();
        return `${start + idx}. ${text}`;
      });
      return items.join("\n");
    }

    case "codeBlock": {
      const lang = (node.attrs?.language as string) || "";
      const code = (node.content ?? []).map((c) => c.text ?? "").join("");
      return `\`\`\`${lang}\n${code}\n\`\`\``;
    }

    case "table": {
      const rows = node.content ?? [];
      if (rows.length === 0) return "";
      const matrix: string[][] = rows.map((row) =>
        (row.content ?? []).map((cell) => {
          // Single-line GFM table cell
          const cellText = (cell.content ?? [])
            .map((c) => serializeBlock(c) ?? "")
            .join(" ")
            .replace(/\r?\n/g, " ")
            .replace(/\|/g, "\\|")
            .trim();
          return cellText;
        })
      );
      const colCount = Math.max(...matrix.map((r) => r.length), 1);
      const padRow = (r: string[]) => {
        const copy = r.slice(0, colCount);
        while (copy.length < colCount) copy.push("");
        return `| ${copy.join(" | ")} |`;
      };
      const headerLine = padRow(matrix[0]);
      const sepLine = `| ${Array(colCount).fill("---").join(" | ")} |`;
      const bodyLines = matrix.slice(1).map(padRow);
      return [headerLine, sepLine, ...bodyLines].join("\n");
    }

    case "horizontalRule":
      return "---";

    default:
      return serializeInline(node.content ?? []);
  }
}

function serializeInline(nodes: JSONContent[]): string {
  let out = "";
  for (const node of nodes) {
    if (node.type === "hardBreak") {
      out += "\n";
      continue;
    }
    if (node.type === "memoRef") {
      const id = String(node.attrs?.id ?? "");
      if (id) out += `@memo:${id}`;
      continue;
    }
    if (node.type !== "text") {
      if (node.content) out += serializeInline(node.content);
      continue;
    }
    let text = node.text ?? "";
    const marks = node.marks ?? [];

    // Apply code first (innermost)
    const hasCode = marks.some((m) => m.type === "code");
    if (hasCode) {
      text = text.includes("`") ? `\`\` ${text} \`\`` : `\`${text}\``;
    } else {
      for (const mark of marks) {
        switch (mark.type) {
          case "bold":
            text = `**${text}**`;
            break;
          case "italic":
            text = `*${text}*`;
            break;
          case "strike":
            text = `~~${text}~~`;
            break;
          case "highlight":
            text = `==${text}==`;
            break;
          case "link": {
            const href = String(mark.attrs?.href ?? "");
            if (href && href !== text) {
              text = `[${text}](${href})`;
            }
            break;
          }
        }
      }
    }
    out += text;
  }
  return out;
}

/** Only these link schemes are rendered as clickable; anything else (e.g. `javascript:`) is neutralized. */
const SAFE_URL_SCHEMES = new Set(["http", "https", "mailto"]);

function isSafeUrl(href: string): boolean {
  const compact = href.replace(/[\u0000-\u0020]/g, "");
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(compact);
  return !scheme || SAFE_URL_SCHEMES.has(scheme[1].toLowerCase());
}

/**
 * Markdown renderer for the read-only card stream. Memo text also arrives from other devices, the
 * Webhook and MCP clients, so raw HTML is displayed as text and unsafe link schemes are dropped:
 * the result goes into `{@html}` inside a webview that can call privileged Tauri commands.
 */
const cardMarked = new Marked({
  gfm: true,
  breaks: true,
  async: false,
  renderer: {
    html(token: Tokens.HTML | Tokens.Tag) {
      const escaped = escapeHtml(token.text);
      return token.block ? `<p>${escaped}</p>` : escaped;
    },
  },
  walkTokens(token) {
    if ((token.type === "link" || token.type === "image") && !isSafeUrl(token.href)) {
      token.href = "#";
    }
  },
});

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

/**
 * Render a memo's Markdown content to safe HTML for the read-only card stream,
 * replacing valid `#tag` spans with clickable tag buttons, `@memo:<ULID>` spans with clickable chips,
 * and `==highlight==` with `<mark>`.
 */
export function renderMemoCardHtml(
  content: string,
  references: MemoSummary[] = [],
  highlightKeyword = ""
): string {
  const refMap = new Map<string, MemoSummary>();
  for (const r of references) {
    refMap.set(r.id.toUpperCase(), r);
  }

  // Use authoritative syntax parser to find exact tag & ref spans outside code/URLs
  const parsed = parseContent(content);
  type TokenReplacement = { start: number; end: number; placeholder: string; html: string };
  const replacements: TokenReplacement[] = [];

  let tokenIdx = 0;
  for (const span of parsed.tagSpans) {
    const placeholder = `@@CDTAG${tokenIdx++}@@`;
    const tagDisplay = escapeHtml(`#${span.normalized}`);
    const tagAttr = escapeHtml(span.normalized);
    replacements.push({
      start: span.start,
      end: span.end,
      placeholder,
      html: `<button type="button" class="memo-tag-chip" data-tag="${tagAttr}">${tagDisplay}</button>`,
    });
  }

  for (const span of parsed.refSpans) {
    const placeholder = `@@CDREF${tokenIdx++}@@`;
    const summary = refMap.get(span.targetId);
    const isDeleted = !summary || summary.is_deleted || summary.is_purged;
    const label = isDeleted
      ? "原卡片已删除"
      : summary.content_preview || span.targetId.slice(0, 10);
    const idAttr = escapeHtml(span.targetId);
    const cls = isDeleted ? "memo-ref-chip deleted" : "memo-ref-chip";
    replacements.push({
      start: span.start,
      end: span.end,
      placeholder,
      html: `<button type="button" class="${cls}" data-memo-ref="${idAttr}" title="@memo:${idAttr}">@${escapeHtml(label)}</button>`,
    });
  }

  replacements.sort((a, b) => b.start - a.start);
  let preprocessed = content;
  for (const rep of replacements) {
    preprocessed =
      preprocessed.slice(0, rep.start) + rep.placeholder + preprocessed.slice(rep.end);
  }

  // Convert ==highlight== outside code spans/fences via safe placeholder pass
  const htmlRaw = cardMarked.parse(preprocessed) as string;

  // Replace ==text== in rendered HTML text nodes (outside <code>/<pre>)
  let html = htmlRaw.replace(
    /(<pre[\s\S]*?<\/pre>|<code[\s\S]*?<\/code>)|==([^=\n]+)==/g,
    (match, codeBlock, hiText) => {
      if (codeBlock) return codeBlock;
      return `<mark class="memo-highlight">${hiText}</mark>`;
    }
  );

  // Restore tag & ref chips
  for (const rep of replacements) {
    html = html.split(rep.placeholder).join(rep.html);
  }

  // Optional search keyword highlighting inside text segments
  const kw = highlightKeyword.trim();
  if (kw) {
    const terms = kw
      .split(/\s+/)
      .filter(Boolean)
      .map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    if (terms.length > 0) {
      const re = new RegExp(`(${terms.join("|")})`, "gi");
      html = html.replace(/(<[^>]+>)|([^<]+)/g, (m, tag, textPart) => {
        if (tag) return tag;
        return textPart.replace(re, `<mark class="search-hit">$1</mark>`);
      });
    }
  }

  return html;
}
