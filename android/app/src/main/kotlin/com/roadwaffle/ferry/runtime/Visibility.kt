package com.roadwaffle.ferry.runtime

import android.app.Activity
import android.app.Application
import android.os.Bundle

/** Whether somebody is looking at Ferry. Android lets an app start a service freely only then. */
object Visibility : Application.ActivityLifecycleCallbacks {
    @Volatile private var started = 0

    val isVisible: Boolean get() = started > 0

    /** Called when the last of Ferry's screens is gone. */
    @Volatile var whenLeft: () -> Unit = {}

    override fun onActivityStarted(activity: Activity) {
        started += 1
    }

    override fun onActivityStopped(activity: Activity) {
        started -= 1
        if (started == 0) whenLeft()
    }

    override fun onActivityCreated(
        activity: Activity,
        savedInstanceState: Bundle?,
    ) = Unit

    override fun onActivityResumed(activity: Activity) = Unit

    override fun onActivityPaused(activity: Activity) = Unit

    override fun onActivitySaveInstanceState(
        activity: Activity,
        outState: Bundle,
    ) = Unit

    override fun onActivityDestroyed(activity: Activity) = Unit
}
