package com.roadwaffle.ferry.runtime

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.FerryException
import uniffi.ferry_ffi.SecretStore
import java.io.File
import java.nio.file.Files
import java.nio.file.StandardCopyOption
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/** Where the key that seals the secrets comes from. Tests hand in a plain one. */
fun interface SecretKeySource {
    fun key(): SecretKey
}

/**
 * A key that lives in the Android Keystore and cannot leave it. It can be used
 * whenever the device has been unlocked since it started, so that a sync at
 * night can sign in; it is not restored to another phone.
 */
class KeystoreKey(
    private val alias: String = "ferry.secrets.1",
) : SecretKeySource {
    @Synchronized
    override fun key(): SecretKey {
        val store = KeyStore.getInstance(PROVIDER).apply { load(null) }
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        val spec =
            KeyGenParameterSpec
                .Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(KEY_BITS)
                .build()
        return KeyGenerator
            .getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
            .apply { init(spec) }
            .generateKey()
    }

    private companion object {
        const val PROVIDER = "AndroidKeyStore"
        const val KEY_BITS = 256
    }
}

/**
 * The core's secrets (ARCHITECTURE §9.3, SPEC §14.2): one small file each, in
 * the app's own storage, sealed with AES-GCM under a Keystore key. The name is
 * bound to the content, so one secret's file cannot stand in for another's.
 */
class KeystoreSecretStore(
    private val folder: File,
    private val source: SecretKeySource,
) : SecretStore {
    override suspend fun get(name: String): String? =
        guarded("get") {
            val file = file(name)
            if (!file.exists()) return@guarded null
            val sealed = file.readBytes()
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(
                Cipher.DECRYPT_MODE,
                source.key(),
                GCMParameterSpec(TAG_BITS, sealed, 0, IV_BYTES),
            )
            cipher.updateAAD(name.toByteArray())
            cipher.doFinal(sealed, IV_BYTES, sealed.size - IV_BYTES).decodeToString()
        }

    override suspend fun set(
        name: String,
        value: String,
    ) = guarded("set") {
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, source.key())
        cipher.updateAAD(name.toByteArray())
        val sealed = cipher.iv + cipher.doFinal(value.toByteArray())
        // Whole or not at all: a phone can lose power between two writes.
        val file = file(name)
        val fresh = File(folder, "${file.name}.new")
        fresh.outputStream().use {
            it.write(sealed)
            it.fd.sync()
        }
        Files.move(fresh.toPath(), file.toPath(), StandardCopyOption.ATOMIC_MOVE, StandardCopyOption.REPLACE_EXISTING)
        Unit
    }

    override suspend fun delete(name: String) =
        guarded("delete") {
            Files.deleteIfExists(file(name).toPath())
            Unit
        }

    private fun file(name: String) =
        File(folder, Base64.getUrlEncoder().withoutPadding().encodeToString(name.toByteArray()))

    /** Runs the work off the caller's thread and turns a failure into the core's own error, never with the secret. */
    private suspend fun <T> guarded(
        action: String,
        work: () -> T,
    ): T =
        withContext(Dispatchers.IO) {
            try {
                synchronized(this@KeystoreSecretStore) { work() }
            } catch (error: GeneralSecurityException) {
                // The key is gone or was replaced: the password must be typed again.
                throw FerryException.Auth(detail(action, error))
            } catch (error: java.io.IOException) {
                throw FerryException.Internal(detail(action, error))
            } catch (error: IllegalArgumentException) {
                // A file cut short: there is no whole sealed secret in it.
                throw FerryException.Auth(detail(action, error))
            }
        }

    private fun detail(
        action: String,
        error: Exception,
    ) = ErrorDetail(
        code = "app.keystore.$action",
        retryable = false,
        path = null,
        message = error.javaClass.simpleName,
    )

    private companion object {
        const val TRANSFORMATION = "AES/GCM/NoPadding"
        const val IV_BYTES = 12
        const val TAG_BITS = 128
    }
}
