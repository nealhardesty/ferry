package com.roadwaffle.ferry.ui.lock

import android.app.Activity
import android.view.View
import android.view.inspector.WindowInspector

/**
 * Hides what was on screen when Ferry was left, until it is known whether it may be seen again. Without it Android
 * shows the last picture for a moment before the lock takes its place. A dialog, a menu and a sheet are windows of
 * their own, so every window of Ferry's is hidden.
 */
object Curtain {
    private val hidden = mutableListOf<View>()

    fun close(activity: Activity) {
        for (window in WindowInspector.getGlobalWindowViews()) {
            // Android shows an activity's own window again by itself, so there it is what is in it.
            val view = if (window === activity.window.decorView) window.findViewById(android.R.id.content) else window
            if (view.visibility != View.VISIBLE) continue
            view.visibility = View.INVISIBLE
            hidden += view
        }
    }

    fun open() {
        hidden.forEach { it.visibility = View.VISIBLE }
        hidden.clear()
    }
}
