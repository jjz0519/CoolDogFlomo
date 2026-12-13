package com.cooldog.flomo.ui.components

import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.FormatListBulleted
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.outlined.AlternateEmail
import androidx.compose.material.icons.outlined.CameraAlt
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.FormatBold
import androidx.compose.material.icons.outlined.FormatItalic
import androidx.compose.material.icons.outlined.FormatListNumbered
import androidx.compose.material.icons.outlined.Highlight
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.StrikethroughS
import androidx.compose.material.icons.outlined.SubdirectoryArrowRight
import androidx.compose.material.icons.outlined.TableChart
import androidx.compose.material.icons.outlined.Tag
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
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
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import androidx.core.content.FileProvider
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.state.CaptureTarget
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.util.TimeFormat
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import java.io.File

private const val TABLE_TEMPLATE =
    "\n| 列1 | 列2 | 列3 |\n| --- | --- | --- |\n|  |  |  |\n"

/**
 * Extracts active `#tagPrefix` right before the cursor for instant tag autocomplete.
 */
private fun findActiveTagPrefix(text: String, cursor: Int): Pair<Int, String>? {
    if (cursor <= 0 || cursor > text.length) return null
    var i = cursor - 1
    while (i >= 0) {
        val c = text[i]
        if (c == '#') {
            if (i > 0 && (text[i - 1].isLetterOrDigit() || text[i - 1] == '_')) {
                return null
            }
            val prefix = text.substring(i + 1, cursor)
            if (prefix.any { it.isWhitespace() }) return null
            return i to prefix
        }
        if (c.isWhitespace() || c in ".,;:!?()[]{}<>，。；：！？（）【】") {
            return null
        }
        i--
    }
    return null
}

