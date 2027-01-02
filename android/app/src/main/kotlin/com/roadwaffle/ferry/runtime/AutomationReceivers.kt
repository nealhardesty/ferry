package com.roadwaffle.ferry.runtime

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.Intent.FLAG_ACTIVITY_NEW_TASK
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.lifecycle.lifecycleScope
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

    /** Tasker's own name for the texts in which it puts the values of its variables. */
    const val VARIABLES = "net.dinglisch.android.tasker.extras.VARIABLE_REPLACE_KEYS"
}

/** What a request says, whichever way it came. */
internal class Request(
    action: String?,
    extras: Bundle?,
) {
    val sync = extras.number("sync")
    val ask =
        Ask.of(
            action,
            sync,
            vault = extras.number("vault"),
            favorite = extras.number("favorite"),
            paths = extras.paths(),
        )
    val key = extras.words("key")
    val reply = ReplyTo(extras.words("reply_to"), extras.words("request"))
}

private fun BroadcastReceiver.take(
    context: Context,
    action: String?,
    extras: Bundle?,
) {
    val app = context.applicationContext as FerryApplication
    val request = Request(action, extras)
    val pending = goAsync()
    app.runtime.scope.launch {
        try {
            quietly {
                val answer =
                    app.runtime
                        .ready()
                        ?.automation
                        ?.take(request.ask, request.key, request.reply)
                if (answer != null) Automation.answer(app, request.reply, request.sync, answer)
            }
        } finally {
            pending.finish()
        }
    }
}

/**
 * The same for what shows a screen, started by an app that is on the screen itself: Android lets a broadcast bring
 * nothing to the front. It shows nothing of its own. With the request taken, Ferry opens there, behind App Lock.
 */
class AutomationDoor : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val app = application as FerryApplication
        val request = Request(intent?.action, intent?.extras)
        // Nothing else is done from here: a run and a copy need no screen.
        val shows = request.ask is Ask.UnlockVault || request.ask is Ask.OpenFolder
        if (savedInstanceState != null || !shows) return finish()
        lifecycleScope.launch {
            quietly {
                val answer =
                    app.runtime.ready()?.automation?.take(request.ask, request.key, request.reply) { to ->
                        startActivity(Destination.opening(this@AutomationDoor, to).addFlags(FLAG_ACTIVITY_NEW_TASK))
                        Answer(Answer.SHOWN)
                    }
                if (answer != null) Automation.answer(app, request.reply, null, answer)
            }
            finish()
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

/** One file, as text, or several, as a list of texts. */
private fun Bundle?.paths(): List<String> {
    val several =
        safely { this?.getStringArray("paths")?.toList() } ?: safely { this?.getStringArrayList("paths")?.toList() }
    return several.orEmpty() + listOfNotNull(safely { this?.getString("path") }?.trim()?.takeIf { it.isNotEmpty() })
}

/** As a number or as text: Tasker and its like write either. */
private fun Bundle?.number(name: String): Long? =
    (words(name)?.toLongOrNull() ?: safely { this?.getLong(name) } ?: 0L)
        .let { if (it > 0) it else safely { this?.getInt(name) }?.toLong() ?: 0L }
        .takeIf { it > 0 }

private const val LONGEST = 200
