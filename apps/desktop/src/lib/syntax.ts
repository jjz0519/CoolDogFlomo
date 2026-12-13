export interface ParsedTagSpan {
  start: number;
  end: number;
  raw: string;
  normalized: string;
}

export interface ParsedRefSpan {
  start: number;
  end: number;
  targetId: string;
}

export interface ParseResult {
  tags: string[];
  explicitTags: string[];
  tagSpans: ParsedTagSpan[];
  referencedIds: string[];
  refSpans: ParsedRefSpan[];
}

const ALNUM_RE = /[\p{L}\p{N}]/u;
const ASCII_ALNUM_RE = /^[A-Za-z0-9]$/;
const ULID_CHAR_RE = /^[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]$/;

export function isTagChar(ch: string): boolean {
  return ch === "/" || ch === "_" || ch === "-" || ALNUM_RE.test(ch);
}

export function normalizeTag(raw: string): string | null {
  const trimmed = raw.trim().replace(/^#+/, "");
  const segments = trimmed.split("/").filter((s) => s.length > 0);
  if (segments.length === 0) return null;
  const normalized = segments.join("/");
  if (!ALNUM_RE.test(normalized)) return null;
  for (const ch of normalized) {
    if (!isTagChar(ch)) return null;
  }
  return normalized;
}

export function expandTagAncestors(normalized: string): string[] {
  const out: string[] = [];
  let current = "";
  const parts = normalized.split("/");
  for (const part of parts) {
    if (!part) continue;
    current = current ? `${current}/${part}` : part;
    out.push(current);
  }
  return out;
}

function allowsTagStart(prev: string | null): boolean {
  if (prev === null) return true;
  return !(ASCII_ALNUM_RE.test(prev) || prev === "_" || prev === "#");
}

function matchBareUrl(content: string, start: number): number | null {
  if (start > 0) {
    const prev = content[start - 1];
    if (ASCII_ALNUM_RE.test(prev)) return null;
  }
  const restLower = content.slice(start, start + 8).toLowerCase();
  let prefixLen = 0;
  if (restLower.startsWith("https://")) prefixLen = 8;
  else if (restLower.startsWith("http://")) prefixLen = 7;
  else if (restLower.startsWith("mailto:")) prefixLen = 7;
  else if (restLower.startsWith("ftp://")) prefixLen = 6;
  else return null;

  let end = start + prefixLen;
  let parenDepth = 0;
  let bracketDepth = 0;
  for (let i = start + prefixLen; i < content.length; i++) {
    const ch = content[i];
    if (/\s/.test(ch)) break;
    if (
      ch === "<" ||
      ch === ">" ||
      ch === '"' ||
      ch === "'" ||
      ch === "`" ||
      ch === "，" ||
      ch === "。" ||
      ch === "）" ||
      ch === "】" ||
      ch === "」" ||
      ch === "》" ||
      ch === "；" ||
      ch === "：" ||
      ch === "、" ||
      ch === "！" ||
      ch === "？"
    ) {
      break;
    }
    if (ch === "(") parenDepth++;
    else if (ch === ")") {
      if (parenDepth === 0) break;
      parenDepth--;
    } else if (ch === "[") bracketDepth++;
    else if (ch === "]") {
      if (bracketDepth === 0) break;
      bracketDepth--;
    }
    end = i + 1;
  }
  return end > start + prefixLen ? end : null;
}

function computeExcludedRanges(content: string): Array<[number, number]> {
  const len = content.length;
  const ranges: Array<[number, number]> = [];
  let i = 0;

  while (i < len) {
    // 1. Fenced code block at start of line
    const atLineStart = i === 0 || content[i - 1] === "\n";
    if (atLineStart) {
      let j = i;
      let spaces = 0;
      while (j < len && content[j] === " " && spaces < 3) {
        j++;
        spaces++;
      }
      if (j < len && (content[j] === "`" || content[j] === "~")) {
        const fenceChar = content[j];
        let fenceLen = 0;
        while (j + fenceLen < len && content[j + fenceLen] === fenceChar) {
          fenceLen++;
        }
        if (fenceLen >= 3) {
          let lineEnd = j + fenceLen;
          let validInfo = true;
          while (lineEnd < len && content[lineEnd] !== "\n") {
            if (fenceChar === "`" && content[lineEnd] === "`") {
              validInfo = false;
            }
            lineEnd++;
          }
          if (validInfo) {
            const blockStart = i;
            let cursor = lineEnd < len ? lineEnd + 1 : len;
            let blockEnd = len;
            while (cursor < len) {
              let k = cursor;
              let closeSpaces = 0;
              while (k < len && content[k] === " " && closeSpaces < 3) {
                k++;
                closeSpaces++;
              }
              let closeLen = 0;
              while (k + closeLen < len && content[k + closeLen] === fenceChar) {
                closeLen++;
              }
              let endOfLine = k + closeLen;
              let onlyWs = true;
              while (endOfLine < len && content[endOfLine] !== "\n") {
                if (
                  content[endOfLine] !== " " &&
                  content[endOfLine] !== "\t" &&
                  content[endOfLine] !== "\r"
                ) {
                  onlyWs = false;
                }
                endOfLine++;
              }
              if (closeLen >= fenceLen && onlyWs) {
                blockEnd = endOfLine < len ? endOfLine + 1 : len;
                break;
              }
              cursor = endOfLine < len ? endOfLine + 1 : len;
            }
            ranges.push([blockStart, blockEnd]);
            i = blockEnd;
            continue;
          }
        }
      }
    }

    // 2. Inline code span
    if (content[i] === "`") {
      const tickStart = i;
      let tickCount = 0;
      while (i + tickCount < len && content[i + tickCount] === "`") {
        tickCount++;
      }
      let search = i + tickCount;
      let foundEnd: number | null = null;
      while (search < len) {
        if (content[search] === "`") {
          let run = 0;
          while (search + run < len && content[search + run] === "`") {
            run++;
          }
          if (run === tickCount) {
            foundEnd = search + run;
            break;
          }
          search += run;
        } else {
          search++;
        }
      }
      if (foundEnd !== null) {
        ranges.push([tickStart, foundEnd]);
        i = foundEnd;
        continue;
      } else {
        i += tickCount;
        continue;
      }
    }

    // 3. Markdown link destination `](...)`
    if (content[i] === "]" && i + 1 < len && content[i + 1] === "(") {
      const destStart = i + 1;
      let k = i + 2;
      let depth = 1;
      while (k < len && content[k] !== "\n" && content[k] !== "\r") {
        if (
          content[k] === "\\" &&
          k + 1 < len &&
          content[k + 1] !== "\n" &&
          content[k + 1] !== "\r"
        ) {
          k += 2;
          continue;
        }
        if (content[k] === "(") depth++;
        else if (content[k] === ")") {
          depth--;
          if (depth === 0) {
            ranges.push([destStart, k + 1]);
            i = k + 1;
            break;
          }
        }
        k++;
      }
      if (depth === 0) continue;
    }

    // 4. Bare URLs
    const urlEnd = matchBareUrl(content, i);
    if (urlEnd !== null) {
      ranges.push([i, urlEnd]);
      i = urlEnd;
      continue;
    }

    i++;
  }

  return ranges;
}

/**
 * TypeScript mirror of core-rs's authoritative tag & memo-reference parser.
 * Validated against the exact same `shared/tag-syntax-tests.json` suite.
 */
export function parseContent(content: string): ParseResult {
  const excluded = computeExcludedRanges(content);
  const result: ParseResult = {
    tags: [],
    explicitTags: [],
    tagSpans: [],
    referencedIds: [],
    refSpans: [],
  };
  const seenExplicit = new Set<string>();
  const seenExpanded = new Set<string>();
  const seenRefs = new Set<string>();

  let exclIdx = 0;
  const len = content.length;
  let i = 0;

  while (i < len) {
    while (exclIdx < excluded.length && excluded[exclIdx][1] <= i) {
      exclIdx++;
    }
    if (exclIdx < excluded.length && i >= excluded[exclIdx][0] && i < excluded[exclIdx][1]) {
      i = excluded[exclIdx][1];
      continue;
    }

    // Tag `#...`
    if (content[i] === "#") {
      const prevChar = i === 0 ? null : content[i - 1];
      if (allowsTagStart(prevChar)) {
        const bodyStart = i + 1;
        let bodyEnd = bodyStart;
        while (bodyEnd < len) {
          if (exclIdx < excluded.length && bodyEnd >= excluded[exclIdx][0]) break;
          // Handle surrogate pairs cleanly using codePointAt
          const cp = content.codePointAt(bodyEnd)!;
          const ch = String.fromCodePoint(cp);
          if (isTagChar(ch)) {
            bodyEnd += ch.length;
          } else {
            break;
          }
        }
        if (bodyEnd > bodyStart) {
          const raw = content.slice(bodyStart, bodyEnd);
          const normalized = normalizeTag(raw);
          if (normalized !== null) {
            result.tagSpans.push({
              start: i,
              end: bodyEnd,
              raw,
              normalized,
            });
            if (!seenExplicit.has(normalized)) {
              seenExplicit.add(normalized);
              result.explicitTags.push(normalized);
            }
            for (const anc of expandTagAncestors(normalized)) {
              if (!seenExpanded.has(anc)) {
                seenExpanded.add(anc);
                result.tags.push(anc);
              }
            }
          }
          i = bodyEnd;
          continue;
        }
      }
      i++;
      continue;
    }

    // Memo reference `@memo:<26-char ULID>`
    if (
      content[i] === "@" &&
      i + 32 <= len &&
      content.slice(i, i + 6) === "@memo:"
    ) {
      const prevOk =
        i === 0 || !(ASCII_ALNUM_RE.test(content[i - 1]) || content[i - 1] === "_");
      const idSlice = content.slice(i + 6, i + 32);
      let idOk = idSlice.length === 26;
      if (idOk) {
        for (let k = 0; k < 26; k++) {
          if (!ULID_CHAR_RE.test(idSlice[k])) {
            idOk = false;
            break;
          }
        }
      }
      const nextOk =
        i + 32 === len ||
        !(ASCII_ALNUM_RE.test(content[i + 32]) || content[i + 32] === "_");
      const overlapsExcl = exclIdx < excluded.length && excluded[exclIdx][0] < i + 32;

      if (prevOk && idOk && nextOk && !overlapsExcl) {
        const targetId = idSlice.toUpperCase();
        result.refSpans.push({
          start: i,
          end: i + 32,
          targetId,
        });
        if (!seenRefs.has(targetId)) {
          seenRefs.add(targetId);
          result.referencedIds.push(targetId);
        }
        i += 32;
        continue;
      }
    }

    i++;
  }

  return result;
}
