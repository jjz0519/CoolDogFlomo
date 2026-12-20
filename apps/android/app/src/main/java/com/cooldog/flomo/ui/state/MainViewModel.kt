package com.cooldog.flomo.ui.state

import android.app.Application
import android.net.Uri
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import com.cooldog.flomo.CoolDogApp
import com.cooldog.flomo.data.SyncSettingsConfig
import com.cooldog.flomo.data.SyncUiStatus
import com.cooldog.flomo.ui.theme.ThemeMode
import com.cooldog.flomo.util.TimeFormat
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiCalendarStatsBundle
import uniffi.core_uniffi.FfiDailyReviewResult
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiMonthStats
import uniffi.core_uniffi.FfiOverviewStats
import uniffi.core_uniffi.FfiReviewRule
import uniffi.core_uniffi.FfiTagNode
import uniffi.core_uniffi.FfiWalkCandidate
import java.io.File

enum class NavView {
    ALL,
    PINNED_STARRED,
    DAILY_REVIEW,
    RANDOM_WALK,
    TRASH,
}

data class CaptureTarget(
    val editingMemo: FfiMemoDetail? = null,
    val annotationParent: FfiMemoDetail? = null,
    val initialTagPrefix: String? = null,
    val initialFullscreen: Boolean = false,
)

data class MainUiState(
    val activeView: NavView = NavView.ALL,
    val selectedTags: List<String> = emptyList(),
    val selectedDate: String? = null,
    val dateFrom: String? = null,
    val dateTo: String? = null,
    val filterHasAttachments: Boolean = false,
    val filterStarred: Boolean = false,
    val sortOrder: String = "created_desc",
    val searchQuery: String = "",
    val memos: List<FfiMemoDetail> = emptyList(),
    val hasMoreMemos: Boolean = false,
    val isLoadingMore: Boolean = false,
    val focusedMemoId: String? = null,
    val focusRequestNonce: Long = 0L,
    val stats: FfiOverviewStats = FfiOverviewStats(0u, 0u, 0u, 0u),
    val monthHeatmap: FfiMonthStats? = null,
    val currentMonthYear: Int? = null,
    val currentMonthNum: UInt? = null,
    val viewingYear: Int? = null,
    val viewingMonth: UInt? = null,
    val tagTree: List<FfiTagNode> = emptyList(),
    val dailyReview: FfiDailyReviewResult? = null,
    val reviewRule: FfiReviewRule = FfiReviewRule(6u, "all", emptyList(), emptyList()),
    val walkTrail: List<FfiMemoDetail> = emptyList(),
    val walkCandidates: List<FfiWalkCandidate> = emptyList(),
    val walkCandidatesLoading: Boolean = false,
    val walkUsedSemantic: Boolean = false,
    val walkFinished: Boolean = false,
    val walkExhausted: Boolean = false,
    val walkLoading: Boolean = false,
    val calendarStats: FfiCalendarStatsBundle? = null,
    val calendarStatsLoading: Boolean = false,
    val calendarStatsError: String? = null,
    val syncStatus: SyncUiStatus = SyncUiStatus(),
    val syncConfig: SyncSettingsConfig = SyncSettingsConfig(false, "", "Android", false),
    val memoFontScale: Float = 1.0f,
    val themeMode: ThemeMode = ThemeMode.SYSTEM,
    val launchToCapture: Boolean = false,
    val isLoading: Boolean = true,
    val isRefreshing: Boolean = false,
    val dataRevision: Long = 0L,
) {
    val isCurrentMonth: Boolean
        get() = viewingYear == null ||
            (viewingYear == currentMonthYear && viewingMonth == currentMonthNum)

    val hasActiveFilters: Boolean
        get() = selectedTags.isNotEmpty() ||
            selectedDate != null ||
            dateFrom != null ||
            dateTo != null ||
            filterHasAttachments ||
            filterStarred ||
            searchQuery.isNotBlank()
}

class MainViewModel(application: Application) : AndroidViewModel(application) {
    private val app = application as CoolDogApp
    val repository = app.repository
    val prefs = app.prefs
    val syncCoordinator = app.syncCoordinator

    private var refreshJob: Job? = null
    private var loadMoreJob: Job? = null
    private var heatmapNavJob: Job? = null
    private var walkCandidatesJob: Job? = null

    // Cards already suggested at the current walk station: "换一批" excludes all of them, so
    // repeated presses keep surfacing new cards instead of alternating between two batches.
    private var walkShownStationId: String? = null
    private val walkShownAtStation = mutableSetOf<String>()

    private val _uiState = MutableStateFlow(
        MainUiState(
            syncStatus = syncCoordinator.status.value,
            syncConfig = prefs.getSyncConfig(),
            memoFontScale = prefs.memoFontScale,
            themeMode = ThemeMode.fromKey(prefs.themeMode),
            launchToCapture = prefs.launchToCapture,
        )
    )
    val uiState: StateFlow<MainUiState> = _uiState.asStateFlow()

