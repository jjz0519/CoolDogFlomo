package com.cooldog.flomo.data

import android.content.Context
import android.os.Build
import androidx.core.content.edit

data class SyncSettingsConfig(
    val enabled: Boolean,
    val serverUrl: String,
    val deviceName: String,
    val hasToken: Boolean,
) {
    val isConfigured: Boolean get() = serverUrl.isNotBlank() && hasToken
    val isReady: Boolean get() = enabled && isConfigured
}

class AppPrefs(context: Context, private val tokenStore: KeystoreTokenStore) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    var syncEnabled: Boolean
        get() = prefs.getBoolean(KEY_SYNC_ENABLED, false)
        set(value) = prefs.edit { putBoolean(KEY_SYNC_ENABLED, value) }

    var serverUrl: String
        get() = prefs.getString(KEY_SERVER_URL, "") ?: ""
        set(value) = prefs.edit { putString(KEY_SERVER_URL, value.trim().trimEnd('/')) }

    var deviceName: String
        get() {
            val saved = prefs.getString(KEY_DEVICE_NAME, null)
            if (!saved.isNullOrBlank()) return saved
            return defaultDeviceName()
        }
        set(value) = prefs.edit { putString(KEY_DEVICE_NAME, value.trim()) }

    var launchToCapture: Boolean
        get() = prefs.getBoolean(KEY_LAUNCH_TO_CAPTURE, false)
        set(value) = prefs.edit { putBoolean(KEY_LAUNCH_TO_CAPTURE, value) }

    /** Font size multiplier for memo card body: 0.9f, 1.0f, 1.1f, 1.2f */
    var memoFontScale: Float
        get() = prefs.getFloat(KEY_MEMO_FONT_SCALE, 1.0f).coerceIn(0.85f, 1.35f)
        set(value) = prefs.edit { putFloat(KEY_MEMO_FONT_SCALE, value.coerceIn(0.85f, 1.35f)) }

    /** Theme mode key: "system" | "light" | "dark" */
    var themeMode: String
        get() = prefs.getString(KEY_THEME_MODE, "system") ?: "system"
        set(value) = prefs.edit { putString(KEY_THEME_MODE, value.trim().lowercase().ifBlank { "system" }) }

    var lastSyncAt: String?
        get() = prefs.getString(KEY_LAST_SYNC_AT, null)
        set(value) = prefs.edit { putString(KEY_LAST_SYNC_AT, value) }

    /** Persisted draft for new quick-capture memos so accidental dismiss never loses text. */
    var captureDraft: String
        get() = prefs.getString(KEY_CAPTURE_DRAFT, "") ?: ""
        set(value) = prefs.edit { putString(KEY_CAPTURE_DRAFT, value) }

    /** Persisted staged attachment IDs for the new quick-capture draft. */
    var captureDraftAttachmentIds: List<String>
        get() = prefs.getString(KEY_CAPTURE_DRAFT_ATTACHMENTS, "")
            ?.split(',')
            ?.map { it.trim() }
            ?.filter { it.isNotEmpty() }
            ?: emptyList()
        set(value) = prefs.edit {
            putString(KEY_CAPTURE_DRAFT_ATTACHMENTS, value.filter { it.isNotBlank() }.joinToString(","))
        }

    /** Persisted memo source for the new quick-capture draft ("manual" | "excerpt" | "ai" | "api"). */
    var captureDraftSource: String
        get() = prefs.getString(KEY_CAPTURE_DRAFT_SOURCE, "manual") ?: "manual"
        set(value) = prefs.edit { putString(KEY_CAPTURE_DRAFT_SOURCE, value.ifBlank { "manual" }) }

    /** Persisted edit draft for an existing memo so accidental dismiss/crash never loses long edits. */
    fun loadEditDraft(memoId: String): Pair<String, String>? {
        val key = "$KEY_EDIT_DRAFT_PREFIX$memoId"
        if (!prefs.contains(key)) return null
        val content = prefs.getString(key, "") ?: ""
        val source = prefs.getString("$KEY_EDIT_DRAFT_SOURCE_PREFIX$memoId", "manual") ?: "manual"
        return content to source
    }

    fun saveEditDraft(memoId: String, content: String, source: String) {
        prefs.edit {
            putString("$KEY_EDIT_DRAFT_PREFIX$memoId", content)
            putString("$KEY_EDIT_DRAFT_SOURCE_PREFIX$memoId", source.ifBlank { "manual" })
        }
    }

    fun clearEditDraft(memoId: String) {
        prefs.edit {
            remove("$KEY_EDIT_DRAFT_PREFIX$memoId")
            remove("$KEY_EDIT_DRAFT_SOURCE_PREFIX$memoId")
        }
    }

    fun getSyncConfig(): SyncSettingsConfig = SyncSettingsConfig(
        enabled = syncEnabled,
        serverUrl = serverUrl,
        deviceName = deviceName,
        hasToken = tokenStore.hasToken(),
    )

    fun loadMasterToken(): String? = tokenStore.loadToken()

    fun saveMasterToken(token: String) = tokenStore.saveToken(token)

    fun clearMasterToken() {
        tokenStore.clearToken()
        syncEnabled = false
    }

    companion object {
        private const val PREFS_NAME = "cooldog_flomo_prefs"
        private const val KEY_SYNC_ENABLED = "sync_enabled"
        private const val KEY_SERVER_URL = "server_url"
        private const val KEY_DEVICE_NAME = "device_name"
        private const val KEY_LAUNCH_TO_CAPTURE = "launch_to_capture"
        private const val KEY_MEMO_FONT_SCALE = "memo_font_scale"
        private const val KEY_THEME_MODE = "theme_mode"
        private const val KEY_LAST_SYNC_AT = "last_sync_at"
        private const val KEY_CAPTURE_DRAFT = "capture_draft"
        private const val KEY_CAPTURE_DRAFT_ATTACHMENTS = "capture_draft_attachments"
        private const val KEY_CAPTURE_DRAFT_SOURCE = "capture_draft_source"
        private const val KEY_EDIT_DRAFT_PREFIX = "edit_draft_content_"
        private const val KEY_EDIT_DRAFT_SOURCE_PREFIX = "edit_draft_source_"

        fun defaultDeviceName(): String {
            val model = Build.MODEL?.trim().orEmpty()
            return if (model.isNotEmpty()) "Android ($model)" else "Android"
        }
    }
}
