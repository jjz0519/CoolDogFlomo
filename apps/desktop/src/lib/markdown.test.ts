import { describe, expect, it } from "vitest";
import {
  isSafeUrl,
  markdownToTiptapDoc,
  PURIFY_CONFIG,
  renderMemoCardHtml,
  tiptapDocToMarkdown,
} from "./markdown";

describe("bidirectional Markdown <-> Tiptap serializer", () => {
  it("round-trips inline styles, highlight, lists, and code blocks", () => {
    const src = [
      "支持 **加粗**、*斜体*、~~删除线~~、==高亮== 和 `inline`",
      "- 项目一 #工具/笔记",
      "- 项目二",
      "1. 第一步",
      "2. 第二步",
      "```rust",
      "fn main() {}",
      "```",
    ].join("\n");

    const doc = markdownToTiptapDoc(src);
    const out = tiptapDocToMarkdown(doc);
    expect(out).toBe(src);
  });

  it("round-trips GFM tables losslessly", () => {
    const src = [
      "| 服务 | 月费 | 备注 |",
      "| --- | --- | --- |",
      "| Google AI Pro | $20 | **主力** |",
      "| Claude Pro | $20 | `coding` |",
    ].join("\n");

    const doc = markdownToTiptapDoc(src);
    expect(doc.content?.[0].type).toBe("table");
    const out = tiptapDocToMarkdown(doc);
    expect(out).toBe(src);
  });

  it("round-trips headings, blockquotes, horizontal rules, and task lists without colliding with tags", () => {
    const src = [
      "# 一级标题",
      "## 二级标题 #工作",
      "### 三级标题",
      "> 引用第一行",
      "> 引用第二行",
      "",
      "- [ ] 待办一",
      "- [x] 已完成二",
      "  - [ ] 嵌套子任务",
      "",
      "---",
      "表达式 2 * 3 * 4 不会被误判为斜体",
      "普通正文 #标签 @memo:01ARZ3NDEKTSV4RRFFQ69G5FAV",
    ].join("\n");

    const doc = markdownToTiptapDoc(src);
    expect(doc.content?.[0].type).toBe("heading");
    expect(doc.content?.[0].attrs).toEqual({ level: 1 });
    expect(doc.content?.[1].type).toBe("heading");
    expect(doc.content?.[1].attrs).toEqual({ level: 2 });
    expect(doc.content?.[3].type).toBe("blockquote");
    expect(doc.content?.some((n) => n.type === "taskList")).toBe(true);
    expect(doc.content?.some((n) => n.type === "horizontalRule")).toBe(true);
    expect(tiptapDocToMarkdown(doc)).toBe(src);

    // A paragraph immediately followed by horizontalRule gets a blank line so CommonMark
    // never misinterprets `---` as a setext H2 underline.
    const hrAfterPara = tiptapDocToMarkdown({
      type: "doc",
      content: [
        { type: "paragraph", content: [{ type: "text", text: "普通段落" }] },
        { type: "horizontalRule" },
        { type: "paragraph", content: [{ type: "text", text: "下方正文" }] },
      ],
    });
    expect(hrAfterPara).toBe("普通段落\n\n---\n下方正文");
    const rendered = renderMemoCardHtml(hrAfterPara);
    expect(rendered).toContain("<p>普通段落</p>");
    expect(rendered).toContain("<hr>");
    expect(rendered).not.toContain("<h2>普通段落</h2>");
  });

  it("keeps `#tag` at line start as a normal paragraph rather than a heading", () => {
    const src = "#标签 不是标题";
    const doc = markdownToTiptapDoc(src);
    expect(doc.content?.[0].type).toBe("paragraph");
    expect(tiptapDocToMarkdown(doc)).toBe(src);
  });

  it("parses @memo:<ULID> into memoRef chip nodes and round-trips losslessly", () => {
    const id = "01ARZ3NDEKTSV4RRFFQ69G5FAV";
    const src = `关联思考 @memo:${id} 与代码 \`@memo:${id}\``;
    const metaMap = new Map([
      [id, { date: "12-12", preview: "历史卡片摘要", deleted: false }],
    ]);

    const doc = markdownToTiptapDoc(src, metaMap);
    const para = doc.content?.[0]?.content ?? [];
    const chip = para.find((n) => n.type === "memoRef");
    expect(chip).toBeDefined();
    expect(chip?.attrs).toEqual({
      id,
      date: "12-12",
      preview: "历史卡片摘要",
      deleted: false,
    });
    // Inline code must NOT become a memoRef node
    expect(para.filter((n) => n.type === "memoRef").length).toBe(1);

    const out = tiptapDocToMarkdown(doc);
    expect(out).toBe(src);
  });

  it("keeps blank lines and ordered list start numbers through a round trip", () => {
    const src = ["段落一", "", "段落二", "", "", "3. 第三步", "4. 第四步"].join("\n");
    expect(tiptapDocToMarkdown(markdownToTiptapDoc(src))).toBe(src);
  });

  it("separates text typed after a list, table or quote so it is not swallowed", () => {
    const table = {
      type: "table",
      content: [
        { type: "tableRow", content: [{ type: "tableHeader", content: [{ type: "paragraph", content: [{ type: "text", text: "h" }] }] }] },
        { type: "tableRow", content: [{ type: "tableCell", content: [{ type: "paragraph", content: [{ type: "text", text: "1" }] }] }] },
      ],
    };
    const para = (text: string) => ({ type: "paragraph", content: [{ type: "text", text }] });
    const list = {
      type: "bulletList",
      content: [{ type: "listItem", content: [para("项")] }],
    };
    const md = tiptapDocToMarkdown({ type: "doc", content: [list, para("列表后"), table, para("表格后")] });
    expect(md).toBe(["- 项", "", "列表后", "| h |", "| --- |", "| 1 |", "", "表格后"].join("\n"));

    const html = renderMemoCardHtml(md);
    expect(html).toContain("<li>项</li>");
    expect(html).toContain("<p>列表后</p>");
    expect(html).not.toContain("<td>表格后</td>");
    // Stable on a second round trip.
    expect(tiptapDocToMarkdown(markdownToTiptapDoc(md))).toBe(md);
  });

  it("shows raw HTML as text and neutralizes unsafe link schemes", () => {
    const html = renderMemoCardHtml(
      '<img src=x onerror="alert(1)"> 和 <script>alert(2)</script>\n\n[点我](javascript:alert(3)) [官网](https://example.com)'
    );
    expect(html).not.toContain("<img");
    expect(html).not.toContain("<script");
    expect(html).toContain("&lt;img src=x onerror=&quot;alert(1)&quot;&gt;");
    expect(html).not.toContain("javascript:");
    expect(html).toContain('href="https://example.com"');
  });

  it("renders tags, memo refs, and highlight in card HTML while skipping code", () => {
    const html = renderMemoCardHtml(
      "==重点== #工作/A `@memo:01ARZ3NDEKTSV4RRFFQ69G5FAV` @memo:01ARZ3NDEKTSV4RRFFQ69G5FAV",
      [
        {
          id: "01ARZ3NDEKTSV4RRFFQ69G5FAV",
          content_preview: "历史笔记摘要",
          created_at: "2026-12-10T00:00:00.000Z",
          is_deleted: false,
          is_purged: false,
        },
      ]
    );
    expect(html).toContain('<mark class="memo-highlight">重点</mark>');
    expect(html).toContain('data-tag="工作/A"');
    expect(html).toContain('data-memo-ref="01ARZ3NDEKTSV4RRFFQ69G5FAV"');
    expect(html).toContain("@历史笔记摘要");
    expect(html).toContain("<code>@memo:01ARZ3NDEKTSV4RRFFQ69G5FAV</code>");
  });

  it("blocks XSS via image alt attribute breakout, HTML entities, highlight in attributes, and placeholder spoofing", () => {
    // 1. Image alt attribute breakout
    const imgBreakout = renderMemoCardHtml('![" onerror="alert(1)](https://example.com/a.png)');
    expect(imgBreakout).toContain('alt="&quot; onerror=&quot;alert(1)"');
    expect(imgBreakout).not.toContain('" onerror="');

    // 2. HTML entity obfuscated javascript: URL
    expect(isSafeUrl("&#106;avascript:alert(1)")).toBe(false);
    expect(isSafeUrl("&#x6a;avascript:alert(1)")).toBe(false);
    expect(isSafeUrl("java&colon;alert(1)")).toBe(false);
    expect(isSafeUrl("//evil.example/x")).toBe(false);
    expect(isSafeUrl("https://example.com")).toBe(true);
    expect(isSafeUrl("mailto:test@example.com")).toBe(true);
    const entityHref = renderMemoCardHtml("[click](&#106;avascript:alert(1))");
    expect(entityHref).not.toContain("javascript:");
    expect(entityHref).toContain('href="#"');

    // 3. ==highlight== inside link title attribute must NOT inject <mark> inside the tag
    const hiInAttr = renderMemoCardHtml('[ok](https://example.com "==hi==")');
    expect(hiInAttr).not.toContain('title="<mark');
    expect(hiInAttr).toContain('title="==hi=="');

    // 4. Placeholder spoofing with literal @@CDTAG0@@
    const spoof = renderMemoCardHtml("字面量 @@CDTAG0@@ 与真实 #标签");
    expect(spoof).toContain("@@CDTAG0@@");
    expect(spoof).toContain('data-tag="标签"');

    // 5. Search highlighting must never corrupt HTML entities like &amp;
    const entitySearch = renderMemoCardHtml("A & B amp", [], "amp");
    expect(entitySearch).toContain("&amp;");
    expect(entitySearch).not.toContain("&<mark");
    expect(entitySearch).toContain('<mark class="search-hit">amp</mark>');
  });

  it("drops unsafe link schemes when parsing Markdown into Tiptap", () => {
    const doc = markdownToTiptapDoc("[evil](javascript:alert(1)) and [good](https://example.com)");
    const para = doc.content?.[0]?.content ?? [];
    const evilLink = para.find((n) => n.marks?.some((m) => m.type === "link" && String(m.attrs?.href).includes("javascript")));
    expect(evilLink).toBeUndefined();
    const goodLink = para.find((n) => n.marks?.some((m) => m.type === "link" && m.attrs?.href === "https://example.com"));
    expect(goodLink).toBeDefined();
  });

  it("round-trips nested lists, nested marks, paren URLs, and code fences containing triple backticks", () => {
    const nestedList = [
      "- 一级 A",
      "  - 二级 A1",
      "  - 二级 A2",
      "- 一级 B",
      "  1. 有序 B1",
      "  2. 有序 B2",
    ].join("\n");
    expect(tiptapDocToMarkdown(markdownToTiptapDoc(nestedList))).toBe(nestedList);

    // Nested marks
    const nestedMarksDoc = markdownToTiptapDoc("**加粗 ==高亮==** 与 ***粗斜***");
    const para = nestedMarksDoc.content?.[0]?.content ?? [];
    expect(
      para.some(
        (n) =>
          n.text === "高亮" &&
          n.marks?.some((m) => m.type === "bold") &&
          n.marks?.some((m) => m.type === "highlight")
      )
    ).toBe(true);
    expect(
      para.some(
        (n) =>
          n.text === "粗斜" &&
          n.marks?.some((m) => m.type === "bold") &&
          n.marks?.some((m) => m.type === "italic")
      )
    ).toBe(true);

    // Balanced parentheses in URL
    const wikiUrl = "查看 [Rust](https://en.wikipedia.org/wiki/Rust_(programming_language)) 文档";
    expect(tiptapDocToMarkdown(markdownToTiptapDoc(wikiUrl))).toBe(wikiUrl);

    // Code block containing ``` gets a 4-backtick fence
    const fencedDoc = {
      type: "doc",
      content: [
        {
          type: "codeBlock",
          attrs: { language: "md" },
          content: [{ type: "text", text: "```js\n1+1\n```" }],
        },
      ],
    };
    const fencedMd = tiptapDocToMarkdown(fencedDoc);
    expect(fencedMd.startsWith("````md\n")).toBe(true);
    expect(tiptapDocToMarkdown(markdownToTiptapDoc(fencedMd))).toBe(fencedMd);
  });

  it("marks data-memo-ref and data-tag as URI-safe in PURIFY_CONFIG while keeping href/src guarded", () => {
    expect(PURIFY_CONFIG.ALLOW_DATA_ATTR).toBe(false);
    expect(PURIFY_CONFIG.ADD_URI_SAFE_ATTR).toContain("data-memo-ref");
    expect(PURIFY_CONFIG.ADD_URI_SAFE_ATTR).toContain("data-tag");
    expect(PURIFY_CONFIG.ADD_URI_SAFE_ATTR).toContain("type");
    expect(PURIFY_CONFIG.ADD_URI_SAFE_ATTR).not.toContain("href");
    expect(PURIFY_CONFIG.ADD_URI_SAFE_ATTR).not.toContain("src");
  });
});
