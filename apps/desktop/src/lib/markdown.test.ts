import { describe, expect, it } from "vitest";
import {
  markdownToTiptapDoc,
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

  it("preserves unsupported Markdown syntax verbatim instead of dropping it", () => {
    const src = [
      "## 二级标题保留",
      "> 引用块原文保留",
      "表达式 2 * 3 * 4 不会被误判为斜体",
      "普通正文 #标签 @memo:01ARZ3NDEKTSV4RRFFQ69G5FAV",
    ].join("\n");

    const doc = markdownToTiptapDoc(src);
    const out = tiptapDocToMarkdown(doc);
    expect(out).toBe(src);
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
});
