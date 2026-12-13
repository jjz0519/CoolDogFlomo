package com.cooldog.flomo.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.border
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
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.outlined.Explore
import androidx.compose.material.icons.outlined.Flag
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Shuffle
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.util.TimeFormat
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiMemoDetail

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun RandomWalkScreen(
    trail: List<FfiMemoDetail>,
    finished: Boolean,
    exhausted: Boolean,
    loading: Boolean,
    repository: CoolDogRepository,
    fontScale: Float,
    onNextHop: () -> Unit,
    onFinish: (Boolean) -> Unit,
    onRestart: () -> Unit,
    onSavePostcard: suspend (String) -> Result<Unit>,
    onEdit: (FfiMemoDetail) -> Unit,
    onAnnotate: (FfiMemoDetail) -> Unit,
    onTogglePin: (String) -> Unit,
    onToggleStar: (String) -> Unit,
    onSoftDelete: (String) -> Unit,
    onTagClick: (String) -> Unit,
    onJumpMemo: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    onOpenLightbox: (List<FfiAttachment>, Int) -> Unit,
    onToast: (String) -> Unit,
) {
    val scope = rememberCoroutineScope()
    var reflection by remember { mutableStateOf("") }
    var savingPostcard by remember { mutableStateOf(false) }
    val currentMemo = trail.lastOrNull()
    val uniqueTagsCount = remember(trail) { trail.flatMap { it.tags }.toSet().size }

    LazyColumn(
        modifier = Modifier.fillMaxSize(),
        contentPadding = PaddingValues(start = 14.dp, end = 14.dp, top = 12.dp, bottom = 96.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        // Header card
        item {
            Surface(
                shape = RoundedCornerShape(12.dp),
                color = FlomoColors.BgCard,
                border = BorderStroke(1.dp, FlomoColors.BorderCard),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(modifier = Modifier.padding(16.dp)) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(
                            Icons.Outlined.Explore,
                            contentDescription = null,
                            tint = FlomoColors.AccentDeep,
                            modifier = Modifier.size(18.dp),
                        )
                        Spacer(Modifier.width(6.dp))
                        Text(
                            text = "随机漫步",
                            fontSize = 16.sp,
                            fontWeight = FontWeight.Bold,
                            color = FlomoColors.TextPrimary,
                        )
                    }
                    Spacer(Modifier.height(4.dp))
                    Text(
                        text = "当前为离线跨标签、跨日期随机游走模式（阶段 3 接入云端向量后将升级为语义近邻推荐）。",
                        fontSize = 12.sp,
                        color = FlomoColors.TextMuted,
                    )
                    Spacer(Modifier.height(12.dp))

                    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                        when {
                            trail.isEmpty() -> {
                                Button(
                                    onClick = onNextHop,
                                    enabled = !loading,
                                    colors = ButtonDefaults.buttonColors(containerColor = FlomoColors.Accent),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Icon(Icons.Outlined.Shuffle, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text("开始漫步", fontWeight = FontWeight.SemiBold)
                                }
                            }
                            !finished -> {
                                Button(
                                    onClick = onNextHop,
                                    enabled = !loading && !exhausted,
                                    colors = ButtonDefaults.buttonColors(containerColor = FlomoColors.Accent),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Icon(Icons.Outlined.Shuffle, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text("下一站灵感", fontWeight = FontWeight.SemiBold)
                                }
                                OutlinedButton(
                                    onClick = { onFinish(true) },
                                    border = BorderStroke(1.dp, FlomoColors.BorderLight),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Icon(Icons.Outlined.Flag, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(5.dp))
                                    Text("结束结算", color = FlomoColors.TextSecondary)
                                }
                            }
                            else -> {
                                OutlinedButton(
                                    onClick = {
                                        reflection = ""
                                        onRestart()
                                    },
                                    border = BorderStroke(1.dp, FlomoColors.BorderLight),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Icon(Icons.Outlined.Refresh, contentDescription = null, modifier = Modifier.size(16.dp))
                                    Spacer(Modifier.width(5.dp))
                                    Text("开启新一轮", color = FlomoColors.TextSecondary)
                                }
                            }
                        }
                    }
                }
            }
        }

        when {
            trail.isEmpty() -> {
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
                                .padding(horizontal = 24.dp, vertical = 44.dp),
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Icon(
                                Icons.Outlined.Explore,
                                contentDescription = null,
                                tint = FlomoColors.Accent,
                                modifier = Modifier.size(38.dp),
                            )
                            Spacer(Modifier.height(10.dp))
                            Text(
                                text = "打破分类盲区，偶遇被遗忘的思考",
                                fontSize = 15.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = FlomoColors.TextPrimary,
                            )
                            Spacer(Modifier.height(6.dp))
                            Text(
                                text = "系统会自动避开同一天和相同标签，为你挑选下一张历史卡片。",
                                fontSize = 13.sp,
                                color = FlomoColors.TextMuted,
                                textAlign = TextAlign.Center,
                            )
                            Spacer(Modifier.height(14.dp))
                            Button(
                                onClick = onNextHop,
                                enabled = !loading,
                                colors = ButtonDefaults.buttonColors(containerColor = FlomoColors.Accent),
                                shape = RoundedCornerShape(8.dp),
                            ) {
                                Icon(Icons.Outlined.Shuffle, contentDescription = null, modifier = Modifier.size(16.dp))
                                Spacer(Modifier.width(6.dp))
                                Text("立即出发", fontWeight = FontWeight.SemiBold)
                            }
                        }
                    }
                }
            }

            finished -> {
                item {
                    Surface(
                        shape = RoundedCornerShape(14.dp),
                        border = BorderStroke(1.5.dp, FlomoColors.AccentSoftBorder),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(
                                    Brush.verticalGradient(
                                        colors = listOf(Color.White, Color(0xFFF5FDF8)),
                                    )
                                )
                                .padding(18.dp),
                            verticalArrangement = Arrangement.spacedBy(12.dp),
                        ) {
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(99.dp))
                                    .background(FlomoColors.AccentSoft)
                                    .padding(horizontal = 10.dp, vertical = 3.dp),
                            ) {
                                Text(
                                    text = "漫步结算明信片",
                                    fontSize = 11.5.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    color = FlomoColors.AccentDeep,
                                )
                            }

                            Text(
                                text = "本次共游走 ${trail.size} 张卡片 · 跨越 $uniqueTagsCount 个标签",
                                fontSize = 15.5.sp,
                                fontWeight = FontWeight.Bold,
                                color = FlomoColors.TextPrimary,
                            )

                            Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                                trail.forEachIndexed { idx, step ->
                                    Row(
                                        modifier = Modifier
                                            .fillMaxWidth()
                                            .clip(RoundedCornerShape(8.dp))
                                            .background(FlomoColors.BgCard)
                                            .border(1.dp, FlomoColors.BorderCard, RoundedCornerShape(8.dp))
                                            .clickable { onJumpMemo(step.id) }
                                            .padding(horizontal = 10.dp, vertical = 7.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Box(
                                            modifier = Modifier
                                                .size(20.dp)
                                                .clip(CircleShape)
                                                .background(FlomoColors.AccentSoft),
                                            contentAlignment = Alignment.Center,
                                        ) {
                                            Text(
                                                text = (idx + 1).toString(),
                                                fontSize = 11.sp,
                                                fontWeight = FontWeight.SemiBold,
                                                color = FlomoColors.AccentDeep,
                                            )
                                        }
                                        Spacer(Modifier.width(8.dp))
                                        Text(
                                            text = TimeFormat.formatShortDate(step.createdAt),
                                            fontSize = 11.5.sp,
                                            color = FlomoColors.TextMuted,
                                        )
                                        Spacer(Modifier.width(8.dp))
                                        Text(
                                            text = step.content.replace("\n", " ").ifBlank { "(图片卡片)" },
                                            fontSize = 12.5.sp,
                                            color = FlomoColors.TextPrimary,
                                            maxLines = 1,
                                            overflow = TextOverflow.Ellipsis,
                                            modifier = Modifier.weight(1f),
                                        )
                                    }
                                }
                            }

                            OutlinedTextField(
                                value = reflection,
                                onValueChange = { reflection = it },
                                placeholder = {
                                    Text(
                                        "写下这次灵感碰撞带来的新思考（可选），一键存为带双向引用的新卡片...",
                                        fontSize = 13.sp,
                                        color = FlomoColors.TextMuted,
                                    )
                                },
                                minLines = 3,
                                colors = OutlinedTextFieldDefaults.colors(
                                    focusedBorderColor = FlomoColors.Accent,
                                    unfocusedBorderColor = FlomoColors.BorderLight,
                                    focusedContainerColor = Color.White,
                                    unfocusedContainerColor = Color.White,
                                ),
                                shape = RoundedCornerShape(8.dp),
                                modifier = Modifier.fillMaxWidth(),
                            )

                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.End,
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                OutlinedButton(
                                    onClick = { onFinish(false) },
                                    border = BorderStroke(1.dp, FlomoColors.BorderLight),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Text("继续漫步", color = FlomoColors.TextSecondary)
                                }
                                Spacer(Modifier.width(8.dp))
                                Button(
                                    onClick = {
                                        if (savingPostcard) return@Button
                                        savingPostcard = true
                                        val text = reflection
                                        scope.launch {
                                            val res = onSavePostcard(text)
                                            if (res.isSuccess) {
                                                reflection = ""
                                            }
                                            savingPostcard = false
                                        }
                                    },
                                    enabled = !savingPostcard,
                                    colors = ButtonDefaults.buttonColors(containerColor = FlomoColors.Accent),
                                    shape = RoundedCornerShape(8.dp),
                                ) {
                                    Icon(Icons.AutoMirrored.Filled.Send, contentDescription = null, modifier = Modifier.size(15.dp))
                                    Spacer(Modifier.width(6.dp))
                                    Text("保存感悟为新卡片", fontWeight = FontWeight.SemiBold)
                                }
                            }
                        }
                    }
                }
            }

            currentMemo != null -> {
                item {
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        modifier = Modifier.padding(horizontal = 4.dp),
                    ) {
                        Text(
                            text = "第 ${trail.size} 站",
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.Medium,
                            color = FlomoColors.TextMuted,
                        )
                        if (exhausted) {
                            Box(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(99.dp))
                                    .background(FlomoColors.AccentSoft)
                                    .padding(horizontal = 8.dp, vertical = 2.dp),
                            ) {
                                Text(
                                    text = "已遍历全部活跃卡片",
                                    fontSize = 11.5.sp,
                                    color = FlomoColors.AccentDeep,
                                )
                            }
                        }
                    }
                }

                item {
                    MemoCard(
                        memo = currentMemo,
                        repository = repository,
                        fontScale = fontScale,
                        collapsible = false,
                        onTagClick = onTagClick,
                        onJumpMemo = onJumpMemo,
                        onUrlClick = onUrlClick,
                        onOpenLightbox = onOpenLightbox,
                        onEdit = onEdit,
                        onAnnotate = onAnnotate,
                        onTogglePin = onTogglePin,
                        onToggleStar = onToggleStar,
                        onSoftDelete = onSoftDelete,
                        onRestore = {},
                        onPurge = {},
                        onToast = onToast,
                    )
                }

                if (trail.size > 1) {
                    item {
                        Column(verticalArrangement = Arrangement.spacedBy(6.dp)) {
                            Text("已走过：", fontSize = 12.sp, color = FlomoColors.TextMuted)
                            FlowRow(
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                                verticalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                trail.dropLast(1).forEachIndexed { idx, prev ->
                                    Surface(
                                        shape = RoundedCornerShape(99.dp),
                                        color = FlomoColors.BgCard,
                                        border = BorderStroke(1.dp, FlomoColors.BorderLight),
                                        modifier = Modifier.clickable { onJumpMemo(prev.id) },
                                    ) {
                                        Text(
                                            text = "#${idx + 1} ${prev.content.replace("\n", " ").take(16)}",
                                            fontSize = 12.sp,
                                            color = FlomoColors.TextSecondary,
                                            modifier = Modifier.padding(horizontal = 10.dp, vertical = 4.dp),
                                        )
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
