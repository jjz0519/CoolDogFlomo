package com.cooldog.flomo

import com.cooldog.flomo.ui.components.MdBlock
import com.cooldog.flomo.ui.components.isSafeExternalUrl
import com.cooldog.flomo.ui.components.normalizeParsedTag
import com.cooldog.flomo.ui.components.parseMarkdownBlocks
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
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
}
