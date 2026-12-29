package com.roadwaffle.ferry.words

import android.content.Context
import android.text.format.DateFormat
import android.text.format.DateUtils
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.SyncTrigger
import java.util.Calendar

const val MINUTES_IN_HOUR = 60

/** "Every 15 minutes", "Every hour", "Every day at 02:00": how a schedule is read. */
fun SyncTrigger.scheduleWords(context: Context): String? {
    val plurals = context.resources
    return when (this) {
        is SyncTrigger.Every -> {
            val all = minutes.toInt()
            val hours = all / MINUTES_IN_HOUR
            if (all % MINUTES_IN_HOUR == 0) {
                plurals.getQuantityString(R.plurals.every_hours, hours, hours)
            } else {
                plurals.getQuantityString(R.plurals.every_minutes, all, all)
            }
        }

        is SyncTrigger.Daily -> {
            context.getString(R.string.every_day, clock(context, hour.toInt(), minute.toInt()))
        }

        is SyncTrigger.Cron -> {
            context.getString(R.string.schedule_other, expr)
        }

        else -> {
            null
        }
    }
}

/** An hour and a minute the way this phone shows the time. */
fun clock(
    context: Context,
    hour: Int,
    minute: Int,
): String {
    val at =
        Calendar.getInstance().apply {
            set(Calendar.HOUR_OF_DAY, hour)
            set(Calendar.MINUTE, minute)
        }
    return DateFormat.getTimeFormat(context).format(at.time)
}

/** A moment to come: "Today, 14:30". */
fun moment(
    context: Context,
    ms: Long,
): String =
    DateUtils
        .getRelativeDateTimeString(context, ms, DateUtils.DAY_IN_MILLIS, DateUtils.WEEK_IN_MILLIS, 0)
        .toString()
