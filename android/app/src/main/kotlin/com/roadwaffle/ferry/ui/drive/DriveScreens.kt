package com.roadwaffle.ferry.ui.drive

import android.content.ActivityNotFoundException
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.browser.customtabs.CustomTabsIntent
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ListItem
import androidx.compose.material3.ListItemDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.RadioButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavController
import androidx.navigation.NavDestination.Companion.hasRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.AppSignature
import com.roadwaffle.ferry.runtime.DriveClientInbox
import com.roadwaffle.ferry.runtime.DriveStage
import com.roadwaffle.ferry.runtime.DriveState
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.GoogleClientId
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.DriveAccountRoute
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.wide.readable
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.AccountState

/** Opens the wizard when a client ID came from outside, or an answer of Google's found no screen waiting for it. */
@Composable
fun DriveArrivals(
    ferry: Ferry,
    nav: NavController,
    open: () -> Unit,
) {
    val given by DriveClientInbox.pending.collectAsStateWithLifecycle()
    LaunchedEffect(given) { if (given != null) open() }
    val answered by ferry.drive.answered.collectAsStateWithLifecycle()
    LaunchedEffect(answered) {
        if (!answered) return@LaunchedEffect
        ferry.drive.answered.value = false
        // An account that signs in again shows it itself.
        val at = nav.currentDestination
        if (at?.hasRoute<DriveAccountRoute>() != true && at?.hasRoute<ConnectionRoute>() != true) open()
    }
}