    private val _toastEvents = MutableSharedFlow<String>(extraBufferCapacity = 8)
    val toastEvents: SharedFlow<String> = _toastEvents.asSharedFlow()

    init {
        viewModelScope.launch {
            syncCoordinator.status.collect { snap ->
                _uiState.update { it.copy(syncStatus = snap, syncConfig = prefs.getSyncConfig()) }
            }
        }
        viewModelScope.launch {
            syncCoordinator.remoteChanges.collect {
                bumpDataRevision()
                refreshAll()
            }
        }
        refreshAll()
    }

    fun showToast(message: String) {
        _toastEvents.tryEmit(message)
    }

    private fun bumpDataRevision() {
        _uiState.update { it.copy(dataRevision = it.dataRevision + 1L) }
    }

    fun loadCaptureDraft(): String = prefs.captureDraft

    fun loadEditDraft(memoId: String): Pair<String, String>? = prefs.loadEditDraft(memoId)

    fun saveEditDraft(memoId: String, content: String, source: String) {
        prefs.saveEditDraft(memoId, content, source)
    }

    fun clearEditDraft(memoId: String) {
        prefs.clearEditDraft(memoId)
    }

    fun saveCaptureDraft(text: String) {
        prefs.captureDraft = text
    }

    fun loadCaptureDraftAttachmentIds(): List<String> = prefs.captureDraftAttachmentIds

    fun saveCaptureDraftAttachmentIds(ids: List<String>) {
        prefs.captureDraftAttachmentIds = ids
    }

    fun loadCaptureDraftSource(): String = prefs.captureDraftSource

    fun saveCaptureDraftSource(source: String) {
        prefs.captureDraftSource = source
    }

    fun clearCaptureDraft() {
        prefs.captureDraft = ""
        prefs.captureDraftAttachmentIds = emptyList()
        prefs.captureDraftSource = "manual"
    }

