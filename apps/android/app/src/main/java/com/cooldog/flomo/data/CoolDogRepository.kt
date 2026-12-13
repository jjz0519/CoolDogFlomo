package com.cooldog.flomo.data

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.util.LruCache
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.core_uniffi.CoolDogClient
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiCalendarStatsBundle
import uniffi.core_uniffi.FfiDailyReviewResult
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiMonthStats
import uniffi.core_uniffi.FfiOverviewStats
import uniffi.core_uniffi.FfiReviewRule
import uniffi.core_uniffi.FfiSyncReport
import uniffi.core_uniffi.FfiTagNode
import uniffi.core_uniffi.testSyncConnection
import uniffi.core_uniffi.validateSyncServerUrl
import java.io.File
import java.util.concurrent.ConcurrentHashMap

class CoolDogRepository(
    private val appContext: Context,
    private val prefs: AppPrefs,
) {
    private val dataDir: File = File(appContext.filesDir, "cooldog_data").apply { mkdirs() }
    private val client: CoolDogClient = CoolDogClient.open(dataDir.absolutePath)

    private val bitmapCache: LruCache<String, Bitmap> = object : LruCache<String, Bitmap>(
        ((Runtime.getRuntime().maxMemory() / 1024L) / 8L).toInt().coerceIn(8 * 1024, 32 * 1024)
    ) {
        override fun sizeOf(key: String, value: Bitmap): Int = (value.byteCount / 1024).coerceAtLeast(1)
    }
    private val downloadLocks = ConcurrentHashMap<String, Mutex>()

    // -------------------------------------------------------------------------
    // Memos CRUD & Queries
    // -------------------------------------------------------------------------

    suspend fun listMemos(query: FfiListMemosQuery): List<FfiMemoDetail> =
        withContext(Dispatchers.IO) { client.listMemos(query) }

    suspend fun getMemo(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { client.getMemo(id) }

    suspend fun createMemo(
        content: String,
        annotationOf: String? = null,
        attachmentIds: List<String> = emptyList(),
    ): FfiMemoDetail = withContext(Dispatchers.IO) {
        client.createMemo(content, annotationOf, attachmentIds)
    }

    suspend fun updateMemo(
        id: String,
        content: String?,
        addAttachmentIds: List<String> = emptyList(),
        removeAttachmentIds: List<String> = emptyList(),
    ): FfiMemoDetail = withContext(Dispatchers.IO) {
        client.updateMemo(id, content, addAttachmentIds, removeAttachmentIds)
    }

    suspend fun togglePin(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { client.togglePin(id) }

    suspend fun toggleStar(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { client.toggleStar(id) }

    suspend fun setReviewExcluded(id: String, excluded: Boolean): FfiMemoDetail =
        withContext(Dispatchers.IO) { client.setReviewExcluded(id, excluded) }

    suspend fun markReviewed(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { client.markReviewed(id) }

    suspend fun softDeleteMemo(id: String) =
        withContext(Dispatchers.IO) { client.softDeleteMemo(id) }

    suspend fun restoreMemo(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { client.restoreMemo(id) }

    suspend fun purgeMemo(id: String) =
        withContext(Dispatchers.IO) { client.purgeMemo(id) }

    suspend fun emptyTrash(): UInt =
        withContext(Dispatchers.IO) { client.emptyTrash() }

    // -------------------------------------------------------------------------
    // Attachments (Local WebP Compression + On-Demand Cloud Run Proxy Cache)
    // -------------------------------------------------------------------------

    suspend fun stageAttachmentFromUri(uri: Uri): FfiAttachment = withContext(Dispatchers.IO) {
        val bytes = appContext.contentResolver.openInputStream(uri)?.use { stream ->
            val maxBytes = 25 * 1024 * 1024 // core-rs MAX_INPUT_IMAGE_BYTES is 25 MiB
            val buf = stream.readBytes()
            if (buf.size > maxBytes) {
                throw IllegalArgumentException("图片体积超过 25MB 上限")
            }
            buf
        } ?: throw IllegalArgumentException("无法读取所选图片")
        client.stageAttachment(bytes)
    }

    suspend fun stageAttachmentFromFile(file: File): FfiAttachment = withContext(Dispatchers.IO) {
        val bytes = file.readBytes()
        client.stageAttachment(bytes)
    }

    suspend fun cancelStagedAttachment(id: String) =
        withContext(Dispatchers.IO) { client.cancelStagedAttachment(id) }

    fun getCachedBitmap(attachmentId: String, thumb: Boolean): Bitmap? {
        val key = "$attachmentId:${if (thumb) "t" else "f"}"
        return bitmapCache.get(key)
    }

    suspend fun loadAttachmentBitmap(attachmentId: String, thumb: Boolean): Bitmap? {
        val key = "$attachmentId:${if (thumb) "t" else "f"}"
        bitmapCache.get(key)?.let { return it }

        val lock = downloadLocks.computeIfAbsent(key) { Mutex() }
        return lock.withLock {
            bitmapCache.get(key)?.let { return@withLock it }
            withContext(Dispatchers.IO) {
                val cfg = prefs.getSyncConfig()
                val token = if (cfg.isReady) prefs.loadMasterToken() else null
                val url = if (cfg.isReady) cfg.serverUrl else null
                val data = runCatching {
                    client.ensureAttachmentBytes(url, token, cfg.deviceName, attachmentId, thumb)
                }.getOrNull() ?: return@withContext null

                val bmp = BitmapFactory.decodeByteArray(data.bytes, 0, data.bytes.size)
                    ?: return@withContext null
                if (!data.isFallback) {
                    bitmapCache.put(key, bmp)
                }
                bmp
            }
        }
    }

    // -------------------------------------------------------------------------
    // Tags
    // -------------------------------------------------------------------------

    suspend fun getTagTree(): List<FfiTagNode> =
        withContext(Dispatchers.IO) { client.getTagTree() }

    suspend fun suggestTags(prefix: String, limit: UInt = 12u): List<String> =
        withContext(Dispatchers.IO) { client.suggestTags(prefix, limit) }

    suspend fun toggleTagPin(path: String): Boolean =
        withContext(Dispatchers.IO) { client.toggleTagPin(path) }

    suspend fun renameTag(oldPath: String, newPath: String): UInt =
        withContext(Dispatchers.IO) { client.renameTag(oldPath, newPath) }

    suspend fun cleanEmptyTags(): UInt =
        withContext(Dispatchers.IO) { client.cleanEmptyTags() }

    // -------------------------------------------------------------------------
    // Stats & Heatmap
    // -------------------------------------------------------------------------

    suspend fun getOverviewStats(): FfiOverviewStats =
        withContext(Dispatchers.IO) { client.getOverviewStats() }

    suspend fun getCurrentMonthHeatmap(): FfiMonthStats =
        withContext(Dispatchers.IO) { client.getCurrentMonthHeatmap() }

    suspend fun getMonthHeatmap(year: Int, month: UInt): FfiMonthStats =
        withContext(Dispatchers.IO) { client.getMonthHeatmap(year, month) }

    suspend fun getCalendarStats(): FfiCalendarStatsBundle =
        withContext(Dispatchers.IO) { client.getCalendarStats() }

    // -------------------------------------------------------------------------
    // Daily Review & Random Walk (Offline / Local-First)
    // -------------------------------------------------------------------------

    suspend fun getDailyReview(): FfiDailyReviewResult =
        withContext(Dispatchers.IO) { client.getDailyReview() }

    suspend fun getReviewRule(): FfiReviewRule =
        withContext(Dispatchers.IO) { client.getReviewRule() }

    suspend fun setReviewRule(rule: FfiReviewRule) =
        withContext(Dispatchers.IO) { client.setReviewRule(rule) }

    suspend fun randomWalkNext(visitedIds: List<String>, currentId: String?): FfiMemoDetail? =
        withContext(Dispatchers.IO) { client.randomWalkNext(visitedIds, currentId) }

    // -------------------------------------------------------------------------
    // Phase 2 Sync Engine
    // -------------------------------------------------------------------------

    suspend fun countPendingSync(): Long =
        withContext(Dispatchers.IO) { client.countPendingSync().toLong() }

    suspend fun prepareFullResync(): UInt =
        withContext(Dispatchers.IO) { client.prepareFullResync() }

    suspend fun validateServerUrl(raw: String): String =
        withContext(Dispatchers.IO) { validateSyncServerUrl(raw) }

    suspend fun testConnection(serverUrl: String, masterToken: String, deviceName: String) =
        withContext(Dispatchers.IO) {
            testSyncConnection(serverUrl, masterToken, deviceName)
        }

    suspend fun syncOnce(
        serverUrl: String,
        masterToken: String,
        deviceName: String,
        pullOnly: Boolean,
    ): FfiSyncReport = withContext(Dispatchers.IO) {
        client.syncOnce(serverUrl, masterToken, deviceName, pullOnly)
    }
}
