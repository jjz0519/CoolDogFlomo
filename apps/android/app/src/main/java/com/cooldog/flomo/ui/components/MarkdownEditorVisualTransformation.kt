package com.cooldog.flomo.ui.components

import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.OffsetMapping
import androidx.compose.ui.text.input.TransformedText
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.ui.theme.FlomoColorPalette
import com.cooldog.flomo.ui.theme.LightFlomoPalette

private val EDITOR_FENCE_OPEN_RE = Regex("""^ {0,3}(`{3,}|~{3,})(.*)$""")
private val EDITOR_HEADING_RE = Regex("""^(#{1,4})(\s+)(.*)$""")
private val EDITOR_HR_RE = Regex("""^\s*(?:---+|\*\*\*+|___+)\s*$""")
private val EDITOR_QUOTE_RE = Regex("""^(\s*>\s?)(.*)$""")
private val EDITOR_TASK_RE = Regex("""^(\s*[-*+]\s+\[([ xX])\]\s+)(.*)$""")
private val EDITOR_UL_RE = Regex("""^(\s*[-*+]\s+)(.*)$""")
private val EDITOR_OL_RE = Regex("""^(\s*\d+\.\s+)(.*)$""")
private val EDITOR_TABLE_SEP_RE = Regex("""^\s*\|?(?:\s*:?-{3,}:?\s*\|)+\s*:?-{3,}:?\s*\|?\s*$""")

private val EDITOR_INLINE_RE = Regex(
    """(`[^`\n]+`)|(\[[^\]\n]+\]\((https?://[^\s)]+)\))|(https?://[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]+)|(@memo:[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26})|(\*\*\*[^*\n]+?\*\*\*)|(\*\*[^*\n]+?\*\*)|(~~[^~\n]+?~~)|(==[^=\n]+?==)|(\*[^*\n]+?\*)|(#[A-Za-z0-9_\-\u4E00-\u9FFF\u3400-\u4DBF\u3040-\u30FF\uAC00-\uD7AF][A-Za-z0-9_\-/\u4E00-\u9FFF\u3400-\u4DBF\u3040-\u30FF\uAC00-\uD7AF]*)"""
)

private data class RawLineSpan(
    val start: Int,
    val end: Int, // excludes trailing \r or \n
)

private fun splitRawLines(raw: String): List<RawLineSpan> {
    if (raw.isEmpty()) return emptyList()
    val out = mutableListOf<RawLineSpan>()
    var i = 0
    while (i <= raw.length) {
        val nl = raw.indexOf('\n', i)
        if (nl == -1) {
            val end = if (raw.length > i && raw[raw.length - 1] == '\r') raw.length - 1 else raw.length
            out.add(RawLineSpan(i, end))
            break
        } else {
            val end = if (nl > i && raw[nl - 1] == '\r') nl - 1 else nl
            out.add(RawLineSpan(i, end))
            i = nl + 1
        }
    }
    return out
}

private fun isEditorTagStartAllowed(text: String, hashIdx: Int): Boolean {
    if (hashIdx == 0) return true
    val prev = text[hashIdx - 1]
    return !prev.isLetterOrDigit() && prev != '_' && prev != '/' && prev != '#'
}

/**
 * Styles Markdown syntax directly inside an editable Compose TextField while preserving
 * a strict 1-to-1 character mapping (`OffsetMapping.Identity`) so cursor placement,
 * selection, and CJK IME composition always stay rock-solid.
 */
