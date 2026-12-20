package com.cooldog.flomo.ui.components

import android.content.Context
import android.net.Uri
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.FormatListBulleted
import androidx.compose.material.icons.automirrored.filled.Send
import androidx.compose.material.icons.outlined.AlternateEmail
import androidx.compose.material.icons.outlined.CameraAlt
import androidx.compose.material.icons.outlined.Check
import androidx.compose.material.icons.outlined.CheckBox
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.CloseFullscreen
import androidx.compose.material.icons.outlined.Edit
import androidx.compose.material.icons.outlined.FormatBold
import androidx.compose.material.icons.outlined.FormatItalic
import androidx.compose.material.icons.outlined.FormatListNumbered
import androidx.compose.material.icons.outlined.FormatQuote
import androidx.compose.material.icons.outlined.Highlight
import androidx.compose.material.icons.outlined.HorizontalRule
import androidx.compose.material.icons.outlined.KeyboardArrowDown
import androidx.compose.material.icons.outlined.OpenInFull
import androidx.compose.material.icons.outlined.PhotoLibrary
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material.icons.outlined.StrikethroughS
import androidx.compose.material.icons.outlined.SubdirectoryArrowRight
import androidx.compose.material.icons.outlined.TableChart
import androidx.compose.material.icons.outlined.Tag
import androidx.compose.material.icons.outlined.Title
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.saveable.rememberSaveable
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
import androidx.core.content.FileProvider
import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.ui.state.CaptureTarget
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.LocalFlomoColors
import com.cooldog.flomo.ui.theme.safeBottomWithImeWindowInsets
import com.cooldog.flomo.ui.theme.safeHorizontalWindowInsets
import com.cooldog.flomo.ui.theme.safeTopWindowInsets
import com.cooldog.flomo.util.TimeFormat
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import java.io.File
import java.util.concurrent.atomic.AtomicBoolean

private const val TABLE_TEMPLATE =
    "\n| 列1 | 列2 | 列3 |\n| --- | --- | --- |\n|  |  |  |\n"

private val MEMO_SOURCE_OPTIONS = listOf(
    Triple("manual", "手动创建", "来源"),
    Triple("excerpt", "摘录", "摘录"),
    Triple("ai", "AI", "AI"),
    Triple("api", "API", "API"),
)

