package com.roadwaffle.ferry.words

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.VaultCipher
import uniffi.ferry_ffi.VaultDetection
import uniffi.ferry_ffi.VaultStatus

/**
 * What went wrong with a vault (SPEC §10.3): a wrong password, damaged files and a kind Ferry cannot read are three
 * things, and a server that does not answer is a fourth that has nothing to do with the password.
 */
internal fun Throwable.vaultProblem(
    /** Nothing was typed: it is the kept password that was refused. */
    kept: Boolean = false,
): Problem {
    val error = asFerry()
    val detail = error.detail()
    val words =
        when {
            kept && detail.code == WRONG -> R.string.vault_kept_wrong to R.string.vault_kept_wrong_advice
            detail.code == "vault.not-a-vault" -> R.string.vault_none to R.string.vault_none_advice
            detail.code == "vault.exists" -> R.string.error_vault_exists to R.string.vault_exists_advice
            detail.code == "vault.already-added" -> R.string.vault_added to R.string.vault_added_advice
            detail.code == "vault.uvf" -> R.string.vault_newer to R.string.vault_newer_advice
            detail.code == "vault.unsupported" -> R.string.error_vault_kind to R.string.vault_kind_advice
            detail.code.startsWith("vault.") -> null
            error.kind() == ErrorKind.CORRUPT -> R.string.error_vault_damaged to R.string.error_vault_damaged_advice
            error.kind() == ErrorKind.UNREACHABLE -> R.string.vault_away to R.string.error_unreachable_advice
            else -> null
        } ?: return problem()
    return Problem(words.first, words.second, detail.code, detail.retryable)
}

/** Whether it is the place of the encrypted files that cannot be used now, and not the vault. */
internal fun Throwable.isOfStorage(): Boolean =
    asFerry().kind().let {
        it == ErrorKind.UNREACHABLE ||
            it == ErrorKind.AUTH
    }

internal fun Throwable.isWrongPassword(): Boolean = asFerry().detail().code == WRONG

private const val WRONG = "vault.password.wrong"

/** What is in the way of adding what a folder holds; `null` when it is a vault Ferry reads. */
internal fun VaultDetection.problem(): Problem? =
    when (this) {
        VaultDetection.CRYPTOMATOR -> null
        VaultDetection.LEGACY -> Problem(R.string.vault_here_old, R.string.vault_here_old_note, "vault.legacy")
        VaultDetection.UVF -> Problem(R.string.vault_newer, R.string.vault_newer_advice, "vault.uvf")
        VaultDetection.NOT_A_VAULT -> Problem(R.string.vault_none, R.string.vault_none_advice, "vault.not-a-vault")
    }

@get:StringRes
internal val VaultCipher.title: Int
    get() = if (this == VaultCipher.AES_GCM) R.string.cipher_gcm else R.string.cipher_ctr

@get:StringRes
internal val VaultCipher.note: Int
    get() = if (this == VaultCipher.AES_GCM) R.string.cipher_gcm_note else R.string.cipher_ctr_note

@get:StringRes
internal val VaultStatus.words: Int
    get() =
        when {
            !unlocked -> R.string.vault_locked
            skippingUnreadable -> R.string.vault_unlocked_skipping
            else -> R.string.vault_unlocked
        }
