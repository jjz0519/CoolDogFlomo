package com.cooldog.flomo.ui.components

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.Bitmap
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Comment
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.outlined.ContentCopy
import androidx.compose.material.icons.outlined.Delete
import androidx.compose.material.icons.outlined.DeleteForever
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.ExpandLess
import androidx.compose.material.icons.outlined.ExpandMore
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Link
import androidx.compose.material.icons.outlined.MoreHoriz
import androidx.compose.material.icons.outlined.OpenInFull
import androidx.compose.material.icons.outlined.PushPin
import androidx.compose.material.icons.outlined.RestoreFromTrash
import androidx.compose.material.icons.outlined.StarBorder
import androidx.compose.material.icons.outlined.SubdirectoryArrowRight
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.util.TimeFormat
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiMemoSummary

@Composable
fun MemoCard(
    memo: FfiMemoDetail,
    repository: CoolDogRepository,
    onTagClick: (String) -> Unit,
    onJumpMemo: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    onOpenLightbox: (List<FfiAttachment>, Int) -> Unit,
    onOpenDetail: ((FfiMemoDetail) -> Unit)? = null,
    onEdit: (FfiMemoDetail) -> Unit,
    onAnnotate: (FfiMemoDetail) -> Unit,
    onTogglePin: (String) -> Unit,
    onToggleStar: (String) -> Unit,
    onSoftDelete: (String) -> Unit,
    onRestore: (String) -> Unit,
    onPurge: (String) -> Unit,
    onToast: (String) -> Unit,
    modifier: Modifier = Modifier,
    fontScale: Float = 1.0f,
    isTrash: Boolean = false,
    focused: Boolean = false,
    collapsible: Boolean = true,
    highlightKeyword: String = "",
) {
    val context = LocalContext.current
    var menuExpanded by remember { mutableStateOf(false) }
    var connectionsExpanded by remember { mutableStateOf(false) }
    var confirmPurge by remember { mutableStateOf(false) }

    val shouldOfferCollapse = remember(memo.id, memo.content, collapsible) {
        collapsible && isLongMemoContent(memo.content)
    }
    val charCount = remember(memo.id, memo.content) { countMemoChars(memo.content) }
    var expanded by remember(memo.id, focused) { mutableStateOf(focused) }
    val isCollapsed = shouldOfferCollapse && !expanded

    val borderStroke = if (focused) {
        BorderStroke(1.5.dp, FlomoColors.Accent)
    } else {
        BorderStroke(1.dp, FlomoColors.BorderCard)
    }

    val sourceBadge = when (memo.source.lowercase()) {
        "ai" -> "AI"
        "api" -> "API"
        "excerpt" -> "摘录"
        else -> null
    }

    val connectionCount = memo.annotations.size + memo.references.size + memo.backlinks.size

    Surface(
        modifier = modifier.fillMaxWidth(),
        shape = RoundedCornerShape(12.dp),
        color = FlomoColors.BgCard,
        border = borderStroke,
        shadowElevation = 0.5.dp,
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 13.dp),
        ) {
            // Card Header: Timestamp + Status Badges + Overflow Menu
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = TimeFormat.formatDeviceTimestamp(memo.createdAt),
                    fontSize = 14.5.sp,
                    fontWeight = FontWeight.Medium,
                    color = FlomoColors.TextSecondary,
                )
                if (memo.isPinned && !isTrash) {
                    Spacer(Modifier.width(6.dp))
                    Icon(
                        imageVector = Icons.Filled.PushPin,
                        contentDescription = "已置顶",
                        tint = FlomoColors.AccentDeep,
                        modifier = Modifier.size(13.dp),
                    )
                }
                if (memo.isStarred && !isTrash) {
                    Spacer(Modifier.width(5.dp))
                    Icon(
                        imageVector = Icons.Filled.Star,
                        contentDescription = "已星标",
                        tint = FlomoColors.Warning,
                        modifier = Modifier.size(14.dp),
                    )
                }
                if (sourceBadge != null) {
                    Spacer(Modifier.width(6.dp))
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
                if (isTrash) {
                    Spacer(Modifier.width(6.dp))
                    val daysLeft = TimeFormat.daysRemainingInTrash(memo.deletedAt)
                    Text(
                        text = "剩余 $daysLeft 天",
                        fontSize = 11.sp,
                        color = FlomoColors.Danger,
                    )
                }

                Spacer(Modifier.weight(1f))

                if (onOpenDetail != null) {
                    IconButton(
                        onClick = { onOpenDetail(memo) },
                        modifier = Modifier.size(28.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.OpenInFull,
                            contentDescription = "沉浸阅读",
                            tint = FlomoColors.TextMuted,
                            modifier = Modifier.size(16.dp),
                        )
                    }
                }

                Box {
                    IconButton(
                        onClick = { menuExpanded = true },
                        modifier = Modifier.size(28.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.MoreHoriz,
                            contentDescription = "更多操作",
                            tint = FlomoColors.TextMuted,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                    DropdownMenu(
                        expanded = menuExpanded,
                        onDismissRequest = { menuExpanded = false },
                        containerColor = FlomoColors.BgCard,
                    ) {
                        if (!isTrash) {
                            DropdownMenuItem(
                                text = { Text(if (memo.isPinned) "取消置顶" else "置顶") },
                                leadingIcon = {
                                    Icon(
                                        if (memo.isPinned) Icons.Filled.PushPin else Icons.Outlined.PushPin,
                                        contentDescription = null,
                                        modifier = Modifier.size(18.dp),
                                        tint = if (memo.isPinned) FlomoColors.AccentDeep else FlomoColors.TextSecondary,
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    onTogglePin(memo.id)
                                },
                            )
                            DropdownMenuItem(
                                text = { Text(if (memo.isStarred) "取消星标" else "星标收藏") },
                                leadingIcon = {
                                    Icon(
                                        if (memo.isStarred) Icons.Filled.Star else Icons.Outlined.StarBorder,
                                        contentDescription = null,
                                        modifier = Modifier.size(18.dp),
                                        tint = if (memo.isStarred) FlomoColors.Warning else FlomoColors.TextSecondary,
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    onToggleStar(memo.id)
                                },
                            )
                            DropdownMenuItem(
                                text = { Text("添加批注") },
                                leadingIcon = {
                                    Icon(
                                        Icons.AutoMirrored.Outlined.Comment,
                                        contentDescription = null,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    onAnnotate(memo)
                                },
                            )
                            DropdownMenuItem(
                                text = { Text("编辑") },
                                leadingIcon = {
                                    Icon(
                                        Icons.Outlined.Edit,
                                        contentDescription = null,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    onEdit(memo)
                                },
                            )
                            if (onOpenDetail != null) {
                                DropdownMenuItem(
                                    text = { Text("沉浸阅读") },
                                    leadingIcon = {
                                        Icon(
                                            Icons.Outlined.OpenInFull,
                                            contentDescription = null,
                                            modifier = Modifier.size(18.dp),
                                        )
                                    },
                                    onClick = {
                                        menuExpanded = false
                                        onOpenDetail(memo)
                                    },
                                )
                            }
                            DropdownMenuItem(
                                text = { Text("复制纯文本") },
                                leadingIcon = {
                                    Icon(
                                        Icons.Outlined.ContentCopy,
                                        contentDescription = null,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                                    cm?.setPrimaryClip(ClipData.newPlainText("memo", memo.content))
                                    onToast("已复制纯文本")
                                },
                            )
                            HorizontalDivider(color = FlomoColors.BorderLight)
                            DropdownMenuItem(
                                text = { Text("移入回收站", color = FlomoColors.Danger) },
                                leadingIcon = {
                                    Icon(
                                        Icons.Outlined.Delete,
                                        contentDescription = null,
                                        tint = FlomoColors.Danger,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    onSoftDelete(memo.id)
                                },
                            )
                        } else {
                            DropdownMenuItem(
                                text = { Text("恢复卡片", color = FlomoColors.AccentDeep) },
                                leadingIcon = {
                                    Icon(
                                        Icons.Outlined.RestoreFromTrash,
                                        contentDescription = null,
                                        tint = FlomoColors.AccentDeep,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    onRestore(memo.id)
                                },
                            )
                            DropdownMenuItem(
                                text = { Text("彻底删除", color = FlomoColors.Danger) },
                                leadingIcon = {
                                    Icon(
                                        Icons.Outlined.DeleteForever,
                                        contentDescription = null,
                                        tint = FlomoColors.Danger,
                                        modifier = Modifier.size(18.dp),
                                    )
                                },
                                onClick = {
                                    menuExpanded = false
                                    confirmPurge = true
                                },
                            )
                        }
                    }
                }
            }

            // Annotation parent indicator
            if (memo.annotationOf != null) {
                val parent = memo.annotationParent
                val parentDeleted = parent == null || parent.isDeleted || parent.isPurged
                Row(
                    modifier = Modifier
                        .padding(top = 4.dp, bottom = 6.dp)
                        .clip(RoundedCornerShape(6.dp))
                        .background(if (parentDeleted) FlomoColors.BgSubtle else FlomoColors.AccentSoft)
                        .clickable(enabled = !parentDeleted) {
                            parent?.let { onJumpMemo(it.id) }
                        }
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        imageVector = Icons.Outlined.SubdirectoryArrowRight,
                        contentDescription = null,
                        tint = if (parentDeleted) FlomoColors.TextMuted else FlomoColors.AccentDeep,
                        modifier = Modifier.size(13.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                    Text(
                        text = if (parentDeleted) {
                            "批注 · 原卡片已删除"
                        } else {
                            "批注于 ${TimeFormat.formatShortDate(parent!!.createdAt)} ${parent.contentPreview}"
                        },
                        fontSize = 11.5.sp,
                        color = if (parentDeleted) FlomoColors.TextMuted else FlomoColors.AccentDeep,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                        textDecoration = if (parentDeleted) TextDecoration.LineThrough else null,
                    )
                }
            } else {
                Spacer(Modifier.height(4.dp))
            }

            // Markdown Body (with optional collapse for long cards)
            if (memo.content.isNotBlank()) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .then(
                            if (isCollapsed) Modifier.heightIn(max = 220.dp).clip(RoundedCornerShape(4.dp))
                            else Modifier
                        ),
                ) {
                    MarkdownMemoContent(
                        content = memo.content,
                        references = memo.references,
                        fontScale = fontScale,
                        highlightKeyword = highlightKeyword,
                        onTagClick = onTagClick,
                        onMemoRefClick = onJumpMemo,
                        onUrlClick = onUrlClick,
                    )
                    if (isCollapsed) {
                        Box(
                            modifier = Modifier
                                .align(Alignment.BottomCenter)
                                .fillMaxWidth()
                                .height(48.dp)
                                .background(
                                    Brush.verticalGradient(
                                        colors = listOf(Color.Transparent, FlomoColors.BgCard),
                                    )
                                ),
                        )
                    }
                }

                if (shouldOfferCollapse) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Row(
                            modifier = Modifier
                                .clip(RoundedCornerShape(6.dp))
                                .clickable { expanded = !expanded }
                                .padding(horizontal = 4.dp, vertical = 2.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Text(
                                text = if (expanded) "收起" else "展开全文 · 约 $charCount 字",
                                fontSize = 12.sp,
                                fontWeight = FontWeight.Medium,
                                color = FlomoColors.AccentDeep,
                            )
                            Icon(
                                imageVector = if (expanded) Icons.Outlined.ExpandLess else Icons.Outlined.ExpandMore,
                                contentDescription = null,
                                tint = FlomoColors.AccentDeep,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                        if (onOpenDetail != null) {
                            Row(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(99.dp))
                                    .background(FlomoColors.BgCanvas)
                                    .border(1.dp, FlomoColors.BorderLight, RoundedCornerShape(99.dp))
                                    .clickable { onOpenDetail(memo) }
                                    .padding(horizontal = 9.dp, vertical = 3.dp),
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Icon(
                                    imageVector = Icons.Outlined.OpenInFull,
                                    contentDescription = null,
                                    tint = FlomoColors.TextSecondary,
                                    modifier = Modifier.size(12.dp),
                                )
                                Spacer(Modifier.width(4.dp))
                                Text(
                                    text = "沉浸阅读",
                                    fontSize = 11.5.sp,
                                    fontWeight = FontWeight.Medium,
                                    color = FlomoColors.TextSecondary,
                                )
                            }
                        }
                    }
                }
            }

            // Image Attachment Grid (independent section below body per DESIGN.md Section 1)
            if (memo.attachments.isNotEmpty()) {
                Spacer(Modifier.height(10.dp))
                AttachmentThumbnailGrid(
                    attachments = memo.attachments,
                    repository = repository,
                    onClickIndex = { idx -> onOpenLightbox(memo.attachments, idx) },
                )
            }

            // Trash quick bar
            if (isTrash) {
                Spacer(Modifier.height(10.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Surface(
                        shape = RoundedCornerShape(7.dp),
                        color = FlomoColors.AccentSoft,
                        modifier = Modifier.clickable { onRestore(memo.id) },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                Icons.Outlined.RestoreFromTrash,
                                contentDescription = null,
                                tint = FlomoColors.AccentDeep,
                                modifier = Modifier.size(14.dp),
                            )
                            Spacer(Modifier.width(4.dp))
                            Text("恢复", fontSize = 12.sp, color = FlomoColors.AccentDeep, fontWeight = FontWeight.Medium)
                        }
                    }
                    Surface(
                        shape = RoundedCornerShape(7.dp),
                        color = FlomoColors.DangerSoft,
                        modifier = Modifier.clickable { confirmPurge = true },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 5.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                Icons.Outlined.DeleteForever,
                                contentDescription = null,
                                tint = FlomoColors.Danger,
                                modifier = Modifier.size(14.dp),
                            )
                            Spacer(Modifier.width(4.dp))
                            Text("彻底删除", fontSize = 12.sp, color = FlomoColors.Danger, fontWeight = FontWeight.Medium)
                        }
                    }
                }
            }

            // Connections Bar (Annotations / Forward Refs / Backlinks)
            if (!isTrash && connectionCount > 0) {
                Spacer(Modifier.height(10.dp))
                val summaryParts = buildList {
                    if (memo.annotations.isNotEmpty()) add("批注 ${memo.annotations.size}")
                    if (memo.references.isNotEmpty()) add("引用 ${memo.references.size}")
                    if (memo.backlinks.isNotEmpty()) add("反链 ${memo.backlinks.size}")
                }
                Row(
                    modifier = Modifier
                        .clip(RoundedCornerShape(6.dp))
                        .background(FlomoColors.BgSubtle)
                        .clickable { connectionsExpanded = !connectionsExpanded }
                        .padding(horizontal = 8.dp, vertical = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Icon(
                        imageVector = Icons.Outlined.Link,
                        contentDescription = null,
                        tint = FlomoColors.TextSecondary,
                        modifier = Modifier.size(13.dp),
                    )
                    Spacer(Modifier.width(4.dp))
                    Text(
                        text = summaryParts.joinToString(" · "),
                        fontSize = 11.5.sp,
                        color = FlomoColors.TextSecondary,
                    )
                    Spacer(Modifier.width(2.dp))
                    Icon(
                        imageVector = if (connectionsExpanded) Icons.Outlined.ExpandLess else Icons.Outlined.ExpandMore,
                        contentDescription = null,
                        tint = FlomoColors.TextMuted,
                        modifier = Modifier.size(15.dp),
                    )
                }

                AnimatedVisibility(visible = connectionsExpanded) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(top = 8.dp)
                            .clip(RoundedCornerShape(8.dp))
                            .background(FlomoColors.BgQuote)
                            .border(1.dp, FlomoColors.BorderLight, RoundedCornerShape(8.dp))
                            .padding(10.dp),
                        verticalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        if (memo.annotations.isNotEmpty()) {
                            ConnectionGroup("批注", memo.annotations, onJumpMemo)
                        }
                        if (memo.references.isNotEmpty()) {
                            ConnectionGroup("引用了", memo.references, onJumpMemo)
                        }
                        if (memo.backlinks.isNotEmpty()) {
                            ConnectionGroup("被引用（反向链接）", memo.backlinks, onJumpMemo)
                        }
                    }
                }
            }
        }
    }

    if (confirmPurge) {
        AlertDialog(
            onDismissRequest = { confirmPurge = false },
            containerColor = FlomoColors.BgCard,
            title = { Text("确认彻底删除？") },
            text = { Text("彻底删除后将清除卡片正文与附件，且无法恢复。删除状态也会同步到其他设备。") },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmPurge = false
                        onPurge(memo.id)
                    }
                ) {
                    Text("彻底删除", color = FlomoColors.Danger)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmPurge = false }) {
                    Text("取消")
                }
            },
        )
    }
}

