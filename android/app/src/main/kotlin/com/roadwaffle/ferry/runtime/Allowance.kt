package com.roadwaffle.ferry.runtime

import android.app.ActivityManager
import android.app.usage.UsageStatsManager
import android.content.Context
import android.net.ConnectivityManager
import android.os.PowerManager

/** What Android lets Ferry do while nobody looks at it: why a sync did not run on time (SPEC §15.2, §20.3). */
data class Allowance(
    /** Exempt from battery optimisation: work is not put off while the phone sleeps. */
    val asleep: Boolean,
    /** The person, or the phone by itself, keeps Ferry from working in the background at all. */
    val restricted: Boolean,
    /** How often Android lets it run, by how much it is used: a number of `UsageStatsManager`. */
    val bucket: Int,
    val batterySaver: Boolean,
    /** No mobile data in the background. */
    val dataSaver: Boolean,
) {
    companion object {
        fun now(context: Context): Allowance {
            val power = context.getSystemService(PowerManager::class.java)
            return Allowance(
                asleep = power.isIgnoringBatteryOptimizations(context.packageName),
                restricted = context.getSystemService(ActivityManager::class.java).isBackgroundRestricted,
                bucket = context.getSystemService(UsageStatsManager::class.java).appStandbyBucket,
                batterySaver = power.isPowerSaveMode,
                dataSaver =
                    context.getSystemService(ConnectivityManager::class.java).restrictBackgroundStatus ==
                        ConnectivityManager.RESTRICT_BACKGROUND_STATUS_ENABLED,
            )
        }

        /** The last times Ferry's process ended, newest first. Android's own text of why can say anything. */
        fun exits(context: Context): List<ProcessExit> =
            context
                .getSystemService(ActivityManager::class.java)
                .getHistoricalProcessExitReasons(context.packageName, 0, EXITS)
                .filter { it.processName == context.packageName }
                .map { ProcessExit(it.timestamp, it.reason) }

        private const val EXITS = 16
    }
}
