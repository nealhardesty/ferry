package com.roadwaffle.ferry.ui.transfers

import android.content.Context
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.PlacesState
import com.roadwaffle.ferry.runtime.isActive
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.lastName
import uniffi.ferry_ffi.TransferKind
import uniffi.ferry_ffi.TransferPhase
import uniffi.ferry_ffi.TransferRecord
import uniffi.ferry_ffi.TransferState

/** What it does, or how it ended. */
fun TransferRecord.icon(): Int =
    when (state) {
        TransferState.FAILED -> R.drawable.ic_error
        TransferState.DONE -> R.drawable.ic_check
        TransferState.CANCELLED -> R.drawable.ic_close
        TransferState.PAUSED, TransferState.INTERRUPTED -> R.drawable.ic_pause
        else -> kind.icon()
    }

private fun TransferKind.icon(): Int =
    when (this) {
        TransferKind.DELETE -> R.drawable.ic_delete
        TransferKind.MOVE -> R.drawable.ic_drive_file_move
        TransferKind.COMPRESS, TransferKind.EXTRACT -> R.drawable.ic_folder_zip
        TransferKind.VERIFY -> R.drawable.ic_compare_arrows
        TransferKind.UPLOAD -> R.drawable.ic_arrow_circle_up
        TransferKind.DOWNLOAD -> R.drawable.ic_arrow_circle_down
        TransferKind.COPY -> R.drawable.ic_content_copy
    }

/** "Copying Photos: it could not be finished". */
fun TransferRecord.ending(
    context: Context,
    places: PlacesState,
): String =
    when (state) {
        TransferState.FAILED -> context.getString(R.string.spoken_transfer_failed, title(context, places))
        TransferState.CANCELLED -> context.getString(R.string.spoken_transfer_stopped, title(context, places))
        else -> title(context, places)
    }

/** "Copying Photos", "Deleted 3 items", "Uploading 2 items". What comes from another app to this device is "Added". */
fun TransferRecord.title(
    context: Context,
    places: PlacesState,
): String {
    val one = sourcePaths.singleOrNull()?.let(::lastName)
    val what =
        when {
            one != null -> one

            // Nothing is named in or out of a vault (SPEC §10.5), not even how many.
            sourcePaths.isEmpty() -> context.getString(R.string.transfer_files)

            else -> context.resources.getQuantityString(R.plurals.items, sourcePaths.size, sourcePaths.size)
        }
    val (now, done) =
        if (kind == TransferKind.UPLOAD && destLocationId?.let(places::isHere) == true) {
            R.string.transfer_adding to R.string.transfer_added
        } else {
            kind.words()
        }
    return context.getString(if (state == TransferState.DONE) done else now, what)
}

private fun TransferKind.words(): Pair<Int, Int> =
    when (this) {
        TransferKind.COPY -> R.string.transfer_copying to R.string.transfer_copied
        TransferKind.MOVE -> R.string.transfer_moving to R.string.transfer_moved
        TransferKind.DELETE -> R.string.transfer_deleting to R.string.transfer_deleted
        TransferKind.COMPRESS -> R.string.transfer_compressing to R.string.transfer_compressed
        TransferKind.EXTRACT -> R.string.transfer_extracting to R.string.transfer_extracted
        TransferKind.VERIFY -> R.string.transfer_comparing to R.string.transfer_compared
        TransferKind.DOWNLOAD -> R.string.transfer_downloading to R.string.transfer_downloaded
        TransferKind.UPLOAD -> R.string.transfer_uploading to R.string.transfer_uploaded
    }

/** Where it stands, in a word or two. One that waits is never called failed (SPEC §16.3). */
internal fun TransferRecord.stateWords(): Int =
    when (state) {
        TransferState.QUEUED -> {
            R.string.transfer_queued
        }

        TransferState.RUNNING -> {
            when (phase) {
                TransferPhase.PREPARING -> R.string.transfer_counting
                TransferPhase.ASKING -> R.string.transfer_asking
                TransferPhase.IDLE, TransferPhase.WORKING -> R.string.transfer_working
            }
        }

        TransferState.PAUSED -> {
            R.string.transfer_paused
        }

        TransferState.INTERRUPTED -> {
            R.string.transfer_cut_off
        }

        TransferState.DONE -> {
            R.string.transfer_done
        }

        TransferState.FAILED -> {
            R.string.transfer_problems
        }

        TransferState.CANCELLED -> {
            R.string.transfer_canceled
        }
    }

/** Whether it can be gone on with: after a restart nobody knows any more what a job of a vault was about. */
internal val TransferRecord.goesOn: Boolean get() = canResume && sourcePaths.isNotEmpty()

/**
 * How many files got where they were to go. The core counts those it is through with, [failed] ones too; `null` when
 * some failed and nobody knows any more how many.
 */
internal fun TransferRecord.arrived(failed: ULong?): ULong? =
    when {
        failed != null -> filesDone - failed.coerceAtMost(filesDone)
        state == TransferState.FAILED -> null
        else -> filesDone
    }

/** One line under its name: how it stands, how far it is, where to, and the file it is at. */
internal fun TransferRecord.detail(
    context: Context,
    places: PlacesState,
): String {
    val parts = mutableListOf(context.getString(stateWords()))
    val end = finishedMs
    if (end != null) return (parts + ago(context, end)).joinToString(" · ")
    filesTotal?.takeIf { it > 0u }?.let {
        parts += context.getString(R.string.sync_progress, filesDone.toLong(), it.toLong())
    }
    val to = destLocationId
    if (to != null && (kind == TransferKind.COPY || kind == TransferKind.MOVE || kind == TransferKind.UPLOAD)) {
        parts += context.getString(R.string.transfer_to, places.describe(to, destPath.orEmpty()))
    }
    if (isActive && phase == TransferPhase.WORKING) current?.let { parts += lastName(it) }
    return parts.joinToString(" · ")
}
