package com.roadwaffle.ferry.ui.settings

import android.Manifest
import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Build
import android.provider.Settings.ACTION_CHANNEL_NOTIFICATION_SETTINGS
import android.provider.Settings.EXTRA_APP_PACKAGE
import android.provider.Settings.EXTRA_CHANNEL_ID
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Notices
import com.roadwaffle.ferry.runtime.Told
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.openNotificationSettings
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic

private val Told.icon
    get() =
        when (this) {
            Told.OVERDUE -> R.drawable.ic_schedule
            Told.APPROVAL -> R.drawable.ic_warning
            Told.CONFLICT -> R.drawable.ic_compare_arrows
            Told.FAILED -> R.drawable.ic_error
            Told.VAULT -> R.drawable.ic_lock
            Told.FINISHED -> R.drawable.ic_check
        }

/**
 * Which of what Ferry has to say becomes a notification (SPEC §18, §21.4). Android can close each kind too, on its
 * own page; one that is closed there is shown as off, and its row leads there.
 */
@Composable
fun NotificationsScreen(
    ferry: Ferry,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val settings = rememberSettings(ferry)
    var allowed by remember { mutableStateOf(Notices.isAllowed(context)) }
    var open by remember { mutableStateOf(Told.entries.filter { it.isOpen(context) }) }
    val look = {
        allowed = Notices.isAllowed(context)
        open = Told.entries.filter { it.isOpen(context) }
    }
    // Android's own pages change both; coming back shows what they say.
    LifecycleResumeEffect(Unit) {
        look()
        onPauseOrDispose {}
    }
    val allow = rememberAllowNotices(look)
    SettingsPage(R.string.settings_notices, "notifications", onBack) {
        if (!allowed) {
            Row(
                title = stringResource(R.string.settings_notices),
                icon = R.drawable.ic_notifications,
                detail = stringResource(R.string.settings_notices_off),
                onClick = allow,
            )
            Note(stringResource(R.string.tell_off_note))
            Note(stringResource(R.string.tell_here))
            HelpLink(HelpTopic.NOTIFICATIONS)
            return@SettingsPage
        }
        SectionTitle(R.string.tell_title)
        Told.entries.forEach { told ->
            val through = told in open
            SwitchRow(
                told.title,
                told.icon,
                on = through && settings.now.isOn(told.setting),
                detail = if (through) null else stringResource(R.string.tell_closed),
            ) { on ->
                settings.set(told.setting, "$on")
                if (!through) context.openChannel(told)
            }
        }
        Note(stringResource(R.string.tell_note))
        Row(
            title = stringResource(R.string.tell_sounds),
            icon = R.drawable.ic_sound_on,
            detail = stringResource(R.string.tell_sounds_line),
            onClick = context::openNotificationSettings,
        )
        Note(stringResource(R.string.tell_here))
        HelpLink(HelpTopic.NOTIFICATIONS)
    }
}

private fun Context.openChannel(told: Told) =
    startActivity(
        Intent(ACTION_CHANNEL_NOTIFICATION_SETTINGS)
            .putExtra(EXTRA_APP_PACKAGE, packageName)
            .putExtra(EXTRA_CHANNEL_ID, told.channel),
    )

/** Asks for notifications where Android still asks, and opens its page for Ferry where it does not any more. */
@Composable
private fun rememberAllowNotices(onAnswer: () -> Unit): () -> Unit {
    val context = LocalContext.current
    var explained by remember { mutableStateOf(false) }

    fun refusedBefore() =
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            (context as? Activity)?.shouldShowRequestPermissionRationale(Manifest.permission.POST_NOTIFICATIONS) == true
    val ask =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { given ->
            // Android showed nothing and answered no: only its page is left.
            if (!given && !explained && !refusedBefore()) context.openNotificationSettings()
            onAnswer()
        }
    return {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU || Notices.isGranted(context)) {
            context.openNotificationSettings()
        } else {
            explained = refusedBefore()
            ask.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
}