fun buildMarkdownEditorAnnotatedString(
    raw: String,
    palette: FlomoColorPalette = LightFlomoPalette,
    baseFontSizeSp: Float = 15.5f,
): AnnotatedString = buildAnnotatedString {
    append(raw)
    if (raw.isEmpty()) return@buildAnnotatedString

    val syntaxMuted = palette.textMuted.copy(alpha = 0.6f)
    val codeFontSize = (baseFontSizeSp * 0.88f).sp
    val lines = splitRawLines(raw)

    var inCodeBlock = false
    var fenceChar = '`'
    var fenceLen = 3
    var inTable = false

    fun styleSpan(style: SpanStyle, start: Int, end: Int) {
        if (end > start && start >= 0 && end <= raw.length) {
            addStyle(style, start, end)
        }
    }

    fun styleInline(lineText: String, lineStart: Int, fromInLine: Int) {
        if (fromInLine >= lineText.length) return
        val slice = lineText.substring(fromInLine)
        var cursor = 0
        for (m in EDITOR_INLINE_RE.findAll(slice)) {
            if (m.range.first < cursor) continue
            val tokenStart = lineStart + fromInLine + m.range.first
            val tokenEnd = lineStart + fromInLine + m.range.last + 1
            val value = m.value

            when {
                // Inline code `code`
                m.groups[1] != null -> {
                    styleSpan(
                        SpanStyle(
                            fontFamily = FontFamily.Monospace,
                            background = palette.codeBg,
                            color = syntaxMuted,
                            fontSize = codeFontSize,
                        ),
                        tokenStart,
                        tokenStart + 1,
                    )
                    styleSpan(
                        SpanStyle(
                            fontFamily = FontFamily.Monospace,
                            background = palette.codeBg,
                            color = palette.codeText,
                            fontSize = codeFontSize,
                        ),
                        tokenStart + 1,
                        tokenEnd - 1,
                    )
                    styleSpan(
                        SpanStyle(
                            fontFamily = FontFamily.Monospace,
                            background = palette.codeBg,
                            color = syntaxMuted,
                            fontSize = codeFontSize,
                        ),
                        tokenEnd - 1,
                        tokenEnd,
                    )
                }

                // Markdown link [label](url)
                m.groups[2] != null -> {
                    val mid = value.indexOf("](")
                    val url = value.substring(mid + 2, value.length - 1)
                    if (mid > 1 && isSafeExternalUrl(url)) {
                        styleSpan(SpanStyle(color = syntaxMuted), tokenStart, tokenStart + 1)
                        styleSpan(
                            SpanStyle(
                                color = palette.accentDeep,
                                textDecoration = TextDecoration.Underline,
                            ),
                            tokenStart + 1,
                            tokenStart + mid,
                        )
                        styleSpan(
                            SpanStyle(color = syntaxMuted, fontSize = (baseFontSizeSp * 0.9f).sp),
                            tokenStart + mid,
                            tokenEnd,
                        )
                    }
                }

                // Bare URL
                m.groups[4] != null -> {
                    val (cleanedUrl, _) = stripTrailingBareUrlPunctuation(value)
                    if (cleanedUrl.isNotEmpty() && isSafeExternalUrl(cleanedUrl)) {
                        styleSpan(
                            SpanStyle(
                                color = palette.accentDeep,
                                textDecoration = TextDecoration.Underline,
                            ),
                            tokenStart,
                            tokenStart + cleanedUrl.length,
                        )
                    }
                }

                // @memo:<26-ULID>
                m.groups[5] != null -> {
                    styleSpan(
                        SpanStyle(
                            background = palette.refBg,
                            color = palette.refText,
                            fontWeight = FontWeight.Medium,
                            fontSize = (baseFontSizeSp * 0.9f).sp,
                        ),
                        tokenStart,
                        tokenEnd,
                    )
                }

                // ***bold italic***
                m.groups[6] != null -> {
                    styleSpan(SpanStyle(color = syntaxMuted), tokenStart, tokenStart + 3)
                    styleSpan(
                        SpanStyle(fontWeight = FontWeight.Bold, fontStyle = FontStyle.Italic),
                        tokenStart + 3,
                        tokenEnd - 3,
                    )
                    styleSpan(SpanStyle(color = syntaxMuted), tokenEnd - 3, tokenEnd)
                }

                // **bold**
                m.groups[7] != null -> {
                    styleSpan(SpanStyle(color = syntaxMuted), tokenStart, tokenStart + 2)
                    styleSpan(SpanStyle(fontWeight = FontWeight.Bold), tokenStart + 2, tokenEnd - 2)
                    styleSpan(SpanStyle(color = syntaxMuted), tokenEnd - 2, tokenEnd)
                }

                // ~~strike~~
                m.groups[8] != null -> {
                    styleSpan(SpanStyle(color = syntaxMuted), tokenStart, tokenStart + 2)
                    styleSpan(
                        SpanStyle(
                            textDecoration = TextDecoration.LineThrough,
                            color = palette.textMuted,
                        ),
                        tokenStart + 2,
                        tokenEnd - 2,
                    )
                    styleSpan(SpanStyle(color = syntaxMuted), tokenEnd - 2, tokenEnd)
                }

                // ==highlight==
                m.groups[9] != null -> {
                    styleSpan(
                        SpanStyle(color = syntaxMuted, background = palette.highlightBg),
                        tokenStart,
                        tokenStart + 2,
                    )
                    styleSpan(
                        SpanStyle(background = palette.highlightBg),
                        tokenStart + 2,
                        tokenEnd - 2,
                    )
                    styleSpan(
                        SpanStyle(color = syntaxMuted, background = palette.highlightBg),
                        tokenEnd - 2,
                        tokenEnd,
                    )
                }

                // *italic*
                m.groups[10] != null -> {
                    styleSpan(SpanStyle(color = syntaxMuted), tokenStart, tokenStart + 1)
                    styleSpan(SpanStyle(fontStyle = FontStyle.Italic), tokenStart + 1, tokenEnd - 1)
                    styleSpan(SpanStyle(color = syntaxMuted), tokenEnd - 1, tokenEnd)
                }

                // #tag
                m.groups[11] != null -> {
                    val hashIdxInLine = fromInLine + m.range.first
                    if (isEditorTagStartAllowed(lineText, hashIdxInLine) && normalizeParsedTag(value) != null) {
                        styleSpan(
                            SpanStyle(
                                color = palette.accentDeep,
                                background = palette.accentSoft,
                                fontWeight = FontWeight.Medium,
                            ),
                            tokenStart,
                            tokenEnd,
                        )
                    }
                }
            }
            cursor = m.range.last + 1
        }
    }

    for (idx in lines.indices) {
        val span = lines[idx]
        val lineText = raw.substring(span.start, span.end)

        if (inCodeBlock) {
            val trimmed = lineText.trimStart()
            val isClosingFence = trimmed.length >= fenceLen &&
                trimmed.take(fenceLen).all { it == fenceChar } &&
                trimmed.dropWhile { it == fenceChar }.isBlank()
            if (isClosingFence) {
                styleSpan(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        color = syntaxMuted,
                        background = palette.preBg,
                        fontSize = codeFontSize,
                    ),
                    span.start,
                    span.end,
                )
                inCodeBlock = false
            } else {
                styleSpan(
                    SpanStyle(
                        fontFamily = FontFamily.Monospace,
                        color = palette.textPrimary,
                        background = palette.preBg,
                        fontSize = codeFontSize,
                    ),
                    span.start,
                    span.end,
                )
            }
            continue
        }

        val fenceOpen = EDITOR_FENCE_OPEN_RE.matchEntire(lineText)
        if (fenceOpen != null) {
            val fence = fenceOpen.groupValues[1]
            fenceChar = fence[0]
            fenceLen = fence.length
            inCodeBlock = true
            inTable = false
            styleSpan(
                SpanStyle(
                    fontFamily = FontFamily.Monospace,
                    color = syntaxMuted,
                    background = palette.preBg,
                    fontSize = codeFontSize,
                ),
                span.start,
                span.end,
            )
            continue
        }

        if (lineText.isBlank()) {
            inTable = false
            continue
        }

        // GFM table header / separator / body
        val nextLineText = if (idx + 1 < lines.size) raw.substring(lines[idx + 1].start, lines[idx + 1].end) else null
        if (lineText.contains('|') && nextLineText != null && EDITOR_TABLE_SEP_RE.matches(nextLineText)) {
            inTable = true
            styleSpan(
                SpanStyle(fontWeight = FontWeight.SemiBold, background = palette.preBg),
                span.start,
                span.end,
            )
            styleInline(lineText, span.start, 0)
            for (c in lineText.indices) {
                if (lineText[c] == '|') {
                    styleSpan(
                        SpanStyle(color = syntaxMuted, fontFamily = FontFamily.Monospace),
                        span.start + c,
                        span.start + c + 1,
                    )
                }
            }
            continue
        }
        if (inTable && EDITOR_TABLE_SEP_RE.matches(lineText)) {
            styleSpan(
                SpanStyle(
                    color = syntaxMuted,
                    fontFamily = FontFamily.Monospace,
                    background = palette.preBg,
                    fontSize = codeFontSize,
                ),
                span.start,
                span.end,
            )
            continue
        }
        if (inTable && lineText.contains('|')) {
            styleInline(lineText, span.start, 0)
            for (c in lineText.indices) {
                if (lineText[c] == '|') {
                    styleSpan(
                        SpanStyle(color = syntaxMuted, fontFamily = FontFamily.Monospace),
                        span.start + c,
                        span.start + c + 1,
                    )
                }
            }
            continue
        }
        inTable = false

        // Horizontal rule
        if (EDITOR_HR_RE.matches(lineText)) {
            styleSpan(SpanStyle(color = syntaxMuted), span.start, span.end)
            continue
        }

        // ATX Heading
        val heading = EDITOR_HEADING_RE.matchEntire(lineText)
        if (heading != null) {
            val level = heading.groupValues[1].length
            val prefixLen = heading.groupValues[1].length + heading.groupValues[2].length
            val scale = when (level) {
                1 -> 1.22f
                2 -> 1.13f
                3 -> 1.06f
                else -> 1.01f
            }
            val headingSize = (baseFontSizeSp * scale).sp
            styleSpan(
                SpanStyle(
                    fontSize = headingSize,
                    fontWeight = FontWeight.SemiBold,
                    color = palette.accentDeep.copy(alpha = 0.65f),
                ),
                span.start,
                span.start + prefixLen,
            )
            styleSpan(
                SpanStyle(
                    fontSize = headingSize,
                    fontWeight = FontWeight.Bold,
                    color = palette.textPrimary,
                ),
                span.start + prefixLen,
                span.end,
            )
            styleInline(lineText, span.start, prefixLen)
            continue
        }

        // Blockquote
        val quote = EDITOR_QUOTE_RE.matchEntire(lineText)
        if (quote != null) {
            val prefixLen = quote.groupValues[1].length
            styleSpan(
                SpanStyle(color = palette.textSecondary, background = palette.bgQuote),
                span.start,
                span.end,
            )
            styleSpan(
                SpanStyle(color = palette.accent, fontWeight = FontWeight.Bold),
                span.start,
                span.start + prefixLen,
            )
            styleInline(lineText, span.start, prefixLen)
            continue
        }

        // Task list item
        val task = EDITOR_TASK_RE.matchEntire(lineText)
        if (task != null) {
            val prefixLen = task.groupValues[1].length
            val checked = task.groupValues[2].equals("x", ignoreCase = true)
            styleSpan(
                SpanStyle(
                    color = if (checked) palette.accentDeep else palette.accentStrong,
                    fontWeight = FontWeight.SemiBold,
                    fontFamily = FontFamily.Monospace,
                ),
                span.start,
                span.start + prefixLen,
            )
            if (checked) {
                styleSpan(
                    SpanStyle(
                        color = palette.textMuted,
                        textDecoration = TextDecoration.LineThrough,
                    ),
                    span.start + prefixLen,
                    span.end,
                )
            }
            styleInline(lineText, span.start, prefixLen)
            continue
        }

        // Unordered list item
        val ul = EDITOR_UL_RE.matchEntire(lineText)
        if (ul != null) {
            val prefixLen = ul.groupValues[1].length
            styleSpan(
                SpanStyle(color = palette.accentDeep, fontWeight = FontWeight.Bold),
                span.start,
                span.start + prefixLen,
            )
            styleInline(lineText, span.start, prefixLen)
            continue
        }

        // Ordered list item
        val ol = EDITOR_OL_RE.matchEntire(lineText)
        if (ol != null) {
            val prefixLen = ol.groupValues[1].length
            styleSpan(
                SpanStyle(color = palette.accentDeep, fontWeight = FontWeight.SemiBold),
                span.start,
                span.start + prefixLen,
            )
            styleInline(lineText, span.start, prefixLen)
            continue
        }

        // Regular paragraph line
        styleInline(lineText, span.start, 0)
    }
}

class MarkdownEditorVisualTransformation(
    private val palette: FlomoColorPalette,
    private val baseFontSizeSp: Float = 15.5f,
) : VisualTransformation {
    override fun filter(text: AnnotatedString): TransformedText {
        return TransformedText(
            text = buildMarkdownEditorAnnotatedString(
                raw = text.text,
                palette = palette,
                baseFontSizeSp = baseFontSizeSp,
            ),
            offsetMapping = OffsetMapping.Identity,
        )
    }

    override fun equals(other: Any?): Boolean {
        if (this === other) return true
        if (other !is MarkdownEditorVisualTransformation) return false
        return palette == other.palette && baseFontSizeSp == other.baseFontSizeSp
    }

    override fun hashCode(): Int = 31 * palette.hashCode() + baseFontSizeSp.hashCode()
}
