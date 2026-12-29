package com.roadwaffle.ferry.runtime

import uniffi.ferry_ffi.DueReport

/** When Android should start Ferry next, from what the core said is owed (SPEC §5.7, §20.3). */
data class WakePlan(
    /** Whether any sync runs with Ferry closed. If not, Android is asked for nothing. */
    val any: Boolean,
    /** The moment the core asked for, in Unix milliseconds. */
    val at: Long? = null,
    /** Something waits for this, so Ferry is also started as soon as it is there. */
    val onNetwork: Boolean = false,
    val onWifi: Boolean = false,
    val onPower: Boolean = false,
) {
    /** How long until then. Never at once: a run that cannot start would be asked for again without end. */
    fun delay(now: Long): Long? = at?.let { (it - now).coerceAtLeast(SOONEST_MS) }

    companion object {
        const val SOONEST_MS = 60_000L

        fun of(
            report: DueReport,
            any: Boolean,
        ): WakePlan {
            if (!any) return WakePlan(any = false)
            // A run that finds its condition unmet is listed as started, with the reason; the wakes after it
            // list the sync as waiting.
            val reasons =
                (report.waiting.map { it.reason } + report.ran.mapNotNull { it.detail })
                    .map { it.substringBefore(':') }
                    .toSet()
            return WakePlan(
                any = true,
                at = report.nextWakeMs,
                onNetwork = "offline" in reasons,
                onWifi = "not_on_wifi" in reasons,
                onPower = "not_charging" in reasons,
            )
        }
    }
}
