package com.cooldog.flomo.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Comment
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.Tune
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiDailyReviewResult
import uniffi.core_uniffi.FfiMemoDetail

private fun reviewReasonLabel(reason: String): String = when (reason) {
    "on_this_day" -> "历史上的今天"
    "spaced_interval" -> "间隔记忆节点"
    else -> "久未回看"
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun DailyReviewScreen(
    review: FfiDailyReviewResult?,
    repository: CoolDogRepository,
    fontScale: Float,
    onOpenRules: () -> Unit,
    onAnnotate: (FfiMemoDetail) -> Unit,
    onMarkReviewed: (String) -> Unit,
    onExclude: (String) -> Unit,
    onSoftDelete: (String) -> Unit,
    onEdit: (FfiMemoDetail) -> Unit,
    onTogglePin: (String) -> Unit,
    onToggleStar: (String) -> Unit,
    onTagClick: (String) -> Unit,
    onJumpMemo: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    onOpenLightbox: (List<FfiAttachment>, Int) -> Unit,
    onOpenDetail: ((FfiMemoDetail) -> Unit)? = null,
    onToast: (String) -> Unit,
) {
    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 96.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // Banner
        item {
            Surface(
                shape = RoundedCornerShape(12.dp),
                border = BorderStroke(1.dp, FlomoColors.AccentSoftBorder),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(
                            Brush.linearGradient(
                                colors = listOf(FlomoColors.BannerGradientStart, FlomoColors.BannerGradientEnd),
                            )
                        )
                        .padding(horizontal = 16.dp, vertical = 14.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Icon(
                                Icons.Outlined.AutoAwesome,
                                contentDescription = null,
                                tint = FlomoColors.AccentDeep,
                                modifier = Modifier.size(17.dp),
                            )
                            Spacer(Modifier.width(6.dp))
                            Text(
                                text = "每日回顾 · ${review?.date.orEmpty()}",
                                fontSize = 15.5.sp,
                                fontWeight = FontWeight.Bold,
                                color = FlomoColors.AccentDeep,
                            )
                        }
                        Spacer(Modifier.height(4.dp))
                        Text(
                            text = "同日稳定混排历史卡片，支持写批注、不再回顾或熵减清理。",
                            fontSize = 12.sp,
                            color = FlomoColors.TextSecondary,
                        )
                    }
                    Spacer(Modifier.width(10.dp))
                    Surface(
                        shape = RoundedCornerShape(8.dp),
                        color = FlomoColors.BgCard,
                        border = BorderStroke(1.dp, FlomoColors.BorderLight),
                        modifier = Modifier.clickable { onOpenRules() },
                    ) {
                        Row(
                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 6.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                Icons.Outlined.Tune,
                                contentDescription = null,
                                tint = FlomoColors.TextSecondary,
                                modifier = Modifier.size(14.dp),
                            )
                            Spacer(Modifier.width(4.dp))
                            Text("规则", fontSize = 12.sp, color = FlomoColors.TextSecondary)
                        }
                    }
                }
            }
        }

        if (review == null || review.items.isEmpty()) {
            item {
                Surface(
                    shape = RoundedCornerShape(12.dp),
                    color = FlomoColors.BgCard,
                    border = BorderStroke(1.dp, FlomoColors.BorderCard),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Column(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 24.dp, vertical = 42.dp),
                        horizontalAlignment = Alignment.CenterHorizontally,
                    ) {
                        Icon(
                            Icons.Outlined.AutoAwesome,
                            contentDescription = null,
                            tint = FlomoColors.Accent,
                            modifier = Modifier.size(34.dp),
                        )
                        Spacer(Modifier.height(10.dp))
                        Text(
                            text = "今日暂无可回顾的历史卡片",
                            fontSize = 15.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = FlomoColors.TextPrimary,
                        )
                        Spacer(Modifier.height(6.dp))
                        Text(
                            text = "今天新记的卡片会从明天起进入回顾池；多积累几天后这里会自动混排历史记忆。",
                            fontSize = 13.sp,
                            color = FlomoColors.TextMuted,
                            textAlign = TextAlign.Center,
                        )
                    }
                }
            }
        } else {
            items(review.items, key = { it.memo.id }) { item ->
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .alpha(if (item.reviewedToday) 0.84f else 1f),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.padding(horizontal = 4.dp),
                    ) {
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(99.dp))
                                .background(FlomoColors.AccentSoft)
                                .padding(horizontal = 9.dp, vertical = 3.dp),
                        ) {
                            Text(
                                text = reviewReasonLabel(item.reason),
                                fontSize = 11.5.sp,
                                fontWeight = FontWeight.Medium,
                                color = FlomoColors.AccentDeep,
                            )
                        }
                        if (item.reviewedToday) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Icon(
                                    Icons.Outlined.Check,
                                    contentDescription = null,
                                    tint = FlomoColors.TextMuted,
                                    modifier = Modifier.size(13.dp),
                                )
                                Spacer(Modifier.width(2.dp))
                                Text("今日已看", fontSize = 11.5.sp, color = FlomoColors.TextMuted)
                            }
                        }
                    }

                    MemoCard(
                        memo = item.memo,
                        repository = repository,
                        fontScale = fontScale,
                        onTagClick = onTagClick,
                        onJumpMemo = onJumpMemo,
                        onUrlClick = onUrlClick,
                        onOpenLightbox = onOpenLightbox,
                        onOpenDetail = onOpenDetail,
                        onEdit = onEdit,
                        onAnnotate = onAnnotate,
                        onTogglePin = onTogglePin,
                        onToggleStar = onToggleStar,
                        onSoftDelete = onSoftDelete,
                        onRestore = {},
                        onPurge = {},
                        onToast = onToast,
                    )

                    FlowRow(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 2.dp),
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                    ) {
                        ReviewActionChip(
                            icon = Icons.AutoMirrored.Outlined.Comment,
                            label = "写批注",
                            primary = true,
                            onClick = { onAnnotate(item.memo) },
                        )
                        if (!item.reviewedToday) {
                            ReviewActionChip(
                                icon = Icons.Outlined.Check,
                                label = "已看",
                                onClick = { onMarkReviewed(item.memo.id) },
                            )
                        }
                        ReviewActionChip(
                            icon = Icons.Outlined.VisibilityOff,
                            label = "不再回顾",
                            onClick = { onExclude(item.memo.id) },
                        )
                        ReviewActionChip(
                            icon = Icons.Outlined.DeleteOutline,
                            label = "回收站",
                            danger = true,
                            onClick = { onSoftDelete(item.memo.id) },
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun ReviewActionChip(
    icon: ImageVector,
    label: String,
    primary: Boolean = false,
    danger: Boolean = false,
    onClick: () -> Unit,
) {
    val bg = when {
        primary -> FlomoColors.AccentSoft
        danger -> FlomoColors.BgCard
        else -> FlomoColors.BgCard
    }
    val border = when {
        primary -> FlomoColors.AccentSoftBorder
        danger -> FlomoColors.BorderLight
        else -> FlomoColors.BorderLight
    }
    val fg = when {
        primary -> FlomoColors.AccentDeep
        danger -> FlomoColors.Danger
        else -> FlomoColors.TextSecondary
    }
    Surface(
        shape = RoundedCornerShape(7.dp),
        color = bg,
        border = BorderStroke(1.dp, border),
        modifier = Modifier.clickable { onClick() },
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 9.dp, vertical = 5.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Icon(icon, contentDescription = null, tint = fg, modifier = Modifier.size(13.dp))
            Spacer(Modifier.width(4.dp))
            Text(label, fontSize = 12.sp, color = fg, fontWeight = if (primary) FontWeight.Medium else FontWeight.Normal)
        }
    }
}
