package com.cooldog.flomo.ui.components

import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.AutoAwesome
import androidx.compose.material.icons.outlined.CloudDone
import androidx.compose.material.icons.outlined.CloudOff
import androidx.compose.material.icons.outlined.DarkMode
import androidx.compose.material.icons.outlined.DeleteOutline
import androidx.compose.material.icons.outlined.Description
import androidx.compose.material.icons.outlined.ErrorOutline
import androidx.compose.material.icons.outlined.Explore
import androidx.compose.material.icons.outlined.LightMode
import androidx.compose.material.icons.outlined.Settings
import androidx.compose.material.icons.outlined.StarOutline
import androidx.compose.material.icons.outlined.Sync
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ModalDrawerSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.R
import com.cooldog.flomo.data.SyncStatusKind
import com.cooldog.flomo.data.SyncUiStatus
import com.cooldog.flomo.ui.state.MainUiState
import com.cooldog.flomo.ui.state.NavView
import com.cooldog.flomo.ui.theme.FlomoColors

@Composable
fun DrawerContent(
    state: MainUiState,
    isDarkTheme: Boolean,
    onSelectView: (NavView) -> Unit,
    onSelectDate: (String?) -> Unit,
    onStepMonth: (Int) -> Unit,
    onResetMonth: () -> Unit,
    onOpenAllStats: () -> Unit,
    onSelectTag: (String) -> Unit,
    onToggleTagPin: (String) -> Unit,
    onRenameTag: (String, String) -> Unit,
    onCleanEmptyTags: () -> Unit,
    onOpenSettings: () -> Unit,
    onToggleDarkMode: () -> Unit,
    onTriggerSync: () -> Unit,
) {
    ModalDrawerSheet(
        drawerContainerColor = FlomoColors.BgCanvas,
        drawerContentColor = FlomoColors.TextPrimary,
        modifier = Modifier.width(308.dp),
    ) {
        Column(
            modifier = Modifier
                .fillMaxHeight()
                .statusBarsPadding()
                .navigationBarsPadding()
                .padding(horizontal = 14.dp, vertical = 10.dp),
        ) {
            // Brand Header
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(bottom = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier.weight(1f),
                ) {
                    Image(
                        painter = painterResource(id = R.drawable.ic_brand_logo),
                        contentDescription = "CoolDogFlomo",
                        modifier = Modifier
                            .size(24.dp)
                            .clip(RoundedCornerShape(6.dp)),
                    )
                    Spacer(Modifier.width(7.dp))
                    Text(
                        text = "CoolDogFlomo",
                        fontSize = 15.5.sp,
                        fontWeight = FontWeight.Bold,
                        color = FlomoColors.TextPrimary,
                        maxLines = 1,
                        overflow = TextOverflow.Ellipsis,
                    )
                }

                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    SyncStatusPill(
                        syncStatus = state.syncStatus,
                        onClick = {
                            if (state.syncStatus.kind == SyncStatusKind.UNCONFIGURED) {
                                onOpenSettings()
                            } else if (state.syncStatus.kind != SyncStatusKind.SYNCING) {
                                onTriggerSync()
                            }
                        },
                    )
                    IconButton(
                        onClick = onOpenSettings,
                        modifier = Modifier.size(30.dp),
                    ) {
                        Icon(
                            imageVector = Icons.Outlined.Settings,
                            contentDescription = "设置",
                            tint = FlomoColors.TextMuted,
                            modifier = Modifier.size(18.dp),
                        )
                    }
                }
            }

            // Scrollable middle content
            Column(
                modifier = Modifier
                    .weight(1f)
                    .verticalScroll(rememberScrollState()),
            ) {
                // 3-Item Overview Stats (Matching Desktop & Flomo Mobile)
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 6.dp),
                    horizontalArrangement = Arrangement.SpaceEvenly,
                ) {
                    StatCell(
                        number = state.stats.totalMemos.toString(),
                        label = "笔记",
                        modifier = Modifier.weight(1f),
                    )
                    StatCell(
                        number = state.stats.totalTags.toString(),
                        label = "标签",
                        modifier = Modifier.weight(1f),
                    )
                    StatCell(
                        number = state.stats.totalDays.toString(),
                        label = "天",
                        onClick = onOpenAllStats,
                        modifier = Modifier.weight(1f),
                    )
                }

                // Monthly Calendar Heatmap
                MonthlyHeatmap(
                    monthStats = state.monthHeatmap,
                    selectedDate = state.selectedDate,
                    isCurrentMonth = state.isCurrentMonth,
                    onSelectDate = onSelectDate,
                    onStepMonth = onStepMonth,
                    onResetToCurrentMonth = onResetMonth,
                    onOpenAllStats = onOpenAllStats,
                    modifier = Modifier.padding(top = 4.dp, bottom = 10.dp),
                )

                HorizontalDivider(color = FlomoColors.BorderLight)
                Spacer(Modifier.height(10.dp))

                // Core View Navigation Items
                DrawerNavItem(
                    icon = Icons.Outlined.Description,
                    label = "全部笔记",
                    active = state.activeView == NavView.ALL &&
                        state.selectedTags.isEmpty() &&
                        state.selectedDate == null,
                    prominent = true,
                    onClick = { onSelectView(NavView.ALL) },
                )
                DrawerNavItem(
                    icon = Icons.Outlined.StarOutline,
                    label = "置顶与星标",
                    active = state.activeView == NavView.PINNED_STARRED,
                    prominent = true,
                    onClick = { onSelectView(NavView.PINNED_STARRED) },
                )
                DrawerNavItem(
                    icon = Icons.Outlined.AutoAwesome,
                    label = "每日回顾",
                    active = state.activeView == NavView.DAILY_REVIEW,
                    prominent = true,
                    onClick = { onSelectView(NavView.DAILY_REVIEW) },
                )
                DrawerNavItem(
                    icon = Icons.Outlined.Explore,
                    label = "随机漫步",
                    active = state.activeView == NavView.RANDOM_WALK,
                    prominent = true,
                    onClick = { onSelectView(NavView.RANDOM_WALK) },
                )

                Spacer(Modifier.height(10.dp))
                HorizontalDivider(color = FlomoColors.BorderLight)
                Spacer(Modifier.height(8.dp))

                // Hierarchical Multi-Level Tag Tree
                TagTreeSection(
                    tagTree = state.tagTree,
                    selectedTags = state.selectedTags,
                    onSelectTag = onSelectTag,
                    onTogglePinTag = onToggleTagPin,
                    onRenameTag = onRenameTag,
                    onCleanEmptyTags = onCleanEmptyTags,
                )
            }

            // Footer: Trash + Quick Dark Mode Toggle
            HorizontalDivider(color = FlomoColors.BorderLight, modifier = Modifier.padding(vertical = 6.dp))
            Row(
                modifier = Modifier.fillMaxWidth(),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                DrawerNavItem(
                    icon = Icons.Outlined.DeleteOutline,
                    label = "回收站",
                    badge = if (state.stats.trashCount > 0u) state.stats.trashCount.toString() else null,
                    active = state.activeView == NavView.TRASH,
                    onClick = { onSelectView(NavView.TRASH) },
                    modifier = Modifier.weight(1f),
                )
                Box(
                    modifier = Modifier
                        .size(38.dp)
                        .clip(RoundedCornerShape(8.dp))
                        .background(FlomoColors.BgSubtle)
                        .clickable { onToggleDarkMode() },
                    contentAlignment = Alignment.Center,
                ) {
                    Icon(
                        imageVector = if (isDarkTheme) Icons.Outlined.LightMode else Icons.Outlined.DarkMode,
                        contentDescription = if (isDarkTheme) "切换浅色模式" else "切换夜间模式",
                        tint = FlomoColors.TextSecondary,
                        modifier = Modifier.size(19.dp),
                    )
                }
            }
        }
    }
}

