package com.cooldog.flomo.ui.components

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.windowInsetsPadding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.outlined.CheckCircle
import androidx.compose.material.icons.outlined.Close
import androidx.compose.material.icons.outlined.CloudDownload
import androidx.compose.material.icons.outlined.CloudSync
import androidx.compose.material.icons.outlined.Key
import androidx.compose.material.icons.outlined.Refresh
import androidx.compose.material.icons.outlined.Save
import androidx.compose.material.icons.outlined.Visibility
import androidx.compose.material.icons.outlined.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.cooldog.flomo.data.SyncSettingsConfig
import com.cooldog.flomo.data.SyncStatusKind
import com.cooldog.flomo.data.SyncUiStatus
import com.cooldog.flomo.ui.theme.FlomoColors
import com.cooldog.flomo.ui.theme.ThemeMode
import com.cooldog.flomo.ui.theme.safeBottomWithImeWindowInsets
import com.cooldog.flomo.ui.theme.safeHorizontalWindowInsets
import com.cooldog.flomo.ui.theme.safeTopHorizontalWindowInsets
import com.cooldog.flomo.util.TimeFormat
import kotlinx.coroutines.launch
import uniffi.core_uniffi.FfiReviewRule

private val REVIEW_RANGE_OPTIONS = listOf(
    "all" to "全部时间",
    "1y" to "近 1 年",
    "6m" to "近半年",
    "3m" to "近 3 个月",
    "30d" to "近 30 天",
)

private val FONT_SCALE_OPTIONS = listOf(
    0.9f to "紧凑",
    1.0f to "标准",
    1.1f to "舒适",
    1.2f to "偏大",
)

