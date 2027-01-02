package com.roadwaffle.ferry.words

import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.ErrorDetail
import uniffi.ferry_ffi.ErrorKind
import uniffi.ferry_ffi.FerryException

/**
 * A failure as a person reads it (SPEC §22.4): what happened, what to do next,
 * and the code for Details. The library's own text is never the message.
 */
data class Problem(
    @param:StringRes val headline: Int,
    @param:StringRes val advice: Int,
    val code: String,
    /** Whether trying the same again can help. */
    val retryable: Boolean = false,
    /** What the advice names: files, folders. */
    val names: List<String> = emptyList(),
)

fun Throwable.asFerry(): FerryException =
    this as? FerryException
        ?: FerryException.Internal(ErrorDetail("app.unexpected", false, null, javaClass.simpleName))

fun Throwable.problem(): Problem {
    val error = asFerry()
    return problemFor(error.detail(), error.kind())
}

/** Whether this is somebody pressing Stop, which nobody needs to be told of. */
fun Throwable.isCancelled(): Boolean =
    this is kotlinx.coroutines.CancellationException || this is FerryException.Cancelled

/** The words for a run that ended with only a code. */
fun failure(code: String): Problem {
    val kind =
        ErrorKind.AUTH.takeIf { GitWords.isSignIn(code) } ?: ErrorKind.entries.firstOrNull {
            code.startsWith(it.name.lowercase()) ||
                code.startsWith("store.${it.name.lowercase()}")
        }
    return problemFor(ErrorDetail(code, false, null, null), kind ?: ErrorKind.INTERNAL)
}

fun problemFor(
    detail: ErrorDetail,
    kind: ErrorKind,
): Problem {
    val (headline, advice) =
        byCode[detail.code] ?: gitError(detail.code, kind) ?: byPrefix(detail.code)
            ?: byKind.getValue(kind)
    return Problem(headline, advice, detail.code, detail.retryable)
}

private fun byPrefix(code: String): Pair<Int, Int>? =
    when {
        code.startsWith("store.unsupported.name_") -> R.string.error_name to R.string.error_name_advice
        code.startsWith("db.") -> R.string.error_database to R.string.error_database_advice
        else -> null
    }

private val exists = R.string.error_exists to R.string.error_exists_advice
private val changed = R.string.error_changed to R.string.error_changed_advice
private val inUse = R.string.error_in_use to R.string.error_in_use_advice
private val notFolder = R.string.error_not_folder to R.string.error_not_folder_advice
private val untrusted = R.string.error_untrusted to R.string.error_untrusted_advice

/** The folder of this sync is between two places. */
internal const val MOVING = "app.folder-move.busy-sync"

/** The refusals that have a reason of their own, by their code. */
private val byCode: Map<String, Pair<Int, Int>> =
    mapOf(
        "files.ferry-own" to (R.string.error_ferry_own to R.string.error_ferry_own_advice),
        MOVING to (R.string.moving_refused to R.string.moving_refused_advice),
        "location.hidden" to (R.string.error_belongs to R.string.error_belongs_advice),
        "store.corrupt.damaged" to (R.string.error_damaged to R.string.error_damaged_advice),
        "files.exists" to exists,
        "store.conflict.already_exists" to exists,
        "taken" to exists,
        "files.changed" to changed,
        "store.conflict.something_new" to changed,
        "store.conflict.folder_not_empty" to (R.string.error_not_empty to R.string.error_not_empty_advice),
        "store.conflict.not_a_folder" to notFolder,
        "location.path.not-a-folder" to notFolder,
        "files.copy.into-itself" to (R.string.error_into_itself to R.string.error_into_itself_advice),
        "location.in-use" to inUse,
        "connection.in-use" to inUse,
        "vault.in-use" to inUse,
        "store.unsupported.share_level" to (R.string.error_shares_only to R.string.error_shares_only_advice),
        "store.permission.shares_not_listed" to
            (R.string.error_shares_not_listed to R.string.error_shares_not_listed_advice),
        "sync.side.all-shares" to (R.string.error_side_all_shares to R.string.error_side_all_shares_advice),
        "connection.smb.share.in-use" to (R.string.error_share_in_use to R.string.error_share_in_use_advice),
        "sync.trash.in-the-way" to (R.string.error_in_the_way to R.string.error_in_the_way_advice),
        "sync.trash.gone" to (R.string.error_trash_gone to R.string.error_trash_gone_advice),
        "sync.skip.read-only" to (R.string.error_skip_read_only to R.string.error_skip_read_only_advice),
        "sync.skip.unreadable" to (R.string.error_skip_unreadable to R.string.error_skip_unreadable_advice),
        "vault.password.wrong" to (R.string.error_vault_wrong to R.string.error_vault_wrong_advice),
        "vault.exists" to (R.string.error_vault_exists to R.string.error_vault_exists_advice),
        "vault.locked" to (R.string.error_vault_locked to R.string.error_vault_locked_advice),
        "vault.unsupported" to (R.string.error_vault_kind to R.string.error_vault_kind_advice),
        "vault.corrupt" to (R.string.error_vault_damaged to R.string.error_vault_damaged_advice),
        "app.unreadable" to (R.string.viewer_cannot to R.string.viewer_cannot_advice),
        "app.no-app" to (R.string.error_no_app to R.string.error_no_app_advice),
        "sync.overlap" to (R.string.error_overlap to R.string.error_overlap_advice),
        "sync.sync_disabled" to (R.string.error_sync_off to R.string.error_sync_off_advice),
        "sync.not_stopped" to (R.string.error_not_stopped to R.string.error_not_stopped_advice),
        "store.unreachable.tailscale_off" to (R.string.error_tailscale to R.string.error_tailscale_advice),
        "store.tls.untrusted" to untrusted,
        "store.permission.untrusted_certificate" to untrusted,
        "store.unreachable.untrusted_certificate" to untrusted,
        "store.unsupported.too_large" to (R.string.error_too_large to R.string.error_too_large_advice),
    )

private val byKind: Map<ErrorKind, Pair<Int, Int>> =
    mapOf(
        ErrorKind.AUTH to (R.string.error_auth to R.string.error_auth_advice),
        ErrorKind.UNREACHABLE to (R.string.error_unreachable to R.string.error_unreachable_advice),
        ErrorKind.NOT_FOUND to (R.string.error_not_found to R.string.error_refresh_advice),
        ErrorKind.PERMISSION to (R.string.error_permission to R.string.error_permission_advice),
        ErrorKind.CONFLICT to (R.string.error_conflict to R.string.error_conflict_advice),
        ErrorKind.UNSUPPORTED to (R.string.error_unsupported to R.string.error_unsupported_advice),
        ErrorKind.CORRUPT to (R.string.error_corrupt to R.string.error_corrupt_advice),
        ErrorKind.QUOTA to (R.string.error_quota to R.string.error_quota_advice),
        ErrorKind.LOCKED to (R.string.error_locked to R.string.error_locked_advice),
        ErrorKind.CANCELLED to (R.string.error_cancelled to R.string.error_cancelled_advice),
        ErrorKind.INTERNAL to (R.string.error_internal to R.string.error_internal_advice),
    )

/** Problems the app finds by itself, in the same words and with a code as the core's. */
private fun own(code: String) = problemFor(ErrorDetail(code, false, null, null), ErrorKind.UNSUPPORTED)

val unreadable: Problem = own("app.unreadable")
