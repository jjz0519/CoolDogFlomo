package com.cooldog.flomo

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import com.cooldog.flomo.ui.components.MarkdownEditorVisualTransformation
import com.cooldog.flomo.ui.components.MdBlock
import com.cooldog.flomo.ui.components.buildMarkdownEditorAnnotatedString
import com.cooldog.flomo.ui.components.buildMemoInlineText
import com.cooldog.flomo.ui.theme.LightFlomoPalette
import com.cooldog.flomo.ui.components.countMemoChars
import com.cooldog.flomo.ui.components.formatCompactChars
import com.cooldog.flomo.ui.components.isLongMemoContent
import com.cooldog.flomo.ui.components.isSafeExternalUrl
import com.cooldog.flomo.ui.components.normalizeParsedTag
import com.cooldog.flomo.ui.components.parseMarkdownBlocks
import com.cooldog.flomo.ui.components.parseValidatedIsoDate
import com.cooldog.flomo.ui.components.stripTrailingBareUrlPunctuation
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class MarkdownParserTest {

    @Test
    fun parsesGfmTableWithHeadersAndRows() {
        val md = """
            #订阅
            | 服务 | 价格 | 备注 |
            | --- | --- | --- |
            | Google AI Pro | $20/mo | 2TB Drive |
            | Claude Pro | $20/mo | |
        """.trimIndent()

        val blocks = parseMarkdownBlocks(md)
        assertEquals(2, blocks.size)
        assertTrue(blocks[0] is MdBlock.Paragraph)
        val table = blocks[1] as MdBlock.Table
        assertEquals(listOf("服务", "价格", "备注"), table.headers)
        assertEquals(2, table.rows.size)
        assertEquals(listOf("Google AI Pro", "$20/mo", "2TB Drive"), table.rows[0])
        assertEquals(listOf("Claude Pro", "$20/mo", ""), table.rows[1])
    }

    @Test
    fun parsesFencedCodeListsQuotesAndHeadings() {
        val md = """
            ## 今日复盘
            > 保持本地优先 #架构

            - 第一项
            - [x] 已完成任务
            - [ ] 待办任务

            1. 步骤一
            2. 步骤二

            ```rust
            // #not_a_tag inside code
            let x = 42;
            ```
        """.trimIndent()

        val blocks = parseMarkdownBlocks(md)
        assertTrue(blocks[0] is MdBlock.Heading)
        assertEquals(2, (blocks[0] as MdBlock.Heading).level)
        assertTrue(blocks[1] is MdBlock.Blockquote)
        val ul = blocks[2] as MdBlock.BulletList
        assertEquals(3, ul.items.size)
        assertNull(ul.items[0].checked)
        assertEquals(true, ul.items[1].checked)
        assertEquals(false, ul.items[2].checked)
        val ol = blocks[3] as MdBlock.OrderedList
        assertEquals(2, ol.items.size)
        val code = blocks[4] as MdBlock.CodeBlock
        assertEquals("rust", code.lang)
        assertTrue(code.code.contains("#not_a_tag"))
    }

    @Test
    fun normalizesTagsCorrectly() {
        assertEquals("工作/项目A", normalizeParsedTag("#工作/项目A/"))
        assertEquals("a/b", normalizeParsedTag("#a//b"))
        assertEquals("AI", normalizeParsedTag("#AI"))
        assertNull(normalizeParsedTag("#///"))
    }

    @Test
    fun filtersUnsafeUrls() {
        assertTrue(isSafeExternalUrl("https://flomoapp.com"))
        assertTrue(isSafeExternalUrl("http://localhost:8080"))
        assertFalse(isSafeExternalUrl("javascript:alert(1)"))
        assertFalse(isSafeExternalUrl("file:///etc/passwd"))
    }

    @Test
    fun bareUrlDoesNotSwallowAdjacentChineseAndKeepsBalancedParens() {
        val annotated = buildMemoInlineText(
            text = "看这个https://en.wikipedia.org/wiki/Kotlin_(programming_language)很有用",
            references = emptyMap(),
            highlightKeyword = "",
            onTagClick = {},
            onMemoRefClick = {},
            onUrlClick = {},
        )
        val links = annotated.getLinkAnnotations(0, annotated.length)
        assertEquals(1, links.size)
        val urlSlice = annotated.text.substring(links[0].start, links[0].end)
        assertEquals("https://en.wikipedia.org/wiki/Kotlin_(programming_language)", urlSlice)
        assertTrue(annotated.text.endsWith("很有用"))

        val (cleaned, trailing) = stripTrailingBareUrlPunctuation("https://example.com/a).")
        assertEquals("https://example.com/a", cleaned)
        assertEquals(").", trailing)
    }

    @Test
    fun searchHighlightHandlesUnicodeCaseLengthExpansionWithoutCrash() {
        // Turkish capital I with dot (\u0130) expands to 2 chars when lowercased in some locales.
        val text = "prefix \u0130stanbul and Kotlin suffix"
        val annotated = buildMemoInlineText(
            text = text,
            references = emptyMap(),
            highlightKeyword = "kotlin",
            onTagClick = {},
            onMemoRefClick = {},
            onUrlClick = {},
        )
        assertEquals(text, annotated.text)
        assertTrue(annotated.spanStyles.isNotEmpty())
    }

    @Test
    fun validatesIsoDatesProperly() {
        assertEquals(null to null, parseValidatedIsoDate(""))
        assertEquals("2026-04-05" to null, parseValidatedIsoDate("2026-04-05"))
        val (badFmtVal, badFmtErr) = parseValidatedIsoDate("2026-4-5")
        assertNull(badFmtVal)
        assertNotNull(badFmtErr)
        val (badCalVal, badCalErr) = parseValidatedIsoDate("2026-02-31")
        assertNull(badCalVal)
        assertNotNull(badCalErr)
    }

    @Test
    fun formatsCompactCharsWithUsDecimalSeparator() {
        assertEquals("9999", formatCompactChars(9999uL))
        assertEquals("1.2w", formatCompactChars(12345uL))
    }

    @Test
    fun countsMemoCharsAndDetectsLongMemos() {
        assertEquals(0, countMemoChars("   \n\t "))
        assertEquals(5, countMemoChars("参考 @memo:01ARZ3NDEKTSV4RRFFQ69G5FAV 结论"))
        assertFalse(isLongMemoContent("简短灵感卡片"))
        assertTrue(isLongMemoContent("a".repeat(381)))
        assertTrue(isLongMemoContent((1..11).joinToString("\n") { "第 $it 行" }))
    }

    @Test
    fun editorVisualTransformationStylesMarkdownWithIdentityMapping() {
        val md = """
            ## 回顾标题
            > 灵感引用 **加粗** *斜体* ==高亮== ~~删除~~ `code` #思考/复盘
            - [x] 已完成任务
            - [ ] 待办任务
            ```kotlin
            // #not_a_tag
            val ok = true
            ```
        """.trimIndent()

        val transformation = MarkdownEditorVisualTransformation(LightFlomoPalette, 15.5f)
        val transformed = transformation.filter(AnnotatedString(md))

        // Exact 1-to-1 text identity guarantees safe cursor & IME editing
        assertEquals(md, transformed.text.text)
        assertEquals(md.length, transformed.offsetMapping.originalToTransformed(md.length))
        assertEquals(0, transformed.offsetMapping.transformedToOriginal(0))

        val spans = transformed.text.spanStyles
        assertTrue(spans.any { it.item.fontWeight == FontWeight.Bold })
        assertTrue(spans.any { it.item.fontStyle == FontStyle.Italic })
        assertTrue(spans.any { it.item.background == LightFlomoPalette.highlightBg })
        assertTrue(spans.any { it.item.textDecoration == TextDecoration.LineThrough })
        assertTrue(spans.any { it.item.fontFamily == FontFamily.Monospace && it.item.color == LightFlomoPalette.codeText })
        assertTrue(spans.any { it.item.color == LightFlomoPalette.accentDeep && it.item.background == LightFlomoPalette.accentSoft })

        // Code block contents should stay monospace and never be styled as tags
        val notATagIdx = md.indexOf("#not_a_tag")
        assertTrue(notATagIdx > 0)
        assertFalse(
            spans.any {
                it.start <= notATagIdx && it.end >= notATagIdx + "#not_a_tag".length &&
                    it.item.background == LightFlomoPalette.accentSoft
            }
        )
    }

    @Test
    fun editorMarkdownHandlesCrLfAndEmptyInputSafely() {
        assertEquals("", buildMarkdownEditorAnnotatedString("").text)
        val crlf = "# 标题\r\n**重点** [官网](https://example.com)"
        val styled = buildMarkdownEditorAnnotatedString(crlf)
        assertEquals(crlf, styled.text)
        assertTrue(styled.spanStyles.all { it.start in 0..crlf.length && it.end in it.start..crlf.length })
    }
}
