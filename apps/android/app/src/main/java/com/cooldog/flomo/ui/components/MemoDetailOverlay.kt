package com.cooldog.flomo.ui.components

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.automirrored.outlined.Comment
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.MyLocation
import androidx.compose.material.icons.outlined.PushPin
import androidx.compose.material.icons.outlined.StarBorder
import androidx.compose.material.icons.outlined.SubdirectoryArrowRight
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.safeSystemWindowInsets
import com.cooldog.flomo.util.TimeFormat
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiMemoSummary

private val MEMO_REF_TOKEN_RE = Regex("""@memo:[0-9A-HJKMNP-TV-Za-hjkmnp-tv-z]{26}""")

fun isLongMemoContent(content: String): Boolean =
    content.length > 380 || content.count { it == '\n' } >= 10

fun countMemoChars(content: String): Int {
    if (content.isEmpty()) return 0
    val cleaned = content
        .replace(MEMO_REF_TOKEN_RE, "引")
        .replace(Regex("""\s+"""), "")
    return cleaned.codePointCount(0, cleaned.length)
}

@Composable
fun MemoDetailOverlay(
    initialMemo: FfiMemoDetail,
    dataRevision: Long,
    repository: CoolDogRepository,
    fontScale: Float,
    highlightKeyword: String = "",
    onTagClick: (String) -> Unit,
    onLocateInStream: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    onOpenLightbox: (List<FfiAttachment>, Int) -> Unit,
    onEdit: (FfiMemoDetail) -> Unit,
    onAnnotate: (FfiMemoDetail) -> Unit,
    onTogglePin: (String) -> Unit,
    onToggleStar: (String) -> Unit,
    onDismiss: () -> Unit,
    onToast: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val bodyScrollState = rememberScrollState()
    var currentMemo by remember(initialMemo.id) { mutableStateOf(initialMemo) }
    val historyStack = remember(initialMemo.id) { mutableStateListOf<FfiMemoDetail>() }
    var loadingTarget by remember { mutableStateOf(false) }
    var moreMenuOpen by remember { mutableStateOf(false) }

    // Reset reading scroll to top when switching cards inside the reader
    LaunchedEffect(currentMemo.id) {
        bodyScrollState.scrollTo(0)
    }

    // Keep current memo fresh after edits, stars, pins, or new annotations
    LaunchedEffect(dataRevision, currentMemo.id) {
        val refreshed = runCatching { repository.getMemo(currentMemo.id) }.getOrNull()
        if (refreshed != null) {
            if (refreshed.purgedAt != null) {
                onDismiss()
            } else {
                currentMemo = refreshed
            }
        }
    }

    fun navigateToMemo(targetId: String) {
        if (targetId == currentMemo.id || loadingTarget) return
        loadingTarget = true
        scope.launch {
            val target = runCatching { repository.getMemo(targetId) }.getOrNull()
            loadingTarget = false
            when {
                target == null -> onToast("未找到目标卡片")
                target.purgedAt != null -> onToast("目标卡片已彻底删除")
                target.deletedAt != null -> onToast("目标卡片位于回收站中")
                else -> {
                    historyStack.add(currentMemo)
                    currentMemo = target
                }
            }
        }
    }

    fun handleBack() {
        if (historyStack.isNotEmpty()) {
            currentMemo = historyStack.removeAt(historyStack.lastIndex)
        } else {
            onDismiss()
        }
    }

    BackHandler { handleBack() }

    val isDeleted = currentMemo.deletedAt != null || currentMemo.purgedAt != null
    val charCount = remember(currentMemo.content) { countMemoChars(currentMemo.content) }
    val sourceBadge = when (currentMemo.source.lowercase()) {
        "ai" -> "AI"
        "api" -> "API"
        "excerpt" -> "摘录"
        else -> null
    }
    val hasConnections = currentMemo.annotations.isNotEmpty() ||
        currentMemo.references.isNotEmpty() ||
        currentMemo.backlinks.isNotEmpty()

    Surface(
        modifier = Modifier.fillMaxSize(),
        color = FlomoColors.BgCard,
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .windowInsetsPadding(safeSystemWindowInsets()),
        ) {
            // Minimal sticky reader top bar
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(horizontal = 6.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                IconButton(
                    onClick = { handleBack() },
                    modifier = Modifier.size(40.dp),
                ) {
                    Icon(
                        imageVector = Icons.AutoMirrored.Outlined.ArrowBack,
                        contentDescription = if (historyStack.isNotEmpty()) "返回上一张" else "关闭阅读",
                        tint = FlomoColors.TextPrimary,
                    )
                }

                Column(
                    modifier = Modifier
                        .weight(1f)
                        .padding(horizontal = 4.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        Text(
                            text = TimeFormat.formatDeviceTimestamp(currentMemo.createdAt),
                            fontSize = 14.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = FlomoColors.TextPrimary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                        )
                        if (sourceBadge != null) {
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(4.dp))
                                    .background(FlomoColors.BgSubtle)
                                    .padding(horizontal = 5.dp, vertical = 1.dp),
                            ) {
                                Text(
                                    text = sourceBadge,
                                    fontSize = 10.sp,
                                    fontWeight = FontWeight.Medium,
                                    color = FlomoColors.TextSecondary,
                                )
                            }
                        }
                    }
                    Text(
                        text = buildString {
                            if (historyStack.isNotEmpty()) {
                                append("已连跳 ${historyStack.size + 1} 张 · ")
                            }
                            append("约 $charCount 字")
                        },
                        fontSize = 11.5.sp,
                        color = FlomoColors.TextMuted,
                    )
                }

                if (!isDeleted) {
                    IconButton(
                        onClick = { onToggleStar(currentMemo.id) },
                        modifier = Modifier.size(36.dp),
                    ) {
                        Icon(
                            imageVector = if (currentMemo.isStarred) Icons.Filled.Star else Icons.Outlined.StarBorder,
                            contentDescription = if (currentMemo.isStarred) "取消星标" else "星标",
                            tint = if (currentMemo.isStarred) FlomoColors.Warning else FlomoColors.TextSecondary,
                            modifier = Modifier.size(19.dp),
                        )
                    }
                    IconButton(
                        onClick = { onEdit(currentMemo) },
                        modifier = Modifier.size(36.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.Edit,
                            contentDescription = "专注编辑",
                            tint = FlomoColors.AccentDeep,
                            modifier = Modifier.size(19.dp),
                        )
                    }
                }
                IconButton(
                    onClick = {
                        val targetId = currentMemo.id
                        onDismiss()
                        onLocateInStream(targetId)
                    },
                    modifier = Modifier.size(36.dp),
                ) {
                    Icon(
                        imageVector = Icons.Outlined.MyLocation,
                        contentDescription = "定位到当天卡片流",
                        tint = FlomoColors.TextSecondary,
                        modifier = Modifier.size(19.dp),
                    )
                }
                Box {
                    IconButton(
                        onClick = { moreMenuOpen = true },
                        modifier = Modifier.size(36.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.MoreHoriz,
                            contentDescription = "更多操作",
                            tint = FlomoColors.TextSecondary,
                            modifier = Modifier.size(20.dp),
                        )
                    }
                    DropdownMenu(
                        expanded = moreMenuOpen,
                        onDismissRequest = { moreMenuOpen = false },
                        containerColor = FlomoColors.BgCard,
                    ) {
                        if (!isDeleted) {
                            DropdownMenuItem(
                                text = { Text(if (currentMemo.isPinned) "取消置顶" else "置顶") },
                                leadingIcon = {
                                    Icon(
                                        imageVector = if (currentMemo.isPinned) Icons.Filled.PushPin else Icons.Outlined.PushPin,
                                        contentDescription = null,
                                        tint = if (currentMemo.isPinned) FlomoColors.AccentDeep else FlomoColors.TextSecondary,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    moreMenuOpen = false
                                    onTogglePin(currentMemo.id)
                                },
                            )
                        }
                        DropdownMenuItem(
                            text = { Text("定位到当天卡片流") },
                            leadingIcon = {
                                Icon(
                                    imageVector = Icons.Outlined.MyLocation,
                                    contentDescription = null,
                                    tint = FlomoColors.TextSecondary,
                                    modifier = Modifier.size(18.dp),
                                )
                            },
                            onClick = {
                                moreMenuOpen = false
                                val targetId = currentMemo.id
                                onDismiss()
                                onLocateInStream(targetId)
                            },
                        )
                        DropdownMenuItem(
                            text = { Text("复制纯文本") },
                            leadingIcon = {
                                Icon(
                                    imageVector = Icons.Outlined.ContentCopy,
                                    contentDescription = null,
                                    tint = FlomoColors.TextSecondary,
                                    modifier = Modifier.size(18.dp),
                                )
                            },
                            onClick = {
                                moreMenuOpen = false
                                val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                                cm?.setPrimaryClip(ClipData.newPlainText("memo", currentMemo.content))
                                onToast("已复制纯文本")
                            },
                        )
                    }
                }
            }

            HorizontalDivider(color = FlomoColors.BorderLight)

            // Reference chain navigation strip when deeper than 1 level
            if (historyStack.isNotEmpty()) {
                val prevMemo = historyStack.last()
                val prevSnippet = prevMemo.content
                    .replace(MEMO_REF_TOKEN_RE, "引用")
                    .replace(Regex("""\s+"""), " ")
                    .trim()
                    .ifBlank { TimeFormat.formatShortDate(prevMemo.createdAt) }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(FlomoColors.BgCanvas)
                        .padding(horizontal = 12.dp, vertical = 6.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Row(
                        modifier = Modifier
                            .weight(1f)
                            .clip(RoundedCornerShape(6.dp))
                            .clickable { handleBack() }
                            .padding(horizontal = 4.dp, vertical = 2.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = "← 返回上一张：",
                            fontSize = 11.5.sp,
                            fontWeight = FontWeight.Medium,
                            color = FlomoColors.AccentDeep,
                        )
                        Text(
                            text = prevSnippet,
                            fontSize = 11.5.sp,
                            color = FlomoColors.TextSecondary,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis,
                            modifier = Modifier.weight(1f),
                        )
                    }
                    Row(
                        modifier = Modifier
                            .clip(RoundedCornerShape(99.dp))
                            .background(FlomoColors.BgSubtle)
                            .clickable { onDismiss() }
                            .padding(horizontal = 8.dp, vertical = 3.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(3.dp),
                    ) {
                        Text(
                            text = "回到列表",
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Medium,
                            color = FlomoColors.TextSecondary,
                        )
                        Icon(
                            imageVector = Icons.Outlined.Close,
                            contentDescription = "关闭全部阅读",
                            tint = FlomoColors.TextMuted,
                            modifier = Modifier.size(12.dp),
                        )
                    }
                }
                HorizontalDivider(color = FlomoColors.BorderLight)
            }

            // Immersive reading body
            Column(
                modifier = Modifier
                    .weight(1f)
                    .fillMaxWidth()
                    .verticalScroll(bodyScrollState)
                    .padding(horizontal = 20.dp, vertical = 18.dp),
            ) {
                if (currentMemo.annotationOf != null) {
                    val parent = currentMemo.annotationParent
                    val parentDeleted = parent == null || parent.isDeleted || parent.isPurged
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(bottom = 14.dp)
                            .clip(RoundedCornerShape(8.dp))
                            .background(if (parentDeleted) FlomoColors.BgSubtle else FlomoColors.AccentSoft)
                            .clickable(enabled = !parentDeleted) {
                                parent?.let { navigateToMemo(it.id) }
                            }
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.SubdirectoryArrowRight,
                            contentDescription = null,
                            tint = if (parentDeleted) FlomoColors.TextMuted else FlomoColors.AccentDeep,
                            modifier = Modifier.size(15.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(
                            text = if (parentDeleted) {
                                "批注 · 原卡片已删除"
                            } else {
                                "批注于 ${TimeFormat.formatShortDate(parent!!.createdAt)} ${parent.contentPreview}"
                            },
                            fontSize = 12.5.sp,
                            color = if (parentDeleted) FlomoColors.TextMuted else FlomoColors.AccentDeep,
                            maxLines = 2,
                            overflow = TextOverflow.Ellipsis,
                            textDecoration = if (parentDeleted) TextDecoration.LineThrough else null,
                        )
                    }
                }

                if (currentMemo.content.isNotBlank()) {
                    MarkdownMemoContent(
                        content = currentMemo.content,
                        references = currentMemo.references,
                        fontScale = fontScale,
                        highlightKeyword = highlightKeyword,
                        onTagClick = { tag ->
                            onDismiss()
                            onTagClick(tag)
                        },
                        onMemoRefClick = { refId -> navigateToMemo(refId) },
                        onUrlClick = onUrlClick,
                    )
                }

                if (currentMemo.attachments.isNotEmpty()) {
                    Spacer(Modifier.height(18.dp))
                    AttachmentThumbnailGrid(
                        attachments = currentMemo.attachments,
                        repository = repository,
                        onClickIndex = { idx -> onOpenLightbox(currentMemo.attachments, idx) },
                    )
                }

                if (hasConnections) {
                    Spacer(Modifier.height(22.dp))
                    HorizontalDivider(color = FlomoColors.BorderLight)
                    Spacer(Modifier.height(14.dp))
                    Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                        if (currentMemo.annotations.isNotEmpty()) {
                            DetailConnectionSection(
                                title = "批注 (${currentMemo.annotations.size})",
                                items = currentMemo.annotations,
                                onSelect = ::navigateToMemo,
                            )
                        }
                        if (currentMemo.references.isNotEmpty()) {
                            DetailConnectionSection(
                                title = "引用了 (${currentMemo.references.size})",
                                items = currentMemo.references,
                                onSelect = ::navigateToMemo,
                            )
                        }
                        if (currentMemo.backlinks.isNotEmpty()) {
                            DetailConnectionSection(
                                title = "被以下卡片引用 (${currentMemo.backlinks.size})",
                                items = currentMemo.backlinks,
                                onSelect = ::navigateToMemo,
                            )
                        }
                    }
                }

                if (!isDeleted) {
                    Spacer(Modifier.height(24.dp))
                    Surface(
                        shape = RoundedCornerShape(10.dp),
                        color = FlomoColors.BgCanvas,
                        border = BorderStroke(1.dp, FlomoColors.BorderLight),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clickable { onAnnotate(currentMemo) },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 14.dp, vertical = 11.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                imageVector = Icons.AutoMirrored.Outlined.Comment,
                                contentDescription = null,
                                tint = FlomoColors.AccentDeep,
                                modifier = Modifier.size(16.dp),
                            )
                            Spacer(Modifier.width(8.dp))
                            Text(
                                text = "顺手写一条批注...",
                                fontSize = 13.5.sp,
                                color = FlomoColors.TextSecondary,
                            )
                        }
                    }
                }

                Spacer(Modifier.height(32.dp))
            }
        }
    }
}

@Composable
private fun DetailConnectionSection(
    title: String,
    items: List<FfiMemoSummary>,
    onSelect: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        Text(
            text = title,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            color = FlomoColors.TextMuted,
        )
        items.forEach { item ->
            val deleted = item.isDeleted || item.isPurged
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(8.dp))
                    .background(FlomoColors.BgCanvas)
                    .border(1.dp, FlomoColors.BorderCard, RoundedCornerShape(8.dp))
                    .clickable(enabled = !deleted) { onSelect(item.id) }
                    .padding(horizontal = 10.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = TimeFormat.formatShortDate(item.createdAt),
                    fontSize = 11.5.sp,
                    color = FlomoColors.TextMuted,
                )
                Spacer(Modifier.width(8.dp))
                Text(
                    text = if (deleted) "原卡片已删除" else item.contentPreview.ifBlank { "(仅图片卡片)" },
                    fontSize = 13.sp,
                    color = if (deleted) FlomoColors.TextMuted else FlomoColors.TextPrimary,
                    textDecoration = if (deleted) TextDecoration.LineThrough else null,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}
