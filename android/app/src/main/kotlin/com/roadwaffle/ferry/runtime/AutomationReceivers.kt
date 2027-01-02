package com.roadwaffle.ferry.runtime

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Bundle
import com.roadwaffle.ferry.FerryApplication
import kotlinx.coroutines.launch

/** A request from another app (SPEC §21.2). Whether it is heeded is for [Automation] to say. */
class AutomationReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) = take(context, intent.action, intent.extras)
}

/** The same out of an automation app's own list of actions, as [com.roadwaffle.ferry.ui.automation.AutomationActivity] set it up. */
class PluginReceiver : BroadcastReceiver() {
    override fun onReceive(
        context: Context,
        intent: Intent,
    ) {
        if (intent.action != Plugin.FIRE) return
        val set = safely { intent.getBundleExtra(Plugin.BUNDLE) } ?: return
        take(context, safely { set.getString(Plugin.ACTION) }, set)
    }
}

/** The names automation apps and their plug-ins have agreed on. */
internal object Plugin {
    const val FIRE = "com.twofortyfouram.locale.intent.action.FIRE_SETTING"
    const val BUNDLE = "com.twofortyfouram.locale.intent.extra.BUNDLE"
    const val BLURB = "com.twofortyfouram.locale.intent.extra.BLURB"
    const val ACTION = "action"
}

private fun BroadcastReceiver.take(
    context: Context,
    action: String?,
    extras: Bundle?,
) {
    val app = context.applicationContext as FerryApplication
    val sync = extras.number("sync")
    val ask = Ask.of(action, sync)
    val key = extras.words("key")
    val reply = ReplyTo(extras.words("reply_to"), extras.words("request"))
    val pending = goAsync()
    app.runtime.scope.launch {
        try {
            quietly {
                val answer =
                    app.runtime
                        .ready()
                        ?.automation
                        ?.take(ask, key, reply)
                if (answer != null) Automation.answer(app, reply, sync, answer)
            }
        } finally {
            pending.finish()
        }
    }
}

/** What another app packs can be anything, and unpacking it may fail. */
private fun <T> safely(work: () -> T?): T? =
    try {
        work()
    } catch (_: RuntimeException) {
        null
    }

private fun Bundle?.words(name: String): String? =
    safely { this?.getString(name) }?.trim()?.takeIf { it.length in 1..LONGEST }

/** As a number or as text: Tasker and its like write either. */
private fun Bundle?.number(name: String): Long? =
    (words(name)?.toLongOrNull() ?: safely { this?.getLong(name) } ?: 0L)
        .let { if (it > 0) it else safely { this?.getInt(name) }?.toLong() ?: 0L }
        .takeIf { it > 0 }

private const val LONGEST = 200
