package com.cooldog.flomo.data

import android.content.Context
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.ImageDecoder
import android.net.Uri
import android.os.Build
import android.util.LruCache
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import uniffi.core_uniffi.CoolDogClient
import uniffi.core_uniffi.FfiAttachment
import uniffi.core_uniffi.FfiCalendarStatsBundle
import uniffi.core_uniffi.FfiDailyReviewResult
import uniffi.core_uniffi.FfiHybridSearchResponse
import uniffi.core_uniffi.FfiListMemosQuery
import uniffi.core_uniffi.FfiMemoDetail
import uniffi.core_uniffi.FfiMonthStats
import uniffi.core_uniffi.FfiOverviewStats
import uniffi.core_uniffi.FfiRandomWalkCandidatesResult
import uniffi.core_uniffi.FfiReviewRule
import uniffi.core_uniffi.FfiSyncReport
import uniffi.core_uniffi.FfiTagNode
import uniffi.core_uniffi.testSyncConnection
import uniffi.core_uniffi.validateSyncServerUrl
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.InputStream
import kotlin.math.max

class CoolDogRepository(
    private val appContext: Context,
    private val prefs: AppPrefs,
) {
    private val dataDir: File = File(appContext.filesDir, "cooldog_data")
    private val clientInitMutex = Mutex()
    @Volatile
    private var clientInstance: CoolDogClient? = null

    private val bitmapCache: LruCache<String, Bitmap> = object : LruCache<String, Bitmap>(
        ((Runtime.getRuntime().maxMemory() / 1024L) / 8L).toInt().coerceIn(8 * 1024, 32 * 1024)
    ) {
        override fun sizeOf(key: String, value: Bitmap): Int = (value.byteCount / 1024).coerceAtLeast(1)
    }

    // Fixed striped locks prevent unbounded ConcurrentHashMap growth across long sessions.
    private val downloadLocks = Array(DOWNLOAD_LOCK_STRIPES) { Mutex() }

    private suspend fun getClient(): CoolDogClient {
        clientInstance?.let { return it }
        return clientInitMutex.withLock {
            clientInstance?.let { return@withLock it }
            withContext(Dispatchers.IO) {
                dataDir.mkdirs()
                CoolDogClient.open(dataDir.absolutePath).also { clientInstance = it }
            }
        }
    }

    suspend fun warmUp() {
        getClient()
    }

    fun clearMemoryCache() {
        bitmapCache.evictAll()
    }

    // -------------------------------------------------------------------------
    // Memos CRUD & Queries
    // -------------------------------------------------------------------------

    suspend fun listMemos(query: FfiListMemosQuery): List<FfiMemoDetail> =
        withContext(Dispatchers.IO) { getClient().listMemos(query) }

    suspend fun hybridSearch(
        query: FfiListMemosQuery,
        enableSemantic: Boolean,
    ): FfiHybridSearchResponse = withContext(Dispatchers.IO) {
        val cfg = prefs.getSyncConfig()
        val canCallRemote = enableSemantic && cfg.isReady
        val url = if (canCallRemote) cfg.serverUrl else null
        val token = if (canCallRemote) prefs.loadMasterToken() else null
        val dev = if (canCallRemote) cfg.deviceName else null
        getClient().hybridSearch(query, url, token, dev, enableSemantic)
    }

    suspend fun getMemo(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { getClient().getMemo(id) }

    suspend fun createMemo(
        content: String,
        annotationOf: String? = null,
        attachmentIds: List<String> = emptyList(),
        source: String? = null,
    ): FfiMemoDetail = withContext(Dispatchers.IO) {
        getClient().createMemo(content, annotationOf, attachmentIds, source)
    }

    suspend fun updateMemo(
        id: String,
        content: String?,
        addAttachmentIds: List<String> = emptyList(),
        removeAttachmentIds: List<String> = emptyList(),
        source: String? = null,
    ): FfiMemoDetail = withContext(Dispatchers.IO) {
        getClient().updateMemo(id, content, addAttachmentIds, removeAttachmentIds, source)
    }

    suspend fun togglePin(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { getClient().togglePin(id) }

    suspend fun toggleStar(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { getClient().toggleStar(id) }

    suspend fun setReviewExcluded(id: String, excluded: Boolean): FfiMemoDetail =
        withContext(Dispatchers.IO) { getClient().setReviewExcluded(id, excluded) }

    suspend fun markReviewed(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { getClient().markReviewed(id) }

    suspend fun softDeleteMemo(id: String) =
        withContext(Dispatchers.IO) { getClient().softDeleteMemo(id) }

    suspend fun restoreMemo(id: String): FfiMemoDetail =
        withContext(Dispatchers.IO) { getClient().restoreMemo(id) }

    suspend fun purgeMemo(id: String) =
        withContext(Dispatchers.IO) { getClient().purgeMemo(id) }

    suspend fun emptyTrash(): UInt =
        withContext(Dispatchers.IO) { getClient().emptyTrash() }

    // -------------------------------------------------------------------------
    // Attachments (Stream-Bounded Read + HEIC/HEIF Transcode + Cloud Run Cache)
    // -------------------------------------------------------------------------

    suspend fun stageAttachmentFromUri(uri: Uri): FfiAttachment = withContext(Dispatchers.IO) {
        val mime = appContext.contentResolver.getType(uri)?.lowercase()
        val rawBytes = appContext.contentResolver.openInputStream(uri)?.use { stream ->
            readBytesWithLimit(stream, MAX_INPUT_IMAGE_BYTES)
        } ?: throw IllegalArgumentException("无法读取所选图片")

        val normalizedBytes = if (isCoreRsSupportedImage(mime, rawBytes)) {
            rawBytes
        } else {
            transcodeUriToJpegOrPng(uri)
                ?: throw IllegalArgumentException("不支持该图片格式（请尝试常见图片或拍照）")
        }
        getClient().stageAttachment(normalizedBytes)
    }

    suspend fun stageAttachmentFromFile(file: File): FfiAttachment = withContext(Dispatchers.IO) {
        if (!file.exists()) {
            throw IllegalArgumentException("拍照文件不存在")
        }
        if (file.length() > MAX_INPUT_IMAGE_BYTES) {
            throw IllegalArgumentException("图片体积超过 25MB 上限")
        }
        val rawBytes = file.inputStream().use { stream ->
            readBytesWithLimit(stream, MAX_INPUT_IMAGE_BYTES)
        }
        val normalizedBytes = if (isCoreRsSupportedImage(null, rawBytes)) {
            rawBytes
        } else {
            transcodeFileToJpegOrPng(file)
                ?: throw IllegalArgumentException("不支持该图片格式")
        }
        getClient().stageAttachment(normalizedBytes)
    }

    suspend fun cancelStagedAttachment(id: String) =
        withContext(Dispatchers.IO) { getClient().cancelStagedAttachment(id) }

    suspend fun getStagedAttachments(ids: List<String>): List<FfiAttachment> =
        withContext(Dispatchers.IO) {
            if (ids.isEmpty()) emptyList() else getClient().getStagedAttachments(ids)
        }

    fun getCachedBitmap(attachmentId: String, thumb: Boolean): Bitmap? {
        val key = "$attachmentId:${if (thumb) "t" else "f"}"
        return bitmapCache.get(key)
    }

    suspend fun loadAttachmentBitmap(attachmentId: String, thumb: Boolean): Bitmap? {
        val key = "$attachmentId:${if (thumb) "t" else "f"}"
        bitmapCache.get(key)?.let { return it }

        val lock = downloadLocks[Math.floorMod(key.hashCode(), downloadLocks.size)]
        return lock.withLock {
            bitmapCache.get(key)?.let { return@withLock it }
            withContext(Dispatchers.IO) {
                val cfg = prefs.getSyncConfig()
                val token = if (cfg.isReady) prefs.loadMasterToken() else null
                val url = if (cfg.isReady) cfg.serverUrl else null
                val data = runCatching {
                    getClient().ensureAttachmentBytes(url, token, cfg.deviceName, attachmentId, thumb)
                }.getOrNull() ?: return@withContext null

                val maxDim = if (thumb) MAX_THUMB_DECODE_DIM else MAX_FULL_DECODE_DIM
                val bmp = decodeSampledBitmap(data.bytes, maxDim) ?: return@withContext null
                if (!data.isFallback) {
                    bitmapCache.put(key, bmp)
                }
                bmp
            }
        }
    }

    private fun transcodeUriToJpegOrPng(uri: Uri): ByteArray? = runCatching {
        val bmp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val source = ImageDecoder.createSource(appContext.contentResolver, uri)
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val longest = max(info.size.width, info.size.height)
                if (longest > MAX_FULL_DECODE_DIM) {
                    val ratio = MAX_FULL_DECODE_DIM.toFloat() / longest.toFloat()
                    decoder.setTargetSize(
                        (info.size.width * ratio).toInt().coerceAtLeast(1),
                        (info.size.height * ratio).toInt().coerceAtLeast(1),
                    )
                }
            }
        } else {
            appContext.contentResolver.openInputStream(uri)?.use { stream ->
                val raw = readBytesWithLimit(stream, MAX_INPUT_IMAGE_BYTES)
                decodeSampledBitmap(raw, MAX_FULL_DECODE_DIM)
            }
        } ?: return null
        try {
            compressBitmapForCoreRs(bmp)
        } finally {
            bmp.recycle()
        }
    }.getOrNull()

    private fun transcodeFileToJpegOrPng(file: File): ByteArray? = runCatching {
        val bmp = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val source = ImageDecoder.createSource(file)
            ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                decoder.allocator = ImageDecoder.ALLOCATOR_SOFTWARE
                val longest = max(info.size.width, info.size.height)
                if (longest > MAX_FULL_DECODE_DIM) {
                    val ratio = MAX_FULL_DECODE_DIM.toFloat() / longest.toFloat()
                    decoder.setTargetSize(
                        (info.size.width * ratio).toInt().coerceAtLeast(1),
                        (info.size.height * ratio).toInt().coerceAtLeast(1),
                    )
                }
            }
        } else {
            val raw = file.inputStream().use { readBytesWithLimit(it, MAX_INPUT_IMAGE_BYTES) }
            decodeSampledBitmap(raw, MAX_FULL_DECODE_DIM)
        } ?: return null
        try {
            compressBitmapForCoreRs(bmp)
        } finally {
            bmp.recycle()
        }
    }.getOrNull()

    private fun compressBitmapForCoreRs(bmp: Bitmap): ByteArray {
        val out = ByteArrayOutputStream()
        val format = if (bmp.hasAlpha()) Bitmap.CompressFormat.PNG else Bitmap.CompressFormat.JPEG
        val quality = if (format == Bitmap.CompressFormat.JPEG) 90 else 100
        bmp.compress(format, quality, out)
        return out.toByteArray()
    }

    // -------------------------------------------------------------------------
    // Tags
    // -------------------------------------------------------------------------

    suspend fun getTagTree(): List<FfiTagNode> =
        withContext(Dispatchers.IO) { getClient().getTagTree() }

    suspend fun suggestTags(prefix: String, limit: UInt = 12u): List<String> =
        withContext(Dispatchers.IO) { getClient().suggestTags(prefix, limit) }

    suspend fun toggleTagPin(path: String): Boolean =
        withContext(Dispatchers.IO) { getClient().toggleTagPin(path) }

    suspend fun renameTag(oldPath: String, newPath: String): UInt =
        withContext(Dispatchers.IO) { getClient().renameTag(oldPath, newPath) }

    suspend fun cleanEmptyTags(): UInt =
        withContext(Dispatchers.IO) { getClient().cleanEmptyTags() }

    // -------------------------------------------------------------------------
    // Stats & Heatmap
    // -------------------------------------------------------------------------

    suspend fun getOverviewStats(): FfiOverviewStats =
        withContext(Dispatchers.IO) { getClient().getOverviewStats() }

    suspend fun getCurrentMonthHeatmap(): FfiMonthStats =
        withContext(Dispatchers.IO) { getClient().getCurrentMonthHeatmap() }

    suspend fun getMonthHeatmap(year: Int, month: UInt): FfiMonthStats =
        withContext(Dispatchers.IO) { getClient().getMonthHeatmap(year, month) }

    suspend fun getCalendarStats(): FfiCalendarStatsBundle =
        withContext(Dispatchers.IO) { getClient().getCalendarStats() }

    // -------------------------------------------------------------------------
    // Daily Review & Random Walk (Offline / Local-First)
    // -------------------------------------------------------------------------

    suspend fun getDailyReview(): FfiDailyReviewResult =
        withContext(Dispatchers.IO) { getClient().getDailyReview() }

    suspend fun getReviewRule(): FfiReviewRule =
        withContext(Dispatchers.IO) { getClient().getReviewRule() }

    suspend fun setReviewRule(rule: FfiReviewRule) =
        withContext(Dispatchers.IO) { getClient().setReviewRule(rule) }

    suspend fun randomWalkNext(visitedIds: List<String>, currentId: String?): FfiMemoDetail? =
        withContext(Dispatchers.IO) { getClient().randomWalkNext(visitedIds, currentId) }

    suspend fun randomWalkCandidates(
        visitedIds: List<String>,
        excludeIds: List<String>,
        currentId: String?,
        count: UInt = 3u,
    ): FfiRandomWalkCandidatesResult = withContext(Dispatchers.IO) {
        getClient().randomWalkCandidates(visitedIds, excludeIds, currentId, count)
    }

    // -------------------------------------------------------------------------
    // Phase 2 Sync Engine
    // -------------------------------------------------------------------------

    suspend fun countPendingSync(): Long =
        withContext(Dispatchers.IO) { getClient().countPendingSync().toLong() }

    suspend fun prepareFullResync(): UInt =
        withContext(Dispatchers.IO) { getClient().prepareFullResync() }

    suspend fun resetSyncCursors() =
        withContext(Dispatchers.IO) { getClient().resetSyncCursors() }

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
        getClient().syncOnce(serverUrl, masterToken, deviceName, pullOnly)
    }

    companion object {
        const val MAX_INPUT_IMAGE_BYTES = 25 * 1024 * 1024
        private const val MAX_THUMB_DECODE_DIM = 480
        private const val MAX_FULL_DECODE_DIM = 2048
        private const val DOWNLOAD_LOCK_STRIPES = 32

        internal fun readBytesWithLimit(stream: InputStream, maxBytes: Int): ByteArray {
            val out = ByteArrayOutputStream()
            val buf = ByteArray(16 * 1024)
            var total = 0
            while (true) {
                val n = stream.read(buf)
                if (n < 0) break
                total += n
                if (total > maxBytes) {
                    throw IllegalArgumentException("图片体积超过 25MB 上限")
                }
                out.write(buf, 0, n)
            }
            return out.toByteArray()
        }

        internal fun isCoreRsSupportedImage(mime: String?, bytes: ByteArray): Boolean {
            if (mime != null) {
                val norm = mime.trim().lowercase()
                if (norm in setOf("image/heic", "image/heif", "image/avif", "image/heic-sequence", "image/heif-sequence")) {
                    return false
                }
            }
            if (bytes.size < 12) return false
            // JPEG: FF D8 FF
            if (bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()) return true
            // PNG: 89 50 4E 47 0D 0A 1A 0A
            if (bytes[0] == 0x89.toByte() && bytes[1] == 0x50.toByte() && bytes[2] == 0x4E.toByte() && bytes[3] == 0x47.toByte()) return true
            // GIF: GIF87a / GIF89a
            if (bytes[0] == 0x47.toByte() && bytes[1] == 0x49.toByte() && bytes[2] == 0x46.toByte() && bytes[3] == 0x38.toByte()) return true
            // WEBP: RIFF....WEBP
            if (bytes[0] == 0x52.toByte() && bytes[1] == 0x49.toByte() && bytes[2] == 0x46.toByte() && bytes[3] == 0x46.toByte() &&
                bytes[8] == 0x57.toByte() && bytes[9] == 0x45.toByte() && bytes[10] == 0x42.toByte() && bytes[11] == 0x50.toByte()
            ) return true
            // BMP: BM
            if (bytes[0] == 0x42.toByte() && bytes[1] == 0x4D.toByte()) return true
            return false
        }

        private fun decodeSampledBitmap(bytes: ByteArray, maxDim: Int): Bitmap? {
            val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
            BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
            val w = bounds.outWidth
            val h = bounds.outHeight
            if (w <= 0 || h <= 0) {
                return BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            }
            var sampleSize = 1
            while ((w / sampleSize) > maxDim || (h / sampleSize) > maxDim) {
                sampleSize *= 2
            }
            val opts = BitmapFactory.Options().apply { inSampleSize = sampleSize }
            return BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts)
        }
    }
}
