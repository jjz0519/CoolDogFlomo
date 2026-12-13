package com.cooldog.flomo.util

import java.time.Instant
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.temporal.ChronoUnit

object TimeFormat {
    private val displayFmt: DateTimeFormatter = DateTimeFormatter.ofPattern("yyyy-MM-dd HH:mm")
    private val shortDateFmt: DateTimeFormatter = DateTimeFormatter.ofPattern("MM-dd")

    /**
     * Format a UTC ISO-8601 timestamp into the device's current local timezone for card display
     * (per DESIGN.md Section 1: buckets are Pacific/Auckland, UI display uses device local timezone).
     */
    fun formatDeviceTimestamp(isoUtc: String?): String {
        if (isoUtc.isNullOrBlank()) return ""
        return runCatching {
            val instant = Instant.parse(isoUtc)
            displayFmt.format(instant.atZone(ZoneId.systemDefault()))
        }.getOrElse {
            isoUtc.take(16).replace('T', ' ')
        }
    }

    fun formatShortDate(isoUtc: String?): String {
        if (isoUtc.isNullOrBlank()) return ""
        return runCatching {
            val instant = Instant.parse(isoUtc)
            shortDateFmt.format(instant.atZone(ZoneId.systemDefault()))
        }.getOrElse {
            isoUtc.take(10)
        }
    }

    fun daysRemainingInTrash(deletedAtIso: String?): Int {
        if (deletedAtIso.isNullOrBlank()) return 30
        return runCatching {
            val deleted = Instant.parse(deletedAtIso)
            val elapsed = ChronoUnit.DAYS.between(deleted, Instant.now()).toInt().coerceAtLeast(0)
            (30 - elapsed).coerceIn(0, 30)
        }.getOrDefault(30)
    }
}
