package com.roadwaffle.ferry.words

import android.content.Context
import android.text.format.DateUtils
import android.text.format.Formatter
import com.roadwaffle.ferry.R

fun bytes(
    context: Context,
    count: ULong,
): String = Formatter.formatShortFileSize(context, count.coerceAtMost(Long.MAX_VALUE.toULong()).toLong())

/** "12 minutes ago", or "just now" inside a minute. */
fun ago(
    context: Context,
    ms: Long,
    now: Long = System.currentTimeMillis(),
): String =
    if (now - ms < DateUtils.MINUTE_IN_MILLIS) {
        context.getString(R.string.just_now)
    } else {
        DateUtils.getRelativeTimeSpanString(ms, now, DateUtils.MINUTE_IN_MILLIS).toString()
    }

/** A file's date as a list shows it: short, and with the year when it is not this one. */
fun date(
    context: Context,
    ms: Long,
): String =
    DateUtils.formatDateTime(
        context,
        ms,
        DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_ABBREV_ALL,
    )

/** A moment's time of day as this phone shows it. */
fun time(
    context: Context,
    ms: Long,
): String = DateUtils.formatDateTime(context, ms, DateUtils.FORMAT_SHOW_TIME)

/** The last part of a path. */
fun lastName(path: String): String = path.trimEnd('/').substringAfterLast('/')

/** The path of the folder that holds this one; empty at the top. */
fun parentPath(path: String): String = path.trimEnd('/').substringBeforeLast('/', "")

fun childPath(
    folder: String,
    name: String,
): String = if (folder.isEmpty()) name else "$folder/$name"
