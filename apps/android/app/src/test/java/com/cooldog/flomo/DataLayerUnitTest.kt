package com.cooldog.flomo

import com.cooldog.flomo.data.CoolDogRepository
import com.cooldog.flomo.data.SyncCoordinator
import com.cooldog.flomo.util.TimeFormat
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream

class DataLayerUnitTest {

    @Test
    fun readBytesWithLimitReadsWithinBoundAndRejectsOversizedStream() {
        val okPayload = ByteArray(1024) { it.toByte() }
        val read = CoolDogRepository.readBytesWithLimit(ByteArrayInputStream(okPayload), 1024)
        assertArrayEquals(okPayload, read)

        val oversized = ByteArray(1025) { 1 }
        var threw = false
        try {
            CoolDogRepository.readBytesWithLimit(ByteArrayInputStream(oversized), 1024)
        } catch (e: IllegalArgumentException) {
            threw = true
        }
        assertTrue("Expected IllegalArgumentException for oversized image stream", threw)
    }

    @Test
    fun detectsCoreRsSupportedImagesAndFlagsHeicForTranscode() {
        val jpegHeader = byteArrayOf(0xFF.toByte(), 0xD8.toByte(), 0xFF.toByte(), 0xE0.toByte()) + ByteArray(16)
        val pngHeader = byteArrayOf(0x89.toByte(), 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A) + ByteArray(12)
        val webpHeader = "RIFF1234WEBP".toByteArray() + ByteArray(8)
        val heicHeader = byteArrayOf(0x00, 0x00, 0x00, 0x18) + "ftypheic".toByteArray() + ByteArray(8)

        assertTrue(CoolDogRepository.isCoreRsSupportedImage("image/jpeg", jpegHeader))
        assertTrue(CoolDogRepository.isCoreRsSupportedImage("image/png", pngHeader))
        assertTrue(CoolDogRepository.isCoreRsSupportedImage("image/webp", webpHeader))
        assertFalse(CoolDogRepository.isCoreRsSupportedImage("image/heic", heicHeader))
        assertFalse(CoolDogRepository.isCoreRsSupportedImage(null, heicHeader))
        assertFalse(CoolDogRepository.isCoreRsSupportedImage("image/heic", jpegHeader))
    }

    @Test
    fun classifiesOfflineAndPermanentSyncErrors() {
        assertTrue(SyncCoordinator.isLikelyOffline("DNS lookup failed"))
        assertTrue(SyncCoordinator.isLikelyOffline("request timed out"))
        assertFalse(SyncCoordinator.isLikelyOffline("HTTP 401 Unauthorized"))

        assertTrue(SyncCoordinator.isPermanentAuthOrConfigError("HTTP 401 Unauthorized"))
        assertTrue(SyncCoordinator.isPermanentAuthOrConfigError("Keystore 密钥不可用"))
        assertFalse(SyncCoordinator.isPermanentAuthOrConfigError("connection timed out"))
    }

    @Test
    fun formatsBucketDateInPacificAucklandTimezone() {
        // 2025-07-10T11:30:00Z is 2025-07-10 23:30 NZST (UTC+12)
        assertEquals("2025-07-10", TimeFormat.formatBucketDate("2025-07-10T11:30:00Z"))
        // 2025-07-10T12:30:00Z is 2025-07-11 00:30 NZST (UTC+12)
        assertEquals("2025-07-11", TimeFormat.formatBucketDate("2025-07-10T12:30:00Z"))
        // 2025-12-20T11:30:00Z is 2025-12-21 00:30 NZDT (UTC+13)
        assertEquals("2025-12-21", TimeFormat.formatBucketDate("2025-12-20T11:30:00Z"))
        assertNull(TimeFormat.formatBucketDate(null))
        assertNull(TimeFormat.formatBucketDate("not-a-timestamp"))
    }
}
