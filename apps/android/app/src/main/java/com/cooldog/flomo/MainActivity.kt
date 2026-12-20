package com.cooldog.flomo

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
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
import androidx.compose.foundation.layout.consumeWindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.outlined.Sort
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.DeleteSweep
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.Menu
import androidx.compose.material.icons.outlined.Search
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DrawerValue
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FloatingActionButton
import androidx.compose.material3.FloatingActionButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalNavigationDrawer
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.material3.TopAppBarDefaults
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.material3.rememberDrawerState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.net.toUri
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.cooldog.flomo.ui.components.CalendarStatsSheet
import com.cooldog.flomo.ui.components.CaptureSheet
import com.cooldog.flomo.ui.components.DailyReviewScreen
import com.cooldog.flomo.ui.components.DrawerContent
import com.cooldog.flomo.ui.components.LightboxDialog
import com.cooldog.flomo.ui.components.MemoCard
import com.cooldog.flomo.ui.components.MemoDetailOverlay
import com.cooldog.flomo.ui.components.RandomWalkScreen
import com.cooldog.flomo.ui.components.SearchSheet
import com.cooldog.flomo.ui.components.SettingsSheet
import com.cooldog.flomo.ui.components.isLongMemoContent
import com.cooldog.flomo.ui.components.isSafeExternalUrl
import com.cooldog.flomo.ui.state.CaptureTarget
import com.cooldog.flomo.ui.state.MainUiState
import com.cooldog.flomo.ui.state.MainViewModel
import com.cooldog.flomo.ui.state.NavView
import com.cooldog.flomo.ui.theme.CoolDogFlomoTheme
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.ThemeMode
import com.cooldog.flomo.ui.theme.isDarkThemeFor
import com.cooldog.flomo.ui.theme.safeBottomWithImeWindowInsets
import com.cooldog.flomo.ui.theme.safeHorizontalWindowInsets
import com.cooldog.flomo.ui.theme.safeSystemWindowInsets
import com.cooldog.flomo.ui.theme.safeTopHorizontalWindowInsets
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiMemoDetail
import kotlin.math.abs

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.light(
                Color.Transparent.toArgb(),
                Color.Transparent.toArgb(),
            ),
            navigationBarStyle = SystemBarStyle.light(
                Color.Transparent.toArgb(),
                Color.Transparent.toArgb(),
            ),
        )
        setContent {
            val vm: MainViewModel = viewModel()
            val state by vm.uiState.collectAsStateWithLifecycle()
            val darkTheme = isDarkThemeFor(state.themeMode)

            DisposableEffect(darkTheme) {
                val barStyle = if (darkTheme) {
                    SystemBarStyle.dark(Color.Transparent.toArgb())
                } else {
                    SystemBarStyle.light(
                        Color.Transparent.toArgb(),
                        Color.Transparent.toArgb(),
                    )
                }
                enableEdgeToEdge(
                    statusBarStyle = barStyle,
                    navigationBarStyle = barStyle,
                )
                onDispose {}
            }

            CoolDogFlomoTheme(darkTheme = darkTheme) {
                CoolDogRootScreen(
                    vm = vm,
                    isDarkTheme = darkTheme,
                )
            }
        }
    }
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun CoolDogRootScreen(
    vm: MainViewModel,
    isDarkTheme: Boolean,
) {
    val context = LocalContext.current
    val state by vm.uiState.collectAsStateWithLifecycle()
    val drawerState = rememberDrawerState(initialValue = DrawerValue.Closed)
    val snackbarHostState = remember { SnackbarHostState() }
    val scope = rememberCoroutineScope()
    val listState = rememberLazyListState()

    var captureTarget by remember { mutableStateOf<CaptureTarget?>(null) }
    var detailMemo by remember { mutableStateOf<FfiMemoDetail?>(null) }
    var openingMemoRef by remember { mutableStateOf(false) }
    var searchOpen by remember { mutableStateOf(false) }
    var settingsOpen by remember { mutableStateOf(false) }
    var statsOpen by remember { mutableStateOf(false) }
    var lightboxState by remember { mutableStateOf<Pair<List<FfiAttachment>, Int>?>(null) }
    var sortMenuOpen by remember { mutableStateOf(false) }
    var confirmEmptyTrash by remember { mutableStateOf(false) }
    var handledColdLaunchCapture by remember { mutableStateOf(false) }

    fun openEditForMemo(memo: FfiMemoDetail, forceFullscreen: Boolean = false) {
        captureTarget = CaptureTarget(
            editingMemo = memo,
            initialFullscreen = forceFullscreen || isLongMemoContent(memo.content),
        )
    }

    fun openMemoById(memoId: String) {
        if (openingMemoRef) return
        openingMemoRef = true
        scope.launch {
            try {
                val target = vm.fetchMemoForReader(memoId)
                if (target != null) {
                    detailMemo = target
                }
            } finally {
                openingMemoRef = false
            }
        }
    }

    // Close drawer first on system back when open (and no fullscreen overlay is above it)
    val hasOverlay = captureTarget != null || detailMemo != null || searchOpen || settingsOpen || statsOpen || lightboxState != null
    BackHandler(enabled = drawerState.isOpen && !hasOverlay) {
        scope.launch { drawerState.close() }
    }
    BackHandler(
        enabled = !drawerState.isOpen && !hasOverlay && (state.activeView != NavView.ALL || state.hasActiveFilters),
    ) {
        vm.clearAllFilters()
    }

    // Optional launch-straight-to-capture (DESIGN.md Section 2.8)
    LaunchedEffect(state.launchToCapture) {
        if (!handledColdLaunchCapture) {
            handledColdLaunchCapture = true
            if (state.launchToCapture) {
                delay(120)
                captureTarget = CaptureTarget()
            }
        }
    }

    // Toast / Snackbar messages
    LaunchedEffect(Unit) {
        vm.toastEvents.collect { msg ->
            snackbarHostState.currentSnackbarData?.dismiss()
            snackbarHostState.showSnackbar(msg)
        }
    }

    // Jump to focused memo when locating in stream (instant snap when far, smooth scroll when nearby)
    LaunchedEffect(state.focusedMemoId, state.focusRequestNonce, state.memos) {
        val targetId = state.focusedMemoId ?: return@LaunchedEffect
        val idx = state.memos.indexOfFirst { it.id == targetId }
        if (idx >= 0) {
            if (abs(idx - listState.firstVisibleItemIndex) <= 12) {
                listState.animateScrollToItem(idx)
            } else {
                listState.scrollToItem(idx)
            }
            delay(2800)
            vm.clearFocusedMemo()
        }
    }

    // Trigger pagination when scrolling near the end of the feed
    val shouldLoadMore by remember(state.hasMoreMemos, state.isLoadingMore) {
        derivedStateOf {
            if (!state.hasMoreMemos || state.isLoadingMore) return@derivedStateOf false
            val layoutInfo = listState.layoutInfo
            val total = layoutInfo.totalItemsCount
            val lastVisible = layoutInfo.visibleItemsInfo.lastOrNull()?.index ?: -1
            total > 0 && lastVisible >= total - 8
        }
    }
    LaunchedEffect(shouldLoadMore) {
        if (shouldLoadMore) {
            vm.loadMoreMemos()
        }
    }

    fun openExternalUrl(url: String) {
        if (!isSafeExternalUrl(url)) return
        runCatching {
            val intent = Intent(Intent.ACTION_VIEW, url.toUri())
            context.startActivity(intent)
        }.onFailure {
            vm.showToast("无法打开链接")
        }
    }

    val topTitle = buildTopBarTitle(state)

    Box(modifier = Modifier.fillMaxSize()) {
        ModalNavigationDrawer(
            drawerState = drawerState,
            gesturesEnabled = !hasOverlay,
            drawerContent = {
                DrawerContent(
                    state = state,
                    isDarkTheme = isDarkTheme,
                    onSelectView = { view ->
                        vm.selectView(view)
                        scope.launch { drawerState.close() }
                    },
                    onSelectDate = { date ->
                        vm.selectDate(date)
                        scope.launch { drawerState.close() }
                    },
                    onStepMonth = { delta -> vm.stepHeatmapMonth(delta) },
                    onResetMonth = { vm.resetHeatmapToCurrentMonth() },
                    onOpenAllStats = {
                        vm.loadCalendarStats()
                        statsOpen = true
                        scope.launch { drawerState.close() }
                    },
                    onSelectTag = { path ->
                        vm.selectTag(path, multi = false)
                        scope.launch { drawerState.close() }
                    },
                    onToggleTagPin = { path -> vm.toggleTagPin(path) },
                    onRenameTag = { oldPath, newPath -> vm.renameTag(oldPath, newPath) },
                    onCleanEmptyTags = { vm.cleanEmptyTags() },
                    onOpenSettings = {
                        settingsOpen = true
                        scope.launch { drawerState.close() }
                    },
                    onToggleDarkMode = {
                        vm.setThemeMode(if (isDarkTheme) ThemeMode.LIGHT else ThemeMode.DARK)
                    },
                    onTriggerSync = { vm.triggerSyncNow() },
                )
            },
        ) {
            Scaffold(
                containerColor = FlomoColors.BgCanvas,
                contentWindowInsets = safeSystemWindowInsets(),
                topBar = {
                    TopAppBar(
                        windowInsets = safeTopHorizontalWindowInsets(),
                        colors = TopAppBarDefaults.topAppBarColors(
                            containerColor = FlomoColors.BgCanvas,
                            titleContentColor = FlomoColors.TextPrimary,
                        ),
                        navigationIcon = {
                            IconButton(onClick = { scope.launch { drawerState.open() } }) {
                                Icon(
                                    imageVector = Icons.Outlined.Menu,
                                    contentDescription = "打开抽屉菜单",
                                    tint = FlomoColors.TextPrimary,
                                )
                            }
                        },
                        title = {
                            Text(
                                text = topTitle,
                                fontSize = 17.sp,
                                fontWeight = FontWeight.Bold,
                                maxLines = 1,
                                overflow = TextOverflow.Ellipsis,
                            )
                        },
                        actions = {
                            if (state.activeView == NavView.ALL || state.activeView == NavView.PINNED_STARRED) {
                                Box {
                                    IconButton(onClick = { sortMenuOpen = true }) {
                                        Icon(
                                            imageVector = Icons.AutoMirrored.Outlined.Sort,
                                            contentDescription = "排序",
                                            tint = FlomoColors.TextSecondary,
                                        )
                                    }
                                    DropdownMenu(
                                        expanded = sortMenuOpen,
                                        onDismissRequest = { sortMenuOpen = false },
                                        containerColor = FlomoColors.BgCard,
                                    ) {
                                        listOf(
                                            "created_desc" to "创建时间（最新在前）",
                                            "created_asc" to "创建时间（最早在前）",
                                            "updated_desc" to "修改时间（最新在前）",
                                            "updated_asc" to "修改时间（最早在前）",
                                        ).forEach { (key, label) ->
                                            DropdownMenuItem(
                                                text = {
                                                    Text(
                                                        text = label,
                                                        fontWeight = if (state.sortOrder == key) FontWeight.SemiBold else FontWeight.Normal,
                                                        color = if (state.sortOrder == key) FlomoColors.AccentDeep else FlomoColors.TextPrimary,
                                                    )
                                                },
                                                onClick = {
                                                    sortMenuOpen = false
                                                    vm.updateSortOrder(key)
                                                },
                                            )
                                        }
                                    }
                                }
                            }
                            IconButton(onClick = { searchOpen = true }) {
                                Icon(
                                    imageVector = Icons.Outlined.Search,
                                    contentDescription = "搜索",
                                    tint = FlomoColors.TextPrimary,
                                )
                            }
                        },
                    )
                },
                floatingActionButton = {
                    if (state.activeView != NavView.TRASH) {
                        FloatingActionButton(
                            onClick = {
                                captureTarget = CaptureTarget(
                                    initialTagPrefix = state.selectedTags.firstOrNull(),
                                )
                            },
                            containerColor = FlomoColors.Accent,
                            contentColor = Color.White,
                            shape = CircleShape,
                            elevation = FloatingActionButtonDefaults.elevation(defaultElevation = 4.dp),
                            modifier = Modifier.size(58.dp),
                        ) {
                            Icon(
                                imageVector = Icons.Filled.Edit,
                                contentDescription = "速记",
                                modifier = Modifier.size(24.dp),
                            )
                        }
                    }
                },
            ) { innerPadding ->
                Box(
                    modifier = Modifier
                        .fillMaxSize()
                        .padding(innerPadding)
                        .consumeWindowInsets(innerPadding),
                ) {
                    when (state.activeView) {
                        NavView.DAILY_REVIEW -> {
                            DailyReviewScreen(
                                review = state.dailyReview,
                                repository = vm.repository,
                                fontScale = state.memoFontScale,
                                onOpenRules = { settingsOpen = true },
                                onAnnotate = { m -> captureTarget = CaptureTarget(annotationParent = m) },
                                onMarkReviewed = { id -> vm.markReviewed(id) },
                                onExclude = { id -> vm.excludeFromReview(id) },
                                onSoftDelete = { id -> vm.softDeleteMemo(id) },
                                onEdit = { m -> openEditForMemo(m) },
                                onTogglePin = { id -> vm.togglePin(id) },
                                onToggleStar = { id -> vm.toggleStar(id) },
                                onTagClick = { tag -> vm.selectTag(tag) },
                                onJumpMemo = ::openMemoById,
                                onUrlClick = ::openExternalUrl,
                                onOpenLightbox = { atts, idx -> lightboxState = atts to idx },
                                onOpenDetail = { m -> detailMemo = m },
                                onToast = vm::showToast,
                            )
                        }

                        NavView.RANDOM_WALK -> {
                            RandomWalkScreen(
                                trail = state.walkTrail,
                                candidates = state.walkCandidates,
                                candidatesLoading = state.walkCandidatesLoading,
                                usedSemantic = state.walkUsedSemantic,
                                finished = state.walkFinished,
                                exhausted = state.walkExhausted,
                                loading = state.walkLoading,
                                repository = vm.repository,
                                fontScale = state.memoFontScale,
                                onNextHop = { vm.walkNextHop() },
                                onSelectCandidate = { cand -> vm.walkSelectCandidate(cand) },
                                onRefreshCandidates = { vm.refreshWalkCandidates() },
                                onFinish = { fin -> vm.setWalkFinished(fin) },
                                onRestart = { vm.restartWalk() },
                                onSavePostcard = vm::saveWalkPostcard,
                                onEdit = { m -> openEditForMemo(m) },
                                onAnnotate = { m -> captureTarget = CaptureTarget(annotationParent = m) },
                                onTogglePin = { id -> vm.togglePin(id) },
                                onToggleStar = { id -> vm.toggleStar(id) },
                                onSoftDelete = { id -> vm.softDeleteMemo(id) },
                                onTagClick = { tag -> vm.selectTag(tag) },
                                onJumpMemo = ::openMemoById,
                                onUrlClick = ::openExternalUrl,
                                onOpenLightbox = { atts, idx -> lightboxState = atts to idx },
                                onOpenDetail = { m -> detailMemo = m },
                                onToast = vm::showToast,
                            )
                        }

                        else -> {
                            PullToRefreshBox(
                                isRefreshing = state.isRefreshing,
                                onRefresh = { vm.pullToRefresh() },
                                modifier = Modifier.fillMaxSize(),
                            ) {
                                Column(modifier = Modifier.fillMaxSize()) {
                                    // Active filter chips bar
                                    if (state.hasActiveFilters && state.activeView != NavView.TRASH) {
                                        ActiveFiltersStrip(
                                            state = state,
                                            onRemoveTag = vm::removeTagFilter,
                                            onClearDate = { vm.selectDate(null) },
                                            onClearDateRange = vm::clearDateRange,
                                            onClearStarred = vm::clearStarredFilter,
                                            onClearHasAttachments = vm::clearHasAttachmentsFilter,
                                            onClearSearch = vm::clearSearchQuery,
                                            onClearAll = vm::clearAllFilters,
                                        )
                                    }

                                    // Trash banner
                                    if (state.activeView == NavView.TRASH) {
                                        Surface(
                                            color = FlomoColors.DangerSoft,
                                            shape = RoundedCornerShape(10.dp),
                                            modifier = Modifier
                                                .fillMaxWidth()
                                                .padding(horizontal = 14.dp, vertical = 6.dp),
                                        ) {
                                            Row(
                                                modifier = Modifier
                                                    .fillMaxWidth()
                                                    .padding(horizontal = 12.dp, vertical = 8.dp),
                                                verticalAlignment = Alignment.CenterVertically,
                                                horizontalArrangement = Arrangement.SpaceBetween,
                                            ) {
                                                Text(
                                                    text = "回收站卡片保留 30 天后自动清理",
                                                    fontSize = 12.sp,
                                                    color = FlomoColors.Danger,
                                                    modifier = Modifier.weight(1f),
                                                )
                                                if (state.memos.isNotEmpty()) {
                                                    Row(
                                                        modifier = Modifier
                                                            .clip(RoundedCornerShape(6.dp))
                                                            .background(FlomoColors.Danger)
                                                            .clickable { confirmEmptyTrash = true }
                                                            .padding(horizontal = 10.dp, vertical = 4.dp),
                                                        verticalAlignment = Alignment.CenterVertically,
                                                    ) {
                                                        Icon(
                                                            Icons.Outlined.DeleteSweep,
                                                            contentDescription = null,
                                                            tint = Color.White,
                                                            modifier = Modifier.size(14.dp),
                                                        )
                                                        Spacer(Modifier.width(4.dp))
                                                        Text("清空", fontSize = 12.sp, color = Color.White, fontWeight = FontWeight.Medium)
                                                    }
                                                }
                                            }
                                        }
                                    }

                                    when {
                                        state.isLoading -> {
                                            Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                                                CircularProgressIndicator(color = FlomoColors.Accent)
                                            }
                                        }

                                        state.memos.isEmpty() -> {
                                            EmptyFeedPlaceholder(
                                                isTrash = state.activeView == NavView.TRASH,
                                                hasFilters = state.hasActiveFilters,
                                                onClearFilters = vm::clearAllFilters,
                                                onStartCapture = { captureTarget = CaptureTarget() },
                                            )
                                        }

                                        else -> {
                                            LazyColumn(
                                                state = listState,
                                                modifier = Modifier.fillMaxSize(),
                                                contentPadding = PaddingValues(
                                                    start = 14.dp,
                                                    end = 14.dp,
                                                    top = 6.dp,
                                                    bottom = 100.dp,
                                                ),
                                                verticalArrangement = Arrangement.spacedBy(10.dp),
                                            ) {
                                                items(state.memos, key = { it.id }) { memo ->
                                                    MemoCard(
                                                        memo = memo,
                                                        repository = vm.repository,
                                                        fontScale = state.memoFontScale,
                                                        isTrash = state.activeView == NavView.TRASH,
                                                        focused = state.focusedMemoId == memo.id,
                                                        highlightKeyword = state.searchQuery,
                                                        onTagClick = { tag -> vm.selectTag(tag) },
                                                        onJumpMemo = ::openMemoById,
                                                        onUrlClick = ::openExternalUrl,
                                                        onOpenLightbox = { atts, idx -> lightboxState = atts to idx },
                                                        onOpenDetail = { m -> detailMemo = m },
                                                        onEdit = { m -> openEditForMemo(m) },
                                                        onAnnotate = { m -> captureTarget = CaptureTarget(annotationParent = m) },
                                                        onTogglePin = vm::togglePin,
                                                        onToggleStar = vm::toggleStar,
                                                        onSoftDelete = vm::softDeleteMemo,
                                                        onRestore = vm::restoreMemo,
                                                        onPurge = vm::purgeMemo,
                                                        onToast = vm::showToast,
                                                    )
                                                }

                                                if (state.isLoadingMore) {
                                                    item(key = "__loading_more__") {
                                                        Box(
                                                            modifier = Modifier
                                                                .fillMaxWidth()
                                                                .padding(vertical = 12.dp),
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
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Fullscreen overlays rendered in the same Window so the global SnackbarHost stays visible on top.

        // Full Local Search & Structured Filter Sheet
        if (searchOpen) {
            SearchSheet(
                initialQuery = state.searchQuery,
                initialTags = state.selectedTags,
                initialDateFrom = state.dateFrom,
                initialDateTo = state.dateTo,
                initialHasAttachments = state.filterHasAttachments,
                initialStarredOnly = state.filterStarred,
                initialSort = state.sortOrder,
                tagTree = state.tagTree,
                dataRevision = state.dataRevision,
                repository = vm.repository,
                fontScale = state.memoFontScale,
                onApplyToFeed = vm::applySearchFilters,
                onJumpMemo = ::openMemoById,
                onTagClick = { tag -> vm.selectTag(tag) },
                onUrlClick = ::openExternalUrl,
                onOpenLightbox = { atts, idx -> lightboxState = atts to idx },
                onOpenDetail = { m -> detailMemo = m },
                onEdit = { m -> openEditForMemo(m) },
                onAnnotate = { m -> captureTarget = CaptureTarget(annotationParent = m) },
                onTogglePin = vm::togglePin,
                onToggleStar = vm::toggleStar,
                onSoftDelete = vm::softDeleteMemo,
                onToast = vm::showToast,
                onDismiss = { searchOpen = false },
            )
        }

        // Settings Sheet (Phase 2 Sync + Keystore + Review Rules + Quick Launch)
        if (settingsOpen) {
            SettingsSheet(
                syncConfig = state.syncConfig,
                syncStatus = state.syncStatus,
                reviewRule = state.reviewRule,
                launchToCapture = state.launchToCapture,
                memoFontScale = state.memoFontScale,
                themeMode = state.themeMode,
                onTestConnection = vm::testSyncConnection,
                onSaveSyncSettings = vm::saveSyncSettings,
                onClearSyncToken = vm::clearSyncToken,
                onTriggerSyncNow = vm::triggerSyncNow,
                onTriggerRePullCloud = vm::triggerRePullFromCloud,
                onTriggerFullResync = vm::triggerFullResync,
                onSaveReviewRule = vm::saveReviewRule,
                onSetLaunchToCapture = vm::setLaunchToCapture,
                onSetMemoFontScale = vm::setMemoFontScale,
                onSetThemeMode = vm::setThemeMode,
                onToast = vm::showToast,
                onDismiss = { settingsOpen = false },
            )
        }

        // All Months & Yearly Calendar Stats Sheet
        if (statsOpen) {
            CalendarStatsSheet(
                bundle = state.calendarStats,
                isLoading = state.calendarStatsLoading,
                errorMessage = state.calendarStatsError,
                selectedDate = state.selectedDate,
                onSelectDate = { d -> vm.selectDate(d) },
                onRetry = { vm.loadCalendarStats() },
                onDismiss = { statsOpen = false },
            )
        }

        // Fullscreen Immersive Memo Detail Reader (sits below CaptureSheet and Lightbox)
        val curDetail = detailMemo
        if (curDetail != null) {
            MemoDetailOverlay(
                initialMemo = curDetail,
                dataRevision = state.dataRevision,
                repository = vm.repository,
                fontScale = state.memoFontScale,
                highlightKeyword = state.searchQuery,
                onTagClick = { tag ->
                    searchOpen = false
                    vm.selectTag(tag)
                },
                onLocateInStream = { id ->
                    searchOpen = false
                    vm.locateMemoInStream(id)
                },
                onUrlClick = ::openExternalUrl,
                onOpenLightbox = { atts, idx -> lightboxState = atts to idx },
                onEdit = { m -> openEditForMemo(m, forceFullscreen = true) },
                onAnnotate = { m -> captureTarget = CaptureTarget(annotationParent = m) },
                onTogglePin = vm::togglePin,
                onToggleStar = vm::toggleStar,
                onDismiss = { detailMemo = null },
                onToast = vm::showToast,
            )
        }

        // Instant Capture / Edit / Annotate Sheet
        val curCapture = captureTarget
        if (curCapture != null) {
            CaptureSheet(
                target = curCapture,
                repository = vm.repository,
                fontScale = state.memoFontScale,
                initialDraft = vm.loadCaptureDraft(),
                initialDraftAttachmentIds = vm.loadCaptureDraftAttachmentIds(),
                initialDraftSource = vm.loadCaptureDraftSource(),
                onSaveDraft = vm::saveCaptureDraft,
                onSaveDraftAttachmentIds = vm::saveCaptureDraftAttachmentIds,
                onSaveDraftSource = vm::saveCaptureDraftSource,
                onLoadEditDraft = vm::loadEditDraft,
                onSaveEditDraft = vm::saveEditDraft,
                onClearEditDraft = vm::clearEditDraft,
                onStageFromUri = vm::stageAttachmentFromUri,
                onStageFromFile = vm::stageAttachmentFromFile,
                onCancelStaged = vm::cancelStagedAttachment,
                onSubmitNew = vm::createMemo,
                onSubmitEdit = vm::updateMemo,
                onDismiss = { captureTarget = null },
                onToast = vm::showToast,
            )
        }

        // Full-screen Zoomable Image Lightbox
        val lb = lightboxState
        if (lb != null) {
            LightboxDialog(
                attachments = lb.first,
                initialIndex = lb.second,
                repository = vm.repository,
                onDismiss = { lightboxState = null },
            )
        }

        // Global SnackbarHost sits on top of every fullscreen sheet/overlay so feedback is never occluded
        SnackbarHost(
            hostState = snackbarHostState,
            modifier = Modifier
                .align(Alignment.BottomCenter)
                .windowInsetsPadding(safeHorizontalWindowInsets())
                .windowInsetsPadding(safeBottomWithImeWindowInsets())
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) { data ->
            Surface(
                shape = RoundedCornerShape(12.dp),
                color = FlomoColors.SnackbarBg,
                contentColor = FlomoColors.SnackbarText,
                border = BorderStroke(1.dp, FlomoColors.SnackbarBorder),
                shadowElevation = 6.dp,
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 16.dp, vertical = 11.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = data.visuals.message,
                        color = FlomoColors.SnackbarText,
                        fontSize = 13.5.sp,
                        fontWeight = FontWeight.Medium,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    val actionLabel = data.visuals.actionLabel
                    if (actionLabel != null) {
                        Spacer(Modifier.width(12.dp))
                        Text(
                            text = actionLabel,
                            color = FlomoColors.AccentDeep,
                            fontSize = 13.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.clickable { data.performAction() },
                        )
                    }
                }
            }
        }
    }

    if (confirmEmptyTrash) {
        AlertDialog(
            onDismissRequest = { confirmEmptyTrash = false },
            containerColor = FlomoColors.BgCard,
            title = { Text("清空回收站？") },
            text = { Text("将彻底删除回收站中的所有卡片及其附件，且无法恢复。") },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmEmptyTrash = false
                        vm.emptyTrash()
                    }
                ) {
                    Text("确认清空", color = FlomoColors.Danger, fontWeight = FontWeight.SemiBold)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmEmptyTrash = false }) { Text("取消") }
            },
        )
    }
}

private fun buildTopBarTitle(state: MainUiState): String = when (state.activeView) {
    NavView.PINNED_STARRED -> "置顶与星标"
    NavView.DAILY_REVIEW -> "每日回顾"
    NavView.RANDOM_WALK -> "随机漫步"
    NavView.TRASH -> "回收站"
    NavView.ALL -> when {
        state.selectedTags.size == 1 && state.selectedDate == null -> "#${state.selectedTags.first()}"
        state.selectedDate != null -> state.selectedDate
        state.searchQuery.isNotBlank() -> "搜索：${state.searchQuery}"
        else -> "全部笔记"
    }
}

@Composable
private fun ActiveFiltersStrip(
    state: MainUiState,
    onRemoveTag: (String) -> Unit,
    onClearDate: () -> Unit,
    onClearDateRange: () -> Unit,
    onClearStarred: () -> Unit,
    onClearHasAttachments: () -> Unit,
    onClearSearch: () -> Unit,
    onClearAll: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .horizontalScroll(rememberScrollState())
            .padding(horizontal = 14.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        state.selectedTags.forEach { tag ->
            RemovableChip("#$tag") { onRemoveTag(tag) }
        }
        state.selectedDate?.let { date ->
            RemovableChip("日期 $date") { onClearDate() }
        }
        if (state.dateFrom != null || state.dateTo != null) {
            RemovableChip("${state.dateFrom ?: "..."} ~ ${state.dateTo ?: "..."}") { onClearDateRange() }
        }
        if (state.filterStarred) {
            RemovableChip("仅星标") { onClearStarred() }
        }
        if (state.filterHasAttachments) {
            RemovableChip("含图片") { onClearHasAttachments() }
        }
        if (state.searchQuery.isNotBlank()) {
            RemovableChip("关键词：${state.searchQuery}") { onClearSearch() }
        }
        Text(
            text = "清除全部",
            fontSize = 12.sp,
            color = FlomoColors.TextMuted,
            modifier = Modifier
                .clip(RoundedCornerShape(6.dp))
                .clickable { onClearAll() }
                .padding(horizontal = 6.dp, vertical = 4.dp),
        )
    }
}

@Composable
private fun RemovableChip(label: String, onRemove: () -> Unit) {
    Surface(
        shape = RoundedCornerShape(99.dp),
        color = FlomoColors.AccentSoft,
        border = BorderStroke(1.dp, FlomoColors.AccentSoftBorder),
        modifier = Modifier.clickable { onRemove() },
    ) {
        Row(
            modifier = Modifier.padding(horizontal = 9.dp, vertical = 4.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(label, fontSize = 12.sp, color = FlomoColors.AccentDeep, fontWeight = FontWeight.Medium)
            Spacer(Modifier.width(4.dp))
            Icon(Icons.Outlined.Close, contentDescription = "移除", tint = FlomoColors.AccentDeep, modifier = Modifier.size(13.dp))
        }
    }
}

@Composable
private fun EmptyFeedPlaceholder(
    isTrash: Boolean,
    hasFilters: Boolean,
    onClearFilters: () -> Unit,
    onStartCapture: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxSize()
            .padding(32.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(
            imageVector = Icons.Outlined.Description,
            contentDescription = null,
            tint = FlomoColors.TextMuted.copy(alpha = 0.55f),
            modifier = Modifier.size(44.dp),
        )
        Spacer(Modifier.height(10.dp))
        Text(
            text = when {
                isTrash -> "回收站空空如也"
                hasFilters -> "当前筛选条件下暂无卡片"
                else -> "还没有记录，写下今天的第一个想法吧"
            },
            fontSize = 14.5.sp,
            fontWeight = FontWeight.Medium,
            color = FlomoColors.TextSecondary,
        )
        Spacer(Modifier.height(12.dp))
        if (hasFilters) {
            TextButton(onClick = onClearFilters) {
                Text("清除筛选条件", color = FlomoColors.AccentDeep)
            }
        } else if (!isTrash) {
            TextButton(onClick = onStartCapture) {
                Text("立即速记一条", color = FlomoColors.AccentDeep, fontWeight = FontWeight.SemiBold)
            }
        }
    }
}
