package com.cooldog.flomo.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextLinkStyles
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.withStyle
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.TextUnit
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.ui.theme.FlomoColorPalette
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.LightFlomoPalette
import com.cooldog.flomo.ui.theme.LocalFlomoColors
import com.cooldog.flomo.util.TimeFormat
import uniffi.core_uniffi.FfiMemoSummary

// -----------------------------------------------------------------------------
// Pure-Kotlin Markdown + GFM Table Block Parser (unit-testable on JVM)
// -----------------------------------------------------------------------------

sealed class MdBlock {
    data class Heading(val level: Int, val text: String) : MdBlock()
    data class Paragraph(val text: String) : MdBlock()
    data class BulletList(val items: List<BulletItem>) : MdBlock()
    data class OrderedList(val items: List<Pair<String, String>>) : MdBlock()
    data class CodeBlock(val lang: String, val code: String) : MdBlock()
    data class Blockquote(val lines: List<String>) : MdBlock()
    data class Table(val headers: List<String>, val rows: List<List<String>>) : MdBlock()
    data object HorizontalRule : MdBlock()
}

data class BulletItem(
    val text: String,
    val checked: Boolean? = null,
)

private val HEADING_RE = Regex("""^(#{1,4})\s+(.+)$""")
private val FENCE_RE = Regex("""^```(.*)$""")
private val UL_RE = Regex("""^\s*[-*+]\s+(.*)$""")
private val TASK_RE = Regex("""^\[([ xX])\]\s+(.*)$""")
private val OL_RE = Regex("""^\s*(\d+)\.\s+(.*)$""")
private val HR_RE = Regex("""^\s*(?:---+|\*\*\*+|___+)\s*$""")
private val TABLE_SEP_RE = Regex("""^\s*\|?(?:\s*:?-{3,}:?\s*\|)+\s*:?-{3,}:?\s*\|?\s*$""")

fun isSafeExternalUrl(raw: String): Boolean {
    val trimmed = raw.trim().lowercase()
    return trimmed.startsWith("https://") || trimmed.startsWith("http://")
}

private fun splitTableRow(line: String): List<String> {
    val trimmed = line.trim().removePrefix("|").removeSuffix("|")
    return trimmed.split("|").map { it.trim() }
}

private fun isTableHeaderAndSep(lines: List<String>, idx: Int): Boolean {
    if (idx + 1 >= lines.size) return false
    val header = lines[idx]
    val sep = lines[idx + 1]
    return header.contains("|") && TABLE_SEP_RE.matches(sep)
}

