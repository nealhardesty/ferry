package com.roadwaffle.ferry.ui.connections

import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Tailnet
import com.roadwaffle.ferry.runtime.TailnetUse
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.words.waitingCode
import uniffi.ferry_ffi.ConnectionRecord

internal const val TAILSCALE_OFF = "store.unreachable.tailscale_off"

private const val TAILSCALE_APP = "com.tailscale.ipn"

/** Whether what a sync waits for is Tailscale. */
internal fun waitsForTailscale(detail: String?): Boolean =
    waitingCode(detail).let { it == "tailscale_off" || it == "no_tailscale" }

/** "Tailscale is off", and here is the way to turn it on (SPEC §8.8). Without the app, the way to get it. */
@Composable
internal fun OpenTailscale() {
    val context = LocalContext.current
    var installed by remember { mutableStateOf(true) }
    var failed by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        installed = context.tailscale() != null
        onPauseOrDispose { }
    }
    Column {
        OutlinedButton(
            {
                val to = context.tailscale() ?: Intent(Intent.ACTION_VIEW, "market://details?id=$TAILSCALE_APP".toUri())
                failed =
                    try {
                        context.startActivity(to)
                        false
                    } catch (_: ActivityNotFoundException) {
                        true
                    }
            },
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).testTag("tailscale"),
        ) { Text(stringResource(if (installed) R.string.tailscale_open else R.string.tailscale_get)) }
        if (failed) Note(stringResource(R.string.tailscale_none))
    }
}

/**
 * After a test that failed. The core says that Tailscale is off only for a connection it has, and of one that is
 * being made that nobody answers; what is missing is the same.
 */
@Composable
internal fun TailscaleAfterTest(
    ferry: Ferry,
    /** What was entered where an address goes; the fields of another kind are empty. */
    addresses: List<String>,
    code: String?,
) {
    if (code == null || !code.startsWith(UNREACHABLE)) return
    if (code != TAILSCALE_OFF) {
        val up = remember(code, addresses) { isTailscaleUp(ferry) }
        if (up || addresses.none(Tailnet::isHost)) return
        Note(stringResource(R.string.tailscale_only_off))
    }
    OpenTailscale()
}

private const val UNREACHABLE = "store.unreachable"

private fun isTailscaleUp(ferry: Ferry) =
    ferry.device
        .read()
        .tailscaleAddresses
        .any(Tailnet::isAddress)

private fun Context.tailscale(): Intent? = packageManager.getLaunchIntentForPackage(TAILSCALE_APP)

/** What a connection has to do with Tailscale: only for one that uses it. */
@Composable
internal fun TailscaleRows(
    ferry: Ferry,
    record: ConnectionRecord,
) {
    val use = remember(record.settings) { TailnetUse.of(record.settings) }
    if (use == TailnetUse.NONE) return
    var up by remember { mutableStateOf<Boolean?>(null) }
    // Connected in Tailscale's own app, and then back here.
    LifecycleResumeEffect(Unit) {
        up = isTailscaleUp(ferry)
        onPauseOrDispose { }
    }
    val isUp = up ?: return
    SectionTitle(R.string.tailscale)
    Row(
        stringResource(if (isUp) R.string.tailscale_on else R.string.state_tailscale),
        R.drawable.ic_lan,
        detail =
            stringResource(
                when {
                    use == TailnetUse.ONLY && isUp -> R.string.tailscale_only
                    use == TailnetUse.ONLY -> R.string.tailscale_only_off
                    isUp -> R.string.tailscale_away
                    else -> R.string.tailscale_away_off
                },
            ),
        detailColor = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    if (!isUp) OpenTailscale()
}
