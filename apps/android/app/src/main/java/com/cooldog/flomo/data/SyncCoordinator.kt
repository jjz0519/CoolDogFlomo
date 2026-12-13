package com.cooldog.flomo.data

import android.content.Context
import androidx.work.BackoffPolicy
import androidx.work.Constraints
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import com.cooldog.flomo.worker.SyncWorker
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import uniffi.core_uniffi.FfiSyncReport
import java.time.Instant
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong

enum class SyncStatusKind {
    UNCONFIGURED,
    IDLE,
    SYNCING,
    SYNCED,
    OFFLINE,
    ERROR,
}

data class SyncUiStatus(
    val kind: SyncStatusKind = SyncStatusKind.UNCONFIGURED,
    val enabled: Boolean = false,
    val configured: Boolean = false,
    val lastSyncAt: String? = null,
    val lastError: String? = null,
    val pendingCount: Long = 0L,
)

class SyncCoordinator(
    private val appContext: Context,
    private val repository: CoolDogRepository,
    private val prefs: AppPrefs,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val syncMutex = Mutex()
    private val configGen = AtomicLong(1L)

    private var debounceJob: Job? = null
    private var periodicForegroundJob: Job? = null
    private var lastResumePullMs: Long = 0L

    private val _status = MutableStateFlow(buildInitialStatus())
    val status: StateFlow<SyncUiStatus> = _status.asStateFlow()

    private val _remoteChanges = MutableSharedFlow<FfiSyncReport>(extraBufferCapacity = 8)
    val remoteChanges: SharedFlow<FfiSyncReport> = _remoteChanges.asSharedFlow()

    private fun buildInitialStatus(): SyncUiStatus {
        val cfg = prefs.getSyncConfig()
        return SyncUiStatus(
            kind = if (cfg.isReady) SyncStatusKind.IDLE else SyncStatusKind.UNCONFIGURED,
            enabled = cfg.enabled,
            configured = cfg.isConfigured,
            lastSyncAt = prefs.lastSyncAt,
            lastError = null,
            pendingCount = 0L,
        )
    }

    fun start() {
        scope.launch {
            refreshPendingCount()
            val cfg = prefs.getSyncConfig()
            configureBackgroundSchedule(cfg.isReady)
            if (cfg.isReady) {
                executeSyncInternal(pullOnly = false)
            }
        }
    }

    fun onAppForegrounded() {
        startForegroundPeriodicLoop()
        val cfg = prefs.getSyncConfig()
        if (!cfg.isReady) return
        val now = System.currentTimeMillis()
        if (now - lastResumePullMs < FOCUS_COOLDOWN_MS) return
        lastResumePullMs = now
        scope.launch {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            executeSyncInternal(pullOnly = pending == 0L)
        }
    }

    fun onAppBackgrounded() {
        periodicForegroundJob?.cancel()
        periodicForegroundJob = null
        val cfg = prefs.getSyncConfig()
        if (cfg.isReady) {
            scope.launch {
                val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
                if (pending > 0L) {
                    enqueueOneOffBackgroundSync()
                }
            }
        }
    }

    fun notifyLocalWrite() {
        scope.launch {
            refreshPendingCount()
            val cfg = prefs.getSyncConfig()
            if (!cfg.isReady) return@launch
            debounceJob?.cancel()
            debounceJob = scope.launch {
                delay(WRITE_DEBOUNCE_MS)
                val res = executeSyncInternal(pullOnly = false)
                if (res.isFailure) {
                    // Ensure WorkManager retries silently once connectivity recovers
                    enqueueOneOffBackgroundSync()
                }
            }
        }
    }

    fun onConfigChanged() {
        configGen.incrementAndGet()
        val cfg = prefs.getSyncConfig()
        configureBackgroundSchedule(cfg.isReady)
        scope.launch {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            _status.value = _status.value.copy(
                kind = if (cfg.isReady) SyncStatusKind.IDLE else SyncStatusKind.UNCONFIGURED,
                enabled = cfg.enabled,
                configured = cfg.isConfigured,
                lastError = null,
                pendingCount = pending,
            )
            if (cfg.isReady) {
                executeSyncInternal(pullOnly = false)
            }
        }
    }

    suspend fun syncNow(): Result<FfiSyncReport> = executeSyncInternal(pullOnly = false)

    suspend fun forceFullResync(): Result<FfiSyncReport> {
        return syncMutex.withLock {
            runCatching {
                repository.prepareFullResync()
            }.onFailure { err ->
                return Result.failure(err)
            }
            executeSyncLocked(pullOnly = false)
        }
    }

    suspend fun runBackgroundWorkerSync(): Result<FfiSyncReport> {
        val cfg = prefs.getSyncConfig()
        if (!cfg.isReady) {
            return Result.failure(IllegalStateException("sync not ready"))
        }
        return executeSyncInternal(pullOnly = false)
    }

    private fun startForegroundPeriodicLoop() {
        periodicForegroundJob?.cancel()
        periodicForegroundJob = scope.launch {
            while (isActive) {
                delay(FOREGROUND_PERIODIC_MS)
                if (prefs.getSyncConfig().isReady) {
                    executeSyncInternal(pullOnly = false)
                }
            }
        }
    }

    private suspend fun refreshPendingCount() {
        val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
        _status.value = _status.value.copy(pendingCount = pending)
    }

    private suspend fun executeSyncInternal(pullOnly: Boolean): Result<FfiSyncReport> =
        syncMutex.withLock { executeSyncLocked(pullOnly) }

    private suspend fun executeSyncLocked(pullOnly: Boolean): Result<FfiSyncReport> {
        val genBefore = configGen.get()
        val cfg = prefs.getSyncConfig()
        val token = prefs.loadMasterToken()
        if (!cfg.isReady || token.isNullOrBlank()) {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            _status.value = SyncUiStatus(
                kind = SyncStatusKind.UNCONFIGURED,
                enabled = cfg.enabled,
                configured = cfg.isConfigured,
                lastSyncAt = prefs.lastSyncAt,
                lastError = null,
                pendingCount = pending,
            )
            return Result.failure(IllegalStateException("云端同步未启用或配置不完整"))
        }

        _status.value = _status.value.copy(
            kind = SyncStatusKind.SYNCING,
            enabled = true,
            configured = true,
            lastError = null,
        )

        val result = runCatching {
            repository.syncOnce(
                serverUrl = cfg.serverUrl,
                masterToken = token,
                deviceName = cfg.deviceName,
                pullOnly = pullOnly,
            )
        }

        if (configGen.get() != genBefore) {
            return result
        }

        val pendingAfter = runCatching { repository.countPendingSync() }.getOrDefault(0L)
        return result.fold(
            onSuccess = { report ->
                val nowIso = Instant.now().toString()
                prefs.lastSyncAt = nowIso
                if (report.failedUploads > 0uL) {
                    val errText = "${report.failedUploads} 张图片上传失败：${report.uploadError ?: "未知错误"}"
                    _status.value = SyncUiStatus(
                        kind = SyncStatusKind.ERROR,
                        enabled = true,
                        configured = true,
                        lastSyncAt = nowIso,
                        lastError = errText,
                        pendingCount = pendingAfter,
                    )
                } else {
                    _status.value = SyncUiStatus(
                        kind = SyncStatusKind.SYNCED,
                        enabled = true,
                        configured = true,
                        lastSyncAt = nowIso,
                        lastError = null,
                        pendingCount = pendingAfter,
                    )
                }
                if (report.hasRemoteChanges) {
                    _remoteChanges.tryEmit(report)
                }
                Result.success(report)
            },
            onFailure = { err ->
                val msg = err.message ?: err.toString()
                val kind = if (isLikelyOffline(msg)) SyncStatusKind.OFFLINE else SyncStatusKind.ERROR
                _status.value = SyncUiStatus(
                    kind = kind,
                    enabled = true,
                    configured = true,
                    lastSyncAt = prefs.lastSyncAt,
                    lastError = msg,
                    pendingCount = pendingAfter,
                )
                Result.failure(err)
            },
        )
    }

    private fun configureBackgroundSchedule(enabled: Boolean) {
        val wm = WorkManager.getInstance(appContext)
        if (!enabled) {
            wm.cancelUniqueWork(WORK_PERIODIC_SYNC)
            wm.cancelUniqueWork(WORK_ONE_OFF_SYNC)
            return
        }
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build()
        val request = PeriodicWorkRequestBuilder<SyncWorker>(15, TimeUnit.MINUTES)
            .setConstraints(constraints)
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 30, TimeUnit.SECONDS)
            .build()
        wm.enqueueUniquePeriodicWork(
            WORK_PERIODIC_SYNC,
            ExistingPeriodicWorkPolicy.KEEP,
            request,
        )
    }

    private fun enqueueOneOffBackgroundSync() {
        val constraints = Constraints.Builder()
            .setRequiredNetworkType(NetworkType.CONNECTED)
            .build()
        val request = OneTimeWorkRequestBuilder<SyncWorker>()
            .setConstraints(constraints)
            .setBackoffCriteria(BackoffPolicy.EXPONENTIAL, 15, TimeUnit.SECONDS)
            .build()
        WorkManager.getInstance(appContext).enqueueUniqueWork(
            WORK_ONE_OFF_SYNC,
            ExistingWorkPolicy.REPLACE,
            request,
        )
    }

    private fun isLikelyOffline(msg: String): Boolean {
        val lower = msg.lowercase()
        return lower.contains("dns") ||
            lower.contains("connect") ||
            lower.contains("timed out") ||
            lower.contains("timeout") ||
            lower.contains("network") ||
            lower.contains("unreachable") ||
            lower.contains("无法连接")
    }

    companion object {
        private const val WRITE_DEBOUNCE_MS = 2_000L
        private const val FOCUS_COOLDOWN_MS = 10_000L
        private const val FOREGROUND_PERIODIC_MS = 300_000L // 5 minutes per DESIGN.md Section 5
        private const val WORK_PERIODIC_SYNC = "cooldog_periodic_sync"
        private const val WORK_ONE_OFF_SYNC = "cooldog_one_off_sync"
    }
}
