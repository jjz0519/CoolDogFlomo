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
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import com.cooldog.flomo.ui.theme.FlomoColors
import uniffi.core_uniffi.FfiCalendarStatsBundle

@Composable
fun CalendarStatsSheet(
    bundle: FfiCalendarStatsBundle?,
    selectedDate: String?,
    onSelectDate: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val years = bundle?.years.orEmpty()
    var activeYear by remember(bundle) {
        mutableIntStateOf(bundle?.currentYear ?: years.firstOrNull()?.year ?: 2026)
    }
    val yearStats = years.find { it.year == activeYear } ?: years.firstOrNull()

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
            // Top bar
            Surface(color = FlomoColors.BgCard, shadowElevation = 1.dp) {
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(horizontal = 16.dp, vertical = 12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Text(
                        text = "全部月份与年度统计",
                        fontSize = 16.5.sp,
                        fontWeight = FontWeight.Bold,
                        color = FlomoColors.TextPrimary,
                    )
                    IconButton(onClick = onDismiss) {
                        Icon(Icons.Outlined.Close, contentDescription = "关闭")
                    }
                }
            }

            if (bundle == null) {
                Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) {
                    CircularProgressIndicator(color = FlomoColors.Accent)
                }
            } else {
                // Year chips
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(FlomoColors.BgCard)
                        .horizontalScroll(rememberScrollState())
                        .padding(horizontal = 16.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    bundle.availableYears.forEach { y ->
                        val active = y == yearStats?.year
                        Box(
                            modifier = Modifier
                                .clip(RoundedCornerShape(99.dp))
                                .background(if (active) FlomoColors.Accent else FlomoColors.BgSubtle)
                                .clickable { activeYear = y }
                                .padding(horizontal = 14.dp, vertical = 6.dp),
                        ) {
                            Text(
                                text = "${y}年",
                                fontSize = 13.sp,
                                fontWeight = FontWeight.SemiBold,
                                color = if (active) Color.White else FlomoColors.TextSecondary,
                            )
                        }
                    }
                }
                HorizontalDivider(color = FlomoColors.BorderLight)

                if (yearStats != null) {
                    LazyColumn(
                        modifier = Modifier.fillMaxSize(),
                        contentPadding = PaddingValues(14.dp),
                        verticalArrangement = Arrangement.spacedBy(12.dp),
                    ) {
                        // Yearly summary card
                        item {
                            Surface(
                                shape = RoundedCornerShape(12.dp),
                                color = FlomoColors.BgCard,
                                border = BorderStroke(1.dp, FlomoColors.BorderCard),
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Row(
                                    modifier = Modifier
                                        .fillMaxWidth()
                                        .padding(vertical = 14.dp),
                                    horizontalArrangement = Arrangement.SpaceEvenly,
                                ) {
                                    YearMetric(yearStats.memoCount.toString(), "条笔记")
                                    YearMetric(yearStats.activeDays.toString(), "活跃天数")
                                    YearMetric(formatCompactChars(yearStats.charCount), "总字数")
                                }
                            }
                        }

                        items(yearStats.months, key = { "${it.year}-${it.month}" }) { m ->
                            Surface(
                                shape = RoundedCornerShape(12.dp),
                                color = FlomoColors.BgCard,
                                border = BorderStroke(1.dp, FlomoColors.BorderCard),
                                modifier = Modifier.fillMaxWidth(),
                            ) {
                                Column(modifier = Modifier.padding(14.dp)) {
                                    Row(
                                        modifier = Modifier.fillMaxWidth(),
                                        horizontalArrangement = Arrangement.SpaceBetween,
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        Text(
                                            text = "${m.year}年${m.month}月",
                                            fontSize = 14.5.sp,
                                            fontWeight = FontWeight.Bold,
                                            color = FlomoColors.TextPrimary,
                                        )
                                        Text(
                                            text = "${m.memoCount} 条 · ${m.activeDays} 天 · ${formatCompactChars(m.charCount)} 字",
                                            fontSize = 12.sp,
                                            color = FlomoColors.TextMuted,
                                        )
                                    }
                                    Spacer(Modifier.height(10.dp))
                                    MonthlyHeatmap(
                                        monthStats = m,
                                        selectedDate = selectedDate,
                                        isCurrentMonth = m.year == bundle.currentYear && m.month == bundle.currentMonth,
                                        showNavigation = false,
                                        onSelectDate = { d ->
                                            if (d != null) {
                                                onSelectDate(d)
                                                onDismiss()
                                            }
                                        },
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

@Composable
private fun YearMetric(value: String, label: String) {
    Column(horizontalAlignment = Alignment.CenterHorizontally) {
        Text(text = value, fontSize = 20.sp, fontWeight = FontWeight.Bold, color = FlomoColors.AccentDeep)
        Text(text = label, fontSize = 11.5.sp, color = FlomoColors.TextMuted)
    }
}

private fun formatCompactChars(chars: ULong): String {
    val n = chars.toLong()
    return if (n >= 10_000L) String.format("%.1fw", n / 10_000.0) else n.toString()
}