/** Google's sign-in page, over Ferry in the person's own browser. Whether there was one. */
internal fun Context.openSignInPage(address: String): Boolean =
    try {
        CustomTabsIntent
            .Builder()
            .setShowTitle(true)
            .setShareState(CustomTabsIntent.SHARE_STATE_OFF)
            .build()
            .launchUrl(this, address.toUri())
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

internal fun Context.openPage(address: Uri): Boolean =
    try {
        startActivity(Intent(Intent.ACTION_VIEW, address))
        true
    } catch (_: ActivityNotFoundException) {
        false
    }

/** Set Up Google Drive (SPEC §8.5): a list of steps, each with one button, ending at a Drive that was listed. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DriveSetupScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onAdded: (Long) -> Unit,
) {
    val context = LocalContext.current
    val app = remember { AppSignature.of(context) }
    Scaffold(
        topBar = {
            TopAppBar(title = { Text(stringResource(R.string.drive_title)) }, navigationIcon = { BackButton(onBack) })
        },
    ) { padding ->
        if (app == null) {
            // Android would not say who signed Ferry, and without it no client can be made.
            EmptyState(
                R.drawable.ic_error,
                stringResource(R.string.drive_unsigned),
                stringResource(R.string.drive_unsigned_advice),
                Modifier.padding(padding),
            )
            return@Scaffold
        }
        Wizard(ferry, app, Modifier.padding(padding), onAdded)
    }
}

@Composable
private fun Wizard(
    ferry: Ferry,
    app: AppSignature,
    modifier: Modifier,
    onAdded: (Long) -> Unit,
) {
    val context = LocalContext.current
    val model =
        viewModel {
            DriveWizardModel(
                ferry.drive,
                app,
                SavedTicks(context.applicationContext.getSharedPreferences("drive-wizard", Context.MODE_PRIVATE)),
            )
        }
    val state by model.state.collectAsStateWithLifecycle()
    val signIn by ferry.drive.state.collectAsStateWithLifecycle()
    val given by DriveClientInbox.pending.collectAsStateWithLifecycle()
    LaunchedEffect(given) {
        given?.let {
            DriveClientInbox.pending.value = null
            model.take(it)
        }
    }
    LifecycleResumeEffect(Unit) {
        model.cameBack()
        ferry.drive.cameBack()
        onPauseOrDispose {}
    }
    Column(
        modifier
            .imePadding()
            .verticalScroll(rememberScrollState())
            .padding(readable())
            .testTag("drive-wizard"),
    ) {
        if (state.accounts.isNotEmpty()) {
            SectionTitle(R.string.drive_accounts)
            state.accounts.forEach { account ->
                AccountRow(
                    account,
                    enabled = !signIn.busy,
                    onSignIn = { model.signInAgain(account.record, context::openSignInPage) },
                    onUse = { ferry.drive.use(account.record) },
                )
            }
        }
        Introduction(state, model::choose)
        HelpLink(HelpTopic.CONNECTIONS, words = R.string.help_drive, at = "google-drive")
        if (state.id == null || state.done.isNotEmpty()) {
            SectionTitle(R.string.drive_at_google)
            if (!app.isRelease) Note(stringResource(R.string.drive_other_key), color = MaterialTheme.colorScheme.error)
            state.steps.forEach { step -> StepRows(step, state, model) }
        }
        GiveTheId(state, signIn, model)
        SignInAndTest(ferry, state, signIn, model, onAdded)
        if (signIn.closed) Refusals(state, model)
    }
}

@Composable
private fun Introduction(
    state: DriveWizardState,
    choose: (DriveRoute) -> Unit,
) {
    var why by rememberSaveable { mutableStateOf(false) }
    Row(
        title = stringResource(R.string.drive_intro),
        icon = R.drawable.ic_cloud,
        detail = stringResource(R.string.drive_intro_note),
        lines = 4,
    )
    TextButton({ why = !why }, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.drive_why)) }
    if (why) {
        Note(stringResource(R.string.drive_why_1))
        Note(stringResource(R.string.drive_why_2))
    }
    SectionTitle(R.string.drive_whose)
    Column(Modifier.selectableGroup()) {
        DriveRoute.entries.forEach { route ->
            ListItem(
                modifier =
                    Modifier.selectable(route == state.route, role = Role.RadioButton) { choose(route) },
                leadingContent = { RadioButton(route == state.route, onClick = null) },
                supportingContent = { if (route == state.route) Text(stringResource(route.note)) },
                colors = ListItemDefaults.colors(containerColor = Color.Transparent),
            ) { Text(stringResource(route.title)) }
        }
    }
}

@Composable
private fun StepRows(
    step: DriveStep,
    state: DriveWizardState,
    model: DriveWizardModel,
) {
    val context = LocalContext.current
    val ticked = step.kind in state.done
    val open = state.current == step.kind
    Row(
        title =
            stringResource(R.string.drive_step, state.number(step.kind), state.count, stringResource(step.title)),
        icon = if (ticked) R.drawable.ic_check else R.drawable.ic_chevron_right,
        tint = if (ticked) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.onSurfaceVariant,
        detail = stringResource(if (ticked) R.string.drive_done else R.string.drive_not_done),
        modifier = Modifier.testTag("step-${step.kind.name}"),
        onClick = { model.open(step.kind) },
    )
    if (!open) return
    Column(Modifier.padding(start = 40.dp), Arrangement.spacedBy(4.dp)) {
        step.lines.forEach { Note("•  " + stringResource(it), color = MaterialTheme.colorScheme.onSurface) }
        step.caution?.let { Caution(stringResource(it)) }
        step.copies.forEach { CopyRow(it) }
        if (step.registers) Registered()
        Column(Modifier.fillMaxWidth().padding(16.dp), Arrangement.spacedBy(8.dp)) {
            Button(
                {
                    model.leaving(step.kind)
                    if (!context.openPage(step.page.address.toUri())) model.tick(step.kind, false)
                },
                Modifier.fillMaxWidth(),
            ) { Text(stringResource(R.string.drive_open_page)) }
            OutlinedButton({ model.tick(step.kind, !ticked) }, Modifier.fillMaxWidth()) {
                Text(stringResource(if (ticked) R.string.drive_untick else R.string.drive_tick))
            }
        }
    }
}

@Composable
private fun Caution(text: String) =
    Row(title = text, icon = R.drawable.ic_warning, tint = MaterialTheme.colorScheme.error, lines = Int.MAX_VALUE)

/** Google takes one copy of an app in one project only. Said before the page is opened, and what to do about it. */
@Composable
private fun Registered() {
    var open by rememberSaveable { mutableStateOf(false) }
    TextButton({ open = !open }, Modifier.padding(horizontal = 4.dp)) { Text(stringResource(R.string.drive_taken)) }
    if (open) {
        Note(stringResource(R.string.drive_taken_1))
        Note(stringResource(R.string.drive_taken_2))
        Note(stringResource(R.string.drive_taken_3))
    }
}

/** Something to paste into Google's form. */
@Composable
private fun CopyRow(copy: DriveCopy) {
    val context = LocalContext.current
    var copied by remember { mutableStateOf(false) }
    val label = stringResource(copy.label)
    ListItem(
        modifier =
            Modifier.clickable {
                context.clipboard().setPrimaryClip(ClipData.newPlainText(label, copy.value))
                copied = true
            },
        overlineContent = { Text(label) },
        trailingContent = {
            Text(
                stringResource(if (copied) R.string.drive_copied else R.string.drive_copy),
                color = MaterialTheme.colorScheme.primary,
            )
        },
        colors = ListItemDefaults.colors(containerColor = Color.Transparent),
    ) { Text(copy.value, fontFamily = FontFamily.Monospace, style = MaterialTheme.typography.bodyMedium) }
}

private fun Context.clipboard() = getSystemService(ClipboardManager::class.java)

@Composable
private fun GiveTheId(
    state: DriveWizardState,
    signIn: DriveState,
    model: DriveWizardModel,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val picker =
        rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
            if (uri == null) return@rememberLauncherForActivityResult
            scope.launch {
                val text = DriveClientInbox.read(context, uri).orEmpty()
                model.take(GoogleClientId.read(text), R.string.drive_nothing_in_file)
            }
        }
    SectionTitle(stringResource(R.string.drive_step_give, state.steps.size + 1, state.count))
    val id = state.id
    if (id != null) {
        Row(
            title = stringResource(R.string.drive_has_id),
            icon = R.drawable.ic_check,
            tint = MaterialTheme.colorScheme.primary,
            detail = id.masked + "\n" + stringResource(R.string.drive_project_number, id.projectNumber),
            modifier = Modifier.testTag("drive-id"),
        )
        TextButton(model::forget, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.drive_other_id)) }
        return
    }
    if (signIn.stage == DriveStage.CONNECTED) {
        // Ferry was ended behind the browser. The ID is with the account now, and nothing is asked for.
        Row(
            title = stringResource(R.string.drive_has_id),
            icon = R.drawable.ic_check,
            tint = MaterialTheme.colorScheme.primary,
        )
        return
    }
    Column(Modifier.fillMaxWidth().padding(horizontal = 16.dp), Arrangement.spacedBy(8.dp)) {
        OutlinedButton({
            val clip = context.clipboard().primaryClip
            val text =
                if (clip == null ||
                    clip.itemCount == 0
                ) {
                    ""
                } else {
                    clip.getItemAt(0).coerceToText(context).toString()
                }
            model.take(GoogleClientId.read(text))
        }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.drive_paste)) }
        OutlinedButton({
            try {
                picker.launch(arrayOf("*/*"))
            } catch (_: ActivityNotFoundException) {
                model.take(GoogleClientId.Read.Nothing, R.string.drive_nothing_in_file)
            }
        }, Modifier.fillMaxWidth()) { Text(stringResource(R.string.drive_choose_file)) }
        OutlinedTextField(
            value = state.typed,
            onValueChange = model::type,
            modifier = Modifier.fillMaxWidth().testTag("drive-id-field"),
            label = { Text(stringResource(R.string.drive_id)) },
            keyboardOptions =
                KeyboardOptions(
                    capitalization = KeyboardCapitalization.None,
                    autoCorrectEnabled = false,
                    keyboardType = KeyboardType.Uri,
                    imeAction = ImeAction.Done,
                ),
            keyboardActions = KeyboardActions(onDone = { model.typed() }),
            trailingIcon = {
                if (state.typed.isNotBlank()) TextButton(model::typed) { Text(stringResource(R.string.drive_use_id)) }
            },
            maxLines = 3,
        )
    }
    state.refused?.let {
        Note(stringResource(it), Modifier.testTag("drive-refused"), color = MaterialTheme.colorScheme.error)
    }
    Note(stringResource(R.string.drive_give_note))
}