fun parseMarkdownBlocks(raw: String): List<MdBlock> {
    if (raw.isEmpty()) return emptyList()
    val lines = raw.replace("\r\n", "\n").replace("\r", "\n").split("\n")
    val blocks = mutableListOf<MdBlock>()
    var i = 0

    while (i < lines.size) {
        val line = lines[i]
        if (line.isBlank()) {
            i++
            continue
        }

        // Fenced code block
        val fenceMatch = FENCE_RE.matchEntire(line.trimStart())
        if (fenceMatch != null) {
            val lang = fenceMatch.groupValues[1].trim()
            val codeLines = mutableListOf<String>()
            i++
            while (i < lines.size && !lines[i].trimStart().startsWith("```")) {
                codeLines.add(lines[i])
                i++
            }
            if (i < lines.size) i++ // consume closing fence
            blocks.add(MdBlock.CodeBlock(lang, codeLines.joinToString("\n")))
            continue
        }

        // GFM Table
        if (isTableHeaderAndSep(lines, i)) {
            val headers = splitTableRow(lines[i])
            i += 2
            val rows = mutableListOf<List<String>>()
            while (i < lines.size && lines[i].isNotBlank() && lines[i].contains("|")) {
                val cols = splitTableRow(lines[i])
                val normalized = List(headers.size) { c -> cols.getOrElse(c) { "" } }
                rows.add(normalized)
                i++
            }
            blocks.add(MdBlock.Table(headers, rows))
            continue
        }

        // Horizontal rule
        if (HR_RE.matches(line)) {
            blocks.add(MdBlock.HorizontalRule)
            i++
            continue
        }

        // Heading
        val headingMatch = HEADING_RE.matchEntire(line)
        if (headingMatch != null) {
            blocks.add(
                MdBlock.Heading(
                    level = headingMatch.groupValues[1].length,
                    text = headingMatch.groupValues[2].trim(),
                )
            )
            i++
            continue
        }

        // Blockquote
        if (line.trimStart().startsWith(">")) {
            val quoteLines = mutableListOf<String>()
            while (i < lines.size && lines[i].trimStart().startsWith(">")) {
                quoteLines.add(lines[i].trimStart().removePrefix(">").removePrefix(" "))
                i++
            }
            blocks.add(MdBlock.Blockquote(quoteLines))
            continue
        }

        // Unordered / task list
        if (UL_RE.matches(line)) {
            val items = mutableListOf<BulletItem>()
            while (i < lines.size) {
                val m = UL_RE.matchEntire(lines[i]) ?: break
                val body = m.groupValues[1]
                val tm = TASK_RE.matchEntire(body)
                if (tm != null) {
                    items.add(BulletItem(tm.groupValues[2], tm.groupValues[1].equals("x", ignoreCase = true)))
                } else {
                    items.add(BulletItem(body, null))
                }
                i++
            }
            blocks.add(MdBlock.BulletList(items))
            continue
        }

        // Ordered list
        if (OL_RE.matches(line)) {
            val items = mutableListOf<Pair<String, String>>()
            while (i < lines.size) {
                val m = OL_RE.matchEntire(lines[i]) ?: break
                items.add(m.groupValues[1] to m.groupValues[2])
                i++
            }
            blocks.add(MdBlock.OrderedList(items))
            continue
        }

        // Paragraph (collect consecutive non-blank lines that don't start another block)
        val paraLines = mutableListOf<String>()
        while (i < lines.size && lines[i].isNotBlank()) {
            val cur = lines[i]
            if (paraLines.isNotEmpty() && (
                    FENCE_RE.matches(cur.trimStart()) ||
                    HEADING_RE.matches(cur) ||
                    HR_RE.matches(cur) ||
                    cur.trimStart().startsWith(">") ||
                    UL_RE.matches(cur) ||
                    OL_RE.matches(cur) ||
                    isTableHeaderAndSep(lines, i)
                )
            ) {
                break
            }
            paraLines.add(cur)
            i++
        }
        blocks.add(MdBlock.Paragraph(paraLines.joinToString("\n")))
    }

    return blocks
}

// -----------------------------------------------------------------------------
// Inline Tokenization (Tags, @memo:<ULID>, Links, Code, Bold, Italic, Highlight, Strike)
// -----------------------------------------------------------------------------

// Bare URLs match only RFC 3986 ASCII URL characters so adjacent CJK text is never swallowed.
private val INLINE_TOKEN_RE = Regex(
    """(`[^`\n]+`)|(\[[^\]\n]+\]\((https?://[^\s)]+)\))|(https?://[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]+)|(@memo:[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26})|(\*\*[^*\n]+?\*\*)|(~~[^~\n]+?~~)|(==[^=\n]+?==)|(\*[^*\n]+?\*)|(#[A-Za-z0-9_\-\u4E00-\u9FFF\u3400-\u4DBF\u3040-\u30FF\uAC00-\uD7AF][A-Za-z0-9_\-/\u4E00-\u9FFF\u3400-\u4DBF\u3040-\u30FF\uAC00-\uD7AF]*)"""
)

fun normalizeParsedTag(rawHashTag: String): String? {
    val body = rawHashTag.removePrefix("#")
    val segments = body.split('/').filter { it.isNotEmpty() }
    if (segments.isEmpty()) return null
    return segments.joinToString("/")
}

private fun isTagStartAllowed(text: String, hashIdx: Int): Boolean {
    if (hashIdx == 0) return true
    val prev = text[hashIdx - 1]
    return !prev.isLetterOrDigit() && prev != '_' && prev != '/' && prev != '#'
}

internal fun stripTrailingBareUrlPunctuation(raw: String): Pair<String, String> {
    var end = raw.length
    while (end > 0) {
        val ch = raw[end - 1]
        val shouldTrim = when (ch) {
            '.', ',', ';', ':', '!', '?' -> true
            ')' -> raw.substring(0, end).count { it == '(' } < raw.substring(0, end).count { it == ')' }
            ']' -> raw.substring(0, end).count { it == '[' } < raw.substring(0, end).count { it == ']' }
            else -> false
        }
        if (shouldTrim) end-- else break
    }
    return raw.substring(0, end) to raw.substring(end)
}

