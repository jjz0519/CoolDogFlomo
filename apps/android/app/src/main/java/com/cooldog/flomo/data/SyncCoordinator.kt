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
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.core_uniffi.FfiSyncReport
import java.io.File
import java.time.Instant
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.atomic.AtomicReference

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

enum class BackgroundSyncOutcome {
    SUCCESS,
    RETRY,
    PERMANENT_FAILURE,
}

class SyncCoordinator(
    private val appContext: Context,
    private val repository: CoolDogRepository,
    private val prefs: AppPrefs,
) {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val syncMutex = Mutex()
    private val configGen = AtomicLong(1L)
    private val lastResumePullMs = AtomicLong(0L)

    private val debounceJobRef = AtomicReference<Job?>(null)
    private val periodicForegroundJobRef = AtomicReference<Job?>(null)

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
            cleanupStaleCameraTempFiles()
            runCatching { repository.warmUp() }
            refreshPendingCount()
            val cfg = prefs.getSyncConfig()
            configureBackgroundSchedule(cfg.isReady)
            if (cfg.isReady) {
                // Record startup sync timestamp so ProcessLifecycleOwner.onStart doesn't double-sync on cold launch.
                lastResumePullMs.set(System.currentTimeMillis())
                executeSyncInternal(pullOnly = false)
            }
        }
    }

    fun onAppForegrounded() {
        startForegroundPeriodicLoop()
        val cfg = prefs.getSyncConfig()
        if (!cfg.isReady) return
        val now = System.currentTimeMillis()
        val prev = lastResumePullMs.get()
        if (now - prev < FOCUS_COOLDOWN_MS) return
        if (!lastResumePullMs.compareAndSet(prev, now)) return
        scope.launch {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            executeSyncInternal(pullOnly = pending == 0L)
        }
    }

    fun onAppBackgrounded() {
        periodicForegroundJobRef.getAndSet(null)?.cancel()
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
            val nextJob = scope.launch {
                delay(WRITE_DEBOUNCE_MS)
                val res = executeSyncInternal(pullOnly = false)
                val needsRetry = res.isFailure || (res.getOrNull()?.failedUploads ?: 0uL) > 0uL
                if (needsRetry) {
                    // Ensure WorkManager retries silently once connectivity recovers
                    enqueueOneOffBackgroundSync()
                }
            }
            debounceJobRef.getAndSet(nextJob)?.cancel()
        }
    }

    fun onConfigChanged() {
        configGen.incrementAndGet()
        debounceJobRef.getAndSet(null)?.cancel()
        val cfg = prefs.getSyncConfig()
        configureBackgroundSchedule(cfg.isReady)
        scope.launch {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            _status.update {
                it.copy(
                    kind = if (cfg.isReady) SyncStatusKind.IDLE else SyncStatusKind.UNCONFIGURED,
                    enabled = cfg.enabled,
                    configured = cfg.isConfigured,
                    lastError = null,
                    pendingCount = pending,
                )
            }
            if (cfg.isReady) {
                lastResumePullMs.set(System.currentTimeMillis())
                executeSyncInternal(pullOnly = false)
            }
        }
    }

    suspend fun syncNow(): Result<FfiSyncReport> = executeSyncInternal(pullOnly = false)

    suspend fun rePullFromCloud(): Result<FfiSyncReport> {
        return syncMutex.withLock {
            runCatching {
                repository.resetSyncCursors()
            }.onFailure { err ->
                return Result.failure(err)
            }
            executeSyncLocked(pullOnly = false)
        }
    }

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

    suspend fun runBackgroundWorkerSync(): BackgroundSyncOutcome {
        val cfg = prefs.getSyncConfig()
        if (!cfg.isReady) {
            return BackgroundSyncOutcome.SUCCESS
        }
        val res = executeSyncInternal(pullOnly = false)
        return res.fold(
            onSuccess = { report ->
                if (report.failedUploads > 0uL) {
                    BackgroundSyncOutcome.RETRY
                } else {
                    BackgroundSyncOutcome.SUCCESS
                }
            },
            onFailure = { err ->
                val msg = err.message ?: err.toString()
                if (isPermanentAuthOrConfigError(msg)) {
                    BackgroundSyncOutcome.PERMANENT_FAILURE
                } else {
                    BackgroundSyncOutcome.RETRY
                }
            },
        )
    }

    private fun startForegroundPeriodicLoop() {
        val nextJob = scope.launch {
            while (isActive) {
                delay(FOREGROUND_PERIODIC_MS)
                if (prefs.getSyncConfig().isReady) {
                    executeSyncInternal(pullOnly = false)
                }
            }
        }
        periodicForegroundJobRef.getAndSet(nextJob)?.cancel()
    }

    private suspend fun refreshPendingCount() {
        val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
        _status.update { it.copy(pendingCount = pending) }
    }

    private suspend fun executeSyncInternal(pullOnly: Boolean): Result<FfiSyncReport> =
        syncMutex.withLock { executeSyncLocked(pullOnly) }

    /**
     * Runs the sync cycle and its status bookkeeping as non-cancellable: the blocking FFI call
     * cannot be interrupted anyway, so letting a cancelled caller (e.g. a superseded write
     * debounce) unwind mid-cycle would only misreport a finished sync as a failure.
     */
    private suspend fun executeSyncLocked(pullOnly: Boolean): Result<FfiSyncReport> =
        withContext(NonCancellable) { executeSyncLockedBody(pullOnly) }

    private suspend fun executeSyncLockedBody(pullOnly: Boolean): Result<FfiSyncReport> {
        val genBefore = configGen.get()
        val cfg = prefs.getSyncConfig()
        val token = prefs.loadMasterToken()
        if (!cfg.isReady) {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            _status.update {
                SyncUiStatus(
                    kind = SyncStatusKind.UNCONFIGURED,
                    enabled = cfg.enabled,
                    configured = cfg.isConfigured,
                    lastSyncAt = prefs.lastSyncAt,
                    lastError = null,
                    pendingCount = pending,
                )
            }
            return Result.failure(IllegalStateException("云端同步未启用或配置不完整"))
        }
        if (token.isNullOrBlank()) {
            val pending = runCatching { repository.countPendingSync() }.getOrDefault(0L)
            _status.update {
                SyncUiStatus(
                    kind = SyncStatusKind.ERROR,
                    enabled = cfg.enabled,
                    configured = false,
                    lastSyncAt = prefs.lastSyncAt,
                    lastError = "Android Keystore 中的同步密钥无法读取，请在设置中重新输入保存",
                    pendingCount = pending,
                )
            }
            return Result.failure(IllegalStateException("Keystore 密钥不可用，请重新配置 MASTER_API_TOKEN"))
        }

        _status.update {
            it.copy(
                kind = SyncStatusKind.SYNCING,
                enabled = true,
                configured = true,
                lastError = null,
            )
        }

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
                    _status.update {
                        SyncUiStatus(
                            kind = SyncStatusKind.ERROR,
                            enabled = true,
                            configured = true,
                            lastSyncAt = nowIso,
                            lastError = errText,
                            pendingCount = pendingAfter,
                        )
                    }
                } else {
                    _status.update {
                        SyncUiStatus(
                            kind = SyncStatusKind.SYNCED,
                            enabled = true,
                            configured = true,
                            lastSyncAt = nowIso,
                            lastError = null,
                            pendingCount = pendingAfter,
                        )
                    }
                }
                if (report.hasRemoteChanges) {
                    _remoteChanges.tryEmit(report)
                }
                Result.success(report)
            },
            onFailure = { err ->
                val msg = err.message ?: err.toString()
                val kind = if (isLikelyOffline(msg)) SyncStatusKind.OFFLINE else SyncStatusKind.ERROR
                _status.update {
                    SyncUiStatus(
                        kind = kind,
                        enabled = true,
                        configured = true,
                        lastSyncAt = prefs.lastSyncAt,
                        lastError = msg,
                        pendingCount = pendingAfter,
                    )
                }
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

    private fun cleanupStaleCameraTempFiles() {
        runCatching {
            val dir = File(appContext.cacheDir, "camera")
            if (!dir.exists()) return
            val cutoff = System.currentTimeMillis() - TimeUnit.HOURS.toMillis(24)
            dir.listFiles()?.forEach { f ->
                if (f.isFile && f.lastModified() < cutoff) {
                    f.delete()
                }
            }
        }
    }

    companion object {
        private const val WRITE_DEBOUNCE_MS = 2_000L
        private const val FOCUS_COOLDOWN_MS = 10_000L
        private const val FOREGROUND_PERIODIC_MS = 300_000L // 5 minutes per DESIGN.md Section 5
        private const val WORK_PERIODIC_SYNC = "cooldog_periodic_sync"
        private const val WORK_ONE_OFF_SYNC = "cooldog_one_off_sync"

        internal fun isLikelyOffline(msg: String): Boolean {
            val lower = msg.lowercase()
            return lower.contains("dns") ||
                lower.contains("connect") ||
                lower.contains("timed out") ||
                lower.contains("timeout") ||
                lower.contains("network") ||
                lower.contains("unreachable") ||
                lower.contains("无法连接")
        }

        internal fun isPermanentAuthOrConfigError(msg: String): Boolean {
            val lower = msg.lowercase()
            return lower.contains("401") ||
                lower.contains("403") ||
                lower.contains("unauthorized") ||
                lower.contains("forbidden") ||
                lower.contains("keystore") ||
                lower.contains("不支持的服务器协议") ||
                lower.contains("配置不完整")
        }
    }
}
