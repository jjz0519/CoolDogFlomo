package com.cooldog.flomo.data

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import androidx.core.content.edit
import java.nio.charset.StandardCharsets
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Hardware-backed Android Keystore AES-256-GCM storage for `MASTER_API_TOKEN`
 * (per DESIGN.md Section 6: Android stores MASTER_API_TOKEN in Android Keystore).
 */
class KeystoreTokenStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    @Synchronized
    fun hasToken(): Boolean {
        val hasCipher = !prefs.getString(KEY_CIPHERTEXT, null).isNullOrBlank() &&
            !prefs.getString(KEY_IV, null).isNullOrBlank()
        if (!hasCipher) return false
        return runCatching { getExistingSecretKey() != null }.getOrDefault(false)
    }

    @Synchronized
    fun saveToken(token: String) {
        val trimmed = token.trim()
        if (trimmed.isEmpty()) {
            clearToken()
            return
        }
        val encryptedPair = runCatching {
            encryptWithKey(getOrCreateSecretKey(), trimmed)
        }.getOrElse {
            // If an old key was invalidated by OS/lockscreen changes, recreate and retry once.
            deleteExistingSecretKey()
            encryptWithKey(createSecretKey(), trimmed)
        }

        prefs.edit {
            putString(KEY_CIPHERTEXT, Base64.encodeToString(encryptedPair.first, Base64.NO_WRAP))
            putString(KEY_IV, Base64.encodeToString(encryptedPair.second, Base64.NO_WRAP))
        }
    }

    @Synchronized
    fun loadToken(): String? {
        val cipherB64 = prefs.getString(KEY_CIPHERTEXT, null) ?: return null
        val ivB64 = prefs.getString(KEY_IV, null) ?: return null
        return runCatching {
            val secretKey = getExistingSecretKey() ?: return null
            val cipherBytes = Base64.decode(cipherB64, Base64.NO_WRAP)
            val iv = Base64.decode(ivB64, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, secretKey, GCMParameterSpec(GCM_TAG_BITS, iv))
            String(cipher.doFinal(cipherBytes), StandardCharsets.UTF_8)
        }.getOrNull()
    }

    @Synchronized
    fun clearToken() {
        prefs.edit {
            remove(KEY_CIPHERTEXT)
            remove(KEY_IV)
        }
    }

    private fun encryptWithKey(secretKey: SecretKey, plain: String): Pair<ByteArray, ByteArray> {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, secretKey)
        val iv = cipher.iv
        val encrypted = cipher.doFinal(plain.toByteArray(StandardCharsets.UTF_8))
        return encrypted to iv
    }

    private fun getExistingSecretKey(): SecretKey? {
        val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        return ks.getKey(KEY_ALIAS, null) as? SecretKey
    }

    private fun deleteExistingSecretKey() {
        runCatching {
            val ks = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
            if (ks.containsAlias(KEY_ALIAS)) {
                ks.deleteEntry(KEY_ALIAS)
            }
        }
    }

    private fun getOrCreateSecretKey(): SecretKey {
        getExistingSecretKey()?.let { return it }
        return createSecretKey()
    }

    private fun createSecretKey(): SecretKey {
        val keyGenerator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        keyGenerator.init(spec)
        return keyGenerator.generateKey()
    }

    companion object {
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "cooldog_flomo_master_token_aes_gcm"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
        private const val GCM_TAG_BITS = 128
        private const val PREFS_NAME = "cooldog_secure_tokens"
        private const val KEY_CIPHERTEXT = "master_token_ct"
        private const val KEY_IV = "master_token_iv"
    }
}
