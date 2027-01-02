package com.roadwaffle.ferry.ui.welcome

import androidx.activity.compose.BackHandler
import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.requiredSize
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalFocusManager
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Destination
import com.roadwaffle.ferry.runtime.DriveClientInbox
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Inbox
import com.roadwaffle.ferry.runtime.Keys
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.FolderRoute
import com.roadwaffle.ferry.ui.common.Symbol
import com.roadwaffle.ferry.ui.common.hasRoomForDrawing
import com.roadwaffle.ferry.ui.common.openFilesAccess

/**
 * Whether Welcome comes before everything else. Whoever opened Ferry for something, such as a file shared to it,
 * gets that first, and Welcome the next time.
 */
@Composable
internal fun isWelcome(ferry: Ferry): Boolean {
    val due by ferry.welcome.due.collectAsStateWithLifecycle()
    val goes by Destination.pending.collectAsStateWithLifecycle()
    val shared by Inbox.pending.collectAsStateWithLifecycle()
    val coming by Inbox.coming.collectAsStateWithLifecycle()
    val client by DriveClientInbox.pending.collectAsStateWithLifecycle()
    var passed by rememberSaveable { mutableStateOf(false) }
    val busy = goes != null || shared.isNotEmpty() || coming > 0 || client != null
    LaunchedEffect(busy) { if (busy) passed = true }
    return due && !busy && !passed
}

/** What Ferry is, a name for this device, and its files, each of which can be passed over (SPEC §22.3). */
@Composable
internal fun WelcomeScreen(
    ferry: Ferry,
    /** Opens what was chosen at the end; `null` is Browse. */
    onDone: (Any?) -> Unit,
) {
    var step by rememberSaveable { mutableIntStateOf(0) }
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val phone = places.listed.firstOrNull().takeIf { places.storageAllowed }
    val done = { to: Any? ->
        ferry.welcome.seen()
        onDone(to)
    }
    BackHandler(step > 0) { step -= 1 }
    when (step) {
        0 -> {
            Hello(ferry, { step = 1 }) { done(null) }
        }

        1 -> {
            val context = LocalContext.current
            val allowed = places.storageAllowed
            Step(
                "welcome-files",
                primary = if (allowed) R.string.welcome_continue else null,
                onPrimary = { step = 2 },
                other = if (allowed) null else R.string.welcome_later,
                onOther = { step = 2 },
                mark = { Mark(R.drawable.ic_folder) },
                title = stringResource(R.string.welcome_files),
                line = stringResource(if (allowed) R.string.welcome_files_done else R.string.welcome_files_line),
            ) {
                if (!allowed) {
                    Choice(
                        R.drawable.ic_smartphone,
                        R.string.home_allow_title,
                        R.string.home_allow_body,
                        "welcome-allow",
                        context::openFilesAccess,
                    )
                }
                Choice(R.drawable.ic_dns, R.string.welcome_server, R.string.welcome_server_body, "welcome-server") {
                    done(AddLocationRoute)
                }
            }
        }

        else -> {
            Step(
                "welcome-done",
                primary = if (phone == null) R.string.welcome_finish else R.string.welcome_open,
                onPrimary = { done(phone?.let { FolderRoute(it.id) }) },
                other = if (phone == null) null else R.string.welcome_finish,
                onOther = { done(null) },
                mark = { Mark(R.drawable.ic_check_circle) },
                title =
                    phone?.let { stringResource(R.string.welcome_ready, it.name) }
                        ?: stringResource(R.string.welcome_set),
                line = stringResource(if (phone == null) R.string.welcome_set_body else R.string.welcome_ready_body),
            ) {
                Text(
                    stringResource(R.string.welcome_help),
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyMedium,
                    textAlign = TextAlign.Center,
                )
            }
        }
    }
}