@Composable
private fun StatCell(
    number: String,
    label: String,
    modifier: Modifier = Modifier,
    onClick: (() -> Unit)? = null,
) {
    Column(
        modifier = modifier
            .clip(RoundedCornerShape(8.dp))
            .then(if (onClick != null) Modifier.clickable { onClick() } else Modifier)
            .padding(vertical = 4.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Text(
            text = number,
            fontSize = 20.sp,
            fontWeight = FontWeight.Bold,
            color = FlomoColors.TextPrimary,
        )
        Text(
            text = label,
            fontSize = 11.5.sp,
            color = FlomoColors.TextMuted,
        )
    }
}

@Composable
private fun DrawerNavItem(
    icon: ImageVector,
    label: String,
    active: Boolean,
    badge: String? = null,
    prominent: Boolean = false,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(if (prominent) 10.dp else 8.dp)
    Row(
        modifier = modifier
            .fillMaxWidth()
            .padding(vertical = if (prominent) 2.dp else 1.dp)
            .clip(shape)
            .background(if (active) FlomoColors.Accent else Color.Transparent)
            .clickable { onClick() }
            .padding(
                horizontal = if (prominent) 12.dp else 10.dp,
                vertical = if (prominent) 11.dp else 9.dp,
            ),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = when {
                active -> Color.White
                prominent -> FlomoColors.IconProminent
                else -> FlomoColors.TextSecondary
            },
            modifier = Modifier.size(if (prominent) 22.dp else 18.dp),
        )
        Spacer(Modifier.width(if (prominent) 12.dp else 10.dp))
        Text(
            text = label,
            fontSize = if (prominent) 16.sp else 14.sp,
            fontWeight = when {
                active && prominent -> FontWeight.Bold
                prominent -> FontWeight.SemiBold
                else -> FontWeight.Medium
            },
            color = if (active) Color.White else FlomoColors.TextPrimary,
            modifier = Modifier.weight(1f),
        )
        if (badge != null) {
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(99.dp))
                    .background(if (active) Color.White.copy(alpha = 0.25f) else FlomoColors.BgHover)
                    .padding(horizontal = 7.dp, vertical = 1.dp),
            ) {
                Text(
                    text = badge,
                    fontSize = 11.sp,
                    fontWeight = FontWeight.SemiBold,
                    color = if (active) Color.White else FlomoColors.TextSecondary,
                )
            }
        }
    }
}