@Composable
fun CaptureSheet(
    target: CaptureTarget,
    repository: CoolDogRepository,
    onStageFromUri: suspend (Uri) -> Result<FfiAttachment>,
    onStageFromFile: suspend (File) -> Result<FfiAttachment>,
    onCancelStaged: (String) -> Unit,
    onSubmitNew: suspend (content: String, annotationOf: String?, attachmentIds: List<String>) -> Result<FfiMemoDetail>,
    onSubmitEdit: suspend (id: String, content: String, addIds: List<String>, removeIds: List<String>) -> Result<FfiMemoDetail>,
    onDismiss: () -> Unit,
    onToast: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val focusRequester = remember { FocusRequester() }

    val initialText = remember(target) {
        when {
            target.editingMemo != null -> target.editingMemo.content
            !target.initialTagPrefix.isNullOrBlank() -> "#${target.initialTagPrefix} "
            else -> ""
        }
    }

    var textField by remember(target) {
        mutableStateOf(
            TextFieldValue(
                text = initialText,
                selection = TextRange(initialText.length),
            )
        )
    }

    val existingAttachments = remember(target) {
        mutableStateListOf<FfiAttachment>().apply {
            target.editingMemo?.attachments?.let { addAll(it) }
        }
    }
    val removedExistingIds = remember(target) { mutableStateListOf<String>() }
    val newlyStaged = remember(target) { mutableStateListOf<FfiAttachment>() }

    var stagingImage by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var tagSuggestions by remember { mutableStateOf<List<String>>(emptyList()) }
    var showRefPicker by remember { mutableStateOf(false) }
    var pendingCameraFile by remember { mutableStateOf<File?>(null) }

    fun dismissAndCleanup() {
        newlyStaged.forEach { onCancelStaged(it.id) }
        newlyStaged.clear()
        onDismiss()
    }

    // Photo Picker launcher (gallery)
    val galleryLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.PickMultipleVisualMedia(maxItems = 9),
    ) { uris ->
        if (uris.isEmpty()) return@rememberLauncherForActivityResult
        scope.launch {
            stagingImage = true
            var failed = 0
            for (uri in uris) {
                onStageFromUri(uri)
                    .onSuccess { att -> newlyStaged.add(att) }
                    .onFailure { failed++ }
            }
            stagingImage = false
            if (failed > 0) onToast("$failed 张图片处理失败")
        }
    }

    // Native Camera launcher (FileProvider, no storage permission needed)
    val cameraLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.TakePicture(),
    ) { success ->
        val file = pendingCameraFile
        pendingCameraFile = null
        if (success && file != null && file.exists()) {
            scope.launch {
                stagingImage = true
                onStageFromFile(file)
                    .onSuccess { att -> newlyStaged.add(att) }
                    .onFailure { err -> onToast("拍照处理失败：${err.message}") }
                runCatching { file.delete() }
                stagingImage = false
            }
        } else {
            file?.let { runCatching { it.delete() } }
        }
    }

    fun launchCamera() {
        runCatching {
            val file = createCameraTempFile(context)
            val uri = FileProvider.getUriForFile(
                context,
                "${context.packageName}.fileprovider",
                file,
            )
            pendingCameraFile = file
            cameraLauncher.launch(uri)
        }.onFailure { err ->
            onToast("无法启动相机：${err.message}")
        }
    }

    // Auto-focus immediately on open
    LaunchedEffect(Unit) {
        delay(80)
        runCatching { focusRequester.requestFocus() }
    }

    // Live #tag autocomplete suggestions
    val activeTag = remember(textField.text, textField.selection) {
        if (textField.selection.collapsed) {
            findActiveTagPrefix(textField.text, textField.selection.start)
        } else {
            null
        }
    }
    LaunchedEffect(activeTag) {
        if (activeTag != null) {
            tagSuggestions = runCatching {
                repository.suggestTags(activeTag.second, 12u)
            }.getOrDefault(emptyList())
        } else {
            tagSuggestions = emptyList()
        }
    }

    fun insertAtCursor(snippet: String, cursorOffsetFromInsertEnd: Int = 0) {
        val text = textField.text
        val sel = textField.selection
        val start = sel.min.coerceIn(0, text.length)
        val end = sel.max.coerceIn(0, text.length)
        val nextText = text.substring(0, start) + snippet + text.substring(end)
        val nextCursor = (start + snippet.length + cursorOffsetFromInsertEnd).coerceIn(0, nextText.length)
        textField = TextFieldValue(nextText, TextRange(nextCursor))
    }

    fun wrapSelection(prefix: String, suffix: String = prefix) {
        val text = textField.text
        val sel = textField.selection
        val start = sel.min.coerceIn(0, text.length)
        val end = sel.max.coerceIn(0, text.length)
        val selected = text.substring(start, end)
        val nextText = text.substring(0, start) + prefix + selected + suffix + text.substring(end)
        val nextCursor = if (selected.isEmpty()) {
            start + prefix.length
        } else {
            start + prefix.length + selected.length + suffix.length
        }
        textField = TextFieldValue(nextText, TextRange(nextCursor))
    }

    fun insertLinePrefix(prefix: String) {
        val text = textField.text
        val pos = textField.selection.min.coerceIn(0, text.length)
        val lineStart = text.lastIndexOf('\n', (pos - 1).coerceAtLeast(0))
        val insertIdx = if (pos == 0 || lineStart < 0) 0 else lineStart + 1
        val nextText = text.substring(0, insertIdx) + prefix + text.substring(insertIdx)
        val nextCursor = (pos + prefix.length).coerceIn(0, nextText.length)
        textField = TextFieldValue(nextText, TextRange(nextCursor))
    }

    fun completeTagSuggestion(tagPath: String) {
        val active = activeTag ?: return
        val text = textField.text
        val cursor = textField.selection.start.coerceIn(0, text.length)
        val replacement = "#$tagPath "
        val nextText = text.substring(0, active.first) + replacement + text.substring(cursor)
        val nextCursor = (active.first + replacement.length).coerceIn(0, nextText.length)
        textField = TextFieldValue(nextText, TextRange(nextCursor))
    }

    val allAttachments = existingAttachments + newlyStaged
    val canSend = !saving && !stagingImage &&
        (textField.text.trim().isNotEmpty() || allAttachments.isNotEmpty())

    fun handleSend() {
        if (!canSend) return
        saving = true
        scope.launch {
            val content = textField.text
            val res = if (target.editingMemo != null) {
                onSubmitEdit(
                    target.editingMemo.id,
                    content,
                    newlyStaged.map { it.id },
                    removedExistingIds.toList(),
                )
            } else {
                onSubmitNew(
                    content,
                    target.annotationParent?.id,
                    newlyStaged.map { it.id },
                )
            }
            saving = false
            res.onSuccess {
                newlyStaged.clear()
                onDismiss()
            }.onFailure { err ->
                onToast("保存失败：${err.message ?: err}")
            }
        }
    }

    Dialog(
        onDismissRequest = { dismissAndCleanup() },
        properties = DialogProperties(
            usePlatformDefaultWidth = false,
            decorFitsSystemWindows = false,
        ),
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = 0.35f))
                .clickable(onClick = { dismissAndCleanup() })
                .imePadding()
                .navigationBarsPadding(),
            contentAlignment = Alignment.BottomCenter,
        ) {
            Surface(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable(enabled = false, onClick = {}),
                shape = RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp),
                color = FlomoColors.BgCard,
                shadowElevation = 8.dp,
            ) {
                Column(modifier = Modifier.fillMaxWidth()) {
                    // Header bar (when editing or annotating, or subtle drag handle)
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(start = 16.dp, end = 8.dp, top = 10.dp, bottom = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        val headerText = when {
                            target.editingMemo != null -> "编辑卡片"
                            target.annotationParent != null -> "添加批注"
                            else -> "快速记录"
                        }
                        Text(
                            text = headerText,
                            fontSize = 13.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = FlomoColors.TextSecondary,
                        )
                        IconButton(
                            onClick = { dismissAndCleanup() },
                            modifier = Modifier.size(30.dp),
                        ) {
                            Icon(
                                Icons.Outlined.Close,
                                contentDescription = "关闭",
                                tint = FlomoColors.TextMuted,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    }

                    // Parent memo preview banner when annotating
                    if (target.annotationParent != null) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 4.dp)
                                .clip(RoundedCornerShape(8.dp))
                                .background(FlomoColors.AccentSoft)
                                .padding(horizontal = 10.dp, vertical = 7.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            Icon(
                                Icons.Outlined.SubdirectoryArrowRight,
                                contentDescription = null,
                                tint = FlomoColors.AccentDeep,
                                modifier = Modifier.size(14.dp),
                            )
                            Spacer(Modifier.width(6.dp))
                            Text(
                                text = target.annotationParent.content.replace("\n", " "),
                                fontSize = 12.sp,
                                color = FlomoColors.AccentDeep,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        }
                    }

                    // Plain-text Markdown input box (per DESIGN.md Section 2.8 & 3.2.3)
                    Box(
                        modifier = Modifier
                            .fillMaxWidth()
                            .heightIn(min = 124.dp, max = 260.dp)
                            .padding(horizontal = 16.dp, vertical = 8.dp),
                    ) {
                        BasicTextField(
                            value = textField,
                            onValueChange = { textField = it },
                            textStyle = TextStyle(
                                fontSize = 15.5.sp,
                                lineHeight = 24.sp,
                                color = FlomoColors.TextPrimary,
                            ),
                            cursorBrush = SolidColor(FlomoColors.Accent),
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = 108.dp)
                                .focusRequester(focusRequester),
                            decorationBox = { inner ->
                                if (textField.text.isEmpty()) {
                                    Text(
                                        text = if (target.annotationParent != null) {
                                            "基于当下视角写下你的新思考..."
                                        } else {
                                            "现在的想法是...（支持 #标签 与 Markdown）"
                                        },
                                        fontSize = 15.5.sp,
                                        lineHeight = 24.sp,
                                        color = FlomoColors.TextMuted,
                                    )
                                }
                                inner()
                            },
                        )
                    }

                    // Staged image thumbnails strip
                    if (allAttachments.isNotEmpty() || stagingImage) {
                        LazyRow(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(horizontal = 16.dp, vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                            verticalAlignment = Alignment.CenterVertically,
                        ) {
                            items(allAttachments, key = { it.id }) { att ->
                                Box(modifier = Modifier.size(64.dp)) {
                                    AttachmentThumbTile(
                                        attachment = att,
                                        repository = repository,
                                        modifier = Modifier
                                            .fillMaxSize()
                                            .clip(RoundedCornerShape(8.dp)),
                                    )
                                    Box(
                                        modifier = Modifier
                                            .align(Alignment.TopEnd)
                                            .padding(3.dp)
                                            .size(18.dp)
                                            .clip(CircleShape)
                                            .background(Color.Black.copy(alpha = 0.6f))
                                            .clickable {
                                                if (newlyStaged.any { it.id == att.id }) {
                                                    newlyStaged.removeAll { it.id == att.id }
                                                    onCancelStaged(att.id)
                                                } else {
                                                    existingAttachments.removeAll { it.id == att.id }
                                                    removedExistingIds.add(att.id)
                                                }
                                            },
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        Icon(
                                            Icons.Outlined.Close,
                                            contentDescription = "移除图片",
                                            tint = Color.White,
                                            modifier = Modifier.size(12.dp),
                                        )
                                    }
                                }
                            }
                            if (stagingImage) {
                                item {
                                    Box(
                                        modifier = Modifier
                                            .size(64.dp)
                                            .clip(RoundedCornerShape(8.dp))
                                            .background(FlomoColors.BgSubtle),
                                        contentAlignment = Alignment.Center,
                                    ) {
                                        CircularProgressIndicator(
                                            modifier = Modifier.size(22.dp),
                                            color = FlomoColors.Accent,
                                            strokeWidth = 2.dp,
                                        )
                                    }
                                }
                            }
                        }
                    }

                    // Live #tag autocomplete strip docked above toolbar
                    if (tagSuggestions.isNotEmpty()) {
                        HorizontalDivider(color = FlomoColors.BorderLight)
                        LazyRow(
                            modifier = Modifier
                                .fillMaxWidth()
                                .background(Color(0xFFFAFBFC))
                                .padding(horizontal = 12.dp, vertical = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(6.dp),
                        ) {
                            items(tagSuggestions) { tagPath ->
                                Box(
                                    modifier = Modifier
                                        .clip(RoundedCornerShape(6.dp))
                                        .background(FlomoColors.AccentSoft)
                                        .clickable { completeTagSuggestion(tagPath) }
                                        .padding(horizontal = 9.dp, vertical = 5.dp),
                                ) {
                                    Text(
                                        text = "#$tagPath",
                                        fontSize = 12.5.sp,
                                        fontWeight = FontWeight.Medium,
                                        color = FlomoColors.AccentDeep,
                                    )
                                }
                            }
                        }
                    }

                    HorizontalDivider(color = FlomoColors.BorderLight)

                    // Single-row scrollable Markdown & Media Toolbar + Emerald Send Button
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Row(
                            modifier = Modifier
                                .weight(1f)
                                .horizontalScroll(rememberScrollState()),
                            verticalAlignment = Alignment.CenterVertically,
                            horizontalArrangement = Arrangement.spacedBy(2.dp),
                        ) {
                            ToolbarIconBtn(Icons.Outlined.Tag, "标签") { insertAtCursor("#") }
                            ToolbarIconBtn(Icons.Outlined.CameraAlt, "拍照") { launchCamera() }
                            ToolbarIconBtn(Icons.Outlined.PhotoLibrary, "相册选图") {
                                galleryLauncher.launch(
                                    PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)
                                )
                            }
                            ToolbarIconBtn(Icons.Outlined.FormatBold, "加粗") { wrapSelection("**") }
                            ToolbarIconBtn(Icons.Outlined.FormatItalic, "斜体") { wrapSelection("*") }
                            ToolbarIconBtn(Icons.Outlined.Highlight, "高亮") { wrapSelection("==") }
                            ToolbarIconBtn(Icons.Outlined.StrikethroughS, "删除线") { wrapSelection("~~") }
                            ToolbarIconBtn(Icons.AutoMirrored.Filled.FormatListBulleted, "无序列表") {
                                insertLinePrefix("- ")
                            }
                            ToolbarIconBtn(Icons.Outlined.FormatListNumbered, "有序列表") {
                                insertLinePrefix("1. ")
                            }
                            ToolbarIconBtn(Icons.Outlined.TableChart, "插入表格模板") {
                                insertAtCursor(TABLE_TEMPLATE)
                            }
                            ToolbarIconBtn(Icons.Outlined.AlternateEmail, "引用历史卡片") {
                                showRefPicker = true
                            }
                        }

                        Spacer(Modifier.width(8.dp))

                        // Iconic Flomo Emerald Send Button
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(10.dp))
                                .background(if (canSend) FlomoColors.Accent else FlomoColors.BgHover)
                                .clickable(enabled = canSend) { handleSend() }
                                .padding(horizontal = 16.dp, vertical = 9.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            if (saving) {
                                CircularProgressIndicator(
                                    modifier = Modifier.size(16.dp),
                                    color = Color.White,
                                    strokeWidth = 2.dp,
                                )
                            } else {
                                Icon(
                                    imageVector = Icons.AutoMirrored.Filled.Send,
                                    contentDescription = "发送",
                                    tint = if (canSend) Color.White else FlomoColors.TextMuted,
                                    modifier = Modifier.size(18.dp),
                                )
                            }
                        }
                    }
                }
            }
        }
    }

    if (showRefPicker) {
        MemoRefPickerDialog(
            repository = repository,
            excludeMemoId = target.editingMemo?.id,
            onPick = { memoId ->
                showRefPicker = false
                insertAtCursor("@memo:$memoId ")
            },
            onDismiss = { showRefPicker = false },
        )
    }
}