@Composable
private fun Hello(
    ferry: Ferry,
    onNext: () -> Unit,
    onSkip: () -> Unit,
) {
    val settings by ferry.settings.state.collectAsStateWithLifecycle()
    val known = settings.text(Keys.DEVICE_NAME).orEmpty()
    // What the phone is called until somebody writes another.
    var written by rememberSaveable { mutableStateOf<String?>(null) }
    val focus = LocalFocusManager.current
    val next = {
        written?.trim()?.takeIf { it.isNotEmpty() && it != known }?.let { name ->
            ferry.launch { ferry.settings.setText(Keys.DEVICE_NAME, name) }
        }
        onNext()
    }
    Step(
        "welcome-hello",
        primary = R.string.welcome_start,
        onPrimary = next,
        other = R.string.welcome_skip,
        onOther = onSkip,
        mark = {
            Box(
                Modifier
                    .size(96.dp)
                    .clip(RoundedCornerShape(22.dp))
                    .background(colorResource(R.color.launcher_background)),
                Alignment.Center,
            ) {
                // An icon's foreground has room around it, which the system cuts off.
                Image(painterResource(R.drawable.ic_launcher_foreground), null, Modifier.requiredSize(138.dp))
            }
        },
        title = stringResource(R.string.welcome_title),
        line = stringResource(R.string.welcome_line),
    ) {
        Point(R.drawable.ic_folder, R.string.welcome_browse, R.string.welcome_browse_body)
        Point(R.drawable.ic_lock, R.string.welcome_private, R.string.welcome_private_body)
        Point(R.drawable.ic_visibility_off, R.string.welcome_nothing, R.string.welcome_nothing_body)
        OutlinedTextField(
            written ?: known,
            { written = it },
            Modifier.fillMaxWidth().testTag("welcome-name"),
            label = { Text(stringResource(R.string.device_name)) },
            supportingText = { Text(stringResource(R.string.welcome_name_body)) },
            singleLine = true,
            keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { focus.clearFocus() }),
        )
    }
}

/** One step: what it says scrolls when it must, and its buttons are always in sight. */
@Composable
private fun Step(
    tag: String,
    @StringRes primary: Int?,
    onPrimary: () -> Unit,
    @StringRes other: Int?,
    onOther: () -> Unit,
    mark: @Composable () -> Unit,
    title: String,
    line: String,
    content: @Composable () -> Unit,
) = Column(
    Modifier
        .fillMaxSize()
        .safeDrawingPadding()
        .imePadding()
        .testTag(tag),
    horizontalAlignment = Alignment.CenterHorizontally,
) {
    Box(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()), Alignment.TopCenter) {
        Column(
            Modifier.widthIn(max = WIDE).fillMaxWidth().padding(horizontal = 24.dp, vertical = 24.dp),
            Arrangement.spacedBy(20.dp),
            Alignment.CenterHorizontally,
        ) {
            if (hasRoomForDrawing()) mark()
            Column(Modifier, Arrangement.spacedBy(8.dp), Alignment.CenterHorizontally) {
                Text(
                    title,
                    Modifier.semantics { heading() },
                    style = MaterialTheme.typography.headlineMedium,
                    textAlign = TextAlign.Center,
                )
                Text(
                    line,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    style = MaterialTheme.typography.bodyLarge,
                    textAlign = TextAlign.Center,
                )
            }
            content()
        }
    }
    Row(
        Modifier.widthIn(max = WIDE).fillMaxWidth().padding(horizontal = 24.dp, vertical = 12.dp),
        Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
        Alignment.CenterVertically,
    ) {
        if (other != null) {
            TextButton(onOther, if (primary == null) Modifier.fillMaxWidth() else Modifier) {
                Text(stringResource(other), textAlign = TextAlign.Center)
            }
        }
        if (primary != null) {
            Button(onPrimary, Modifier.weight(1f)) { Text(stringResource(primary), textAlign = TextAlign.Center) }
        }
    }
}

private val WIDE = 520.dp

@Composable
private fun Mark(
    @DrawableRes icon: Int,
) = Surface(shape = CircleShape, color = MaterialTheme.colorScheme.primaryContainer) {
    Symbol(
        icon,
        Modifier.padding(20.dp).size(40.dp),
        tint = MaterialTheme.colorScheme.onPrimaryContainer,
    )
}

@Composable
private fun Point(
    @DrawableRes icon: Int,
    @StringRes title: Int,
    @StringRes body: Int,
) = Row(Modifier.fillMaxWidth().semantics(mergeDescendants = true) {}, Arrangement.spacedBy(16.dp)) {
    Symbol(icon, tint = MaterialTheme.colorScheme.primary)
    Words(title, body)
}

@Composable
private fun Words(
    @StringRes title: Int,
    @StringRes body: Int,
) = Column(Modifier, Arrangement.spacedBy(2.dp)) {
    Text(stringResource(title), style = MaterialTheme.typography.titleMedium)
    Text(
        stringResource(body),
        color = MaterialTheme.colorScheme.onSurfaceVariant,
        style = MaterialTheme.typography.bodyMedium,
    )
}

@Composable
private fun Choice(
    @DrawableRes icon: Int,
    @StringRes title: Int,
    @StringRes body: Int,
    tag: String,
    onClick: () -> Unit,
) = Surface(
    onClick,
    Modifier.fillMaxWidth().testTag(tag),
    shape = RoundedCornerShape(16.dp),
    color = MaterialTheme.colorScheme.surfaceContainerHigh,
) {
    Row(Modifier.padding(16.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
        Symbol(icon, tint = MaterialTheme.colorScheme.primary)
        Words(title, body)
    }
}
