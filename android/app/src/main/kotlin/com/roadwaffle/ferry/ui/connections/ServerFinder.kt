package com.roadwaffle.ferry.ui.connections

import android.os.Build
import androidx.compose.foundation.layout.size
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.LocalLifecycleOwner
import androidx.lifecycle.repeatOnLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.FoundServer
import com.roadwaffle.ferry.runtime.NetworkDiscovery
import com.roadwaffle.ferry.runtime.ServerDiscovery
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.needsAsking
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/** How long nothing may answer before a sentence says what can be done without. */
private const val PATIENCE_MS = 6_000L

/**
 * The file servers that announce themselves on this network (SPEC §8.3). Android looks at once where that needs no
 * permission; where it does, the person asks for it first, and the one permission is the one a server needs anyway.
 */
@Composable
fun FoundServers(onChoose: (FoundServer) -> Unit) {
    val context = LocalContext.current
    val owner = LocalLifecycleOwner.current
    val discovery = remember<ServerDiscovery> { NetworkDiscovery(context.applicationContext) }
    val withLocalNetwork = rememberLocalNetwork()
    var refused by remember { mutableStateOf(false) }
    var looks by remember { mutableStateOf(!needsAsking(context)) }
    var found by remember { mutableStateOf(emptyList<FoundServer>()) }
    var quiet by remember { mutableStateOf(false) }
    // Allowed in Android's settings meanwhile, which does not end Ferry.
    var visits by remember { mutableIntStateOf(0) }
    LifecycleResumeEffect(Unit) {
        visits += 1
        onPauseOrDispose {}
    }
    LaunchedEffect(visits) {
        if (!needsAsking(context)) {
            looks = true
            refused = false
        }
    }
    LaunchedEffect(looks) {
        if (!looks) return@LaunchedEffect
        owner.repeatOnLifecycle(Lifecycle.State.STARTED) {
            launch {
                delay(PATIENCE_MS)
                quiet = true
            }
            discovery.servers().collect { found = it }
        }
    }
    SectionTitle(R.string.find_title)
    if (!looks) {
        Row(
            title = stringResource(R.string.find_look),
            icon = R.drawable.ic_wifi,
            modifier = Modifier.testTag("find-servers"),
            detail = stringResource(R.string.find_why),
            onClick = {
                withLocalNetwork {
                    looks = !needsAsking(context)
                    refused = !looks
                }
            },
        )
        if (refused && Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN) {
            Note(stringResource(R.string.local_denied), color = MaterialTheme.colorScheme.error)
        }
        return
    }
    if (found.isEmpty()) {
        Row(
            title = stringResource(R.string.find_looking),
            icon = R.drawable.ic_wifi,
            leading = { CircularProgressIndicator(Modifier.size(24.dp), strokeWidth = 2.dp) },
        )
        if (quiet) Note(stringResource(R.string.find_quiet))
    }
    found.forEach { server ->
        Row(
            title = server.name,
            icon = R.drawable.ic_dns,
            modifier = Modifier.testTag("found-server"),
            detail = if (server.port == SMB_PORT) server.address else "${server.address}:${server.port}",
            onClick = { onChoose(server) },
        )
    }
}

private const val SMB_PORT = 445

/** The form with the server in it. A name that was typed stays. */
internal fun ConnectionForm.at(server: FoundServer): ConnectionForm =
    copy(
        host = server.address,
        port = server.port.toString(),
        name = name.ifBlank { server.name },
    )