fun buildMemoInlineText(
    text: String,
    references: Map<String, FfiMemoSummary>,
    highlightKeyword: String,
    onTagClick: (String) -> Unit,
    onMemoRefClick: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    palette: FlomoColorPalette = LightFlomoPalette,
): AnnotatedString = buildAnnotatedString {
    var cursor = 0
    val matches = INLINE_TOKEN_RE.findAll(text)
    val kw = highlightKeyword.trim()
    val kwRegex = if (kw.isNotEmpty()) Regex(Regex.escape(kw), RegexOption.IGNORE_CASE) else null

    fun appendPlainWithHighlight(segment: String) {
        if (segment.isEmpty()) return
        if (kwRegex == null) {
            append(segment)
            return
        }
        var pos = 0
        for (hit in kwRegex.findAll(segment)) {
            val start = hit.range.first
            val endExclusive = hit.range.last + 1
            if (start > pos) append(segment.substring(pos, start))
            withStyle(
                SpanStyle(
                    background = palette.searchHitBg,
                    color = palette.searchHitText,
                    fontWeight = FontWeight.Medium,
                )
            ) {
                append(segment.substring(start, endExclusive))
            }
            pos = endExclusive
        }
        if (pos < segment.length) {
            append(segment.substring(pos))
        }
    }

    for (m in matches) {
        if (m.range.first < cursor) continue
        if (m.range.first > cursor) {
            appendPlainWithHighlight(text.substring(cursor, m.range.first))
        }
        val raw = m.value

        when {
            // Inline code `code`
            m.groups[1] != null -> {
                val code = raw.substring(1, raw.length - 1)
                withStyle(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        background = palette.codeBg,
                        color = palette.codeText,
                        fontSize = 13.sp,
                    )
                ) {
                    append(" $code ")
                }
            }
            // Markdown link [label](url)
            m.groups[2] != null -> {
                val closeBracket = raw.indexOf("](")
                val label = raw.substring(1, closeBracket)
                val url = raw.substring(closeBracket + 2, raw.length - 1)
                if (isSafeExternalUrl(url)) {
                    pushLink(
                        LinkAnnotation.Clickable(
                            tag = "url",
                            styles = TextLinkStyles(
                                style = SpanStyle(
                                    color = palette.accentDeep,
                                    textDecoration = TextDecoration.Underline,
                                )
                            ),
                            linkInteractionListener = { onUrlClick(url) },
                        )
                    )
                    append(label)
                    pop()
                } else {
                    append(label)
                }
            }
            // Bare URL
            m.groups[4] != null -> {
                val (cleanedUrl, trailing) = stripTrailingBareUrlPunctuation(raw)
                pushLink(
                    LinkAnnotation.Clickable(
                        tag = "url",
                        styles = TextLinkStyles(
                            style = SpanStyle(
                                color = palette.accentDeep,
                                textDecoration = TextDecoration.Underline,
                            )
                        ),
                        linkInteractionListener = { onUrlClick(cleanedUrl) },
                    )
                )
                append(cleanedUrl)
                pop()
                if (trailing.isNotEmpty()) appendPlainWithHighlight(trailing)
            }
            // @memo:<26-ULID>
            m.groups[5] != null -> {
                val memoId = raw.removePrefix("@memo:").uppercase()
                val ref = references[memoId] ?: references[raw.removePrefix("@memo:")]
                val isDeleted = ref == null || ref.isDeleted || ref.isPurged
                val chipLabel = if (isDeleted) {
                    " @ 原卡片已删除 "
                } else {
                    val date = TimeFormat.formatShortDate(ref!!.createdAt)
                    val preview = ref.contentPreview.take(18).ifBlank { "引用卡片" }
                    " @ $date $preview "
                }
                if (isDeleted) {
                    withStyle(
                        SpanStyle(
                            background = palette.bgSubtle,
                            color = palette.textMuted,
                            textDecoration = TextDecoration.LineThrough,
                            fontSize = 13.sp,
                        )
                    ) {
                        append(chipLabel)
                    }
                } else {
                    pushLink(
                        LinkAnnotation.Clickable(
                            tag = "memo_ref",
                            styles = TextLinkStyles(
                                style = SpanStyle(
                                    background = palette.refBg,
                                    color = palette.refText,
                                    fontWeight = FontWeight.Medium,
                                    fontSize = 13.sp,
                                )
                            ),
                            linkInteractionListener = { onMemoRefClick(memoId) },
                        )
                    )
                    append(chipLabel)
                    pop()
                }
            }
            // **bold**
            m.groups[6] != null -> {
                withStyle(SpanStyle(fontWeight = FontWeight.Bold)) {
                    appendPlainWithHighlight(raw.substring(2, raw.length - 2))
                }
            }
            // ~~strike~~
            m.groups[7] != null -> {
                withStyle(SpanStyle(textDecoration = TextDecoration.LineThrough, color = palette.textMuted)) {
                    appendPlainWithHighlight(raw.substring(2, raw.length - 2))
                }
            }
            // ==highlight==
            m.groups[8] != null -> {
                withStyle(SpanStyle(background = palette.highlightBg)) {
                    appendPlainWithHighlight(raw.substring(2, raw.length - 2))
                }
            }
            // *italic*
            m.groups[9] != null -> {
                withStyle(SpanStyle(fontStyle = FontStyle.Italic)) {
                    appendPlainWithHighlight(raw.substring(1, raw.length - 1))
                }
            }
            // #tag
            m.groups[10] != null -> {
                val normalized = if (isTagStartAllowed(text, m.range.first)) {
                    normalizeParsedTag(raw)
                } else {
                    null
                }
                if (normalized != null) {
                    pushLink(
                        LinkAnnotation.Clickable(
                            tag = "tag",
                            styles = TextLinkStyles(
                                style = SpanStyle(
                                    color = palette.accentDeep,
                                    background = palette.accentSoft,
                                    fontWeight = FontWeight.Medium,
                                )
                            ),
                            linkInteractionListener = { onTagClick(normalized) },
                        )
                    )
                    append(" #$normalized ")
                    pop()
                } else {
                    appendPlainWithHighlight(raw)
                }
            }
            else -> appendPlainWithHighlight(raw)
        }
        cursor = m.range.last + 1
    }

    if (cursor < text.length) {
        appendPlainWithHighlight(text.substring(cursor))
    }
}

