package com.cooldog.flomo.ui.components

import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.ArrowBack
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.Image
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import kotlinx.coroutines.delay
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiTagNode

private fun flattenTagPaths(nodes: List<FfiTagNode>): List<String> {
    val out = mutableListOf<String>()
    fun walk(list: List<FfiTagNode>) {
        for (n in list) {
            out.add(n.fullPath)
            walk(n.children)
        }
    }
    walk(nodes)
    return out
}

@Composable
fun SearchSheet(
    initialQuery: String,
    initialTags: List<String>,
    initialDateFrom: String?,
    initialDateTo: String?,
    initialHasAttachments: Boolean,
    initialStarredOnly: Boolean,
    initialSort: String,
    tagTree: List<FfiTagNode>,
    repository: CoolDogRepository,
    fontScale: Float,
    onApplyToFeed: (
        query: String,
        tags: List<String>,
        dateFrom: String?,
        dateTo: String?,
        hasAttachments: Boolean,
        starredOnly: Boolean,
        sort: String,
    ) -> Unit,
    onJumpMemo: (String) -> Unit,
    onTagClick: (String) -> Unit,
    onUrlClick: (String) -> Unit,
    onOpenLightbox: (List<FfiAttachment>, Int) -> Unit,
    onEdit: (FfiMemoDetail) -> Unit,
    onAnnotate: (FfiMemoDetail) -> Unit,
    onTogglePin: (String) -> Unit,
    onToggleStar: (String) -> Unit,
    onSoftDelete: (String) -> Unit,
    onToast: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val focusRequester = remember { FocusRequester() }
    var query by remember { mutableStateOf(initialQuery) }
    val selectedTags = remember { mutableStateListOf<String>().apply { addAll(initialTags) } }
    var dateFrom by remember { mutableStateOf(initialDateFrom.orEmpty()) }
    var dateTo by remember { mutableStateOf(initialDateTo.orEmpty()) }
    var hasAttachments by remember { mutableStateOf(initialHasAttachments) }
    var starredOnly by remember { mutableStateOf(initialStarredOnly) }
    var sortOrder by remember { mutableStateOf(initialSort) }
    var showAdvanced by remember { mutableStateOf(initialDateFrom != null || initialDateTo != null || initialTags.isNotEmpty()) }

    var results by remember { mutableStateOf<List<FfiMemoDetail>>(emptyList()) }
    var searching by remember { mutableStateOf(false) }
    val allTags = remember(tagTree) { flattenTagPaths(tagTree) }

    LaunchedEffect(Unit) {
        delay(80)
        runCatching { focusRequester.requestFocus() }
    }

    LaunchedEffect(query, selectedTags.toList(), dateFrom, dateTo, hasAttachments, starredOnly, sortOrder) {
        delay(120)
        searching = true
        val df = dateFrom.trim().takeIf { Regex("""^\d{4}-\d{2}-\d{2}$""").matches(it) }
        val dt = dateTo.trim().takeIf { Regex("""^\d{4}-\d{2}-\d{2}$""").matches(it) }
        results = runCatching {
            repository.listMemos(
                FfiListMemosQuery(
                    view = "all",
                    tags = selectedTags.toList(),
                    date = null,
                    dateFrom = df,
                    dateTo = dt,
                    hasAttachments = if (hasAttachments) true else null,
                    isStarred = if (starredOnly) true else null,
                    isPinned = null,
                    sort = sortOrder,
                    search = query.trim().ifEmpty { null },
                    limit = 100u,
                    offset = null,
                )
            )
        }.getOrDefault(emptyList())
        searching = false
    }

    Dialog(
        onDismissRequest = onDismiss,
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
        ),
    ) {
        Column(
            modifier = Modifier
                .fillMaxSize()
                .background(FlomoColors.BgCanvas)
                .statusBarsPadding()
                .navigationBarsPadding(),
        ) {
            // Search top bar
            Surface(
                color = FlomoColors.BgCard,
                shadowElevation = 1.dp,
            ) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 8.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        IconButton(onClick = onDismiss) {
                            Icon(Icons.AutoMirrored.Outlined.ArrowBack, contentDescription = "返回")
                        }
                        OutlinedTextField(
                            value = query,
                            onValueChange = { query = it },
                            placeholder = { Text("本地全文搜索卡片...", fontSize = 14.sp, color = FlomoColors.TextMuted) },
                            singleLine = true,
                            leadingIcon = {
                                Icon(Icons.Outlined.Search, contentDescription = null, tint = FlomoColors.TextMuted, modifier = Modifier.size(18.dp))
                            },
                            trailingIcon = {
                                if (query.isNotEmpty()) {
                                    IconButton(onClick = { query = "" }, modifier = Modifier.size(24.dp)) {
                                        Icon(Icons.Outlined.Close, contentDescription = "清空", modifier = Modifier.size(16.dp))
                                    }
                                }
                            },
                            colors = OutlinedTextFieldDefaults.colors(
                                focusedBorderColor = FlomoColors.Accent,
                                unfocusedBorderColor = FlomoColors.BorderLight,
                                focusedContainerColor = FlomoColors.BgCanvas,
                                unfocusedContainerColor = FlomoColors.BgCanvas,
                            ),
                            shape = RoundedCornerShape(10.dp),
                            modifier = Modifier
                                .weight(1f)
                                .focusRequester(focusRequester),
                        )
                        TextButton(
                            onClick = {
                                onApplyToFeed(
                                    query.trim(),
                                    selectedTags.toList(),
                                    dateFrom.trim().takeIf { Regex("""^\d{4}-\d{2}-\d{2}$""").matches(it) },
                                    dateTo.trim().takeIf { Regex("""^\d{4}-\d{2}-\d{2}$""").matches(it) },
                                    hasAttachments,
                                    starredOnly,
                                    sortOrder,
                                )
                                onDismiss()
                            },
                        ) {
                            Text("应用", color = FlomoColors.AccentDeep, fontWeight = FontWeight.SemiBold)
                        }
                    }

                    // Quick structured filter chips row
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .horizontalScroll(rememberScrollState())
                            .padding(horizontal = 14.dp, vertical = 4.dp),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        FilterChip(
                            selected = starredOnly,
                            onClick = { starredOnly = !starredOnly },
                            label = { Text("仅星标", fontSize = 12.sp) },
                            leadingIcon = { Icon(Icons.Outlined.StarOutline, contentDescription = null, modifier = Modifier.size(15.dp)) },
                            colors = FilterChipDefaults.filterChipColors(
                                selectedContainerColor = FlomoColors.AccentSoft,
                                selectedLabelColor = FlomoColors.AccentDeep,
                                selectedLeadingIconColor = FlomoColors.AccentDeep,
                            ),
                        )
                        FilterChip(
                            selected = hasAttachments,
                            onClick = { hasAttachments = !hasAttachments },
                            label = { Text("含图片", fontSize = 12.sp) },
                            leadingIcon = { Icon(Icons.Outlined.Image, contentDescription = null, modifier = Modifier.size(15.dp)) },
                            colors = FilterChipDefaults.filterChipColors(
                                selectedContainerColor = FlomoColors.AccentSoft,
                                selectedLabelColor = FlomoColors.AccentDeep,
                                selectedLeadingIconColor = FlomoColors.AccentDeep,
                            ),
                        )
                        FilterChip(
                            selected = showAdvanced,
                            onClick = { showAdvanced = !showAdvanced },
                            label = { Text(if (showAdvanced) "收起高级筛选" else "标签与日期筛选", fontSize = 12.sp) },
                            colors = FilterChipDefaults.filterChipColors(
                                selectedContainerColor = FlomoColors.AccentSoft,
                                selectedLabelColor = FlomoColors.AccentDeep,
                            ),
                        )
                        val sortLabel = when (sortOrder) {
                            "created_asc" -> "创建正序"
                            "updated_desc" -> "更新倒序"
                            "updated_asc" -> "更新正序"
                            else -> "创建倒序"
                        }
                        FilterChip(
                            selected = sortOrder != "created_desc",
                            onClick = {
                                sortOrder = when (sortOrder) {
                                    "created_desc" -> "created_asc"
                                    "created_asc" -> "updated_desc"
                                    "updated_desc" -> "updated_asc"
                                    else -> "created_desc"
                                }
                            },
                            label = { Text("排序：$sortLabel", fontSize = 12.sp) },
                            colors = FilterChipDefaults.filterChipColors(
                                selectedContainerColor = FlomoColors.AccentSoft,
                                selectedLabelColor = FlomoColors.AccentDeep,
                            ),
                        )
                    }

                    if (showAdvanced) {
                        Column(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 14.dp, vertical = 6.dp),
                            verticalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Row(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(8.dp),
                            ) {
                                OutlinedTextField(
                                    value = dateFrom,
                                    onValueChange = { dateFrom = it },
                                    label = { Text("开始日期", fontSize = 11.sp) },
                                    placeholder = { Text("YYYY-MM-DD", fontSize = 12.sp) },
                                    singleLine = true,
                                    modifier = Modifier.weight(1f),
                                )
                                OutlinedTextField(
                                    value = dateTo,
                                    onValueChange = { dateTo = it },
                                    label = { Text("结束日期", fontSize = 11.sp) },
                                    placeholder = { Text("YYYY-MM-DD", fontSize = 12.sp) },
                                    singleLine = true,
                                    modifier = Modifier.weight(1f),
                                )
                            }

                            if (allTags.isNotEmpty()) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .horizontalScroll(rememberScrollState()),
                                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                                ) {
                                    allTags.take(24).forEach { tag ->
                                        val active = tag in selectedTags
                                        Box(
                                            modifier = Modifier
                                                .clip(RoundedCornerShape(6.dp))
                                                .background(if (active) FlomoColors.Accent else FlomoColors.BgSubtle)
                                                .clickable {
                                                    if (active) selectedTags.remove(tag) else selectedTags.add(tag)
                                                }
                                                .padding(horizontal = 9.dp, vertical = 5.dp),
                                        ) {
                                            Text(
                                                text = "#$tag",
                                                fontSize = 12.sp,
                                                color = if (active) Color.White else FlomoColors.TextSecondary,
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }

                    HorizontalDivider(color = FlomoColors.BorderLight)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .background(Color(0xFFFAFBFC))
                            .padding(horizontal = 14.dp, vertical = 6.dp),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = if (searching) "搜索中..." else "共 ${results.size} 条本地匹配结果",
                            fontSize = 11.5.sp,
                            color = FlomoColors.TextSecondary,
                        )
                        Text(
                            text = "本地 FTS5 检索（语义搜索待阶段 3）",
                            fontSize = 11.sp,
                            color = FlomoColors.TextMuted,
                        )
                    }
                }
            }

            // Results list
            if (results.isEmpty() && !searching) {
                Box(
                    modifier = Modifier.fillMaxSize(),
                    contentAlignment = Alignment.Center,
                ) {
                    Text(
                        text = "未找到符合条件的卡片",
                        fontSize = 14.sp,
                        color = FlomoColors.TextMuted,
                    )
                }
            } else {
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    items(results, key = { it.id }) { memo ->
                        MemoCard(
                            memo = memo,
                            repository = repository,
                            fontScale = fontScale,
                            highlightKeyword = query.trim(),
                            onTagClick = { tag ->
                                onDismiss()
                                onTagClick(tag)
                            },
                            onJumpMemo = { id ->
                                onDismiss()
                                onJumpMemo(id)
                            },
                            onUrlClick = onUrlClick,
                            onOpenLightbox = onOpenLightbox,
                            onEdit = { m ->
                                onDismiss()
                                onEdit(m)
                            },
                            onAnnotate = { m ->
                                onDismiss()
                                onAnnotate(m)
                            },
                            onTogglePin = onTogglePin,
                            onToggleStar = onToggleStar,
                            onSoftDelete = onSoftDelete,
                            onRestore = {},
                            onPurge = {},
                            onToast = onToast,
                        )
                    }
                }
            }
        }
    }
}
