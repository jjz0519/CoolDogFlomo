import type { JSONContent } from "@tiptap/core";
import DOMPurify from "dompurify";
import { Marked, type Tokens } from "marked";
import type { MemoSummary } from "./api";
import { parseContent } from "./syntax";

export interface MemoRefMeta {
  date?: string;
  preview: string;
  deleted?: boolean;
}

const INLINE_MEMO_REF_RE = /^@memo:([0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26})(?![A-Za-z0-9_])/;
const HEADING_LINE_RE = /^(#{1,4})\s+(.*)$/;
const HR_LINE_RE = /^ {0,3}(?:---+|\*\*\*+|___+)\s*$/;
const BLOCKQUOTE_LINE_RE = /^ {0,3}> ?(.*)$/;
const TASK_LINE_RE = /^( *)[-*+]\s+\[([ xX])\]\s+(.*)$/;
const BULLET_LINE_RE = /^( *)([-*+])\s+(.*)$/;
const ORDERED_LINE_RE = /^( *)(\d+)\.\s+(.*)$/;

/**
 * Convert Markdown text into Tiptap ProseMirror JSONContent.
 * Supports headings (H1-H4), blockquotes, horizontal rules, task lists, bullet/ordered lists,
 * fenced code blocks, GFM tables, and inline marks, while preserving any remaining unsupported
 * Markdown syntax as literal paragraph text so round-trip editing never silently drops content.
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

    // 3. Horizontal rule (`---`, `***`, `___`)
    if (HR_LINE_RE.test(line)) {
      blocks.push({ type: "horizontalRule" });
      i++;
      continue;
    }

    // 4. ATX Heading (`#` to `####` followed by whitespace; `#tag` without space stays a paragraph)
    const headingMatch = line.match(HEADING_LINE_RE);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const inlineContent = parseInlineMarkdown(headingMatch[2], refMetaMap);
      blocks.push({
        type: "heading",
        attrs: { level },
        content: inlineContent.length > 0 ? inlineContent : undefined,
      });
      i++;
      continue;
    }

    // 5. Blockquote (`> ...`)
    if (BLOCKQUOTE_LINE_RE.test(line)) {
      const quoteLines: string[] = [];
      while (i < lines.length) {
        const qm = lines[i].match(BLOCKQUOTE_LINE_RE);
        if (!qm) break;
        quoteLines.push(qm[1]);
        i++;
      }
      const innerDoc = markdownToTiptapDoc(quoteLines.join("\n"), refMetaMap);
      blocks.push({
        type: "blockquote",
        content:
          innerDoc.content && innerDoc.content.length > 0
            ? innerDoc.content
            : [{ type: "paragraph" }],
      });
      continue;
    }

    // 6. Task list, unordered list, or ordered list (with nested sublist support)
    const taskMatch = line.match(TASK_LINE_RE);
    if (taskMatch && taskMatch[1].length <= 3) {
      const parsed = parseListBlock(lines, i, taskMatch[1].length, "task", refMetaMap);
      blocks.push(parsed.node);
      i = parsed.nextIndex;
      continue;
    }

    const bulletMatch = line.match(BULLET_LINE_RE);
    if (bulletMatch && bulletMatch[1].length <= 3) {
      const parsed = parseListBlock(lines, i, bulletMatch[1].length, "bullet", refMetaMap);
      blocks.push(parsed.node);
      i = parsed.nextIndex;
      continue;
    }

    const orderedMatch = line.match(ORDERED_LINE_RE);
    if (orderedMatch && orderedMatch[1].length <= 3) {
      const parsed = parseListBlock(lines, i, orderedMatch[1].length, "ordered", refMetaMap);
      blocks.push(parsed.node);
      i = parsed.nextIndex;
      continue;
    }

    // 7. Paragraph (preserving any remaining syntax verbatim)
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

function parseListBlock(
  lines: string[],
  startIndex: number,
  baseIndent: number,
  kind: "task" | "bullet" | "ordered",
  refMetaMap?: Map<string, MemoRefMeta>
): { node: JSONContent; nextIndex: number } {
  const items: JSONContent[] = [];
  let i = startIndex;
  let startNumber = 1;
  let first = true;

  while (i < lines.length) {
    const line = lines[i];
    if (kind === "bullet" && TASK_LINE_RE.test(line)) {
      break;
    }
    const match =
      kind === "task"
        ? line.match(TASK_LINE_RE)
        : kind === "bullet"
          ? line.match(BULLET_LINE_RE)
          : line.match(ORDERED_LINE_RE);
    if (!match || match[1].length !== baseIndent) {
      break;
    }
    if (first && kind === "ordered") {
      startNumber = parseInt(match[2], 10) || 1;
      first = false;
    }
    const checked = kind === "task" ? match[2].toLowerCase() === "x" : false;
    const text = match[3];
    const inline = parseInlineMarkdown(text, refMetaMap);
    const itemContent: JSONContent[] = [
      { type: "paragraph", content: inline.length > 0 ? inline : undefined },
    ];
    i++;

    // Consume indented nested sublists belonging to this list item
    while (i < lines.length) {
      const nextLine = lines[i];
      const nextTask = nextLine.match(TASK_LINE_RE);
      if (nextTask && nextTask[1].length > baseIndent) {
        const sub = parseListBlock(lines, i, nextTask[1].length, "task", refMetaMap);
        itemContent.push(sub.node);
        i = sub.nextIndex;
        continue;
      }
      const nextBullet = nextLine.match(BULLET_LINE_RE);
      if (nextBullet && nextBullet[1].length > baseIndent) {
        const sub = parseListBlock(lines, i, nextBullet[1].length, "bullet", refMetaMap);
        itemContent.push(sub.node);
        i = sub.nextIndex;
        continue;
      }
      const nextOrdered = nextLine.match(ORDERED_LINE_RE);
      if (nextOrdered && nextOrdered[1].length > baseIndent) {
        const sub = parseListBlock(lines, i, nextOrdered[1].length, "ordered", refMetaMap);
        itemContent.push(sub.node);
        i = sub.nextIndex;
        continue;
      }
      break;
    }

    if (kind === "task") {
      items.push({
        type: "taskItem",
        attrs: { checked },
        content: itemContent,
      });
    } else {
      items.push({
        type: "listItem",
        content: itemContent,
      });
    }
  }

  if (kind === "task") {
    return {
      node: { type: "taskList", content: items },
      nextIndex: i,
    };
  }
  if (kind === "bullet") {
    return {
      node: { type: "bulletList", content: items },
      nextIndex: i,
    };
  }
  return {
    node: {
      type: "orderedList",
      attrs: startNumber !== 1 ? { start: startNumber } : undefined,
      content: items,
    },
    nextIndex: i,
  };
}

function isTableRow(line: string): boolean {
  const trimmed = line.trim();
  return trimmed.includes("|") && !trimmed.startsWith("```") && !trimmed.startsWith("~~~");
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
  if (trimmed.endsWith("|") && !isEscapedAt(trimmed, trimmed.length - 1)) {
    trimmed = trimmed.slice(0, -1);
  }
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

function isEscapedAt(s: string, idx: number): boolean {
  let backslashes = 0;
  for (let i = idx - 1; i >= 0 && s[i] === "\\"; i--) {
    backslashes++;
  }
  return backslashes % 2 === 1;
}

function normalizeCells(cells: string[], colCount: number): string[] {
  const out = cells.slice(0, colCount);
  while (out.length < colCount) out.push("");
  return out;
}

type InlineMark = { type: string; attrs?: Record<string, unknown> };

function findExactBacktickClose(text: string, from: number, tickCount: number): number {
  let search = from;
  while (search < text.length) {
    if (text[search] === "`") {
      let run = 0;
      while (search + run < text.length && text[search + run] === "`") {
        run++;
      }
      if (run === tickCount) {
        return search;
      }
      search += run;
    } else {
      search++;
    }
  }
  return -1;
}

function parseMarkdownLinkAt(
  text: string,
  start: number
): { label: string; href: string; end: number } | null {
  if (text[start] !== "[") return null;
  let bracketDepth = 1;
  let mid = -1;
  for (let j = start + 1; j < text.length; j++) {
    if (text[j] === "\\" && j + 1 < text.length) {
      j++;
      continue;
    }
    if (text[j] === "[") {
      bracketDepth++;
    } else if (text[j] === "]") {
      bracketDepth--;
      if (bracketDepth === 0) {
        if (text[j + 1] === "(") {
          mid = j;
        }
        break;
      }
    }
  }
  if (mid === -1) return null;

  let parenDepth = 1;
  let end = -1;
  for (let j = mid + 2; j < text.length; j++) {
    if (text[j] === "\\" && j + 1 < text.length) {
      j++;
      continue;
    }
    if (text[j] === "(") {
      parenDepth++;
    } else if (text[j] === ")") {
      parenDepth--;
      if (parenDepth === 0) {
        end = j;
        break;
      }
    }
  }
  if (end === -1) return null;

  const label = text.slice(start + 1, mid);
  const href = text.slice(mid + 2, end).trim();
  if (!label || !href) return null;
  return { label, href, end: end + 1 };
}

function findSingleStarClose(text: string, from: number): number {
  for (let j = from; j < text.length; j++) {
    if (text[j] === "*") {
      const prevStar = j > from && text[j - 1] === "*";
      const nextStar = j + 1 < text.length && text[j + 1] === "*";
      if (!prevStar && !nextStar && !/\s/.test(text[j - 1])) {
        return j;
      }
    }
  }
  return -1;
}

function findDoubleDelimiterClose(text: string, from: number, delim: string): number {
  let search = from;
  while (search < text.length) {
    const idx = text.indexOf(delim, search);
    if (idx === -1) return -1;
    // Handle `**bold *italic***`: a triple star closes inner `*` first and outer `**` at idx + 1
    if (delim === "**" && text[idx + 2] === "*" && text[idx + 3] !== "*") {
      const adjusted = idx + 1;
      if (adjusted > from && !/\s/.test(text[adjusted - 1])) {
        return adjusted;
      }
    }
    if (idx > from && !/\s/.test(text[idx - 1])) {
      return idx;
    }
    search = idx + delim.length;
  }
  return -1;
}

function hasMarkType(marks: InlineMark[], type: string): boolean {
  return marks.some((m) => m.type === type);
}

/**
 * Parse inline Markdown (`code`, **bold**, *italic*, ~~strike~~, ==highlight==, [text](url), @memo:<ULID>)
 * recursively into Tiptap inline JSONContent nodes.
 */
function parseInlineMarkdown(
  text: string,
  refMetaMap?: Map<string, MemoRefMeta>,
  activeMarks: InlineMark[] = []
): JSONContent[] {
  if (!text) return [];
  const nodes: JSONContent[] = [];

  const pushText = (value: string, extraMarks?: InlineMark[]) => {
    if (!value) return;
    const combined = extraMarks ? [...activeMarks, ...extraMarks] : activeMarks;
    const node: JSONContent = { type: "text", text: value };
    if (combined.length > 0) {
      node.marks = combined.map((m) => (m.attrs ? { type: m.type, attrs: { ...m.attrs } } : { type: m.type }));
    }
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

    // 1. Inline code: `...` (exact CommonMark backtick run matching)
    if (text[i] === "`") {
      let ticks = 0;
      while (i + ticks < text.length && text[i + ticks] === "`") ticks++;
      const closeIdx = findExactBacktickClose(text, i + ticks, ticks);
      if (closeIdx !== -1) {
        flushPlain();
        let inner = text.slice(i + ticks, closeIdx);
        // CommonMark strips one leading and one trailing space if content is not all spaces
        if (
          inner.length >= 2 &&
          inner.startsWith(" ") &&
          inner.endsWith(" ") &&
          inner.trim().length > 0
        ) {
          inner = inner.slice(1, -1);
        }
        pushText(inner, [{ type: "code" }]);
        i = closeIdx + ticks;
        continue;
      }
    }

    // 2. Markdown link: [label](url) with balanced parens and URL scheme validation
    if (text[i] === "[" && !hasMarkType(activeMarks, "link")) {
      const link = parseMarkdownLinkAt(text, i);
      if (link && isSafeUrl(link.href)) {
        flushPlain();
        const linkMarks: InlineMark[] = [
          ...activeMarks,
          { type: "link", attrs: { href: link.href, target: "_blank" } },
        ];
        nodes.push(...parseInlineMarkdown(link.label, refMetaMap, linkMarks));
        i = link.end;
        continue;
      }
    }

    // 3. Bold + Italic: ***...***
    if (
      !hasMarkType(activeMarks, "bold") &&
      !hasMarkType(activeMarks, "italic") &&
      text.startsWith("***", i) &&
      text[i + 3] &&
      !/\s/.test(text[i + 3])
    ) {
      const closeIdx = findDoubleDelimiterClose(text, i + 3, "***");
      if (closeIdx > i + 3) {
        flushPlain();
        const inner = text.slice(i + 3, closeIdx);
        nodes.push(
          ...parseInlineMarkdown(inner, refMetaMap, [
            ...activeMarks,
            { type: "bold" },
            { type: "italic" },
          ])
        );
        i = closeIdx + 3;
        continue;
      }
    }

    // 4. Bold: **...** (must not start or end with whitespace)
    if (
      !hasMarkType(activeMarks, "bold") &&
      text.startsWith("**", i) &&
      text[i + 2] &&
      !/\s/.test(text[i + 2])
    ) {
      const closeIdx = findDoubleDelimiterClose(text, i + 2, "**");
      if (closeIdx > i + 2) {
        flushPlain();
        const inner = text.slice(i + 2, closeIdx);
        nodes.push(
          ...parseInlineMarkdown(inner, refMetaMap, [...activeMarks, { type: "bold" }])
        );
        i = closeIdx + 2;
        continue;
      }
    }

    // 5. Strikethrough: ~~...~~
    if (
      !hasMarkType(activeMarks, "strike") &&
      text.startsWith("~~", i) &&
      text[i + 2] &&
      !/\s/.test(text[i + 2])
    ) {
      const closeIdx = findDoubleDelimiterClose(text, i + 2, "~~");
      if (closeIdx > i + 2) {
        flushPlain();
        const inner = text.slice(i + 2, closeIdx);
        nodes.push(
          ...parseInlineMarkdown(inner, refMetaMap, [...activeMarks, { type: "strike" }])
        );
        i = closeIdx + 2;
        continue;
      }
    }

    // 6. Highlight: ==...==
    if (
      !hasMarkType(activeMarks, "highlight") &&
      text.startsWith("==", i) &&
      text[i + 2] &&
      !/\s/.test(text[i + 2])
    ) {
      const closeIdx = findDoubleDelimiterClose(text, i + 2, "==");
      if (closeIdx > i + 2) {
        flushPlain();
        const inner = text.slice(i + 2, closeIdx);
        nodes.push(
          ...parseInlineMarkdown(inner, refMetaMap, [...activeMarks, { type: "highlight" }])
        );
        i = closeIdx + 2;
        continue;
      }
    }

    // 7. Italic: *...* (single star, not double, not surrounded by whitespace like `2 * 3 * 4`)
    if (
      !hasMarkType(activeMarks, "italic") &&
      text[i] === "*" &&
      text[i + 1] !== "*" &&
      text[i + 1] &&
      !/\s/.test(text[i + 1])
    ) {
      const closeIdx = findSingleStarClose(text, i + 1);
      if (closeIdx > i + 1) {
        flushPlain();
        const inner = text.slice(i + 1, closeIdx);
        nodes.push(
          ...parseInlineMarkdown(inner, refMetaMap, [...activeMarks, { type: "italic" }])
        );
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
    const serialized = serializeBlock(node, "");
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
const ABSORBING_BLOCKS = new Set(["bulletList", "orderedList", "taskList", "table", "blockquote"]);

function isEmptyParagraph(node: JSONContent): boolean {
  return node.type === "paragraph" && (node.content ?? []).length === 0;
}

/**
 * Whether two adjacent blocks need a blank line between them so Markdown renders them as separate
 * blocks again. Fences, headings, quotes and lists interrupt the previous block on their own; plain
 * text, table rows and an ordered list not starting at 1 do not. A `horizontalRule` (`---`)
 * immediately after a paragraph also needs a blank line so CommonMark does not treat it as an H2
 * setext underline.
 */
function needsBlankLineBetween(prev: JSONContent, next: JSONContent): boolean {
  if (isEmptyParagraph(prev) || isEmptyParagraph(next)) return false;
  if (next.type === "horizontalRule" && prev.type === "paragraph") return true;
  const lateOrderedList = next.type === "orderedList" && Number(next.attrs?.start ?? 1) !== 1;
  const absorbable = next.type === "paragraph" || next.type === "table" || lateOrderedList;
  if (!absorbable) return false;
  return ABSORBING_BLOCKS.has(prev.type ?? "") || (lateOrderedList && prev.type === "paragraph");
}

function serializeListItem(item: JSONContent, prefix: string, indent: string): string {
  const children = item.content ?? [];
  if (children.length === 0) return `${indent}${prefix}`;
  const lines: string[] = [];
  const subIndent = `${indent}  `;

  children.forEach((child, idx) => {
    if (
      child.type === "bulletList" ||
      child.type === "orderedList" ||
      child.type === "taskList"
    ) {
      const nested = serializeBlock(child, subIndent);
      if (nested) lines.push(nested);
    } else {
      const text = (serializeBlock(child, "") ?? "").trim();
      if (idx === 0) {
        lines.push(`${indent}${prefix}${text}`);
      } else if (text) {
        lines.push(`${subIndent}${text}`);
      }
    }
  });

  return lines.join("\n");
}

function longestBacktickRun(s: string): number {
  let maxRun = 0;
  let cur = 0;
  for (let i = 0; i < s.length; i++) {
    if (s[i] === "`") {
      cur++;
      if (cur > maxRun) maxRun = cur;
    } else {
      cur = 0;
    }
  }
  return maxRun;
}

function serializeBlock(node: JSONContent, indent = ""): string | null {
  switch (node.type) {
    case "paragraph":
      return serializeInline(node.content ?? []);

    case "heading": {
      const level = Number(node.attrs?.level ?? 1);
      return `${"#".repeat(level)} ${serializeInline(node.content ?? [])}`;
    }

    case "blockquote": {
      const inner = tiptapDocToMarkdown({ type: "doc", content: node.content ?? [] })
        .split("\n")
        .map((line) => (line.length > 0 ? `> ${line}` : ">"))
        .join("\n");
      return inner;
    }

    case "taskList": {
      const items = (node.content ?? []).map((item) => {
        const marker = item.attrs?.checked ? "- [x] " : "- [ ] ";
        return serializeListItem(item, marker, indent);
      });
      return items.join("\n");
    }

    case "bulletList": {
      const items = (node.content ?? []).map((item) =>
        serializeListItem(item, "- ", indent)
      );
      return items.join("\n");
    }

    case "orderedList": {
      const start = Number(node.attrs?.start ?? 1);
      const items = (node.content ?? []).map((item, idx) =>
        serializeListItem(item, `${start + idx}. `, indent)
      );
      return items.join("\n");
    }

    case "codeBlock": {
      const lang = (node.attrs?.language as string) || "";
      const code = (node.content ?? []).map((c) => c.text ?? "").join("");
      const fenceLen = Math.max(3, longestBacktickRun(code) + 1);
      const fence = "`".repeat(fenceLen);
      return `${fence}${lang}\n${code}\n${fence}`;
    }

    case "table": {
      const rows = node.content ?? [];
      if (rows.length === 0) return "";
      const matrix: string[][] = rows.map((row) =>
        (row.content ?? []).map((cell) => {
          // Single-line GFM table cell
          const cellText = (cell.content ?? [])
            .map((c) => serializeBlock(c, "") ?? "")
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

function wrapInlineMarker(text: string, marker: string): string {
  const m = text.match(/^(\s*)([\s\S]*?)(\s*)$/);
  if (!m || !m[2]) return text;
  return `${m[1]}${marker}${m[2]}${marker}${m[3]}`;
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
      const ticks = longestBacktickRun(text) + 1;
      const fence = "`".repeat(ticks);
      const needsPad =
        ticks > 1 ||
        text.startsWith("`") ||
        text.endsWith("`") ||
        (text.startsWith(" ") && text.endsWith(" ") && text.trim().length > 0);
      text = needsPad ? `${fence} ${text} ${fence}` : `${fence}${text}${fence}`;
    } else {
      for (const mark of marks) {
        switch (mark.type) {
          case "bold":
            text = wrapInlineMarker(text, "**");
            break;
          case "italic":
            text = wrapInlineMarker(text, "*");
            break;
          case "strike":
            text = wrapInlineMarker(text, "~~");
            break;
          case "highlight":
            text = wrapInlineMarker(text, "==");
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

const NAMED_HTML_ENTITIES: Record<string, string> = {
  colon: ":",
  tab: "\t",
  newline: "\n",
  amp: "&",
  lt: "<",
  gt: ">",
  quot: '"',
  apos: "'",
  sol: "/",
};

function decodeHtmlEntities(input: string): string {
  let current = input;
  for (let pass = 0; pass < 2; pass++) {
    const next = current.replace(
      /&(?:#(\d+);?|#x([0-9a-fA-F]+);?|([a-zA-Z]+);)/g,
      (match, dec, hex, named) => {
        if (dec) {
          const code = parseInt(dec, 10);
          return Number.isFinite(code) && code >= 0 && code <= 0x10ffff
            ? String.fromCodePoint(code)
            : match;
        }
        if (hex) {
          const code = parseInt(hex, 16);
          return Number.isFinite(code) && code >= 0 && code <= 0x10ffff
            ? String.fromCodePoint(code)
            : match;
        }
        if (named) {
          const hit = NAMED_HTML_ENTITIES[named.toLowerCase()];
          return hit ?? match;
        }
        return match;
      }
    );
    if (next === current) break;
    current = next;
  }
  return current;
}

export function isSafeUrl(href: string): boolean {
  if (!href) return false;
  const decoded = decodeHtmlEntities(href);
  // eslint-disable-next-line no-control-regex
  const compact = decoded.replace(/[\u0000-\u0020\u007f]/g, "");
  if (!compact) return false;
  if (compact.startsWith("#")) return true;
  if (compact.startsWith("//")) return false;
  const scheme = /^([a-z][a-z0-9+.-]*):/i.exec(compact);
  if (!scheme) return false;
  return SAFE_URL_SCHEMES.has(scheme[1].toLowerCase());
}

function escapeHtml(s: string): string {
  return s
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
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
    link(token: Tokens.Link) {
      const rawHref = token.href ?? "";
      const safeHref = isSafeUrl(rawHref) ? rawHref : "#";
      const titleAttr = token.title ? ` title="${escapeHtml(token.title)}"` : "";
      const body = this.parser.parseInline(token.tokens);
      const targetAttr = safeHref === "#" ? "" : ' target="_blank"';
      return `<a href="${escapeHtml(safeHref)}"${titleAttr}${targetAttr} rel="noopener noreferrer">${body}</a>`;
    },
    image(token: Tokens.Image) {
      const rawHref = token.href ?? "";
      const alt = escapeHtml(token.text ?? "");
      if (!isSafeUrl(rawHref)) {
        return alt;
      }
      const titleAttr = token.title ? ` title="${escapeHtml(token.title)}"` : "";
      return `<img src="${escapeHtml(rawHref)}" alt="${alt}"${titleAttr}>`;
    },
  },
  walkTokens(token) {
    if ((token.type === "link" || token.type === "image") && !isSafeUrl(token.href)) {
      token.href = "#";
    }
  },
});

export const PURIFY_CONFIG = {
  ALLOWED_TAGS: [
    "p",
    "br",
    "strong",
    "b",
    "em",
    "i",
    "del",
    "s",
    "code",
    "pre",
    "blockquote",
    "ul",
    "ol",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "hr",
    "table",
    "thead",
    "tbody",
    "tr",
    "th",
    "td",
    "a",
    "img",
    "mark",
    "button",
    "span",
    "input",
  ],
  ALLOWED_ATTR: [
    "href",
    "title",
    "target",
    "rel",
    "src",
    "alt",
    "class",
    "type",
    "data-tag",
    "data-memo-ref",
    "disabled",
    "checked",
    "start",
    "align",
  ],
  // Non-URI attributes must be marked URI-safe so DOMPurify does not strip them
  // against the strict ALLOWED_URI_REGEXP when ALLOW_DATA_ATTR is false.
  ADD_URI_SAFE_ATTR: [
    "data-tag",
    "data-memo-ref",
    "type",
    "target",
    "rel",
    "disabled",
    "checked",
    "start",
    "align",
  ],
  ALLOW_DATA_ATTR: false,
  ALLOWED_URI_REGEXP: /^(?:(?:https?|mailto):|#)/i,
};

function sanitizeCardHtml(html: string): string {
  if (typeof window !== "undefined" && typeof DOMPurify?.sanitize === "function") {
    return String(DOMPurify.sanitize(html, PURIFY_CONFIG));
  }
  return html;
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

  // Generate an unguessable alphanumeric nonce guaranteed not to collide with user content.
  let nonce = `CD${Math.random().toString(36).slice(2, 10)}${Date.now().toString(36)}`;
  while (content.includes(nonce)) {
    nonce += "X";
  }

  // Use authoritative syntax parser to find exact tag & ref spans outside code/URLs
  const parsed = parseContent(content);
  type TokenReplacement = { start: number; end: number; placeholder: string; html: string };
  const replacements: TokenReplacement[] = [];

  let tokenIdx = 0;
  for (const span of parsed.tagSpans) {
    const placeholder = `X${nonce}T${tokenIdx++}X`;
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
    const placeholder = `X${nonce}R${tokenIdx++}X`;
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

  const htmlRaw = cardMarked.parse(preprocessed) as string;

  // Replace ==text== in rendered HTML text nodes only (skipping <code>, <pre>, and any HTML tag/attributes)
  let html = htmlRaw.replace(
    /(<pre[\s\S]*?<\/pre>|<code[\s\S]*?<\/code>|<[^>]+>)|==([^=\n]+)==/g,
    (_match, skipped, hiText) => {
      if (skipped) return skipped;
      return `<mark class="memo-highlight">${hiText}</mark>`;
    }
  );

  // Restore tag & ref chips
  for (const rep of replacements) {
    html = html.split(rep.placeholder).join(rep.html);
  }

  // Optional search keyword highlighting inside plain text segments (skipping tags and HTML entities)
  const kw = highlightKeyword.trim();
  if (kw) {
    const terms = kw
      .split(/\s+/)
      .filter(Boolean)
      .map((t) => t.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
    if (terms.length > 0) {
      const re = new RegExp(`(${terms.join("|")})`, "gi");
      html = html.replace(
        /(<[^>]+>)|(&(?:#\d+|#x[0-9a-fA-F]+|[a-zA-Z][a-zA-Z0-9]+);)|([^<&]+)/g,
        (_m, tag, entity, textPart) => {
          if (tag) return tag;
          if (entity) return entity;
          return textPart.replace(re, `<mark class="search-hit">$1</mark>`);
        }
      );
    }
  }

  return sanitizeCardHtml(html);
}
