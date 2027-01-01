package com.roadwaffle.ferry.words

import android.app.ApplicationExitInfo
import android.app.usage.UsageStatsManager
import android.content.Context
import android.icu.text.ListFormatter
import android.text.format.DateUtils
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.work.WorkInfo
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.NextWake
import com.roadwaffle.ferry.runtime.WakeEntry
import com.roadwaffle.ferry.runtime.WakeSource
import uniffi.ferry_ffi.NetworkKind
import java.util.Locale

/** Background Activity in words (SPEC §15.1). */
@StringRes
fun WakeSource.title(): Int =
    when (this) {
        WakeSource.REGULAR -> R.string.source_regular
        WakeSource.NEXT -> R.string.source_next
        WakeSource.NETWORK -> R.string.source_network
        WakeSource.WIFI -> R.string.source_wifi
        WakeSource.POWER -> R.string.source_power
        WakeSource.CHANGED -> R.string.source_changed
        WakeSource.ASKED -> R.string.source_asked
        WakeSource.NOTICE -> R.string.source_notice
        WakeSource.APP -> R.string.source_app
        WakeSource.TEST -> R.string.source_test
    }

/** The same, of what is still to come. */
@StringRes
private fun WakeSource.asked(): Int =
    when (this) {
        WakeSource.NETWORK -> R.string.ask_network
        WakeSource.WIFI -> R.string.ask_wifi
        WakeSource.POWER -> R.string.ask_power
        WakeSource.CHANGED -> R.string.ask_changed
        else -> title()
    }

fun NextWake.words(
    context: Context,
    now: Long = System.currentTimeMillis(),
): String {
    val what = context.getString(source.asked())
    val at = atMs?.takeIf { it > now } ?: return context.getString(R.string.wakes_soon, what)
    return context.getString(R.string.wakes_not_before, what, stamp(context, at))
}

/** A moment as a record has it: "Dec 31, 02:14". */
fun stamp(
    context: Context,
    ms: Long,
): String =
    DateUtils.formatDateTime(
        context,
        ms,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_TIME or DateUtils.FORMAT_ABBREV_ALL,
    )

@DrawableRes
fun WakeEntry.icon(): Int =
    when {
        failure != null || exit != null -> R.drawable.ic_error
        ran.any { it.result == "failed" } -> R.drawable.ic_warning
        cutOff || stop != null -> R.drawable.ic_schedule
        ran.isNotEmpty() -> R.drawable.ic_check_circle
        waiting.isNotEmpty() -> R.drawable.ic_schedule
        else -> R.drawable.ic_bedtime
    }

/** "Ran Photos and Notes · “Music”: Waiting for Wi-Fi". */
fun WakeEntry.outcome(context: Context): String {
    failure?.let { return context.getString(R.string.wake_failed) + ": " + it }
    val parts = mutableListOf<String>()
    if (ran.isNotEmpty()) {
        parts += context.getString(R.string.wake_ran_names, ListFormatter.getInstance().format(ran.map { it.name }))
    }
    waiting.forEach { parts += context.getString(R.string.wake_one_waited, it.name, it.words(context)) }
    if (cutOff) parts += context.getString(R.string.wake_cut_off)
    ending(context)?.let { parts += it }
    if (parts.isEmpty()) {
        parts += context.getString(if (endedMs == null) R.string.wake_goes_on else R.string.wake_idle)
    }
    return parts.joinToString(" · ")
}

/** Why it did not come to its own end; `null` when it did. */
fun WakeEntry.ending(context: Context): String? =
    when {
        exit != null -> context.getString(exitWords(exit))
        stop != null -> context.getString(R.string.wake_ended_by) + ": " + context.getString(stopWords(stop))
        else -> null
    }

fun WakeEntry.took(context: Context): String? = tookMs?.let { length(context, it) }

private fun length(
    context: Context,
    ms: Long,
): String =
    if (ms < DateUtils.MINUTE_IN_MILLIS) {
        context.getString(R.string.wake_seconds, String.format(Locale.getDefault(), "%.1f", ms / SECOND))
    } else {
        DateUtils.formatElapsedTime(ms / DateUtils.SECOND_IN_MILLIS)
    }

private const val SECOND = 1000.0

fun WakeEntry.Ran.words(context: Context): String {
    val parts = mutableListOf<String>()
    parts +=
        when (result) {
            "done" -> context.getString(R.string.wake_done)
            "done_with_issues" -> context.getString(R.string.status_problems)
            "waiting" -> context.getString(waitingWords(detail))
            "stopped_by_guard" -> context.getString(R.string.status_needs_approval)
            "failed" -> context.getString(R.string.wake_failed_code, errorCode ?: "internal")
            else -> context.getString(R.string.wake_unfinished)
        }
    if (files > 0) {
        val count = files.toInt()
        parts +=
            context.getString(
                R.string.wake_files,
                context.resources.getQuantityString(R.plurals.files, count, count),
                bytes(context, bytes.toULong()),
            )
    }
    if (conflicts > 0) {
        val count = conflicts.toInt()
        parts += context.resources.getQuantityString(R.plurals.conflicts, count, count)
    }
    if (cutOff) parts += context.getString(R.string.wake_cut_off)
    return parts.joinToString(" · ")
}

fun WakeEntry.Waiting.words(context: Context): String {
    val words =
        context.getString(if (reason == "needs_approval") R.string.status_needs_approval else waitingWords(reason))
    return retryMs?.let { context.getString(R.string.wake_tries, words, stamp(context, it)) } ?: words
}