    fun refreshAll(showPullRefresh: Boolean = false) {
        loadMoreJob?.cancel()
        loadMoreJob = null
        refreshJob?.cancel()
        refreshJob = viewModelScope.launch {
            if (showPullRefresh) {
                _uiState.update { it.copy(isRefreshing = true) }
            }
            try {
                val cur = _uiState.value
                val (stats, tagTree, rule, currentHeatmap, displayHeatmap, memosPage, review) = coroutineScope {
                    val statsDef = async { repository.getOverviewStats() }
                    val tagTreeDef = async { repository.getTagTree() }
                    val ruleDef = async { repository.getReviewRule() }
                    val currentHeatmapDef = async { repository.getCurrentMonthHeatmap() }
                    val displayHeatmapDef = if (cur.viewingYear != null && cur.viewingMonth != null) {
                        async { repository.getMonthHeatmap(cur.viewingYear, cur.viewingMonth) }
                    } else {
                        null
                    }
                    val memosDef = when (cur.activeView) {
                        NavView.DAILY_REVIEW, NavView.RANDOM_WALK -> null
                        else -> async { repository.listMemos(buildCurrentQuery(cur, limit = PAGE_SIZE + 1u, offset = 0u)) }
                    }
                    val reviewDef = if (cur.activeView == NavView.DAILY_REVIEW) {
                        async { repository.getDailyReview() }
                    } else {
                        null
                    }
                    val curHm = currentHeatmapDef.await()
                    RefreshBundle(
                        stats = statsDef.await(),
                        tagTree = tagTreeDef.await(),
                        rule = ruleDef.await(),
                        currentHeatmap = curHm,
                        displayHeatmap = displayHeatmapDef?.await() ?: curHm,
                        memosPage = memosDef?.await(),
                        review = reviewDef?.await(),
                    )
                }

                val hasMore = if (memosPage != null) memosPage.size > PAGE_SIZE.toInt() else _uiState.value.hasMoreMemos
                val trimmedMemos = if (memosPage != null) memosPage.take(PAGE_SIZE.toInt()) else _uiState.value.memos

                _uiState.update { latest ->
                    latest.copy(
                        stats = stats,
                        tagTree = tagTree,
                        reviewRule = rule,
                        currentMonthYear = currentHeatmap.year,
                        currentMonthNum = currentHeatmap.month,
                        monthHeatmap = displayHeatmap,
                        memos = trimmedMemos,
                        hasMoreMemos = hasMore,
                        isLoadingMore = false,
                        dailyReview = review ?: latest.dailyReview,
                        syncConfig = prefs.getSyncConfig(),
                        isLoading = false,
                        isRefreshing = false,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _uiState.update { it.copy(isLoading = false, isRefreshing = false, isLoadingMore = false) }
                showToast("加载失败：${e.message ?: e}")
            }
        }
    }

    fun loadMoreMemos() {
        val cur = _uiState.value
        if (cur.isLoading || cur.isLoadingMore || !cur.hasMoreMemos) return
        if (cur.activeView == NavView.DAILY_REVIEW || cur.activeView == NavView.RANDOM_WALK) return

        val offset = cur.memos.size.toUInt()
        _uiState.update { it.copy(isLoadingMore = true) }
        loadMoreJob?.cancel()
        loadMoreJob = viewModelScope.launch {
            try {
                val page = repository.listMemos(buildCurrentQuery(cur, limit = PAGE_SIZE + 1u, offset = offset))
                val hasMore = page.size > PAGE_SIZE.toInt()
                val nextChunk = page.take(PAGE_SIZE.toInt())
                _uiState.update { latest ->
                    val existingIds = latest.memos.asSequence().map { it.id }.toHashSet()
                    val merged = latest.memos + nextChunk.filterNot { it.id in existingIds }
                    latest.copy(
                        memos = merged,
                        hasMoreMemos = hasMore,
                        isLoadingMore = false,
                    )
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: Exception) {
                _uiState.update { it.copy(isLoadingMore = false) }
                showToast("加载更多失败：${e.message ?: e}")
            }
        }
    }

    fun pullToRefresh() {
        viewModelScope.launch {
            _uiState.update { it.copy(isRefreshing = true) }
            val cfg = prefs.getSyncConfig()
            var triggeredRemoteRefresh = false
            if (cfg.isReady) {
                val res = syncCoordinator.syncNow()
                res.onSuccess { report ->
                    if (report.hasRemoteChanges) {
                        triggeredRemoteRefresh = true
                    }
                    if (report.pushedMutations > 0uL || report.pulledMemos > 0uL || report.uploadedAttachments > 0uL) {
                        showToast("同步完成：推送 ${report.pushedMutations}，拉取 ${report.pulledMemos} 条")
                    }
                }.onFailure { err ->
                    showToast("同步失败：${err.message ?: err}")
                }
            }
            if (!triggeredRemoteRefresh) {
                refreshAll(showPullRefresh = false)
            }
        }
    }

    private fun buildCurrentQuery(
        state: MainUiState,
        limit: UInt = PAGE_SIZE,
        offset: UInt? = null,
    ): FfiListMemosQuery {
        val viewStr = when (state.activeView) {
            NavView.PINNED_STARRED -> "pinned_starred"
            NavView.TRASH -> "trash"
            else -> "all"
        }
        return FfiListMemosQuery(
            view = viewStr,
            tags = state.selectedTags,
            date = state.selectedDate,
            dateFrom = state.dateFrom,
            dateTo = state.dateTo,
            hasAttachments = if (state.filterHasAttachments) true else null,
            isStarred = if (state.filterStarred) true else null,
            isPinned = null,
            sort = state.sortOrder,
            search = state.searchQuery.trim().ifEmpty { null },
            limit = limit,
            offset = offset,
        )
    }

    fun selectView(view: NavView) {
        _uiState.update {
            it.copy(
                activeView = view,
                selectedTags = emptyList(),
                selectedDate = null,
                dateFrom = null,
                dateTo = null,
                filterHasAttachments = false,
                filterStarred = false,
                searchQuery = "",
                focusedMemoId = null,
            )
        }
        refreshAll()
    }

    fun selectTag(path: String, multi: Boolean = false) {
        _uiState.update { st ->
            val nextTags = if (multi) {
                if (path in st.selectedTags) st.selectedTags - path else st.selectedTags + path
            } else {
                if (st.selectedTags == listOf(path) && st.activeView == NavView.ALL) emptyList()
                else listOf(path)
            }
            st.copy(
                activeView = NavView.ALL,
                selectedTags = nextTags,
                focusedMemoId = null,
            )
        }
        refreshAll()
    }

    fun removeTagFilter(path: String) {
        _uiState.update { it.copy(selectedTags = it.selectedTags - path) }
        refreshAll()
    }

    fun selectDate(date: String?) {
        _uiState.update {
            it.copy(
                activeView = NavView.ALL,
                selectedDate = date,
                dateFrom = null,
                dateTo = null,
                focusedMemoId = null,
            )
        }
        refreshAll()
    }

    fun clearDateRange() {
        _uiState.update { it.copy(dateFrom = null, dateTo = null) }
        refreshAll()
    }

    fun clearStarredFilter() {
        _uiState.update { it.copy(filterStarred = false) }
        refreshAll()
    }

    fun clearHasAttachmentsFilter() {
        _uiState.update { it.copy(filterHasAttachments = false) }
        refreshAll()
    }

    fun clearSearchQuery() {
        _uiState.update { it.copy(searchQuery = "") }
        refreshAll()
    }

    fun applySearchFilters(
        query: String,
        tags: List<String>,
        dateFrom: String?,
        dateTo: String?,
        hasAttachments: Boolean,
        starredOnly: Boolean,
        sortOrder: String,
    ) {
        _uiState.update {
            it.copy(
                activeView = NavView.ALL,
                searchQuery = query,
                selectedTags = tags,
                selectedDate = null,
                dateFrom = dateFrom?.trim()?.ifEmpty { null },
                dateTo = dateTo?.trim()?.ifEmpty { null },
                filterHasAttachments = hasAttachments,
                filterStarred = starredOnly,
                sortOrder = sortOrder,
                focusedMemoId = null,
            )
        }
        refreshAll()
    }

    fun updateSortOrder(sort: String) {
        _uiState.update { it.copy(sortOrder = sort) }
        refreshAll()
    }

    fun clearAllFilters() {
        _uiState.update {
            it.copy(
                activeView = NavView.ALL,
                selectedTags = emptyList(),
                selectedDate = null,
                dateFrom = null,
                dateTo = null,
                filterHasAttachments = false,
                filterStarred = false,
                searchQuery = "",
                focusedMemoId = null,
            )
        }
        refreshAll()
    }

    /**
     * Fetch a target memo for instant in-place reading in [MemoDetailOverlay] (O(1) lookup,
     * preserving the user's current view, active filters, and scroll position).
     */
    suspend fun fetchMemoForReader(memoId: String): FfiMemoDetail? {
        val target = runCatching { repository.getMemo(memoId) }.getOrNull()
        return when {
            target == null -> {
                showToast("未找到目标卡片")
                null
            }
            target.purgedAt != null -> {
                showToast("目标卡片已彻底删除")
                null
            }
            target.deletedAt != null -> {
                showToast("目标卡片位于回收站中")
                null
            }
            else -> target
        }
    }

    /**
     * Locate a memo in the timeline stream without slow multi-hundred-card scrolling:
     * - If the memo is already in the currently loaded list, focus & jump directly to it.
     * - Otherwise, jump directly to its calendar day (`selectedDate` in Pacific/Auckland bucket TZ)
     *   so even years-old memos load in a single fast query with authentic same-day context.
     */
    fun locateMemoInStream(memoId: String) {
        viewModelScope.launch {
            val target = runCatching { repository.getMemo(memoId) }.getOrNull()
            if (target == null) {
                showToast("未找到目标卡片")
                return@launch
            }
            if (target.purgedAt != null) {
                showToast("目标卡片已彻底删除")
                return@launch
            }

            val isTrash = target.deletedAt != null
            val cur = _uiState.value
            val inMatchingFeedView = if (isTrash) {
                cur.activeView == NavView.TRASH
            } else {
                cur.activeView == NavView.ALL || cur.activeView == NavView.PINNED_STARRED
            }

            // Fast path: target is already present in the current loaded stream — keep context intact.
            if (inMatchingFeedView && cur.memos.any { it.id == memoId }) {
                _uiState.update {
                    it.copy(
                        focusedMemoId = memoId,
                        focusRequestNonce = it.focusRequestNonce + 1L,
                    )
                }
                return@launch
            }

            val bucketDate = if (!isTrash) TimeFormat.formatBucketDate(target.createdAt) else null
            _uiState.update {
                it.copy(
                    activeView = if (isTrash) NavView.TRASH else NavView.ALL,
                    selectedTags = emptyList(),
                    selectedDate = bucketDate,
                    dateFrom = null,
                    dateTo = null,
                    filterHasAttachments = false,
                    filterStarred = false,
                    searchQuery = "",
                    focusedMemoId = memoId,
                    focusRequestNonce = it.focusRequestNonce + 1L,
                )
            }
            loadMoreJob?.cancel()
            loadMoreJob = null
            refreshJob?.cancel()
            refreshJob = viewModelScope.launch {
                val baseState = _uiState.value
                try {
                    val accumulated = mutableListOf<FfiMemoDetail>()
                    var offset = 0u
                    var hasMore = false
                    var found = false
                    for (pageIdx in 0 until MAX_JUMP_PAGES) {
                        val page = repository.listMemos(buildCurrentQuery(baseState, limit = PAGE_SIZE + 1u, offset = offset))
                        hasMore = page.size > PAGE_SIZE.toInt()
                        val chunk = page.take(PAGE_SIZE.toInt())
                        accumulated.addAll(chunk)
                        if (chunk.any { it.id == memoId }) {
                            found = true
                            break
                        }
                        if (!hasMore || chunk.isEmpty()) break
                        offset += chunk.size.toUInt()
                    }
                    if (!found) {
                        accumulated.add(0, target)
                    }

                    // Sync sidebar heatmap to the target card's month when jumping by date
                    val parsedYm = bucketDate?.split("-")?.takeIf { it.size == 3 }?.let { parts ->
                        val y = parts[0].toIntOrNull()
                        val m = parts[1].toUIntOrNull()
                        if (y != null && m != null) y to m else null
                    }
                    val (stats, tagTree, targetHeatmap) = coroutineScope {
                        val statsDef = async { repository.getOverviewStats() }
                        val tagTreeDef = async { repository.getTagTree() }
                        val hmDef = parsedYm?.let { (y, m) ->
                            async { runCatching { repository.getMonthHeatmap(y, m) }.getOrNull() }
                        }
                        Triple(statsDef.await(), tagTreeDef.await(), hmDef?.await())
                    }

                    _uiState.update { latest ->
                        val isCurMonth = parsedYm != null &&
                            latest.currentMonthYear == parsedYm.first &&
                            latest.currentMonthNum == parsedYm.second
                        latest.copy(
                            stats = stats,
                            tagTree = tagTree,
                            memos = accumulated,
                            hasMoreMemos = hasMore,
                            viewingYear = when {
                                targetHeatmap == null -> latest.viewingYear
                                isCurMonth -> null
                                else -> parsedYm?.first
                            },
                            viewingMonth = when {
                                targetHeatmap == null -> latest.viewingMonth
                                isCurMonth -> null
                                else -> parsedYm?.second
                            },
                            monthHeatmap = targetHeatmap ?: latest.monthHeatmap,
                            isLoading = false,
                            isRefreshing = false,
                            isLoadingMore = false,
                        )
                    }
                    if (bucketDate != null) {
                        showToast("已定位到 $bucketDate 的卡片流")
                    } else if (isTrash) {
                        showToast("已定位到回收站")
                    }
                } catch (e: CancellationException) {
                    throw e
                } catch (e: Exception) {
                    showToast("定位卡片失败：${e.message ?: e}")
                }
            }
        }
    }

    fun clearFocusedMemo() {
        _uiState.update { it.copy(focusedMemoId = null) }
    }

    // -------------------------------------------------------------------------
    // Heatmap Month Navigation & Full Calendar Stats
    // -------------------------------------------------------------------------

    fun stepHeatmapMonth(delta: Int) {
        val st = _uiState.value
        val curY = st.viewingYear ?: st.currentMonthYear ?: return
        val curM = (st.viewingMonth ?: st.currentMonthNum ?: return).toInt()
        val totalMonths = curY * 12 + (curM - 1) + delta
        val nextY = Math.floorDiv(totalMonths, 12)
        val nextM = (Math.floorMod(totalMonths, 12) + 1).toUInt()
        heatmapNavJob?.cancel()
        heatmapNavJob = viewModelScope.launch {
            runCatching { repository.getMonthHeatmap(nextY, nextM) }.onSuccess { stats ->
                _uiState.update {
                    it.copy(
                        viewingYear = nextY,
                        viewingMonth = nextM,
                        monthHeatmap = stats,
                    )
                }
            }
        }
    }

    fun resetHeatmapToCurrentMonth() {
        heatmapNavJob?.cancel()
        heatmapNavJob = viewModelScope.launch {
            runCatching { repository.getCurrentMonthHeatmap() }.onSuccess { stats ->
                _uiState.update {
                    it.copy(
                        viewingYear = null,
                        viewingMonth = null,
                        currentMonthYear = stats.year,
                        currentMonthNum = stats.month,
                        monthHeatmap = stats,
                    )
                }
            }
        }
    }

    fun loadCalendarStats() {
        viewModelScope.launch {
            _uiState.update { it.copy(calendarStatsLoading = true, calendarStatsError = null) }
            runCatching { repository.getCalendarStats() }.onSuccess { bundle ->
                _uiState.update {
                    it.copy(
                        calendarStats = bundle,
                        calendarStatsLoading = false,
                        calendarStatsError = null,
                    )
                }
            }.onFailure { err ->
                val msg = err.message ?: err.toString()
                _uiState.update {
                    it.copy(
                        calendarStatsLoading = false,
                        calendarStatsError = msg,
                    )
                }
                showToast("加载日历统计失败：$msg")
            }
        }
    }

    // -------------------------------------------------------------------------
    // Memo Mutations
    // -------------------------------------------------------------------------

    suspend fun createMemo(
        content: String,
        annotationOf: String?,
        attachmentIds: List<String>,
        source: String = "manual",
    ): Result<FfiMemoDetail> {
        return runCatching {
            val created = repository.createMemo(content, annotationOf, attachmentIds, source)
            if (annotationOf != null && _uiState.value.activeView == NavView.DAILY_REVIEW) {
                runCatching { repository.markReviewed(annotationOf) }
            }
            if (annotationOf == null) {
                clearCaptureDraft()
            }
            syncCoordinator.notifyLocalWrite()
            bumpDataRevision()
            refreshAll()
            created
        }
    }

    suspend fun updateMemo(
        id: String,
        content: String,
        addAttachmentIds: List<String>,
        removeAttachmentIds: List<String>,
        source: String? = null,
    ): Result<FfiMemoDetail> {
        return runCatching {
            val updated = repository.updateMemo(id, content, addAttachmentIds, removeAttachmentIds, source)
            syncCoordinator.notifyLocalWrite()
            updateWalkMemoIfPresent(updated)
            bumpDataRevision()
            refreshAll()
            updated
        }
    }

    fun togglePin(id: String) {
        viewModelScope.launch {
            runCatching { repository.togglePin(id) }.onSuccess { updated ->
                syncCoordinator.notifyLocalWrite()
                updateWalkMemoIfPresent(updated)
                bumpDataRevision()
                refreshAll()
                showToast(if (updated.isPinned) "已置顶" else "已取消置顶")
            }.onFailure { showToast("操作失败：${it.message}") }
        }
    }

    fun toggleStar(id: String) {
        viewModelScope.launch {
            runCatching { repository.toggleStar(id) }.onSuccess { updated ->
                syncCoordinator.notifyLocalWrite()
                updateWalkMemoIfPresent(updated)
                bumpDataRevision()
                refreshAll()
                showToast(if (updated.isStarred) "已加入星标收藏" else "已取消星标")
            }.onFailure { showToast("操作失败：${it.message}") }
        }
    }

    fun softDeleteMemo(id: String) {
        viewModelScope.launch {
            runCatching { repository.softDeleteMemo(id) }.onSuccess {
                syncCoordinator.notifyLocalWrite()
                _uiState.update { st -> st.copy(walkTrail = st.walkTrail.filterNot { it.id == id }) }
                bumpDataRevision()
                refreshAll()
                showToast("已移入回收站")
            }.onFailure { showToast("删除失败：${it.message}") }
        }
    }

    fun restoreMemo(id: String) {
        viewModelScope.launch {
            runCatching { repository.restoreMemo(id) }.onSuccess {
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast("已恢复卡片")
            }.onFailure { showToast("恢复失败：${it.message}") }
        }
    }

    fun purgeMemo(id: String) {
        viewModelScope.launch {
            runCatching { repository.purgeMemo(id) }.onSuccess {
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast("已彻底删除")
            }.onFailure { showToast("彻底删除失败：${it.message}") }
        }
    }

    fun emptyTrash() {
        viewModelScope.launch {
            runCatching { repository.emptyTrash() }.onSuccess { count ->
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast("已清空回收站（$count 条）")
            }.onFailure { showToast("清空失败：${it.message}") }
        }
    }

    // -------------------------------------------------------------------------
    // Attachments
    // -------------------------------------------------------------------------

    suspend fun stageAttachmentFromUri(uri: Uri): Result<FfiAttachment> =
        runCatching { repository.stageAttachmentFromUri(uri) }

    suspend fun stageAttachmentFromFile(file: File): Result<FfiAttachment> =
        runCatching { repository.stageAttachmentFromFile(file) }

    fun cancelStagedAttachment(id: String) {
        viewModelScope.launch {
            runCatching { repository.cancelStagedAttachment(id) }
        }
    }

    // -------------------------------------------------------------------------
    // Tags Management
    // -------------------------------------------------------------------------

    fun toggleTagPin(path: String) {
        viewModelScope.launch {
            runCatching { repository.toggleTagPin(path) }.onSuccess { pinned ->
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast(if (pinned) "已置顶 #$path" else "已取消置顶 #$path")
            }.onFailure { showToast("操作失败：${it.message}") }
        }
    }

    fun renameTag(oldPath: String, newPath: String) {
        viewModelScope.launch {
            runCatching { repository.renameTag(oldPath, newPath) }.onSuccess { affected ->
                syncCoordinator.notifyLocalWrite()
                _uiState.update { st ->
                    val replaced = st.selectedTags.map { t ->
                        if (t == oldPath) newPath
                        else if (t.startsWith("$oldPath/")) "$newPath${t.removePrefix(oldPath)}"
                        else t
                    }
                    st.copy(selectedTags = replaced)
                }
                bumpDataRevision()
                refreshAll()
                showToast("已重命名标签（更新 $affected 条卡片）")
            }.onFailure { showToast("重命名失败：${it.message}") }
        }
    }

    fun cleanEmptyTags() {
        viewModelScope.launch {
            runCatching { repository.cleanEmptyTags() }.onSuccess { count ->
                if (count > 0u) syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast(if (count > 0u) "已清理 $count 个空标签" else "没有需要清理的空标签")
            }.onFailure { showToast("清理失败：${it.message}") }
        }
    }

    // -------------------------------------------------------------------------
    // Daily Review
    // -------------------------------------------------------------------------

    fun markReviewed(id: String) {
        viewModelScope.launch {
            runCatching { repository.markReviewed(id) }.onSuccess {
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast("已标记今日已看")
            }.onFailure { showToast("操作失败：${it.message}") }
        }
    }

    fun excludeFromReview(id: String) {
        viewModelScope.launch {
            runCatching { repository.setReviewExcluded(id, true) }.onSuccess {
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast("已移出每日回顾")
            }.onFailure { showToast("操作失败：${it.message}") }
        }
    }

    fun saveReviewRule(rule: FfiReviewRule) {
        viewModelScope.launch {
            runCatching { repository.setReviewRule(rule) }.onSuccess {
                syncCoordinator.notifyLocalWrite()
                bumpDataRevision()
                refreshAll()
                showToast("已保存每日回顾规则")
            }.onFailure { showToast("保存规则失败：${it.message}") }
        }
    }

    // -------------------------------------------------------------------------
    // Offline Semantic Random Walk
    // -------------------------------------------------------------------------

    private fun loadWalkCandidates(refresh: Boolean = false) {
        val st = _uiState.value
        val curId = st.walkTrail.lastOrNull()?.id
        if (curId == null) {
            _uiState.update {
                it.copy(
                    walkCandidates = emptyList(),
                    walkCandidatesLoading = false,
                    walkUsedSemantic = false,
                )
            }
            return
        }
        val visited = st.walkTrail.map { it.id }
        if (!refresh || walkShownStationId != curId) {
            walkShownStationId = curId
            walkShownAtStation.clear()
        }
        val excludeIds = walkShownAtStation.toList()
        walkCandidatesJob?.cancel()
        _uiState.update { it.copy(walkCandidatesLoading = true) }
        walkCandidatesJob = viewModelScope.launch {
            runCatching {
                repository.randomWalkCandidates(visited, excludeIds, curId, 3u)
            }.onSuccess { res ->
                if (walkShownStationId == curId) {
                    res.candidates.forEach { walkShownAtStation.add(it.memo.id) }
                }
                _uiState.update {
                    it.copy(
                        walkCandidates = res.candidates,
                        walkUsedSemantic = res.usedSemantic,
                        walkExhausted = res.exhausted,
                        walkCandidatesLoading = false,
                    )
                }
            }.onFailure { err ->
                if (err is CancellationException) throw err
                _uiState.update { it.copy(walkCandidatesLoading = false) }
                showToast("灵感推荐加载失败：${err.message}")
            }
        }
    }

    fun walkNextHop() {
        val st = _uiState.value
        if (st.walkLoading) return
        _uiState.update { it.copy(walkLoading = true) }
        viewModelScope.launch {
            val visited = st.walkTrail.map { it.id }
            val currentId = st.walkTrail.lastOrNull()?.id
            runCatching { repository.randomWalkNext(visited, currentId) }.onSuccess { next ->
                if (next == null) {
                    _uiState.update {
                        it.copy(
                            walkExhausted = true,
                            walkLoading = false,
                            walkCandidates = emptyList(),
                        )
                    }
                    showToast("已走完所有不重复的卡片")
                } else {
                    _uiState.update { cur ->
                        val nextTrail = if (cur.walkTrail.any { it.id == next.id }) {
                            cur.walkTrail
                        } else {
                            cur.walkTrail + next
                        }
                        cur.copy(
                            walkTrail = nextTrail,
                            walkFinished = false,
                            walkExhausted = false,
                            walkLoading = false,
                        )
                    }
                    loadWalkCandidates()
                }
            }.onFailure { err ->
                _uiState.update { it.copy(walkLoading = false) }
                showToast("随机漫步加载失败：${err.message}")
            }
        }
    }

    fun walkSelectCandidate(candidate: FfiWalkCandidate) {
        val st = _uiState.value
        if (st.walkLoading) return
        _uiState.update { cur ->
            val nextTrail = if (cur.walkTrail.any { it.id == candidate.memo.id }) {
                cur.walkTrail
            } else {
                cur.walkTrail + candidate.memo
            }
            cur.copy(
                walkTrail = nextTrail,
                walkFinished = false,
                walkExhausted = false,
            )
        }
        loadWalkCandidates()
    }

    fun refreshWalkCandidates() {
        val st = _uiState.value
        if (st.walkCandidatesLoading) return
        loadWalkCandidates(refresh = true)
    }

    fun setWalkFinished(finished: Boolean) {
        _uiState.update { it.copy(walkFinished = finished) }
    }

    fun restartWalk() {
        walkCandidatesJob?.cancel()
        _uiState.update {
            it.copy(
                walkTrail = emptyList(),
                walkCandidates = emptyList(),
                walkCandidatesLoading = false,
                walkUsedSemantic = false,
                walkFinished = false,
                walkExhausted = false,
            )
        }
        walkNextHop()
    }

    suspend fun saveWalkPostcard(reflection: String): Result<Unit> {
        val trail = _uiState.value.walkTrail
        if (trail.isEmpty()) return Result.failure(IllegalStateException("漫步轨迹为空"))
        val refs = trail.joinToString("\n") { "- @memo:${it.id}" }
        val header = reflection.trim().ifEmpty { "本次随机漫步的灵感串联：" }
        val body = listOf(
            header,
            "",
            "漫步轨迹（共 ${trail.size} 张卡片）：",
            refs,
            "#随机漫步",
        ).joinToString("\n")
        return runCatching {
            repository.createMemo(body, null, emptyList())
            syncCoordinator.notifyLocalWrite()
            walkCandidatesJob?.cancel()
            _uiState.update {
                it.copy(
                    walkTrail = emptyList(),
                    walkCandidates = emptyList(),
                    walkCandidatesLoading = false,
                    walkUsedSemantic = false,
                    walkFinished = false,
                    walkExhausted = false,
                )
            }
            bumpDataRevision()
            refreshAll()
            showToast("已将漫步感悟保存为新卡片")
        }.onFailure {
            showToast("保存失败：${it.message}")
        }
    }

    private fun updateWalkMemoIfPresent(updated: FfiMemoDetail) {
        _uiState.update { st ->
            if (st.walkTrail.any { it.id == updated.id }) {
                st.copy(walkTrail = st.walkTrail.map { if (it.id == updated.id) updated else it })
            } else {
                st
            }
        }
    }

    // -------------------------------------------------------------------------
    // Settings & Sync Controls
    // -------------------------------------------------------------------------

    fun setLaunchToCapture(enabled: Boolean) {
        prefs.launchToCapture = enabled
        _uiState.update { it.copy(launchToCapture = enabled) }
    }

    fun setMemoFontScale(scale: Float) {
        prefs.memoFontScale = scale
        _uiState.update { it.copy(memoFontScale = scale) }
    }

    fun setThemeMode(mode: ThemeMode) {
        prefs.themeMode = mode.key
        _uiState.update { it.copy(themeMode = mode) }
    }

    suspend fun testSyncConnection(
        serverUrl: String,
        tokenInput: String,
        deviceName: String,
    ): Result<Unit> = runCatching {
        val validUrl = repository.validateServerUrl(serverUrl)
        val effectiveToken = tokenInput.trim().ifEmpty { prefs.loadMasterToken().orEmpty() }
        if (effectiveToken.isEmpty()) {
            throw IllegalArgumentException("请输入 MASTER_API_TOKEN")
        }
        val dev = deviceName.trim().ifEmpty { prefs.deviceName }
        repository.testConnection(validUrl, effectiveToken, dev)
    }

    suspend fun saveSyncSettings(
        enabled: Boolean,
        serverUrl: String,
        tokenInput: String,
        deviceName: String,
    ): Result<Unit> = runCatching {
        val trimmedUrl = serverUrl.trim()
        val normalizedUrl = if (trimmedUrl.isNotEmpty()) {
            repository.validateServerUrl(trimmedUrl)
        } else {
            ""
        }
        val trimmedToken = tokenInput.trim()
        val hasTokenAfterSave = trimmedToken.isNotEmpty() || prefs.getSyncConfig().hasToken
        if (enabled && normalizedUrl.isEmpty()) {
            throw IllegalArgumentException("开启同步前请填写有效的服务器地址")
        }
        if (enabled && !hasTokenAfterSave) {
            throw IllegalArgumentException("开启同步前请输入 MASTER_API_TOKEN")
        }
        if (trimmedToken.isNotEmpty()) {
            prefs.saveMasterToken(trimmedToken)
        }
        prefs.serverUrl = normalizedUrl
        prefs.deviceName = deviceName.trim().ifEmpty { prefs.deviceName }
        prefs.syncEnabled = enabled
        syncCoordinator.onConfigChanged()
        _uiState.update { it.copy(syncConfig = prefs.getSyncConfig()) }
    }

    fun clearSyncToken() {
        prefs.clearMasterToken()
        syncCoordinator.onConfigChanged()
        _uiState.update { it.copy(syncConfig = prefs.getSyncConfig()) }
        showToast("已从 Android Keystore 移除同步密钥")
    }

    fun triggerSyncNow() {
        viewModelScope.launch {
            val res = syncCoordinator.syncNow()
            res.onSuccess { report ->
                showToast("同步完成：推送 ${report.pushedMutations}，拉取 ${report.pulledMemos} 条卡片")
                bumpDataRevision()
                refreshAll()
            }.onFailure { err ->
                showToast("同步失败：${err.message ?: err}")
            }
        }
    }

    fun triggerRePullFromCloud() {
        viewModelScope.launch {
            val res = syncCoordinator.rePullFromCloud()
            res.onSuccess { report ->
                showToast("已重新拉取云端数据：拉取 ${report.pulledMemos} 条卡片及向量")
                bumpDataRevision()
                refreshAll()
            }.onFailure { err ->
                showToast("重新拉取失败：${err.message ?: err}")
            }
        }
    }

    fun triggerFullResync() {
        viewModelScope.launch {
            val res = syncCoordinator.forceFullResync()
            res.onSuccess { report ->
                showToast("全量重同步完成：推送 ${report.pushedMutations}，拉取 ${report.pulledMemos} 条")
                bumpDataRevision()
                refreshAll()
            }.onFailure { err ->
                showToast("全量重同步失败：${err.message ?: err}")
            }
        }
    }

    private data class RefreshBundle(
        val stats: FfiOverviewStats,
        val tagTree: List<FfiTagNode>,
        val rule: FfiReviewRule,
        val currentHeatmap: FfiMonthStats,
        val displayHeatmap: FfiMonthStats,
        val memosPage: List<FfiMemoDetail>?,
        val review: FfiDailyReviewResult?,
    )

    companion object {
        private const val PAGE_SIZE: UInt = 100u
        private const val MAX_JUMP_PAGES = 10
    }
}