@Composable
private fun ToolbarIconBtn(
    icon: ImageVector,
    contentDescription: String,
    onClick: () -> Unit,
) {
    IconButton(
        onClick = onClick,
        modifier = Modifier.size(36.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = contentDescription,
            tint = FlomoColors.TextSecondary,
            modifier = Modifier.size(20.dp),
        )
    }
}

@Composable
private fun MemoRefPickerDialog(
    repository: CoolDogRepository,
    excludeMemoId: String?,
    onPick: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    var query by remember { mutableStateOf("") }
    var results by remember { mutableStateOf<List<FfiMemoDetail>>(emptyList()) }

    LaunchedEffect(query) {
        delay(120)
        results = runCatching {
            repository.listMemos(
                FfiListMemosQuery(
                    view = "all",
                    tags = emptyList(),
                    date = null,
                    dateFrom = null,
                    dateTo = null,
                    hasAttachments = null,
                    isStarred = null,
                    isPinned = null,
                    sort = "created_desc",
                    search = query.trim().ifEmpty { null },
                    limit = 30u,
                    offset = null,
                )
            ).filter { it.id != excludeMemoId }
        }.getOrDefault(emptyList())
    }

    Dialog(onDismissRequest = onDismiss) {
        Surface(
            shape = RoundedCornerShape(14.dp),
            color = FlomoColors.BgCard,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(max = 460.dp),
        ) {
            Column(modifier = Modifier.padding(14.dp)) {
                Text(
                    text = "引用历史卡片",
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = FlomoColors.TextPrimary,
                )
                Spacer(Modifier.height(8.dp))
                OutlinedTextField(
                    value = query,
                    onValueChange = { query = it },
                    placeholder = { Text("搜索卡片关键词...", fontSize = 13.5.sp) },
                    leadingIcon = { Icon(Icons.Outlined.Search, contentDescription = null, modifier = Modifier.size(18.dp)) },
                    singleLine = true,
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )
                Spacer(Modifier.height(8.dp))
                if (results.isEmpty()) {
                    Text(
                        text = "暂无可引用的历史卡片",
                        fontSize = 13.sp,
                        color = FlomoColors.TextMuted,
                        modifier = Modifier.padding(vertical = 20.dp),
                    )
                } else {
                    LazyColumn(
                        verticalArrangement = Arrangement.spacedBy(6.dp),
                        modifier = Modifier.weight(1f, fill = false),
                    ) {
                        items(results, key = { it.id }) { m ->
                            Column(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .clip(RoundedCornerShape(8.dp))
                                    .background(FlomoColors.BgCanvas)
                                    .border(1.dp, FlomoColors.BorderCard, RoundedCornerShape(8.dp))
                                    .clickable { onPick(m.id) }
                                    .padding(horizontal = 10.dp, vertical = 8.dp),
                            ) {
                                Text(
                                    text = TimeFormat.formatDeviceTimestamp(m.createdAt),
                                    fontSize = 11.sp,
                                    color = FlomoColors.TextMuted,
                                )
                                Text(
                                    text = m.content.replace("\n", " ").ifBlank { "(仅图片卡片)" },
                                    fontSize = 13.sp,
                                    color = FlomoColors.TextPrimary,
                                    maxLines = 2,
                                    overflow = TextOverflow.Ellipsis,
                                )
                            }
                        }
                    }
                }
            }
        }
    }
}

private fun createCameraTempFile(context: Context): File {
    val dir = File(context.cacheDir, "camera").apply { mkdirs() }
    return File(dir, "capture_${System.currentTimeMillis()}.jpg")
}