@Composable
fun SettingsSheet(
    syncConfig: SyncSettingsConfig,
    syncStatus: SyncUiStatus,
    reviewRule: FfiReviewRule,
    launchToCapture: Boolean,
    memoFontScale: Float,
    themeMode: ThemeMode,
    onTestConnection: suspend (serverUrl: String, tokenInput: String, deviceName: String) -> Result<Unit>,
    onSaveSyncSettings: suspend (enabled: Boolean, serverUrl: String, tokenInput: String, deviceName: String) -> Result<Unit>,
    onClearSyncToken: () -> Unit,
    onTriggerSyncNow: () -> Unit,
    onTriggerRePullCloud: () -> Unit,
    onTriggerFullResync: () -> Unit,
    onSaveReviewRule: (FfiReviewRule) -> Unit,
    onSetLaunchToCapture: (Boolean) -> Unit,
    onSetMemoFontScale: (Float) -> Unit,
    onSetThemeMode: (ThemeMode) -> Unit,
    onToast: (String) -> Unit,
    onDismiss: () -> Unit,
) {
    val scope = rememberCoroutineScope()

    // Initialize once when SettingsSheet opens so background sync status updates never clobber edits.
    var syncEnabled by remember { mutableStateOf(syncConfig.enabled) }
    var serverUrl by remember { mutableStateOf(syncConfig.serverUrl) }
    var deviceName by remember { mutableStateOf(syncConfig.deviceName) }
    var tokenInput by remember { mutableStateOf("") }
    var tokenVisible by remember { mutableStateOf(false) }

    var testing by remember { mutableStateOf(false) }
    var saving by remember { mutableStateOf(false) }
    var feedbackSuccess by remember { mutableStateOf<String?>(null) }
    var feedbackError by remember { mutableStateOf<String?>(null) }
    var confirmFullResync by remember { mutableStateOf(false) }
    var confirmClearToken by remember { mutableStateOf(false) }

    var dailyCountText by remember(reviewRule) { mutableStateOf(reviewRule.dailyCount.toString()) }
    var reviewRange by remember(reviewRule) { mutableStateOf(reviewRule.range) }
    var whitelistText by remember(reviewRule) { mutableStateOf(reviewRule.tagWhitelist.joinToString(", ")) }
    var blacklistText by remember(reviewRule) { mutableStateOf(reviewRule.tagBlacklist.joinToString(", ")) }

    var quickLaunch by remember(launchToCapture) { mutableStateOf(launchToCapture) }
    var fontScale by remember(memoFontScale) { mutableFloatStateOf(memoFontScale) }
    var selectedThemeMode by remember(themeMode) { mutableStateOf(themeMode) }

    BackHandler(enabled = !confirmFullResync && !confirmClearToken, onBack = onDismiss)

    fun splitTags(raw: String): List<String> =
        raw.split(',', '，', '\n')
            .map { it.trim().removePrefix("#") }
            .filter { it.isNotEmpty() }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(FlomoColors.BgCanvas),
    ) {
        // Top bar
        Surface(color = FlomoColors.BgCard, shadowElevation = 1.dp) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .windowInsetsPadding(safeTopHorizontalWindowInsets())
                    .padding(horizontal = 16.dp, vertical = 10.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = "设置",
                    fontSize = 17.sp,
                    fontWeight = FontWeight.Bold,
                    color = FlomoColors.TextPrimary,
                )
                IconButton(onClick = onDismiss) {
                    Icon(Icons.Outlined.Close, contentDescription = "关闭", tint = FlomoColors.TextPrimary)
                }
            }
        }

        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .windowInsetsPadding(safeHorizontalWindowInsets())
                .windowInsetsPadding(safeBottomWithImeWindowInsets())
                .verticalScroll(rememberScrollState())
                .padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(14.dp),
        ) {
            // Section 1: Cloud Sync (Phase 2)
            SettingsCard(title = "云端增量同步（Phase 2）") {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("开启静默双向同步", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                        Text(
                            text = "本地优先存储，联网后自动与 Cloud Run / Windows 桌面端同步",
                            fontSize = 12.sp,
                            color = FlomoColors.TextMuted,
                        )
                    }
                    Switch(
                        checked = syncEnabled,
                        onCheckedChange = { syncEnabled = it },
                        colors = SwitchDefaults.colors(checkedTrackColor = FlomoColors.Accent),
                    )
                }

                // Live sync status summary
                Row(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(8.dp))
                        .background(FlomoColors.BgCanvas)
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    SyncStatusPill(
                        syncStatus = syncStatus,
                        onClick = {
                            if (syncStatus.kind != SyncStatusKind.UNCONFIGURED &&
                                syncStatus.kind != SyncStatusKind.SYNCING
                            ) {
                                onTriggerSyncNow()
                            }
                        },
                    )
                    Text(
                        text = buildString {
                            if (syncStatus.lastSyncAt != null) {
                                append("上次同步：${TimeFormat.formatDeviceTimestamp(syncStatus.lastSyncAt)}")
                            } else {
                                append("尚未同步")
                            }
                            if (syncStatus.pendingCount > 0) {
                                append(" · 待传 ${syncStatus.pendingCount}")
                            }
                        },
                        fontSize = 11.5.sp,
                        color = FlomoColors.TextMuted,
                    )
                }

                if (!syncStatus.lastError.isNullOrBlank()) {
                    Text(
                        text = "最近错误：${syncStatus.lastError}",
                        fontSize = 12.sp,
                        color = FlomoColors.Danger,
                    )
                }

                OutlinedTextField(
                    value = serverUrl,
                    onValueChange = { serverUrl = it },
                    label = { Text("Cloud Run 服务器地址") },
                    placeholder = { Text("https://your-service.run.app") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = tokenInput,
                    onValueChange = { tokenInput = it },
                    label = {
                        Text(
                            if (syncConfig.hasToken) "MASTER_API_TOKEN（已加密存于 Keystore，留空保持不变）"
                            else "MASTER_API_TOKEN（256-bit 同步密钥）"
                        )
                    },
                    placeholder = { Text(if (syncConfig.hasToken) "••••••••••••" else "输入同步密钥") },
                    singleLine = true,
                    visualTransformation = if (tokenVisible) VisualTransformation.None else PasswordVisualTransformation(),
                    trailingIcon = {
                        IconButton(onClick = { tokenVisible = !tokenVisible }) {
                            Icon(
                                if (tokenVisible) Icons.Outlined.VisibilityOff else Icons.Outlined.Visibility,
                                contentDescription = "显示/隐藏密钥",
                                modifier = Modifier.size(18.dp),
                            )
                        }
                    },
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = deviceName,
                    onValueChange = { deviceName = it },
                    label = { Text("设备名称（用于冲突副本标注）") },
                    singleLine = true,
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )

                if (feedbackSuccess != null) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Outlined.CheckCircle, contentDescription = null, tint = FlomoColors.AccentDeep, modifier = Modifier.size(16.dp))
                        Spacer(Modifier.width(5.dp))
                        Text(feedbackSuccess!!, fontSize = 12.5.sp, color = FlomoColors.AccentDeep)
                    }
                }
                if (feedbackError != null) {
                    Text(feedbackError!!, fontSize = 12.5.sp, color = FlomoColors.Danger)
                }

                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    OutlinedButton(
                        onClick = {
                            if (testing) return@OutlinedButton
                            testing = true
                            feedbackSuccess = null
                            feedbackError = null
                            scope.launch {
                                onTestConnection(serverUrl, tokenInput, deviceName)
                                    .onSuccess { feedbackSuccess = "连接成功！服务器与密钥均有效。" }
                                    .onFailure { feedbackError = it.message ?: it.toString() }
                                testing = false
                            }
                        },
                        enabled = !testing && serverUrl.isNotBlank(),
                        border = BorderStroke(1.dp, FlomoColors.BorderLight),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.weight(1f),
                    ) {
                        if (testing) {
                            CircularProgressIndicator(modifier = Modifier.size(15.dp), strokeWidth = 2.dp)
                        } else {
                            Text("测试连接", fontSize = 13.sp, color = FlomoColors.TextPrimary)
                        }
                    }

                    Button(
                        onClick = {
                            if (saving) return@Button
                            saving = true
                            feedbackSuccess = null
                            feedbackError = null
                            scope.launch {
                                val savedNewToken = tokenInput.trim().isNotEmpty()
                                onSaveSyncSettings(syncEnabled, serverUrl, tokenInput, deviceName)
                                    .onSuccess {
                                        tokenInput = ""
                                        feedbackSuccess = if (savedNewToken) {
                                            "已保存同步配置（密钥已加密存入 Android Keystore）"
                                        } else {
                                            "已保存同步配置"
                                        }
                                        onToast("同步设置已保存")
                                    }
                                    .onFailure { feedbackError = it.message ?: it.toString() }
                                saving = false
                            }
                        },
                        enabled = !saving,
                        colors = ButtonDefaults.buttonColors(containerColor = FlomoColors.Accent),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.weight(1f),
                    ) {
                        Icon(Icons.Outlined.Save, contentDescription = null, modifier = Modifier.size(15.dp))
                        Spacer(Modifier.width(5.dp))
                        Text("保存同步设置", fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    }
                }

                if (syncConfig.isConfigured) {
                    HorizontalDivider(color = FlomoColors.BorderLight)
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        OutlinedButton(
                            onClick = onTriggerSyncNow,
                            enabled = syncStatus.kind != SyncStatusKind.SYNCING,
                            border = BorderStroke(1.dp, FlomoColors.AccentSoftBorder),
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Outlined.CloudSync, contentDescription = null, tint = FlomoColors.AccentDeep, modifier = Modifier.size(15.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("立即同步", fontSize = 12.5.sp, color = FlomoColors.AccentDeep)
                        }
                        OutlinedButton(
                            onClick = onTriggerRePullCloud,
                            enabled = syncStatus.kind != SyncStatusKind.SYNCING,
                            border = BorderStroke(1.dp, FlomoColors.BorderLight),
                            shape = RoundedCornerShape(8.dp),
                            modifier = Modifier.weight(1f),
                        ) {
                            Icon(Icons.Outlined.CloudDownload, contentDescription = null, modifier = Modifier.size(15.dp))
                            Spacer(Modifier.width(4.dp))
                            Text("重新拉取云端", fontSize = 12.5.sp, color = FlomoColors.TextSecondary)
                        }
                    }
                    OutlinedButton(
                        onClick = { confirmFullResync = true },
                        enabled = syncStatus.kind != SyncStatusKind.SYNCING,
                        border = BorderStroke(1.dp, FlomoColors.BorderLight),
                        shape = RoundedCornerShape(8.dp),
                        modifier = Modifier.fillMaxWidth(),
                    ) {
                        Icon(Icons.Outlined.Refresh, contentDescription = null, modifier = Modifier.size(15.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("全量重同步（重推本地 + 重拉云端）", fontSize = 12.5.sp, color = FlomoColors.TextSecondary)
                    }
                }

                if (syncConfig.hasToken) {
                    TextButton(
                        onClick = { confirmClearToken = true },
                    ) {
                        Icon(Icons.Outlined.Key, contentDescription = null, tint = FlomoColors.Danger, modifier = Modifier.size(15.dp))
                        Spacer(Modifier.width(4.dp))
                        Text("清除 Android Keystore 中的密钥", fontSize = 12.5.sp, color = FlomoColors.Danger)
                    }
                }
            }

            // Section 2: Mobile Quick Capture & Typography
            SettingsCard(title = "移动端体验与排版") {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.SpaceBetween,
                ) {
                    Column(modifier = Modifier.weight(1f)) {
                        Text("启动时直达速记", fontSize = 14.sp, fontWeight = FontWeight.Medium)
                        Text(
                            text = "打开 App 自动弹出速记输入面板并拉起键盘",
                            fontSize = 12.sp,
                            color = FlomoColors.TextMuted,
                        )
                    }
                    Switch(
                        checked = quickLaunch,
                        onCheckedChange = {
                            quickLaunch = it
                            onSetLaunchToCapture(it)
                        },
                        colors = SwitchDefaults.colors(checkedTrackColor = FlomoColors.Accent),
                    )
                }

                HorizontalDivider(color = FlomoColors.BorderLight)

                Text("外观主题", fontSize = 13.5.sp, fontWeight = FontWeight.Medium)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    ThemeMode.entries.forEach { mode ->
                        val active = selectedThemeMode == mode
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (active) FlomoColors.AccentSoft else FlomoColors.BgCanvas)
                                .clickable {
                                    selectedThemeMode = mode
                                    onSetThemeMode(mode)
                                }
                                .padding(vertical = 8.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = mode.label,
                                fontSize = 13.sp,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (active) FlomoColors.AccentDeep else FlomoColors.TextSecondary,
                            )
                        }
                    }
                }

                HorizontalDivider(color = FlomoColors.BorderLight)

                Text("卡片正文字号", fontSize = 13.5.sp, fontWeight = FontWeight.Medium)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    FONT_SCALE_OPTIONS.forEach { (scale, label) ->
                        val active = kotlin.math.abs(fontScale - scale) < 0.03f
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(8.dp))
                                .background(if (active) FlomoColors.AccentSoft else FlomoColors.BgCanvas)
                                .clickable {
                                    fontScale = scale
                                    onSetMemoFontScale(scale)
                                }
                                .padding(vertical = 8.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = label,
                                fontSize = 13.sp,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (active) FlomoColors.AccentDeep else FlomoColors.TextSecondary,
                            )
                        }
                    }
                }
            }

            // Section 3: Daily Review Rules (Synced via settings table)
            SettingsCard(title = "每日回顾规则（双端同步）") {
                OutlinedTextField(
                    value = dailyCountText,
                    onValueChange = { v -> dailyCountText = v.filter { it.isDigit() }.take(2) },
                    label = { Text("每日回顾条数（1-50）") },
                    singleLine = true,
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Number),
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )

                Text("时间范围", fontSize = 13.sp, fontWeight = FontWeight.Medium)
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    REVIEW_RANGE_OPTIONS.forEach { (key, label) ->
                        val active = reviewRange == key
                        Box(
                            modifier = Modifier
                                .weight(1f)
                                .clip(RoundedCornerShape(7.dp))
                                .background(if (active) FlomoColors.Accent else FlomoColors.BgCanvas)
                                .clickable { reviewRange = key }
                                .padding(vertical = 7.dp),
                            contentAlignment = Alignment.Center,
                        ) {
                            Text(
                                text = label,
                                fontSize = 11.sp,
                                fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                                color = if (active) Color.White else FlomoColors.TextSecondary,
                            )
                        }
                    }
                }

                OutlinedTextField(
                    value = whitelistText,
                    onValueChange = { whitelistText = it },
                    label = { Text("标签白名单（逗号分隔，留空不限）") },
                    placeholder = { Text("例如：思考, 读书") },
                    singleLine = true,
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )

                OutlinedTextField(
                    value = blacklistText,
                    onValueChange = { blacklistText = it },
                    label = { Text("标签黑名单（逗号分隔，排除噪音）") },
                    placeholder = { Text("例如：订阅, 临时") },
                    singleLine = true,
                    colors = OutlinedTextFieldDefaults.colors(
                        focusedBorderColor = FlomoColors.Accent,
                        unfocusedBorderColor = FlomoColors.BorderLight,
                    ),
                    modifier = Modifier.fillMaxWidth(),
                )

                Button(
                    onClick = {
                        val count = (dailyCountText.toIntOrNull() ?: 6).coerceIn(1, 50).toUInt()
                        dailyCountText = count.toString()
                        onSaveReviewRule(
                            FfiReviewRule(
                                dailyCount = count,
                                range = reviewRange,
                                tagWhitelist = splitTags(whitelistText),
                                tagBlacklist = splitTags(blacklistText),
                            )
                        )
                    },
                    colors = ButtonDefaults.buttonColors(containerColor = FlomoColors.Accent),
                    shape = RoundedCornerShape(8.dp),
                    modifier = Modifier.fillMaxWidth(),
                ) {
                    Text("保存回顾规则", fontWeight = FontWeight.SemiBold)
                }
            }

            // Footer info
            Text(
                text = "CoolDogFlomo Android · 共享 Rust 内核 (core-rs + UniFFI) · 时区分桶固定 Pacific/Auckland",
                fontSize = 11.5.sp,
                color = FlomoColors.TextMuted,
                modifier = Modifier.padding(horizontal = 4.dp, vertical = 6.dp),
            )
        }
    }

    if (confirmFullResync) {
        AlertDialog(
            onDismissRequest = { confirmFullResync = false },
            containerColor = FlomoColors.BgCard,
            title = { Text("确认执行全量重同步？") },
            text = { Text("将重置本地拉取游标并把本地现有记录加入推送队列，确保本机与云端数据完全一致。") },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmFullResync = false
                        onTriggerFullResync()
                    }
                ) {
                    Text("开始重同步", color = FlomoColors.AccentDeep, fontWeight = FontWeight.SemiBold)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmFullResync = false }) { Text("取消") }
            },
        )
    }

    if (confirmClearToken) {
        AlertDialog(
            onDismissRequest = { confirmClearToken = false },
            containerColor = FlomoColors.BgCard,
            title = { Text("确认清除同步密钥？") },
            text = { Text("将从 Android Keystore 移除 MASTER_API_TOKEN 并暂停云端同步，本地笔记不受影响。") },
            confirmButton = {
                TextButton(
                    onClick = {
                        confirmClearToken = false
                        onClearSyncToken()
                        syncEnabled = false
                        tokenInput = ""
                        feedbackSuccess = null
                        feedbackError = null
                    },
                ) {
                    Text("确认清除", color = FlomoColors.Danger, fontWeight = FontWeight.SemiBold)
                }
            },
            dismissButton = {
                TextButton(onClick = { confirmClearToken = false }) { Text("取消") }
            },
        )
    }
}

@Composable
private fun SettingsCard(
    title: String,
    content: @Composable () -> Unit,
) {
    Surface(
        shape = RoundedCornerShape(12.dp),
        color = FlomoColors.BgCard,
        contentColor = FlomoColors.TextPrimary,
        border = BorderStroke(1.dp, FlomoColors.BorderCard),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Text(
                text = title,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Bold,
                color = FlomoColors.TextPrimary,
            )
            content()
        }
    }
}