@Composable
fun SyncStatusPill(
    syncStatus: SyncUiStatus,
    onClick: () -> Unit,
) {
    val (bg, fg, icon, text) = when (syncStatus.kind) {
        SyncStatusKind.UNCONFIGURED -> Quad(
            FlomoColors.BgHover,
            FlomoColors.TextMuted,
            Icons.Outlined.CloudOff,
            "本地",
        )
        SyncStatusKind.SYNCING -> Quad(
            FlomoColors.SyncBusyBg,
            FlomoColors.SyncBusyText,
            Icons.Outlined.Sync,
            "同步中",
        )
        SyncStatusKind.OFFLINE -> Quad(
            FlomoColors.WarningBg,
            FlomoColors.WarningText,
            Icons.Outlined.CloudOff,
            if (syncStatus.pendingCount > 0) "离线(${syncStatus.pendingCount})" else "离线",
        )
        SyncStatusKind.ERROR -> Quad(
            FlomoColors.SyncErrBg,
            FlomoColors.SyncErrText,
            Icons.Outlined.ErrorOutline,
            "异常",
        )
        SyncStatusKind.SYNCED, SyncStatusKind.IDLE -> Quad(
            FlomoColors.BgActive,
            FlomoColors.AccentDeep,
            Icons.Outlined.CloudDone,
            if (syncStatus.pendingCount > 0) "已同步(${syncStatus.pendingCount})" else "已同步",
        )
    }

    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(99.dp))
            .background(bg)
            .clickable { onClick() }
            .padding(horizontal = 8.dp, vertical = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(4.dp),
    ) {
        Icon(
            imageVector = icon,
            contentDescription = null,
            tint = fg,
            modifier = Modifier.size(12.dp),
        )
        Text(
            text = text,
            fontSize = 11.sp,
            fontWeight = FontWeight.Medium,
            color = fg,
        )
    }
}

private data class Quad<A, B, C, D>(val first: A, val second: B, val third: C, val fourth: D)
