package com.roadwaffle.ferry.ui.common

import android.Manifest
import android.annotation.SuppressLint
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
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
import androidx.core.net.toUri
import com.roadwaffle.ferry.R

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
 * still tried: an address on the internet needs no permission.
 */
@Composable
fun rememberLocalNetwork(): ((() -> Unit) -> Unit) {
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
            onConfirm = { if (needsAsking(context)) ask.launch(Manifest.permission.ACCESS_LOCAL_NETWORK) },
        )
    }
    return { work ->
        if (needsAsking(context)) {
            waiting = work
            explains = true
        } else {
            work()
        }
    }
}

/** Whether the local network is closed to Ferry until the person says otherwise. */
fun needsAsking(context: Context): Boolean =
    Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN &&
        context.checkSelfPermission(Manifest.permission.ACCESS_LOCAL_NETWORK) != PackageManager.PERMISSION_GRANTED