// -----------------------------------------------------------------------------
// Composable Renderer
// -----------------------------------------------------------------------------

@Composable
fun MarkdownMemoContent(
    content: String,
    references: List<FfiMemoSummary>,
    onTagClick: (String) -> Unit,
    onMemoRefClick: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    modifier: Modifier = Modifier,
    fontScale: Float = 1.0f,
    highlightKeyword: String = "",
) {
    val blocks = remember(content) { parseMarkdownBlocks(content) }
    val refMap = remember(references) { references.associateBy { it.id.uppercase() } }
    val currentOnTagClick by rememberUpdatedState(onTagClick)
    val currentOnMemoRefClick by rememberUpdatedState(onMemoRefClick)
    val currentOnUrlClick by rememberUpdatedState(onUrlClick)
    val stableTagClick = remember { { tag: String -> currentOnTagClick(tag) } }
    val stableMemoRefClick = remember { { id: String -> currentOnMemoRefClick(id) } }
    val stableUrlClick = remember { { url: String -> currentOnUrlClick(url) } }
    val palette = LocalFlomoColors.current
    val bodySize: TextUnit = (15f * fontScale).sp
    val bodyLineHeight: TextUnit = (24f * fontScale).sp

    Column(
        modifier = modifier.fillMaxWidth(),
        verticalArrangement = Arrangement.spacedBy(6.dp),
    ) {
        blocks.forEach { block ->
            when (block) {
                is MdBlock.Heading -> {
                    val scale = when (block.level) {
                        1 -> 1.22f
                        2 -> 1.12f
                        3 -> 1.05f
                        else -> 1.0f
                    }
                    val annotated = remember(block.text, refMap, highlightKeyword, palette) {
                        buildMemoInlineText(
                            block.text, refMap, highlightKeyword, stableTagClick, stableMemoRefClick, stableUrlClick, palette
                        )
                    }
                    Text(
                        text = annotated,
                        style = TextStyle(
                            fontSize = (15f * fontScale * scale).sp,
                            lineHeight = (22f * fontScale * scale).sp,
                            fontWeight = FontWeight.SemiBold,
                            color = FlomoColors.TextPrimary,
                        ),
                    )
                }

                is MdBlock.Paragraph -> {
                    val annotated = remember(block.text, refMap, highlightKeyword, palette) {
                        buildMemoInlineText(
                            block.text, refMap, highlightKeyword, stableTagClick, stableMemoRefClick, stableUrlClick, palette
                        )
                    }
                    Text(
                        text = annotated,
                        style = TextStyle(
                            fontSize = bodySize,
                            lineHeight = bodyLineHeight,
                            color = FlomoColors.TextPrimary,
                        ),
                    )
                }

                is MdBlock.BulletList -> {
                    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        block.items.forEach { item ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.Top,
                            ) {
                                val bulletSymbol = when (item.checked) {
                                    true -> "☑"
                                    false -> "☐"
                                    null -> "•"
                                }
                                Text(
                                    text = bulletSymbol,
                                    color = if (item.checked == true) FlomoColors.AccentDeep else FlomoColors.TextSecondary,
                                    fontSize = bodySize,
                                    lineHeight = bodyLineHeight,
                                    modifier = Modifier.padding(end = 8.dp, start = 4.dp),
                                )
                                val annotated = remember(item.text, refMap, highlightKeyword, palette) {
                                    buildMemoInlineText(
                                        item.text, refMap, highlightKeyword, stableTagClick, stableMemoRefClick, stableUrlClick, palette
                                    )
                                }
                                Text(
                                    text = annotated,
                                    style = TextStyle(
                                        fontSize = bodySize,
                                        lineHeight = bodyLineHeight,
                                        color = if (item.checked == true) FlomoColors.TextMuted else FlomoColors.TextPrimary,
                                        textDecoration = if (item.checked == true) TextDecoration.LineThrough else null,
                                    ),
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                    }
                }

                is MdBlock.OrderedList -> {
                    Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
                        block.items.forEach { (num, text) ->
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                verticalAlignment = Alignment.Top,
                            ) {
                                Text(
                                    text = "$num.",
                                    color = FlomoColors.TextSecondary,
                                    fontSize = bodySize,
                                    lineHeight = bodyLineHeight,
                                    modifier = Modifier.padding(end = 6.dp, start = 2.dp),
                                )
                                val annotated = remember(text, refMap, highlightKeyword, palette) {
                                    buildMemoInlineText(
                                        text, refMap, highlightKeyword, stableTagClick, stableMemoRefClick, stableUrlClick, palette
                                    )
                                }
                                Text(
                                    text = annotated,
                                    style = TextStyle(
                                        fontSize = bodySize,
                                        lineHeight = bodyLineHeight,
                                        color = FlomoColors.TextPrimary,
                                    ),
                                    modifier = Modifier.weight(1f),
                                )
                            }
                        }
                    }
                }

                is MdBlock.CodeBlock -> {
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(FlomoColors.PreBg)
                            .border(1.dp, FlomoColors.BorderLight, RoundedCornerShape(8.dp))
                            .horizontalScroll(rememberScrollState())
                            .padding(horizontal = 12.dp, vertical = 10.dp),
                    ) {
                        Text(
                            text = block.code,
                            style = TextStyle(
                                fontFamily = FontFamily.Monospace,
                                fontSize = (13f * fontScale).sp,
                                lineHeight = (19f * fontScale).sp,
                                color = FlomoColors.TextPrimary,
                            ),
                        )
                    }
                }

                is MdBlock.Blockquote -> {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .height(IntrinsicSize.Min)
                            .clip(RoundedCornerShape(topEnd = 6.dp, bottomEnd = 6.dp))
                            .background(FlomoColors.BgQuote),
                    ) {
                        Box(
                            modifier = Modifier
                                .width(3.dp)
                                .fillMaxHeight()
                                .background(FlomoColors.Accent),
                        )
                        Column(
                            modifier = Modifier
                                .weight(1f)
                                .padding(horizontal = 10.dp, vertical = 6.dp),
                            verticalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            block.lines.forEach { qLine ->
                                val annotated = remember(qLine, refMap, highlightKeyword, palette) {
                                    buildMemoInlineText(
                                        qLine, refMap, highlightKeyword, stableTagClick, stableMemoRefClick, stableUrlClick, palette
                                    )
                                }
                                Text(
                                    text = annotated,
                                    style = TextStyle(
                                        fontSize = (14f * fontScale).sp,
                                        lineHeight = (21f * fontScale).sp,
                                        color = FlomoColors.TextSecondary,
                                    ),
                                )
                            }
                        }
                    }
                }

                is MdBlock.Table -> {
                    MarkdownGfmTable(
                        headers = block.headers,
                        rows = block.rows,
                        references = refMap,
                        fontScale = fontScale,
                        highlightKeyword = highlightKeyword,
                        onTagClick = stableTagClick,
                        onMemoRefClick = stableMemoRefClick,
                        onUrlClick = stableUrlClick,
                    )
                }

                MdBlock.HorizontalRule -> {
                    HorizontalDivider(
                        modifier = Modifier.padding(vertical = 4.dp),
                        color = FlomoColors.BorderLight,
                    )
                }
            }
        }
    }
}