@StringRes
fun WakeEntry.Device.words(): Int =
    when (network) {
        "wifi" -> if (wifiNamed) R.string.wake_wifi_named else R.string.wake_wifi_unnamed
        "cellular" -> R.string.network_mobile
        "wired" -> R.string.network_wired
        "offline" -> R.string.network_none
        "other" -> R.string.network_other
        else -> R.string.unknown
    }

@StringRes
fun NetworkKind.title(): Int =
    when (this) {
        NetworkKind.WIFI -> R.string.network_wifi
        NetworkKind.CELLULAR -> R.string.network_mobile
        NetworkKind.WIRED -> R.string.network_wired
        NetworkKind.OFFLINE -> R.string.network_none
        NetworkKind.OTHER -> R.string.network_other
        NetworkKind.UNKNOWN -> R.string.unknown
    }

/** WorkManager's reasons, which are those of Android's own jobs. */
@StringRes
fun stopWords(reason: Int): Int =
    when (reason) {
        WorkInfo.STOP_REASON_TIMEOUT, WorkInfo.STOP_REASON_FOREGROUND_SERVICE_TIMEOUT -> R.string.stop_timeout

        WorkInfo.STOP_REASON_QUOTA -> R.string.stop_quota

        WorkInfo.STOP_REASON_CONSTRAINT_CONNECTIVITY -> R.string.stop_network

        WorkInfo.STOP_REASON_CONSTRAINT_BATTERY_NOT_LOW, WorkInfo.STOP_REASON_CONSTRAINT_CHARGING,
        WorkInfo.STOP_REASON_CONSTRAINT_STORAGE_NOT_LOW,
        -> R.string.stop_condition

        WorkInfo.STOP_REASON_CONSTRAINT_DEVICE_IDLE, WorkInfo.STOP_REASON_DEVICE_STATE -> R.string.stop_idle

        WorkInfo.STOP_REASON_BACKGROUND_RESTRICTION -> R.string.stop_restricted

        WorkInfo.STOP_REASON_APP_STANDBY -> R.string.stop_standby

        WorkInfo.STOP_REASON_USER -> R.string.stop_user

        WorkInfo.STOP_REASON_CANCELLED_BY_APP -> R.string.stop_replaced

        else -> R.string.stop_system
    }

@StringRes
fun exitWords(reason: Int): Int =
    when (reason) {
        ApplicationExitInfo.REASON_LOW_MEMORY -> R.string.exit_memory
        ApplicationExitInfo.REASON_CRASH, ApplicationExitInfo.REASON_CRASH_NATIVE -> R.string.exit_crash
        ApplicationExitInfo.REASON_ANR -> R.string.exit_hung
        ApplicationExitInfo.REASON_USER_REQUESTED, ApplicationExitInfo.REASON_USER_STOPPED -> R.string.exit_user
        PACKAGE_STATE_CHANGE, PACKAGE_UPDATED -> R.string.exit_updated
        ApplicationExitInfo.REASON_PERMISSION_CHANGE -> R.string.exit_permission
        ApplicationExitInfo.REASON_EXCESSIVE_RESOURCE_USAGE -> R.string.exit_resources
        ApplicationExitInfo.REASON_EXIT_SELF -> R.string.exit_self
        else -> R.string.exit_other
    }

/** Of Android 14; on an older phone they never come. */
private const val PACKAGE_STATE_CHANGE = 15
private const val PACKAGE_UPDATED = 16

/** How often Android lets an app work that is used as much as Ferry is. */
@StringRes
fun bucketWords(bucket: Int): Int =
    when {
        bucket <= UsageStatsManager.STANDBY_BUCKET_ACTIVE -> R.string.bucket_free
        bucket <= UsageStatsManager.STANDBY_BUCKET_WORKING_SET -> R.string.bucket_often
        bucket <= UsageStatsManager.STANDBY_BUCKET_FREQUENT -> R.string.bucket_less
        bucket <= UsageStatsManager.STANDBY_BUCKET_RARE -> R.string.bucket_rare
        else -> R.string.bucket_restricted
    }

/** The last week in one line. */
fun summary(
    context: Context,
    entries: List<WakeEntry>,
    now: Long = System.currentTimeMillis(),
): String {
    val (ran, idle, rest) = week(entries, now)
    val all = ran + idle + rest
    val times = context.resources.getQuantityString(R.plurals.wakes_times, all, all)
    return context.getString(R.string.wakes_summary, times, ran, idle, rest)
}

/** How many ran a sync, found nothing due, and could only wait; the button's own are not counted. */
internal fun week(
    entries: List<WakeEntry>,
    now: Long,
): Triple<Int, Int, Int> {
    val week = entries.filter { it.startedMs >= now - DateUtils.WEEK_IN_MILLIS && it.source != WakeSource.TEST }
    val ran = week.count { it.ran.isNotEmpty() }
    val idle = week.count { it.wasIdle }
    return Triple(ran, idle, week.size - ran - idle)
}

/** The whole history, newest first, to send to whoever is helping. */
fun historyText(
    context: Context,
    entries: List<WakeEntry>,
): String =
    buildString {
        appendLine("Ferry: background activity")
        appendLine(summary(context, entries))
        for (entry in entries.sortedByDescending { it.startedMs }) {
            appendLine()
            append(stamp(context, entry.startedMs)).append("  ").append(context.getString(entry.source.title()))
            entry.took(context)?.let { append("  ").append(context.getString(R.string.wake_took_line, it)) }
            appendLine()
            appendLine("  " + entry.outcome(context))
            entry.ran.forEach { appendLine("  ${it.name}: ${it.words(context)}") }
        }
    }
