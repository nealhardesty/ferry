package com.roadwaffle.ferry.words

import android.content.Context
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Answer

/**
 * An answer to another app as one sentence, to show or to speak (SPEC §21.2). It names nothing: not the sync, and
 * not what it waits for. `null` for what only a program understands.
 */
internal fun Answer.sentence(context: Context): String? {
    val all = numbers["syncs"]
    return when {
        all != null -> standings(context, all)
        isStanding -> standing(context)
        "ran" in numbers -> due(context)
        else -> ended(context)
    }
}

/** How many syncs are which way, the ones to look at first. */
private fun Answer.standings(
    context: Context,
    all: Int,
): String {
    val syncs = context.resources.getQuantityString(R.plurals.summary_syncs, all, all)
    val parts =
        STANDINGS.entries.mapNotNull { (code, words) ->
            numbers[code]?.let { context.getString(R.string.summary_part, it, context.getString(words).lowercased()) }
        }
    return if (parts.isEmpty()) "$syncs." else "$syncs: ${parts.joinToString()}."
}

private fun Answer.standing(context: Context): String? {
    val words = STANDINGS[outcome] ?: return null
    val state =
        when {
            outcome == Answer.WAITING -> {
                context.getString(waitingWords(reason))
            }

            reason != null && outcome == "overdue" -> {
                context.getString(R.string.summary_overdue, context.getString(waitingWords(reason)).lowercased())
            }

            else -> {
                context.getString(words)
            }
        }
    return listOfNotNull(
        "$state.",
        lastRun?.let { context.getString(R.string.summary_last, moment(context, it)) },
        nextRun?.let { context.getString(R.string.summary_next, moment(context, it)) },
    ).joinToString(" ")
}

/** What a run of everything due came to. */
private fun Answer.due(context: Context): String {
    val parts =
        listOf(
            "ran" to R.plurals.summary_ran,
            "waiting" to R.plurals.summary_waited,
            "needs_approval" to R.plurals.summary_approval,
            "failed" to R.plurals.summary_failed,
        ).mapNotNull { (code, words) ->
            numbers[code]?.takeIf { it > 0 }?.let { context.resources.getQuantityString(words, it, it) }
        }
    return if (parts.isEmpty()) context.getString(R.string.summary_none_due) else parts.joinToString() + "."
}

private fun Answer.ended(context: Context): String? {
    val plurals = context.resources
    return when (outcome) {
        Answer.RAN -> {
            val vaults = numbers["vaults"]
            if (vaults != null) {
                return if (vaults == 0) {
                    context.getString(R.string.summary_no_vault)
                } else {
                    plurals.getQuantityString(R.plurals.summary_locked, vaults, vaults)
                }
            }
            val files = numbers["files"] ?: 0
            val conflicts = numbers["conflicts"] ?: 0
            listOfNotNull(
                plurals.getQuantityString(R.plurals.summary_files, files, files),
                conflicts.takeIf { it > 0 }?.let { plurals.getQuantityString(R.plurals.summary_conflicts, it, it) },
                context.getString(R.string.summary_problems).takeIf { (numbers["problems"] ?: 0) > 0 },
            ).joinToString(" ")
        }

        Answer.NOTHING -> {
            context.getString(R.string.summary_nothing)
        }

        Answer.WAITING -> {
            if (reason == "running") {
                context.getString(R.string.summary_running)
            } else {
                context.getString(R.string.summary_not_now, context.getString(waitingWords(reason)).lowercased())
            }
        }

        Answer.NEEDS_APPROVAL -> {
            context.getString(R.string.summary_stopped)
        }

        Answer.FAILED -> {
            context.getString(R.string.summary_not_done, reason.orEmpty())
        }

        Answer.SHOWN -> {
            context.getString(R.string.summary_shown)
        }

        Answer.TOLD -> {
            context.getString(R.string.summary_told)
        }

        Answer.TAKEN -> {
            val files = numbers["files"] ?: 0
            plurals.getQuantityString(R.plurals.summary_taken, files, files)
        }

        else -> {
            null
        }
    }
}

/** In the middle of a sentence, but for a name such as Wi-Fi or Tailscale. */
private fun String.lowercased(): String =
    if (getOrNull(1)?.isLowerCase() == true && !startsWith("Wi-Fi") && !startsWith("Tailscale")) {
        replaceFirstChar { it.lowercase() }
    } else {
        this
    }

/** The codes of `STATUS`, those to look at first. */
private val STANDINGS =
    linkedMapOf(
        "failed" to R.string.status_failed,
        "needs_approval" to R.string.status_needs_approval,
        "problems" to R.string.status_problems,
        "overdue" to R.string.status_overdue,
        "waiting" to R.string.summary_waiting,
        "due" to R.string.status_due,
        "syncing" to R.string.status_syncing,
        "stopped" to R.string.status_stopped,
        "not_run" to R.string.status_not_run,
        "off" to R.string.status_off,
        "up_to_date" to R.string.status_up_to_date,
    )