private fun normalizeMemoSource(raw: String?): String = when (raw?.trim()?.lowercase()) {
    "excerpt" -> "excerpt"
    "ai" -> "ai"
    "api" -> "api"
    else -> "manual"
}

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
    fontScale: Float = 1.0f,
    initialDraft: String,
    initialDraftAttachmentIds: List<String>,
    initialDraftSource: String,
    onSaveDraft: (String) -> Unit,
    onSaveDraftAttachmentIds: (List<String>) -> Unit,
    onSaveDraftSource: (String) -> Unit,
    onLoadEditDraft: (String) -> Pair<String, String>? = { null },
    onSaveEditDraft: (String, String, String) -> Unit = { _, _, _ -> },
    onClearEditDraft: (String) -> Unit = {},
    onStageFromUri: suspend (Uri) -> Result<FfiAttachment>,
    onStageFromFile: suspend (File) -> Result<FfiAttachment>,
    onCancelStaged: (String) -> Unit,
    onSubmitNew: suspend (content: String, annotationOf: String?, attachmentIds: List<String>, source: String) -> Result<FfiMemoDetail>,
    onSubmitEdit: suspend (id: String, content: String, addIds: List<String>, removeIds: List<String>, source: String) -> Result<FfiMemoDetail>,
    onDismiss: () -> Unit,
    onToast: (String) -> Unit,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val focusRequester = remember { FocusRequester() }
    val editingMemo = target.editingMemo
    val isPlainNewCapture = editingMemo == null && target.annotationParent == null
    val isDisposed = remember { AtomicBoolean(false) }
    val isSubmitted = remember { AtomicBoolean(false) }

    val restoredEditDraft = remember(target) {
        if (editingMemo == null) null
        else onLoadEditDraft(editingMemo.id)?.takeIf { (draftText, draftSrc) ->
            draftText != editingMemo.content ||
                normalizeMemoSource(draftSrc) != normalizeMemoSource(editingMemo.source)
        }
    }
    var showingRestoredEditBanner by remember(target) { mutableStateOf(restoredEditDraft != null) }

    val initialText = remember(target) {
        when {
            editingMemo != null -> restoredEditDraft?.first ?: editingMemo.content
            target.annotationParent != null -> ""
            initialDraft.isNotBlank() || initialDraftAttachmentIds.isNotEmpty() -> initialDraft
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

    var fullscreen by remember(target) {
        mutableStateOf(target.initialFullscreen || (editingMemo != null && isLongMemoContent(initialText)))
    }
    var previewMode by remember(target) { mutableStateOf(false) }

    val existingAttachments = remember(target) {
        mutableStateListOf<FfiAttachment>().apply {
            editingMemo?.attachments?.let { addAll(it) }
        }
    }
    val removedExistingIds = remember(target) { mutableStateListOf<String>() }
    val newlyStaged = remember(target) { mutableStateListOf<FfiAttachment>() }

    var memoSource by remember(target) {
        mutableStateOf(
            when {
                editingMemo != null -> normalizeMemoSource(restoredEditDraft?.second ?: editingMemo.source)
                isPlainNewCapture -> normalizeMemoSource(initialDraftSource)
                else -> "manual"
            }
        )
    }
    var sourceMenuExpanded by remember { mutableStateOf(false) }

    var stagingImage by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var tagSuggestions by remember { mutableStateOf<List<String>>(emptyList()) }
    var showRefPicker by remember { mutableStateOf(false) }
    var confirmDiscard by remember { mutableStateOf(false) }
    var pendingCameraPath by rememberSaveable { mutableStateOf<String?>(null) }

    val latestText by rememberUpdatedState(textField.text)
    val latestSource by rememberUpdatedState(memoSource)
    val latestOnSaveDraft by rememberUpdatedState(onSaveDraft)
    val latestOnSaveDraftAttachmentIds by rememberUpdatedState(onSaveDraftAttachmentIds)
    val latestOnSaveDraftSource by rememberUpdatedState(onSaveDraftSource)
    val latestOnSaveEditDraft by rememberUpdatedState(onSaveEditDraft)
    val latestOnClearEditDraft by rememberUpdatedState(onClearEditDraft)

    val charCount = remember(textField.text) { countMemoChars(textField.text) }

    // Restore any staged attachments saved in the draft for plain new capture.
    LaunchedEffect(target, isPlainNewCapture) {
        if (isPlainNewCapture && initialDraftAttachmentIds.isNotEmpty()) {
            val restored = runCatching {
                repository.getStagedAttachments(initialDraftAttachmentIds)
            }.getOrDefault(emptyList())
            if (!isDisposed.get()) {
                val existingIds = newlyStaged.map { it.id }.toHashSet()
                restored.filterNot { it.id in existingIds }.forEach { newlyStaged.add(it) }
                if (restored.size != initialDraftAttachmentIds.size) {
                    latestOnSaveDraftAttachmentIds(newlyStaged.map { it.id })
                }
            }
        }
    }

    // Persist draft automatically for plain new capture AND existing memo edits so long text is never lost.
    LaunchedEffect(textField.text, memoSource, isPlainNewCapture, editingMemo?.id) {
        if (isPlainNewCapture) {
            delay(150)
            if (!isSubmitted.get()) {
                latestOnSaveDraft(textField.text)
            }
        } else if (editingMemo != null) {
            delay(200)
            if (!isSubmitted.get()) {
                val dirtyEdit = textField.text != editingMemo.content ||
                    memoSource != normalizeMemoSource(editingMemo.source)
                if (dirtyEdit) {
                    latestOnSaveEditDraft(editingMemo.id, textField.text, memoSource)
                } else {
                    latestOnClearEditDraft(editingMemo.id)
                }
            }
        }
    }

    DisposableEffect(isPlainNewCapture, editingMemo?.id) {
        onDispose {
            isDisposed.set(true)
            if (isPlainNewCapture && !isSubmitted.get()) {
                latestOnSaveDraft(latestText)
                latestOnSaveDraftAttachmentIds(newlyStaged.map { it.id })
                latestOnSaveDraftSource(latestSource)
            }
        }
    }

    fun persistDraftNow() {
        if (isPlainNewCapture) {
            onSaveDraft(textField.text)
            onSaveDraftAttachmentIds(newlyStaged.map { it.id })
            onSaveDraftSource(memoSource)
        }
    }

    fun clearDraftAndAttachments() {
        newlyStaged.forEach { onCancelStaged(it.id) }
        newlyStaged.clear()
        textField = TextFieldValue("")
        memoSource = "manual"
        if (isPlainNewCapture) {
            onSaveDraft("")
            onSaveDraftAttachmentIds(emptyList())
            onSaveDraftSource("manual")
        }
    }

    fun cleanupAndClose(clearDraft: Boolean = false, keepEditDraft: Boolean = false) {
        isDisposed.set(true)
        if (!isPlainNewCapture || clearDraft) {
            newlyStaged.forEach { onCancelStaged(it.id) }
            newlyStaged.clear()
        }
        if (clearDraft && isPlainNewCapture) {
            isSubmitted.set(true)
            onSaveDraft("")
            onSaveDraftAttachmentIds(emptyList())
            onSaveDraftSource("manual")
        }
        if (editingMemo != null) {
            if (keepEditDraft) {
                onSaveEditDraft(editingMemo.id, textField.text, memoSource)
            } else {
                onClearEditDraft(editingMemo.id)
            }
        }
        onDismiss()
    }

    fun requestDismiss() {
        if (isPlainNewCapture) {
            persistDraftNow()
            if (textField.text.isNotBlank() || newlyStaged.isNotEmpty()) {
                onToast("草稿已自动保存")
            }
            cleanupAndClose(clearDraft = false)
            return
        }
        val hasDirtyChanges = when {
            target.editingMemo != null ->
                textField.text != target.editingMemo.content ||
                    memoSource != normalizeMemoSource(target.editingMemo.source) ||
                    newlyStaged.isNotEmpty() ||
                    removedExistingIds.isNotEmpty()
            target.annotationParent != null ->
                textField.text.isNotBlank() || newlyStaged.isNotEmpty()
            else -> false
        }
        if (hasDirtyChanges) {
            confirmDiscard = true
        } else {
            cleanupAndClose(clearDraft = false)
        }
    }

    BackHandler(enabled = !showRefPicker && !confirmDiscard) {
        requestDismiss()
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
                    .onSuccess { att ->
                        if (isDisposed.get()) {
                            onCancelStaged(att.id)
                        } else {
                            newlyStaged.add(att)
                            persistDraftNow()
                        }
                    }
                    .onFailure { failed++ }
            }
            stagingImage = false
            if (failed > 0 && !isDisposed.get()) onToast("$failed 张图片处理失败")
        }
    }

    // Native Camera launcher (FileProvider, no storage permission needed)
    val cameraLauncher = rememberLauncherForActivityResult(
        contract = ActivityResultContracts.TakePicture(),
    ) { success ->
        val path = pendingCameraPath
        pendingCameraPath = null
        val file = path?.let { File(it) }
        if (success && file != null && file.exists()) {
            scope.launch {
                stagingImage = true
                onStageFromFile(file)
                    .onSuccess { att ->
                        if (isDisposed.get()) {
                            onCancelStaged(att.id)
                        } else {
                            newlyStaged.add(att)
                            persistDraftNow()
                        }
                    }
                    .onFailure { err ->
                        if (!isDisposed.get()) onToast("拍照处理失败：${err.message}")
                    }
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
            pendingCameraPath = file.absolutePath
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
                    memoSource,
                )
            } else {
                onSubmitNew(
                    content,
                    target.annotationParent?.id,
                    newlyStaged.map { it.id },
                    memoSource,
                )
            }
            saving = false
            res.onSuccess {
                isSubmitted.set(true)
                isDisposed.set(true)
                newlyStaged.clear()
                if (isPlainNewCapture) {
                    onSaveDraft("")
                    onSaveDraftAttachmentIds(emptyList())
                    onSaveDraftSource("manual")
                } else if (editingMemo != null) {
                    onClearEditDraft(editingMemo.id)
                }
                onDismiss()
            }.onFailure { err ->
                onToast("保存失败：${err.message ?: err}")
            }
        }
    }

    // Sibling scrim + sheet inside the main Window: clicks inside the sheet never leak to the scrim,
    // and global SnackbarHost remains visible above the overlay.
    Box(
        modifier = Modifier.fillMaxSize(),
        contentAlignment = Alignment.BottomCenter,
    ) {
        Box(
            modifier = Modifier
                .fillMaxSize()
                .background(Color.Black.copy(alpha = 0.35f))
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = { requestDismiss() },
                ),
        )

        val safeTopInsets = safeTopWindowInsets()
        val safeHorizontalInsets = safeHorizontalWindowInsets()
        val safeBottomImeInsets = safeBottomWithImeWindowInsets()

        Surface(
            modifier = Modifier
                .then(
                    if (fullscreen) {
                        Modifier.fillMaxSize()
                    } else {
                        Modifier
                            .fillMaxWidth()
                            .windowInsetsPadding(safeTopInsets)
                            .padding(top = 12.dp)
                            .windowInsetsPadding(safeHorizontalInsets)
                    }
                )
                .clickable(
                    interactionSource = remember { MutableInteractionSource() },
                    indication = null,
                    onClick = {},
                ),
            shape = if (fullscreen) RoundedCornerShape(0.dp) else RoundedCornerShape(topStart = 18.dp, topEnd = 18.dp),
            color = FlomoColors.BgCard,
            shadowElevation = if (fullscreen) 0.dp else 8.dp,
        ) {
            Column(
                modifier = if (fullscreen) {
                    Modifier
                        .fillMaxSize()
                        .windowInsetsPadding(safeTopInsets)
                        .windowInsetsPadding(safeHorizontalInsets)
                        .windowInsetsPadding(safeBottomImeInsets)
                } else {
                    Modifier
                        .fillMaxWidth()
                        .windowInsetsPadding(safeBottomImeInsets)
                },
            ) {
                // Header bar
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 16.dp, end = 8.dp, top = 10.dp, bottom = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    val headerText = when {
                        editingMemo != null -> if (fullscreen) "专注编辑" else "编辑卡片"
                        target.annotationParent != null -> "添加批注"
                        fullscreen -> "专注写作"
                        else -> "快速记录"
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Text(
                            text = headerText,
                            fontSize = 13.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = FlomoColors.TextSecondary,
                        )
                        val curSourceMeta = MEMO_SOURCE_OPTIONS.firstOrNull { it.first == memoSource }
                            ?: MEMO_SOURCE_OPTIONS.first()
                        val isCustomSource = memoSource != "manual"
                        Box {
                            Row(
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .background(if (isCustomSource) FlomoColors.AccentSoft else FlomoColors.BgCanvas)
                                    .border(
                                        1.dp,
                                        if (isCustomSource) FlomoColors.AccentSoftBorder else FlomoColors.BorderLight,
                                        RoundedCornerShape(6.dp),
                                    )
                                    .clickable { sourceMenuExpanded = true }
                                    .padding(horizontal = 7.dp, vertical = 3.dp),
                                verticalAlignment = Alignment.CenterVertically,
                                horizontalArrangement = Arrangement.spacedBy(3.dp),
                            ) {
                                Icon(
                                    imageVector = Icons.Outlined.FormatQuote,
                                    contentDescription = "笔记来源",
                                    tint = if (isCustomSource) FlomoColors.AccentDeep else FlomoColors.TextMuted,
                                    modifier = Modifier.size(13.dp),
                                )
                                Text(
                                    text = curSourceMeta.third,
                                    fontSize = 11.5.sp,
                                    fontWeight = if (isCustomSource) FontWeight.SemiBold else FontWeight.Normal,
                                    color = if (isCustomSource) FlomoColors.AccentDeep else FlomoColors.TextSecondary,
                                )
                                Icon(
                                    imageVector = Icons.Outlined.KeyboardArrowDown,
                                    contentDescription = null,
                                    tint = if (isCustomSource) FlomoColors.AccentDeep else FlomoColors.TextMuted,
                                    modifier = Modifier.size(13.dp),
                                )
                            }
                            DropdownMenu(
                                expanded = sourceMenuExpanded,
                                onDismissRequest = { sourceMenuExpanded = false },
                                containerColor = FlomoColors.BgCard,
                            ) {
                                MEMO_SOURCE_OPTIONS.forEach { (key, label, _) ->
                                    val selected = memoSource == key
                                    DropdownMenuItem(
                                        text = {
                                            Text(
                                                text = label,
                                                fontSize = 13.5.sp,
                                                fontWeight = if (selected) FontWeight.SemiBold else FontWeight.Normal,
                                                color = if (selected) FlomoColors.AccentDeep else FlomoColors.TextPrimary,
                                            )
                                        },
                                        trailingIcon = if (selected) {
                                            {
                                                Icon(
                                                    imageVector = Icons.Outlined.Check,
                                                    contentDescription = null,
                                                    tint = FlomoColors.AccentDeep,
                                                    modifier = Modifier.size(16.dp),
                                                )
                                            }
                                        } else {
                                            null
                                        },
                                        onClick = {
                                            memoSource = key
                                            sourceMenuExpanded = false
                                            if (isPlainNewCapture) {
                                                onSaveDraftSource(key)
                                            }
                                        },
                                    )
                                }
                            }
                        }
                    }
                    Row(
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.spacedBy(2.dp),
                    ) {
                        if (charCount > 0 && (fullscreen || charCount >= 120)) {
                            Text(
                                text = "$charCount 字",
                                fontSize = 11.5.sp,
                                color = FlomoColors.TextMuted,
                                modifier = Modifier.padding(end = 4.dp),
                            )
                        }
                        if (isPlainNewCapture && (textField.text.isNotBlank() || newlyStaged.isNotEmpty())) {
                            Text(
                                text = "清空",
                                fontSize = 12.sp,
                                color = FlomoColors.TextMuted,
                                modifier = Modifier
                                    .clip(RoundedCornerShape(6.dp))
                                    .clickable {
                                        clearDraftAndAttachments()
                                        onToast("草稿已清空")
                                    }
                                    .padding(horizontal = 6.dp, vertical = 4.dp),
                            )
                        }
                        IconButton(
                            onClick = { previewMode = !previewMode },
                            modifier = Modifier.size(30.dp),
                        ) {
                            Icon(
                                imageVector = if (previewMode) Icons.Outlined.Edit else Icons.Outlined.Visibility,
                                contentDescription = if (previewMode) "切回编辑" else "预览排版",
                                tint = if (previewMode) FlomoColors.AccentDeep else FlomoColors.TextMuted,
                                modifier = Modifier.size(18.dp),
                            )
                        }
                        IconButton(
                            onClick = { fullscreen = !fullscreen },
                            modifier = Modifier.size(30.dp),
                        ) {
                            Icon(
                                imageVector = if (fullscreen) Icons.Outlined.CloseFullscreen else Icons.Outlined.OpenInFull,
                                contentDescription = if (fullscreen) "退出全屏" else "全屏专注",
                                tint = if (fullscreen) FlomoColors.AccentDeep else FlomoColors.TextMuted,
                                modifier = Modifier.size(17.dp),
                            )
                        }
                        IconButton(
                            onClick = { requestDismiss() },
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
                }

                // Restored edit draft banner
                if (showingRestoredEditBanner && editingMemo != null) {
                    Row(
                        modifier = Modifier
                            .fillMaxWidth()
                            .padding(horizontal = 16.dp, vertical = 4.dp)
                            .clip(RoundedCornerShape(8.dp))
                            .background(FlomoColors.HighlightBg.copy(alpha = 0.45f))
                            .padding(horizontal = 10.dp, vertical = 6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                        horizontalArrangement = Arrangement.SpaceBetween,
                    ) {
                        Text(
                            text = "已恢复上次未保存的草稿",
                            fontSize = 12.sp,
                            color = FlomoColors.TextPrimary,
                        )
                        Text(
                            text = "还原",
                            fontSize = 12.sp,
                            fontWeight = FontWeight.SemiBold,
                            color = FlomoColors.AccentDeep,
                            modifier = Modifier
                                .clip(RoundedCornerShape(5.dp))
                                .clickable {
                                    textField = TextFieldValue(
                                        text = editingMemo.content,
                                        selection = TextRange(editingMemo.content.length),
                                    )
                                    memoSource = normalizeMemoSource(editingMemo.source)
                                    onClearEditDraft(editingMemo.id)
                                    showingRestoredEditBanner = false
                                    onToast("已还原为已保存版本")
                                }
                                .padding(horizontal = 6.dp, vertical = 2.dp),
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

                // Plain-text Markdown input box OR live rendered preview
                val editorAreaModifier = if (fullscreen) {
                    Modifier
                        .fillMaxWidth()
                        .weight(1f)
                        .padding(horizontal = 18.dp, vertical = 10.dp)
                } else {
                    Modifier
                        .fillMaxWidth()
                        .weight(1f, fill = false)
                        .heightIn(min = 96.dp, max = 260.dp)
                        .padding(horizontal = 16.dp, vertical = 8.dp)
                }

                if (previewMode) {
                    Box(
                        modifier = editorAreaModifier.verticalScroll(rememberScrollState()),
                    ) {
                        if (textField.text.isBlank()) {
                            Text(
                                text = "暂无可预览的内容",
                                fontSize = 14.5.sp,
                                color = FlomoColors.TextMuted,
                            )
                        } else {
                            MarkdownMemoContent(
                                content = textField.text,
                                references = editingMemo?.references ?: emptyList(),
                                fontScale = fontScale,
                                onTagClick = {},
                                onMemoRefClick = {},
                                onUrlClick = {},
                            )
                        }
                    }
                } else {
                    val palette = LocalFlomoColors.current
                    val editorFontSizeSp = 15.5f * fontScale
                    val markdownVisualTransformation = remember(palette, editorFontSizeSp) {
                        MarkdownEditorVisualTransformation(
                            palette = palette,
                            baseFontSizeSp = editorFontSizeSp,
                        )
                    }
                    Box(
                        modifier = editorAreaModifier.verticalScroll(rememberScrollState()),
                    ) {
                        BasicTextField(
                            value = textField,
                            onValueChange = { textField = it },
                            textStyle = TextStyle(
                                fontSize = editorFontSizeSp.sp,
                                lineHeight = (24f * fontScale).sp,
                                color = FlomoColors.TextPrimary,
                            ),
                            visualTransformation = markdownVisualTransformation,
                            cursorBrush = SolidColor(FlomoColors.Accent),
                            modifier = Modifier
                                .fillMaxWidth()
                                .heightIn(min = if (fullscreen) 240.dp else 108.dp)
                                .focusRequester(focusRequester),
                            decorationBox = { inner ->
                                if (textField.text.isEmpty()) {
                                    Text(
                                        text = if (target.annotationParent != null) {
                                            "基于当下视角写下你的新思考..."
                                        } else {
                                            "现在的想法是...（支持 #标签、## 标题、> 引用、- [ ] 任务）"
                                        },
                                        fontSize = (15.5f * fontScale).sp,
                                        lineHeight = (24f * fontScale).sp,
                                        color = FlomoColors.TextMuted,
                                    )
                                }
                                inner()
                            },
                        )
                    }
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
                                                persistDraftNow()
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
                            .background(FlomoColors.BgCanvas)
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
                        ToolbarIconBtn(Icons.Outlined.Title, "标题 (## )") {
                            insertLinePrefix("## ")
                        }
                        ToolbarIconBtn(Icons.Outlined.FormatQuote, "引用块 (> )") {
                            insertLinePrefix("> ")
                        }
                        ToolbarIconBtn(Icons.Outlined.CheckBox, "任务清单 (- [ ] )") {
                            insertLinePrefix("- [ ] ")
                        }
                        ToolbarIconBtn(Icons.Outlined.HorizontalRule, "分割线 (---)") {
                            insertAtCursor("\n---\n")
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

    if (confirmDiscard) {
        AlertDialog(
            onDismissRequest = { confirmDiscard = false },
            containerColor = FlomoColors.BgCard,
            title = { Text(if (editingMemo != null) "有未保存的修改" else "放弃未保存的内容？") },
            text = {
                Text(
                    when {
                        editingMemo != null ->
                            "你可以保留文字草稿（下次编辑该卡片时自动恢复），或放弃本次全部修改。"
                        newlyStaged.isNotEmpty() ->
                            "关闭后将放弃本次编辑及已选择的 ${newlyStaged.size} 张图片附件。"
                        else ->
                            "关闭后将放弃本次未保存的修改。"
                    }
                )
            },
            confirmButton = {
                Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (editingMemo != null) {
                        TextButton(
                            onClick = {
                                confirmDiscard = false
                                onToast("已保留修改草稿")
                                cleanupAndClose(clearDraft = false, keepEditDraft = true)
                            },
                        ) {
                            Text("保留草稿", color = FlomoColors.AccentDeep, fontWeight = FontWeight.SemiBold)
                        }
                    }
                    TextButton(
                        onClick = {
                            confirmDiscard = false
                            cleanupAndClose(clearDraft = false, keepEditDraft = false)
                        },
                    ) {
                        Text("放弃修改", color = FlomoColors.Danger, fontWeight = FontWeight.SemiBold)
                    }
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmDiscard = false }) { Text("继续编辑") }
            },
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
