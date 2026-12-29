package com.roadwaffle.ferry.runtime

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** After a restart, an update of Ferry, or a change of clock or time zone, what is due is looked at again. */
class SystemReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        when (intent.action) {
            Intent.ACTION_BOOT_COMPLETED, Intent.ACTION_MY_PACKAGE_REPLACED,
            Intent.ACTION_TIME_CHANGED, Intent.ACTION_TIMEZONE_CHANGED,
            -> Background.now(context)
        }
    }
}

/** A notification's Sync Now, which does not open Ferry. */
class NoticeReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        val sync = intent.getLongExtra(SYNC, 0L)
        if (sync == 0L) return
        Notices.withdraw(context, intent.getStringExtra(TAG))
        Background.now(context, sync)
    }

    companion object {
        const val SYNC = "sync"
        const val TAG = "tag"
    }
}