@Composable
private fun SectionTitle(text: String) =
    Text(
        text,
        Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, top = 20.dp, bottom = 4.dp),
        color = MaterialTheme.colorScheme.primary,
        style = MaterialTheme.typography.titleSmall,
    )

@Composable
private fun SignInAndTest(
    ferry: Ferry,
    state: DriveWizardState,
    signIn: DriveState,
    model: DriveWizardModel,
    onAdded: (Long) -> Unit,
) {
    val context = LocalContext.current
    SectionTitle(stringResource(R.string.drive_step_test, state.count, state.count))
    val location = signIn.location
    if (signIn.stage == DriveStage.CONNECTED && location != null) {
        Row(
            title = stringResource(R.string.drive_connected),
            icon = R.drawable.ic_check,
            tint = MaterialTheme.colorScheme.primary,
            detail = pluralStringResource(R.plurals.drive_connected_note, signIn.items, signIn.items),
            modifier = Modifier.testTag("drive-connected"),
        )
        if (state.route == DriveRoute.SEVERAL && DriveStepKind.PUBLISH !in state.done) {
            Caution(stringResource(R.string.drive_expires, state.number(DriveStepKind.PUBLISH)))
        }
        // Set up on another day: Ferry cannot see whether it was published.
        if (state.route == DriveRoute.HAS_PROJECT) Caution(stringResource(R.string.drive_expires_project))
        Button({ onAdded(location) }, Modifier.fillMaxWidth().padding(16.dp)) {
            Text(stringResource(R.string.drive_finish))
        }
        return
    }
    Column(Modifier.fillMaxWidth().padding(16.dp), Arrangement.spacedBy(8.dp)) {
        if (location != null) {
            // Signed in and added; only the listing is in doubt.
            Button(ferry.drive::testAgain, Modifier.fillMaxWidth(), enabled = !signIn.busy) {
                Busy(signIn.busy, R.string.drive_test_again)
            }
            OutlinedButton({ onAdded(location) }, Modifier.fillMaxWidth()) {
                Text(stringResource(R.string.drive_untested))
            }
        } else {
            Button(
                { model.signIn(context::openSignInPage) },
                Modifier.fillMaxWidth().testTag("drive-sign-in"),
                enabled = state.id != null && !signIn.busy,
            ) { Busy(signIn.busy, R.string.drive_sign_in) }
        }
    }
    signIn.stage.words()?.let { Note(stringResource(it)) }
    signIn.problem?.let { ProblemRow(it) }
    signIn.fault?.step?.let { BackToStep(it, state, model) }
    if (signIn.stage == DriveStage.IDLE && location == null) Note(stringResource(R.string.drive_sign_in_note))
}

