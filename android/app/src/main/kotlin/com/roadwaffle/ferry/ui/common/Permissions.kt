package com.roadwaffle.ferry.ui.common

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import android.provider.Settings
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.stringResource
import androidx.core.content.edit
import androidx.core.net.toUri
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Notices

/** Opens the system's page where Ferry is given All Files Access (SPEC §20.2). */
@SuppressLint("InlinedApi")
fun Context.openFilesAccess() {
    val own = Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, "package:$packageName".toUri())
    try {
        startActivity(own)
    } catch (_: ActivityNotFoundException) {
        // Some phones have only the list of every app.
        startActivity(Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION))
    }
}

/**
 * Android 17 lets nothing reach the local network without a permission. The
 * returned function says why in one sentence, asks, and then does the work;
 * where nothing need be asked it does the work at once. Refused, the work is
 * still tried: an address on the internet needs no permission. Nor does what
 * is only on this phone or in Google Drive, and there it is not asked ([needed]).
 */
@Composable
fun rememberLocalNetwork(needed: Boolean = true): ((() -> Unit) -> Unit) {
    val context = LocalContext.current
    var waiting by remember { mutableStateOf<(() -> Unit)?>(null) }
    var explains by remember { mutableStateOf(false) }
    val ask =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
            waiting?.invoke()
            waiting = null
        }
    if (explains) {
        ConfirmDialog(
            title = stringResource(R.string.local_title),
            body = stringResource(R.string.local_body),
            confirm = stringResource(R.string.allow),
            dismiss = stringResource(R.string.not_now),
            onDismiss = { explains = false },
            onRefuse = {
                explains = false
                waiting?.invoke()
                waiting = null
            },
            onConfirm = { if (needsAsking(context)) ask.launch(Manifest.permission.ACCESS_LOCAL_NETWORK) },
        )
    }
    return { work ->
        if (needed && needsAsking(context)) {
            waiting = work
            explains = true
        } else {
            work()
        }
    }
}

/**
 * What a schedule needs from Android (SPEC §20.2): to tell the person when a run needs them, and to
 * work while the phone sleeps. One explanation, once in the app's life; Settings has both for later.
 */
@Composable
fun rememberUnattended(): () -> Unit {
    val context = LocalContext.current
    val kept = remember { context.getSharedPreferences("asked", Context.MODE_PRIVATE) }
    var explains by remember { mutableStateOf(false) }
    val battery = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) {}
    val askBattery = { if (!context.runsWhileAsleep()) battery.launch(context.batteryRequest()) }
    val notices = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { askBattery() }
    if (explains) {
        ConfirmDialog(
            title = stringResource(R.string.unattended_title),
            body = stringResource(R.string.unattended_body),
            confirm = stringResource(R.string.go_on),
            dismiss = stringResource(R.string.not_now),
            onDismiss = { explains = false },
            onConfirm = {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU && !Notices.isAllowed(context)) {
                    notices.launch(Manifest.permission.POST_NOTIFICATIONS)
                } else {
                    askBattery()
                }
            },
        )
    }
    return {
        if (!kept.getBoolean("unattended", false) && !(Notices.isAllowed(context) && context.runsWhileAsleep())) {
            kept.edit { putBoolean("unattended", true) }
            explains = true
        }
    }
}

/** Whether Android lets Ferry work on time while the phone sleeps. */
fun Context.runsWhileAsleep(): Boolean =
    getSystemService(PowerManager::class.java).isIgnoringBatteryOptimizations(packageName)

/** Android's own question. Not allowed to every app on Google Play, where Ferry is not (D-07). */
@SuppressLint("BatteryLife")
fun Context.batteryRequest() =
    Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, "package:$packageName".toUri())

/** The system's page with Ferry's notifications. */
fun Context.openNotificationSettings() =
    startActivity(
        Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName),
    )

/** Whether the local network is closed to Ferry until the person says otherwise. */
fun needsAsking(context: Context): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN &&
        context.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED

/** Android's own page for cards and drives: only there can one be taken out safely. */
fun Context.openStorageSettings() {
    runCatching { startActivity(Intent(Settings.ACTION_INTERNAL_STORAGE_SETTINGS)) }
}
