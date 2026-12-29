package com.roadwaffle.ferry.ui.drive

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.pluralStringResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.core.net.toUri
import androidx.lifecycle.ViewModel
import androidx.lifecycle.compose.LifecycleResumeEffect
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewModelScope
import androidx.lifecycle.viewmodel.compose.viewModel
import androidx.navigation.NavGraphBuilder
import androidx.navigation.toRoute
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.DriveSignIns
import com.roadwaffle.ferry.runtime.DriveStage
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.quietly
import com.roadwaffle.ferry.ui.AddLocationRoute
import com.roadwaffle.ferry.ui.DriveAccountRoute
import com.roadwaffle.ferry.ui.DriveSetupRoute
import com.roadwaffle.ferry.ui.FolderRoute
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.ProblemRow
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.wide.Navigator
import com.roadwaffle.ferry.ui.wide.composable
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.asFerry
import com.roadwaffle.ferry.words.bytes
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.flow.map
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.AccountRecord
import uniffi.ferry_ffi.AccountState
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.CoreInterface
import uniffi.ferry_ffi.DriveAccountInfo

/** The two screens of Google Drive. */
fun NavGraphBuilder.driveScreens(
    ferry: Ferry,
    nav: Navigator,
) {
    composable<DriveSetupRoute> {
        DriveSetupScreen(ferry, onBack = { nav.popBackStack() }) { location ->
            // Back to where adding began, then into what was added.
            if (!nav.popBackStack(AddLocationRoute, inclusive = true)) nav.popBackStack()
            nav.navigate(FolderRoute(location))
        }
    }
    composable<DriveAccountRoute> { entry ->
        DriveAccountScreen(ferry, entry.toRoute<DriveAccountRoute>().connectionId) { nav.popBackStack() }
    }
}

data class DriveAccountScreenState(
    val loaded: Boolean = false,
    val connection: ConnectionRecord? = null,
    val account: AccountRecord? = null,
    val info: DriveAccountInfo? = null,
    val locations: Int = 0,
    val working: Boolean = false,
    val problem: Problem? = null,
)

