package com.roadwaffle.ferry.runtime

import android.app.KeyguardManager
import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_STRONG
import android.hardware.biometrics.BiometricManager.Authenticators.BIOMETRIC_WEAK
import android.hardware.biometrics.BiometricManager.Authenticators.DEVICE_CREDENTIAL
import android.hardware.biometrics.BiometricPrompt
import android.os.CancellationSignal
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.ProviderException
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import kotlin.coroutines.resume

/** What the phone said when it was asked for its owner. */
enum class OwnerAnswer { YES, REFUSED, CANCELLED, UNAVAILABLE }

/** The phone's own ways of knowing who holds it (SPEC §14.3). Tests hand in one of their own. */
interface Owner {
    /** A fingerprint or a face is enrolled that can be asked for now. */
    fun hasBiometrics(): Boolean

    /** The phone has a PIN, a pattern or a password of its own. */
    fun hasPasscode(): Boolean

    /** Whether the enrolled fingers and faces are the ones of the last [trust]. */
    fun isTrusted(): Boolean

    /** The owner is here: whoever is enrolled now is theirs. */
    fun trust()

    /** Asks for a finger or a face, with the phone's passcode behind it if [passcode]. */
    suspend fun ask(
        @StringRes title: Int,
        passcode: Boolean,
    ): OwnerAnswer
}

/** Android's own prompt. It belongs to the system and shows nothing of Ferry's but the title. */
class PhoneOwner(
    private val context: Context,
) : Owner {
    private val biometrics = context.getSystemService(BiometricManager::class.java)

    override fun hasBiometrics() = biometrics.canAuthenticate(BIOMETRIC_WEAK) == BiometricManager.BIOMETRIC_SUCCESS

    override fun hasPasscode() = context.getSystemService(KeyguardManager::class.java).isDeviceSecure

    // Android tells nobody who is enrolled. A key bound to the enrolled fingers and faces does: it is dead for good
    // once one more is added. Only a sensor of the strong class can have such a key, so behind Ferry's own PIN only
    // that class is trusted.
    override fun isTrusted(): Boolean =
        try {
            val key = keys().getKey(KEY, null) as? SecretKey
            key != null && true.also { Cipher.getInstance(TRANSFORMATION).init(Cipher.ENCRYPT_MODE, key) }
        } catch (_: GeneralSecurityException) {
            false
        } catch (_: ProviderException) {
            false
        }

    override fun trust() {
        try {
            keys().deleteEntry(KEY)
            if (biometrics.canAuthenticate(BIOMETRIC_STRONG) != BiometricManager.BIOMETRIC_SUCCESS) return
            val spec =
                KeyGenParameterSpec
                    .Builder(KEY, KeyProperties.PURPOSE_ENCRYPT)
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setUserAuthenticationRequired(true)
                    .setUserAuthenticationParameters(0, KeyProperties.AUTH_BIOMETRIC_STRONG)
                    .setInvalidatedByBiometricEnrollment(true)
                    .build()
            KeyGenerator
                .getInstance(KeyProperties.KEY_ALGORITHM_AES, PROVIDER)
                .apply { init(spec) }
                .generateKey()
        } catch (_: GeneralSecurityException) {
            // No key, no trust: the PIN is asked for, which always works.
        } catch (_: ProviderException) {
        }
    }

    private fun keys() = KeyStore.getInstance(PROVIDER).apply { load(null) }

    override suspend fun ask(
        @StringRes title: Int,
        passcode: Boolean,
    ): OwnerAnswer {
        if (if (passcode) !hasPasscode() else !hasBiometrics()) return OwnerAnswer.UNAVAILABLE
        return withContext(Dispatchers.Main.immediate) {
            suspendCancellableCoroutine { waiting ->
                fun answer(with: OwnerAnswer) {
                    if (waiting.isActive) waiting.resume(with)
                }
                val prompt =
                    BiometricPrompt
                        .Builder(context)
                        .setTitle(context.getString(title))
                        .setConfirmationRequired(false)
                if (passcode) {
                    prompt.setAllowedAuthenticators(BIOMETRIC_WEAK or DEVICE_CREDENTIAL)
                } else {
                    prompt
                        .setAllowedAuthenticators(BIOMETRIC_WEAK)
                        .setNegativeButton(context.getString(R.string.cancel), context.mainExecutor) { _, _ ->
                            answer(OwnerAnswer.CANCELLED)
                        }
                }
                val signal = CancellationSignal()
                waiting.invokeOnCancellation { signal.cancel() }
                prompt.build().authenticate(
                    signal,
                    context.mainExecutor,
                    object : BiometricPrompt.AuthenticationCallback() {
                        override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult) =
                            answer(OwnerAnswer.YES)

                        override fun onAuthenticationError(
                            code: Int,
                            words: CharSequence?,
                        ) = answer(meaning(code))
                    },
                )
            }
        }
    }

    private fun meaning(code: Int) =
        when (code) {
            BiometricPrompt.BIOMETRIC_ERROR_NO_DEVICE_CREDENTIAL,
            BiometricPrompt.BIOMETRIC_ERROR_NO_BIOMETRICS,
            BiometricPrompt.BIOMETRIC_ERROR_HW_NOT_PRESENT,
            BiometricPrompt.BIOMETRIC_ERROR_HW_UNAVAILABLE,
            -> OwnerAnswer.UNAVAILABLE

            BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT,
            BiometricPrompt.BIOMETRIC_ERROR_LOCKOUT_PERMANENT,
            BiometricPrompt.BIOMETRIC_ERROR_UNABLE_TO_PROCESS,
            -> OwnerAnswer.REFUSED

            else -> OwnerAnswer.CANCELLED
        }

    private companion object {
        const val PROVIDER = "AndroidKeyStore"
        const val KEY = "ferry.lock.biometrics"
        const val TRANSFORMATION = "AES/GCM/NoPadding"
    }
}
