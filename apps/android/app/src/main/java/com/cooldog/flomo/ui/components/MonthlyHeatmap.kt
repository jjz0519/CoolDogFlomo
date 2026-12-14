package com.cooldog.flomo.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.ChevronLeft
import androidx.compose.material.icons.outlined.ChevronRight
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.ui.theme.FlomoColors
import uniffi.core_uniffi.FfiHeatmapDay
import uniffi.core_uniffi.FfiMonthStats
import java.time.LocalDate
import java.time.ZoneId

private val WEEKDAYS = listOf("一", "二", "三", "四", "五", "六", "日")
private val BUCKET_ZONE: ZoneId = ZoneId.of("Pacific/Auckland")

private data class HeatmapCell(
    val dayNum: Int,
    val day: FfiHeatmapDay,
)

@Composable
fun MonthlyHeatmap(
    monthStats: FfiMonthStats?,
    selectedDate: String?,
    isCurrentMonth: Boolean,
    onSelectDate: (String?) -> Unit,
    modifier: Modifier = Modifier,
    showNavigation: Boolean = true,
    onStepMonth: ((Int) -> Unit)? = null,
    onResetToCurrentMonth: (() -> Unit)? = null,
    onOpenAllStats: (() -> Unit)? = null,
) {
    val todayStr = remember(monthStats) {
        runCatching { LocalDate.now(BUCKET_ZONE).toString() }
            .getOrElse { LocalDate.now().toString() }
    }

    val cells: List<HeatmapCell?> = remember(monthStats) {
        if (monthStats == null || monthStats.days.isEmpty()) {
            emptyList()
        } else {
            val firstDay = runCatching { LocalDate.parse(monthStats.days.first().date) }.getOrNull()
            // Monday = 0 ... Sunday = 6
            val offset = firstDay?.let { (it.dayOfWeek.value - 1).coerceIn(0, 6) } ?: 0
            buildList {
                repeat(offset) { add(null) }
                monthStats.days.forEach { d ->
                    val num = d.date.takeLast(2).toIntOrNull() ?: 0
                    add(HeatmapCell(num, d))
                }
            }
        }
    }

    Column(modifier = modifier.fillMaxWidth()) {
        if (showNavigation) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(bottom = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    val titleText = monthStats?.let { "${it.year}年${it.month}月" } ?: "本月"
                    Text(
                        text = titleText,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        color = if (isCurrentMonth) FlomoColors.TextSecondary else FlomoColors.AccentDeep,
                        modifier = Modifier
                            .clip(RoundedCornerShape(4.dp))
                            .clickable(enabled = !isCurrentMonth && onResetToCurrentMonth != null) {
                                onResetToCurrentMonth?.invoke()
                            }
                            .padding(horizontal = 2.dp, vertical = 1.dp),
                    )
                    if (onStepMonth != null) {
                        Spacer(Modifier.width(4.dp))
                        Box(
                            modifier = Modifier
                                .size(22.dp)
                                .clip(RoundedCornerShape(4.dp))
                                .clickable { onStepMonth(-1) },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                Icons.Outlined.ChevronLeft,
                                contentDescription = "上个月",
                                tint = FlomoColors.TextMuted,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                        Box(
                            modifier = Modifier
                                .size(22.dp)
                                .clip(RoundedCornerShape(4.dp))
                                .clickable { onStepMonth(1) },
                            contentAlignment = Alignment.Center,
                        ) {
                            Icon(
                                Icons.Outlined.ChevronRight,
                                contentDescription = "下个月",
                                tint = FlomoColors.TextMuted,
                                modifier = Modifier.size(16.dp),
                            )
                        }
                    }
                }

                if (onOpenAllStats != null) {
                    Text(
                        text = "全部月份 ›",
                        fontSize = 11.5.sp,
                        color = FlomoColors.TextMuted,
                        modifier = Modifier
                            .clip(RoundedCornerShape(4.dp))
                            .clickable { onOpenAllStats() }
                            .padding(horizontal = 4.dp, vertical = 2.dp),
                    )
                }
            }
        }

        // Weekday header
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(bottom = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            WEEKDAYS.forEach { w ->
                Text(
                    text = w,
                    fontSize = 11.sp,
                    color = FlomoColors.TextMuted,
                    textAlign = TextAlign.Center,
                    modifier = Modifier.weight(1f),
                )
            }
        }

        // Calendar grid rows
        val rows = cells.chunked(7)
        Column(verticalArrangement = Arrangement.spacedBy(3.dp)) {
            rows.forEach { row ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(2.dp),
                ) {
                    row.forEach { cell ->
                        if (cell == null) {
                            Spacer(
                                modifier = Modifier
                                    .weight(1f)
                                    .aspectRatio(1f),
                            )
                        } else {
                            val isSelected = selectedDate == cell.day.date
                            val isToday = cell.day.date == todayStr
                            val hasNotes = cell.day.count > 0u
                            val dotCount = cell.day.dotCount.toInt().coerceIn(0, 5)
                            val cellBg = when {
                                isToday && isSelected -> FlomoColors.Accent.copy(alpha = 0.24f)
                                isToday -> FlomoColors.Accent.copy(alpha = 0.18f)
                                isSelected -> FlomoColors.Accent.copy(alpha = 0.14f)
                                else -> Color.Transparent
                            }
                            val numColor = when {
                                isToday || isSelected -> FlomoColors.AccentDeep
                                hasNotes -> FlomoColors.TextPrimary
                                else -> FlomoColors.TextMuted
                            }
                            val numWeight = when {
                                isToday || isSelected -> FontWeight.Bold
                                hasNotes -> FontWeight.SemiBold
                                else -> FontWeight.Medium
                            }

                            Box(
                                modifier = Modifier
                                    .weight(1f)
                                    .aspectRatio(1f)
                                    .clip(CircleShape)
                                    .background(cellBg)
                                    .then(
                                        if (isSelected) {
                                            Modifier.border(1.5.dp, FlomoColors.AccentDeep, CircleShape)
                                        } else {
                                            Modifier
                                        }
                                    )
                                    .clickable {
                                        if (isSelected) onSelectDate(null) else onSelectDate(cell.day.date)
                                    },
                                contentAlignment = Alignment.Center,
                            ) {
                                Column(
                                    horizontalAlignment = Alignment.CenterHorizontally,
                                    verticalArrangement = Arrangement.Center,
                                ) {
                                    Text(
                                        text = cell.dayNum.toString(),
                                        fontSize = 14.sp,
                                        lineHeight = 16.sp,
                                        fontWeight = numWeight,
                                        color = numColor,
                                    )
                                    Spacer(Modifier.height(2.dp))
                                    Row(
                                        modifier = Modifier.height(4.dp),
                                        horizontalArrangement = Arrangement.spacedBy(1.5.dp),
                                        verticalAlignment = Alignment.CenterVertically,
                                    ) {
                                        repeat(dotCount) {
                                            Box(
                                                modifier = Modifier
                                                    .size(3.5.dp)
                                                    .clip(CircleShape)
                                                    .background(FlomoColors.AccentStrong),
                                            )
                                        }
                                    }
                                }
                            }
                        }
                    }
                    repeat(7 - row.size) {
                        Spacer(
                            modifier = Modifier
                                .weight(1f)
                                .aspectRatio(1f),
                        )
                    }
                }
            }
        }
    }
}