/** The Google account behind a Drive connection (SPEC §8.5): who it is, how full it is, and signing in or out. */
class DriveAccountModel(
    private val core: CoreInterface,
    private val drive: DriveSignIns,
    private val connectionId: Long,
) : ViewModel() {
    private val mutableState = MutableStateFlow(DriveAccountScreenState())
    val state: StateFlow<DriveAccountScreenState> = mutableState.asStateFlow()

    init {
        viewModelScope.launch {
            // Again after a sign-in that began here has ended.
            drive.state
                .map { it.busy }
                .distinctUntilChanged()
                .collect { if (!it) load(asks = true) }
        }
    }

    private suspend fun load(asks: Boolean) {
        quietly { read() }
        val account = state.value.account
        if (!asks || account?.state != AccountState.OK) return
        // Being offline is not a refusal, and changes nothing.
        quietly {
            if (core.driveNeedsSignIn(account.id)) {
                read()
            } else {
                val info = core.driveAccountInfo(account.id)
                mutableState.update { it.copy(info = info) }
            }
        }
    }

    private suspend fun read() {
        val connection = core.connections().firstOrNull { it.id == connectionId }
        val account = drive.accounts().firstOrNull { it.id == connection?.accountId }
        val locations = core.locations().count { it.connectionId == connectionId && !it.hidden }
        mutableState.update {
            it.copy(loaded = true, connection = connection, account = account, locations = locations)
        }
    }

    fun signIn(open: (String) -> Boolean) {
        val account = state.value.account ?: return
        viewModelScope.launch {
            val page = drive.start("", account.id) ?: return@launch
            if (!open(page)) drive.noBrowser()
        }
    }

    fun signOut() {
        val account = state.value.account ?: return
        work {
            mutableState.update { it.copy(info = null) }
            try {
                core.driveSignOut(account.id)
            } catch (error: Exception) {
                if (error.isCancelled()) throw error
                val code = error.asFerry().detail().code
                val problem = Problem(R.string.drive_out_here, R.string.drive_out_here_advice, code)
                mutableState.update { it.copy(problem = problem) }
            }
            load(asks = false)
        }
    }

    fun disconnect(done: () -> Unit) {
        val connection = state.value.connection ?: return
        work {
            drive.disconnect(connection)
            done()
        }
    }

    private fun work(job: suspend () -> Unit) {
        if (state.value.working) return
        mutableState.update { it.copy(working = true, problem = null) }
        viewModelScope.launch {
            try {
                job()
            } catch (error: Exception) {
                if (!error.isCancelled()) mutableState.update { it.copy(problem = error.problem()) }
            } finally {
                mutableState.update { it.copy(working = false) }
            }
        }
    }

    override fun onCleared() = drive.cancel()
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DriveAccountScreen(
    ferry: Ferry,
    connectionId: Long,
    onBack: () -> Unit,
) {
    val context = LocalContext.current
    val model = viewModel { DriveAccountModel(ferry.core, ferry.drive, connectionId) }
    val state by model.state.collectAsStateWithLifecycle()
    val signIn by ferry.drive.state.collectAsStateWithLifecycle()
    var signsOut by remember { mutableStateOf(false) }
    var removes by remember { mutableStateOf(false) }
    LifecycleResumeEffect(Unit) {
        ferry.drive.cameBack()
        onPauseOrDispose {}
    }
    Scaffold(
        topBar = {
            TopAppBar(title = { Text(stringResource(R.string.drive_account)) }, navigationIcon = { BackButton(onBack) })
        },
    ) { padding ->
        if (!state.loaded) return@Scaffold Waiting(Modifier.padding(padding))
        val account = state.account
        val busy = state.working || signIn.busy || signIn.stage == DriveStage.WAITING
        val needs = account != null && account.state != AccountState.OK
        Column(Modifier.padding(padding).verticalScroll(rememberScrollState()).padding(readable())) {
            SectionTitle(R.string.drive_account)
            Row(
                title =
                    state.info?.email ?: account?.login ?: account?.displayName ?: stringResource(
                        R.string.drive_nobody,
                    ),
                icon = if (needs) R.drawable.ic_error else R.drawable.ic_cloud,
                tint = if (needs) MaterialTheme.colorScheme.error else MaterialTheme.colorScheme.primary,
                detail =
                    account?.let {
                        stringResource(
                            if (needs) R.string.drive_fault_expired else R.string.drive_signed_in,
                        )
                    },
            )
            state.info?.used?.let { used ->
                val total = state.info?.total
                Row(
                    title = stringResource(R.string.drive_storage),
                    icon = R.drawable.ic_info,
                    detail =
                        if (total == null) {
                            stringResource(R.string.drive_used, bytes(context, used))
                        } else {
                            stringResource(R.string.drive_used_of, bytes(context, used), bytes(context, total))
                        },
                )
            }
            (state.problem ?: signIn.problem)?.let { ProblemRow(it) }
            if (needs) {
                Note(stringResource(R.string.drive_fault_expired_advice))
                TextButton(
                    { context.openPage(GooglePage.AUDIENCE.address.toUri()) },
                    Modifier.padding(horizontal = 8.dp),
                ) { Text(stringResource(R.string.drive_open_audience)) }
            }
            if (signIn.closed) Note(stringResource(R.string.drive_saw_error_note))
            Column(Modifier.fillMaxWidth().padding(16.dp), Arrangement.spacedBy(8.dp)) {
                if (busy) CircularProgressIndicator()
                if (needs) {
                    Button({ model.signIn(context::openSignInPage) }, Modifier.fillMaxWidth(), enabled = !busy) {
                        Text(stringResource(R.string.drive_sign_in_again))
                    }
                } else if (account != null) {
                    OutlinedButton({ signsOut = true }, Modifier.fillMaxWidth(), enabled = !busy) {
                        Text(stringResource(R.string.drive_sign_out))
                    }
                }
                OutlinedButton(
                    { removes = true },
                    Modifier.fillMaxWidth().testTag("drive-disconnect"),
                    enabled = !busy && state.connection != null,
                ) { Text(stringResource(R.string.drive_disconnect), color = MaterialTheme.colorScheme.error) }
            }
            Note(stringResource(R.string.drive_sign_out_note))
        }
    }
    if (signsOut) {
        ConfirmDialog(
            stringResource(R.string.drive_sign_out_title),
            stringResource(R.string.drive_sign_out_body),
            stringResource(R.string.drive_sign_out_confirm),
            destructive = true,
            onDismiss = { signsOut = false },
            onConfirm = model::signOut,
        )
    }
    if (removes) {
        ConfirmDialog(
            stringResource(R.string.connection_remove_title, state.connection?.name.orEmpty()),
            pluralStringResource(R.plurals.drive_disconnect_body, state.locations, state.locations),
            stringResource(R.string.remove),
            destructive = true,
            onDismiss = { removes = false },
        ) { model.disconnect(onBack) }
    }
}