@Composable
private fun ConnectionGroup(
    label: String,
    items: List<FfiMemoSummary>,
    onJumpMemo: (String) -> Unit,
) {
    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
        Text(
            text = label,
            fontSize = 11.sp,
            fontWeight = FontWeight.SemiBold,
            color = FlomoColors.TextMuted,
        )
        items.forEach { item ->
            val deleted = item.isDeleted || item.isPurged
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(6.dp))
                    .background(FlomoColors.BgCard)
                    .border(1.dp, FlomoColors.BorderCard, RoundedCornerShape(6.dp))
                    .clickable(enabled = !deleted) { onJumpMemo(item.id) }
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = TimeFormat.formatShortDate(item.createdAt),
                    fontSize = 11.sp,
                    color = FlomoColors.TextMuted,
                )
                Spacer(Modifier.width(6.dp))
                Text(
                    text = if (deleted) "原卡片已删除" else item.contentPreview.ifBlank { "(仅图片卡片)" },
                    fontSize = 12.5.sp,
                    color = if (deleted) FlomoColors.TextMuted else FlomoColors.TextPrimary,
                    textDecoration = if (deleted) TextDecoration.LineThrough else null,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
            }
        }
    }
}

@Composable
fun AttachmentThumbnailGrid(
    attachments: List<FfiAttachment>,
    repository: CoolDogRepository,
    onClickIndex: (Int) -> Unit,
) {
    val cols = when (attachments.size) {
        1 -> 1
        2, 4 -> 2
        else -> 3
    }
    val rows = attachments.chunked(cols)
    Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
        rows.forEachIndexed { rowIdx, rowItems ->
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                rowItems.forEachIndexed { colIdx, att ->
                    val globalIdx = rowIdx * cols + colIdx
                    val aspect = if (cols == 1) {
                        val w = att.width.toFloat().coerceAtLeast(1f)
                        val h = att.height.toFloat().coerceAtLeast(1f)
                        (w / h).coerceIn(0.85f, 2.0f)
                    } else {
                        1f
                    }
                    AttachmentThumbTile(
                        attachment = att,
                        repository = repository,
                        modifier = Modifier
                            .weight(1f)
                            .then(
                                if (cols == 1) Modifier.heightIn(max = 220.dp).aspectRatio(aspect, matchHeightConstraintsFirst = false)
                                else Modifier.aspectRatio(1f)
                            )
                            .clip(RoundedCornerShape(8.dp))
                            .clickable { onClickIndex(globalIdx) },
                    )
                }
                repeat(cols - rowItems.size) {
                    Spacer(Modifier.weight(1f))
                }
            }
        }
    }
}

@Composable
fun AttachmentThumbTile(
    attachment: FfiAttachment,
    repository: CoolDogRepository,
    modifier: Modifier = Modifier,
) {
    var bitmap by remember(attachment.id) {
        mutableStateOf<Bitmap?>(repository.getCachedBitmap(attachment.id, thumb = true))
    }

    LaunchedEffect(attachment.id, attachment.localThumbPath, attachment.thumbDriveFileId) {
        if (bitmap == null) {
            bitmap = repository.loadAttachmentBitmap(attachment.id, thumb = true)
        }
    }

    Box(
        modifier = modifier
            .background(FlomoColors.BgSubtle)
            .border(1.dp, FlomoColors.BorderCard, RoundedCornerShape(8.dp)),
        contentAlignment = Alignment.Center,
    ) {
        val bmp = bitmap
        if (bmp != null) {
            Image(
                bitmap = bmp.asImageBitmap(),
                contentDescription = "图片附件",
                contentScale = ContentScale.Crop,
                modifier = Modifier.fillMaxSize(),
            )
        } else {
            Icon(
                imageVector = Icons.Outlined.Image,
                contentDescription = null,
                tint = FlomoColors.TextMuted,
                modifier = Modifier.size(24.dp),
            )
        }
    }
}
