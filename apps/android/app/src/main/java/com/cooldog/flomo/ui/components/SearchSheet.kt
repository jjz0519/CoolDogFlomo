package com.cooldog.flomo.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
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
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.safeBottomWithImeWindowInsets
import com.cooldog.flomo.ui.theme.safeHorizontalWindowInsets
import com.cooldog.flomo.ui.theme.safeTopHorizontalWindowInsets
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiHybridSearchHit
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiTagNode
import java.time.LocalDate
import kotlin.math.roundToInt

private val ISO_DATE_RE = Regex("""^\d{4}-\d{2}-\d{2}$""")

/**
 * Like `runCatching { ... }.getOrNull()` but rethrows coroutine cancellation, so a superseded
 * search (user kept typing) never writes stale results or a false "offline" status into the UI.
 */
private suspend inline fun <T> searchOrNull(crossinline block: suspend () -> T): T? =
    try {
        block()
    } catch (e: CancellationException) {
        throw e
    } catch (e: Exception) {
        null
    }

internal fun parseValidatedIsoDate(raw: String): Pair<String?, String?> {
    val trimmed = raw.trim()
    if (trimmed.isEmpty()) return null to null
    if (!ISO_DATE_RE.matches(trimmed)) {
        return null to "日期格式应为 YYYY-MM-DD"
    }
    return runCatching {
        LocalDate.parse(trimmed)
        trimmed to null
    }.getOrElse {
        null to "日期无效（如月份或天数超出范围）"
    }
}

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
    dataRevision: Long,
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
    onOpenDetail: ((FfiMemoDetail) -> Unit)? = null,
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

    var hits by remember { mutableStateOf<List<FfiHybridSearchHit>>(emptyList()) }
    var searching by remember { mutableStateOf(false) }
    var semanticLoading by remember { mutableStateOf(false) }
    var semanticUsed by remember { mutableStateOf(false) }
    var fallbackReason by remember { mutableStateOf<String?>(null) }
    var embeddedCount by remember { mutableStateOf(0u) }
    val allTags = remember(tagTree) { flattenTagPaths(tagTree) }

    val (validDateFrom, dateFromError) = remember(dateFrom) { parseValidatedIsoDate(dateFrom) }
    val (validDateTo, dateToError) = remember(dateTo) { parseValidatedIsoDate(dateTo) }
    val dateRangeError = when {
        dateFromError != null -> "开始日期：$dateFromError"
        dateToError != null -> "结束日期：$dateToError"
        validDateFrom != null && validDateTo != null && validDateFrom > validDateTo ->
            "开始日期不能晚于结束日期"
        else -> null
    }

    BackHandler(onBack = onDismiss)

    LaunchedEffect(Unit) {
        delay(80)
        runCatching { focusRequester.requestFocus() }
    }

    // Dual-track debounced hybrid search:
    // Track A (120ms): instant local FTS5 results
    // Track B (+280ms = 400ms total): remote query embedding + local int8 cosine RRF reranking
    LaunchedEffect(
        query,
        selectedTags.toList(),
        validDateFrom,
        validDateTo,
        dateRangeError,
        hasAttachments,
        starredOnly,
        sortOrder,
        dataRevision,
    ) {
        semanticUsed = false
        fallbackReason = null
        semanticLoading = false

        delay(120)
        if (dateRangeError != null) return@LaunchedEffect

        val trimmed = query.trim()
        val ffiQuery = FfiListMemosQuery(
            view = "all",
            tags = selectedTags.toList(),
            date = null,
            dateFrom = validDateFrom,
            dateTo = validDateTo,
            hasAttachments = if (hasAttachments) true else null,
            isStarred = if (starredOnly) true else null,
            isPinned = null,
            sort = sortOrder,
            search = trimmed.ifEmpty { null },
            limit = 60u,
            offset = null,
        )

        searching = hits.isEmpty()
        val kwResp = searchOrNull { repository.hybridSearch(ffiQuery, enableSemantic = false) }
        if (kwResp != null) {
            hits = kwResp.hits
            embeddedCount = kwResp.embeddedMemoCount
        } else {
            hits = emptyList()
        }
        searching = false

        if (trimmed.isNotEmpty()) {
            delay(280)
            semanticLoading = true
            val semResp = searchOrNull { repository.hybridSearch(ffiQuery, enableSemantic = true) }
            if (semResp != null) {
                hits = semResp.hits
                semanticUsed = semResp.semanticUsed
                fallbackReason = semResp.semanticFallbackReason
                embeddedCount = semResp.embeddedMemoCount
            } else {
                semanticUsed = false
                fallbackReason = "离线或云端暂不可用，已降级为本地 FTS5"
            }
            semanticLoading = false
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(FlomoColors.BgCanvas),
    ) {
        // Search top bar
        Surface(
            color = FlomoColors.BgCard,
            shadowElevation = 1.dp,
        ) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .windowInsetsPadding(safeTopHorizontalWindowInsets()),
            ) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 8.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    IconButton(onClick = onDismiss) {
                        Icon(
                            Icons.AutoMirrored.Outlined.ArrowBack,
                            contentDescription = "返回",
                            tint = FlomoColors.TextPrimary,
                        )
                    }
                    OutlinedTextField(
                        value = query,
                        onValueChange = { query = it },
                        placeholder = { Text("关键词或语义搜索卡片...", fontSize = 14.sp, color = FlomoColors.TextMuted) },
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
                            if (dateRangeError != null) {
                                onToast(dateRangeError)
                                return@TextButton
                            }
                            onApplyToFeed(
                                query.trim(),
                                selectedTags.toList(),
                                validDateFrom,
                                validDateTo,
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
                                isError = dateFromError != null,
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                            OutlinedTextField(
                                value = dateTo,
                                onValueChange = { dateTo = it },
                                label = { Text("结束日期", fontSize = 11.sp) },
                                placeholder = { Text("YYYY-MM-DD", fontSize = 12.sp) },
                                isError = dateToError != null,
                                singleLine = true,
                                modifier = Modifier.weight(1f),
                            )
                        }

                        if (dateRangeError != null) {
                            Text(
                                text = dateRangeError,
                                fontSize = 11.5.sp,
                                color = FlomoColors.Danger,
                            )
                        }

                        if (allTags.isNotEmpty()) {
                            LazyRow(
                                modifier = Modifier.fillMaxWidth(),
                                horizontalArrangement = Arrangement.spacedBy(6.dp),
                            ) {
                                items(allTags, key = { it }) { tag ->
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
                val statusLabel = when {
                    query.trim().isEmpty() ->
                        if (embeddedCount > 0u) "本地已索引 $embeddedCount 条向量" else "本地 FTS5 检索"
                    semanticLoading -> "语义融合重排中..."
                    semanticUsed -> "混合检索 · FTS5 + 语义"
                    !fallbackReason.isNullOrBlank() -> fallbackReason!!
                    else -> "本地 FTS5 检索"
                }
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(FlomoColors.BgCanvas)
                        .padding(horizontal = 14.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = if (searching) "搜索中..." else "共 ${hits.size} 条匹配结果",
                        fontSize = 11.5.sp,
                        color = FlomoColors.TextSecondary,
                    )
                    Text(
                        text = statusLabel,
                        fontSize = 11.sp,
                        color = if (semanticUsed) FlomoColors.AccentDeep else FlomoColors.TextMuted,
                        fontWeight = if (semanticUsed) FontWeight.Medium else FontWeight.Normal,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }
            }
        }

        // Results list
        Box(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .windowInsetsPadding(safeHorizontalWindowInsets())
                .windowInsetsPadding(safeBottomWithImeWindowInsets()),
        ) {
            if (hits.isEmpty() && !searching) {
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
                val showBadges = query.trim().isNotEmpty()
                LazyColumn(
                    modifier = Modifier.fillMaxSize(),
                    contentPadding = PaddingValues(14.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                items(hits, key = { it.memo.id }) { hit ->
                    Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                        if (showBadges) {
                            val (badgeText, badgeBg, badgeFg) = when (hit.matchKind) {
                                "both" -> Triple("混合匹配", FlomoColors.AccentSoft, FlomoColors.AccentDeep)
                                "semantic" -> {
                                    val pct = hit.semanticScore?.let {
                                        " ${(it.coerceIn(0f, 1f) * 100f).roundToInt()}%"
                                    }.orEmpty()
                                    Triple("语义关联$pct", FlomoColors.SemanticBadgeBg, FlomoColors.SemanticBadgeText)
                                }
                                else -> Triple("关键词", FlomoColors.NeutralBadgeBg, FlomoColors.NeutralBadgeText)
                            }
                            Row(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .padding(horizontal = 4.dp),
                                horizontalArrangement = Arrangement.End,
                            ) {
                                Box(
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(99.dp))
                                        .background(badgeBg)
                                        .padding(horizontal = 8.dp, vertical = 2.dp),
                                ) {
                                    Text(
                                        text = badgeText,
                                        fontSize = 10.5.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = badgeFg,
                                    )
                                }
                            }
                        }
                        MemoCard(
                            memo = hit.memo,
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
                            onOpenDetail = onOpenDetail?.let { handler ->
                                { m ->
                                    onDismiss()
                                    handler(m)
                                }
                            },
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
}
