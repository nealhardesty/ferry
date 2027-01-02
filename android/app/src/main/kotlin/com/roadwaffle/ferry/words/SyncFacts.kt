package com.roadwaffle.ferry.words

import android.content.Context
import android.text.format.DateUtils
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import com.roadwaffle.ferry.R
import uniffi.ferry_ffi.SyncConditions
import uniffi.ferry_ffi.SyncOverview
import uniffi.ferry_ffi.SyncStanding
import uniffi.ferry_ffi.SyncTrigger

/** When a sync runs by itself, so that the difference is never a surprise (SPEC §16.3). */
enum class RunsWhen(
    @param:StringRes val words: Int,
    @param:DrawableRes val icon: Int,
) {
    BACKGROUND(R.string.runs_background, R.drawable.ic_bedtime),
    OPEN(R.string.runs_when_open, R.drawable.ic_smartphone),
    BY_HAND(R.string.runs_by_hand, R.drawable.ic_play_circle),
    ;

    companion object {
        /** The core has the one rule. Until it has said, the triggers alone decide. */
        fun of(
            sync: SyncOverview,
            standing: SyncStanding?,
        ): RunsWhen {
            val triggers = sync.sync.settings.triggers
            val unattended = triggers.any { it.isUnattended() }
            return when {
                standing?.runsInBackground ?: unattended -> BACKGROUND
                unattended || SyncTrigger.OnOpen in triggers -> OPEN
                else -> BY_HAND
            }
        }
    }
}

/** "Next run at 02:00", with the day when that is not today. A time that is not ahead is a run that is owed. */
fun nextRun(
    context: Context,
    ms: Long?,
    now: Long = System.currentTimeMillis(),
): String? =
    when {
        ms == null -> {
            null
        }

        ms <= now -> {
            context.getString(R.string.next_due)
        }

        sameDay(ms, now) -> {
            context.getString(R.string.next_today, time(context, ms))
        }

        else -> {
            val day = DateUtils.FORMAT_SHOW_DATE or DateUtils.FORMAT_SHOW_WEEKDAY or DateUtils.FORMAT_ABBREV_ALL
            context.getString(R.string.next_day, DateUtils.formatDateTime(context, ms, day), time(context, ms))
        }
    }

private fun sameDay(
    one: Long,
    other: Long,
): Boolean {
    val zone = java.time.ZoneId.systemDefault()

    fun day(ms: Long) =
        java.time.Instant
            .ofEpochMilli(ms)
            .atZone(zone)
            .toLocalDate()
    return day(one) == day(other)
}

/** A sync's state in one line of its row: with the vault it waits for, when it tries again, why it is late. */
fun SyncStatus.line(
    context: Context,
    sync: SyncOverview,
    standing: SyncStanding?,
    /** The vault that is in its way, by name. */
    vault: String?,
    now: Long = System.currentTimeMillis(),
): String {
    val title = context.getString(title())
    return when (this) {
        SyncStatus.UpToDate, SyncStatus.Problems, SyncStatus.Stopped, is SyncStatus.Failed -> {
            val ended = sync.lastRun?.endedMs ?: return title
            context.getString(R.string.sync_ago, title, ago(context, ended, now))
        }

        is SyncStatus.Waiting -> {
            val retry = standing?.retryAtMs?.takeIf { it > now }
            when {
                vault != null && waitingCode(detail) in setOf("locked", "") -> {
                    context.getString(R.string.status_waits_for, vault)
                }

                retry != null -> {
                    context.getString(R.string.status_tries_again, title, time(context, retry))
                }

                else -> {
                    title
                }
            }
        }

        is SyncStatus.Overdue -> {
            if (waitingFor == null) {
                context.getString(R.string.status_overdue_android)
            } else {
                context.getString(R.string.status_overdue_why, context.getString(waitingWords(waitingFor)))
            }
        }

        SyncStatus.Due -> {
            context.getString(R.string.status_due_long)
        }

        // A run that waits has changed nothing, and a first run that waits has copied nothing at all.
        SyncStatus.NeedsApproval -> {
            context.getString(
                if (sync.targets.any { it.firstRun }) R.string.status_approval_first else R.string.status_approval,
            )
        }

        else -> {
            title
        }
    }
}

/** What to do about it, or why there is nothing to do, in the sync's own screen. */
fun SyncStatus.advice(
    context: Context,
    sync: SyncOverview,
    standing: SyncStanding?,
): String? =
    when (this) {
        SyncStatus.Off -> {
            context.getString(R.string.status_off_body)
        }

        is SyncStatus.Moving -> {
            context.getString(if (isStuck) R.string.status_move_stuck_body else R.string.status_moving_body)
        }

        SyncStatus.NeedsApproval -> {
            context.getString(R.string.status_approval_body)
        }

        is SyncStatus.Waiting -> {
            context.getString(waitingAdvice(detail))
        }

        is SyncStatus.Overdue -> {
            val owed =
                standing?.owedSinceMs?.let { context.getString(R.string.overdue_since, moment(context, it)) }
                    ?: context.getString(R.string.overdue_plain)
            val why = waitingFor?.let(::waitingAdvice) ?: R.string.overdue_android
            owed + " " + context.getString(why)
        }

        SyncStatus.Due -> {
            context.getString(R.string.due_advice)
        }

        SyncStatus.NotRunYet -> {
            val reviews = sync.sync.settings.reviewFirstRun
            context.getString(if (reviews) R.string.status_not_run_review else R.string.sync_not_run_body)
        }

        else -> {
            null
        }
    }

/** "Only on Wi-Fi · Only while charging". A sync with none of its own follows the usual ones, and it is said. */
fun conditionWords(
    context: Context,
    conditions: SyncConditions?,
): String {
    if (conditions == null) return context.getString(R.string.conditions_usual)
    val networks = conditions.wifiNames.map { context.getString(R.string.conditions_quoted, it) }
    return listOfNotNull(
        when {
            networks.isNotEmpty() -> {
                val names = networks.reduce { all, next -> context.getString(R.string.conditions_or, all, next) }
                context.getString(R.string.conditions_named, names)
            }

            conditions.wifiOnly -> {
                context.getString(R.string.conditions_wifi)
            }

            else -> {
                null
            }
        },
        context.getString(R.string.conditions_charging).takeIf { conditions.charging },
        context.getString(R.string.conditions_tailscale).takeIf { conditions.tailscale },
        context.getString(R.string.conditions_saver).takeIf { conditions.notLowPower },
    ).joinToString(" · ").ifEmpty { context.getString(R.string.conditions_none) }
}
