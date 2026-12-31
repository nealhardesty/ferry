package com.roadwaffle.ferry.ui.syncs

import android.Manifest.permission.ACCESS_BACKGROUND_LOCATION
import android.Manifest.permission.ACCESS_COARSE_LOCATION
import android.Manifest.permission.ACCESS_FINE_LOCATION
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.activity.compose.BackHandler
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.WifiName
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.NameDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.SymbolButton
import com.roadwaffle.ferry.ui.wide.readable

/** The Wi-Fi networks a sync may start on by itself, and what Android wants before it tells their names (SPEC §5.4). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun WifiNamesScreen(
    ferry: Ferry,
    names: List<String>,
    onChange: (List<String>) -> Unit,
    onBack: () -> Unit,
) {
    // It stands inside the options: the system's Back leads there too.
    BackHandler(onBack = onBack)
    val context = LocalContext.current
    var may by remember { mutableStateOf(WifiName.mayRead(context)) }
    var always by remember { mutableStateOf(WifiName.mayReadAlways(context)) }
    var current by remember { mutableStateOf<String?>(null) }
    var types by remember { mutableStateOf(false) }
    var refused by remember { mutableStateOf(false) }

    fun look() {
        may = WifiName.mayRead(context)
        always = WifiName.mayReadAlways(context)
        current = WifiName.now(context)
        // What the sync waits for may be known from now on.
        ferry.device.reportNow()
    }
    LifecycleResumeEffect(Unit) {
        look()
        onPauseOrDispose {}
    }
    val ask =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
            look()
            refused = !may
        }
    val askAlways =
        rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) {
            look()
            refused = !always
        }

    fun add(name: String) {
        if (name !in names) onChange(names + name)
    }

    fun openSettings() =
        context.startActivity(
            Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", context.packageName, null)),
        )
    Scaffold(topBar = {
        TopAppBar(
            title = { Text(stringResource(R.string.wifi_title)) },
            navigationIcon = { BackButton(onBack, inner = true) },
        )
    }) { padding ->
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("wifi-names"),
        ) {
            SectionTitle(R.string.wifi_networks)
            for (name in names) {
                Row(
                    title = name,
                    icon = R.drawable.ic_wifi,
                    trailing = { SymbolButton(R.drawable.ic_delete, R.string.remove) { onChange(names - name) } },
                )
            }
            current?.takeIf { it !in names }?.let { here ->
                Row(
                    title = stringResource(R.string.wifi_add_this, here),
                    icon = R.drawable.ic_add_circle,
                    onClick = { add(here) },
                )
            }
            Row(
                title = stringResource(R.string.wifi_add_name),
                icon = R.drawable.ic_edit,
                onClick = { types = true },
            )
            Note(stringResource(if (names.isEmpty()) R.string.wifi_any_note else R.string.wifi_some_note))
            SectionTitle(R.string.wifi_reading)
            Row(
                title = stringResource(R.string.wifi_allow),
                icon = R.drawable.ic_wifi,
                detail =
                    when {
                        !may -> stringResource(R.string.wifi_allow_why)
                        current == null -> stringResource(R.string.wifi_allowed_none)
                        else -> stringResource(R.string.wifi_allowed, current.orEmpty())
                    },
                onClick =
                    if (may) {
                        null
                    } else {
                        {
                            if (refused) {
                                openSettings()
                            } else {
                                ask.launch(
                                    arrayOf(ACCESS_FINE_LOCATION, ACCESS_COARSE_LOCATION),
                                )
                            }
                        }
                    },
            )
            if (may) {
                Row(
                    title = stringResource(R.string.wifi_always),
                    icon = R.drawable.ic_schedule,
                    detail = stringResource(if (always) R.string.wifi_always_on else R.string.wifi_always_why),
                    onClick =
                        if (always) {
                            null
                        } else {
                            { if (refused) openSettings() else askAlways.launch(ACCESS_BACKGROUND_LOCATION) }
                        },
                )
            }
            Note(stringResource(R.string.wifi_private))
        }
    }
    if (types) {
        NameDialog(
            stringResource(R.string.wifi_add_name),
            stringResource(R.string.wifi_add),
            onDismiss = { types = false },
            label = R.string.wifi_name,
            onName = ::add,
        )
    }
}