private fun estimateVisualUnits(text: String): Float {
    var units = 0f
    for (ch in text) {
        units += if (ch.code > 0x2E7F) 1.85f else 1.0f
    }
    return units
}

private fun computeAlignedColumnWidths(
    headers: List<String>,
    rows: List<List<String>>,
    fontScale: Float,
): List<Dp> {
    return List(headers.size) { colIdx ->
        var maxUnits = estimateVisualUnits(headers[colIdx])
        for (row in rows) {
            val cell = row.getOrElse(colIdx) { "" }
            val u = estimateVisualUnits(cell)
            if (u > maxUnits) maxUnits = u
        }
        val estimatedDp = (maxUnits * 7.8f * fontScale + 26f).coerceIn(84f, 200f)
        estimatedDp.dp
    }
}

@Composable
private fun MarkdownGfmTable(
    headers: List<String>,
    rows: List<List<String>>,
    references: Map<String, FfiMemoSummary>,
    fontScale: Float,
    highlightKeyword: String,
    onTagClick: (String) -> Unit,
    onMemoRefClick: (String) -> Unit,
    onUrlClick: (String) -> Unit,
) {
    val palette = LocalFlomoColors.current
    val borderColor = FlomoColors.BorderTable
    val cellSize = (13.5f * fontScale).sp
    val cellLineHeight = (19f * fontScale).sp
    val colWidths = remember(headers, rows, fontScale) {
        computeAlignedColumnWidths(headers, rows, fontScale)
    }

    Box(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState()),
    ) {
        Column(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .border(1.dp, borderColor, RoundedCornerShape(8.dp)),
        ) {
            // Header row
            Row(
                modifier = Modifier
                    .background(FlomoColors.PreBg)
                    .height(IntrinsicSize.Min),
            ) {
                headers.forEachIndexed { idx, cell ->
                    if (idx > 0) {
                        Box(
                            modifier = Modifier
                                .width(1.dp)
                                .fillMaxHeight()
                                .background(borderColor),
                        )
                    }
                    val annotated = remember(cell, references, highlightKeyword, palette) {
                        buildMemoInlineText(
                            cell, references, highlightKeyword, onTagClick, onMemoRefClick, onUrlClick, palette
                        )
                    }
                    Box(
                        modifier = Modifier
                            .width(colWidths[idx])
                            .padding(horizontal = 10.dp, vertical = 7.dp),
                    ) {
                        Text(
                            text = annotated,
                            style = TextStyle(
                                fontSize = cellSize,
                                lineHeight = cellLineHeight,
                                fontWeight = FontWeight.SemiBold,
                                color = FlomoColors.TextPrimary,
                            ),
                        )
                    }
                }
            }
            // Body rows
            rows.forEach { row ->
                HorizontalDivider(color = borderColor, thickness = 1.dp)
                Row(
                    modifier = Modifier
                        .background(FlomoColors.BgCard)
                        .height(IntrinsicSize.Min),
                ) {
                    row.forEachIndexed { idx, cell ->
                        if (idx > 0) {
                            Box(
                                modifier = Modifier
                                    .width(1.dp)
                                    .fillMaxHeight()
                                    .background(borderColor),
                            )
                        }
                        val annotated = remember(cell, references, highlightKeyword, palette) {
                            buildMemoInlineText(
                                cell, references, highlightKeyword, onTagClick, onMemoRefClick, onUrlClick, palette
                            )
                        }
                        Box(
                            modifier = Modifier
                                .width(colWidths[idx])
                                .padding(horizontal = 10.dp, vertical = 7.dp),
                        ) {
                            Text(
                                text = annotated,
                                style = TextStyle(
                                    fontSize = cellSize,
                                    lineHeight = cellLineHeight,
                                    color = FlomoColors.TextPrimary,
                                ),
                            )
                        }
                    }
                }
            }
        }
    }
}
