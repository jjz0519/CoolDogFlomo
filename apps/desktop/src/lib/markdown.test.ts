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