@Composable
private fun Busy(
    busy: Boolean,
    words: Int,
) = if (busy) CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp) else Text(stringResource(words))

private fun DriveStage.words(): Int? =
    when (this) {
        DriveStage.WAITING, DriveStage.SIGNING_IN -> R.string.drive_stage_signing
        DriveStage.ADDING -> R.string.drive_stage_adding
        DriveStage.LISTING -> R.string.drive_stage_listing
        DriveStage.IDLE, DriveStage.CONNECTED -> null
    }

@Composable
private fun BackToStep(
    kind: DriveStepKind,
    state: DriveWizardState,
    model: DriveWizardModel,
) {
    val step = state.steps.meant(kind) ?: return
    TextButton({ model.tick(step.kind, false) }, Modifier.padding(horizontal = 8.dp)) {
        Text(stringResource(R.string.drive_back_to, stringResource(step.title)))
    }
}

/** What only the person saw. */
@Composable
private fun Refusals(
    state: DriveWizardState,
    model: DriveWizardModel,
) {
    SectionTitle(R.string.drive_saw_error)
    Note(stringResource(R.string.drive_saw_error_note))
    DriveRefusal.entries.forEach { refusal ->
        ListItem(
            supportingContent = { Text(stringResource(refusal.means)) },
            colors = ListItemDefaults.colors(containerColor = Color.Transparent),
        ) { Text(stringResource(refusal.says), fontWeight = FontWeight.Medium) }
        refusal.step?.let { BackToStep(it, state, model) }
    }
}

/** One Google account: whether its sign-in still works, and what can be done about it. */
@Composable
private fun AccountRow(
    account: DriveAccount,
    enabled: Boolean,
    onSignIn: () -> Unit,
    onUse: () -> Unit,
) {
    val ok = account.record.state == AccountState.OK
    Row(
        title = account.record.login ?: account.record.displayName,
        icon = if (ok) R.drawable.ic_check else R.drawable.ic_error,
        tint = if (ok) MaterialTheme.colorScheme.primary else MaterialTheme.colorScheme.error,
        detail = stringResource(if (ok) R.string.drive_signed_in else R.string.state_sign_in),
    )
    if (!ok) {
        TextButton(onSignIn, Modifier.padding(horizontal = 8.dp), enabled) {
            Text(stringResource(R.string.drive_sign_in_again))
        }
    } else if (!account.hasDrive) {
        TextButton(onUse, Modifier.padding(horizontal = 8.dp), enabled) { Text(stringResource(R.string.drive_use)) }
    }
}
