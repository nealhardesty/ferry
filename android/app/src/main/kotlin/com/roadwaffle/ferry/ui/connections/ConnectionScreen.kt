package com.roadwaffle.ferry.ui.connections

import android.content.Context
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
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
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.Removing
import com.roadwaffle.ferry.ui.ConnectionRoute
import com.roadwaffle.ferry.ui.browse.icon
import com.roadwaffle.ferry.ui.browse.words
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.CertificateFacts
import com.roadwaffle.ferry.ui.common.EmptyState
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.Waiting
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.places.RemovalDialog
import com.roadwaffle.ferry.ui.wide.LocalNavigator
import com.roadwaffle.ferry.ui.wide.readable
import com.roadwaffle.ferry.words.Problem
import com.roadwaffle.ferry.words.ago
import com.roadwaffle.ferry.words.isCancelled
import com.roadwaffle.ferry.words.problem
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.ConnectionReport
import uniffi.ferry_ffi.ConnectionSettings
import uniffi.ferry_ffi.ConnectionState
import uniffi.ferry_ffi.ConnectionTestRun
import uniffi.ferry_ffi.SmbSignIn

/** What is wrong with it, or `null` when nothing is. */
@Composable
fun ConnectionRecord.stateWords(): String? =
    when (state) {
        ConnectionState.UNREACHABLE -> {
            stringResource(if (stateCode == TAILSCALE_OFF) R.string.state_tailscale else R.string.state_unreachable)
        }

        ConnectionState.NEEDS_SIGN_IN -> {
            stringResource(R.string.state_sign_in)
        }

        else -> {
            null
        }
    }

/** What One Share gets around: the server does not list its shares. */
internal const val SHARES_NOT_LISTED = "store.permission.shares_not_listed"

/** One connection: how it stands, what it is, a test, and the way to change it or sign in again (SPEC §16.2). */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConnectionScreen(
    ferry: Ferry,
    id: Long,
    onBack: () -> Unit,
    onEdit: (ConnectionRecord, oneShare: Boolean) -> Unit,
    onOpen: (Long) -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val record = places.connections[id]
    val scope = rememberCoroutineScope()
    var tests by remember { mutableStateOf(false) }
    var problem by remember { mutableStateOf<Problem?>(null) }
    var report by remember { mutableStateOf<ConnectionReport?>(null) }
    var run by remember { mutableStateOf<ConnectionTestRun?>(null) }
    var removing by remember { mutableStateOf<Removing?>(null) }

    fun test() {
        if (tests) return
        tests = true
        scope.launch {
            try {
                report = null
                problem = null
                val started = ferry.core.testConnection(id)
                run = started
                val found = started.wait()
                report = found
                problem = found.failure?.let { if (record == null) it.problem() else it.problem(record.kind) }
            } catch (error: Exception) {
                if (error is CancellationException) throw error
                problem = error.problem().takeIf { !error.isCancelled() }
            } finally {
                run = null
                tests = false
            }
            ferry.places.reload()
        }
    }
    val withLocalNetwork = rememberLocalNetwork()
    Scaffold(
        topBar = {
            TopAppBar(title = { Text(record?.name.orEmpty()) }, navigationIcon = { BackButton(onBack) })
        },
    ) { padding ->
        if (record == null) {
            if (places.loaded) {
                EmptyState(
                    R.drawable.ic_dns,
                    stringResource(R.string.connection_gone),
                    null,
                    Modifier.padding(padding),
                )
            } else {
                Waiting(Modifier.padding(padding))
            }
            return@Scaffold
        }
        // Changed since it was last looked at here: whether it works now is the next question.
        var seen by rememberSaveable { mutableStateOf(record.updatedMs) }
        val scroll = rememberScrollState()
        LaunchedEffect(record.updatedMs) {
            if (seen != record.updatedMs) {
                seen = record.updatedMs
                problem = null
                withLocalNetwork(::test)
                // The answer stands at the top, and Edit, which led here, far below it.
                scroll.animateScrollTo(0)
            }
        }
        Column(
            Modifier
                .padding(padding)
                .verticalScroll(scroll)
                .padding(readable())
                .testTag("connection"),
        ) {
            Standing(record)
            if (record.state == ConnectionState.NEEDS_SIGN_IN) {
                Button({ onEdit(record, false) }, Modifier.padding(horizontal = 16.dp).testTag("sign-in")) {
                    Text(stringResource(R.string.connection_sign_in))
                }
            }
            ReportRows(report, problem)
            CheckCertificate(ferry, id, problem?.code ?: record.stateCode) { test() }
            TailscaleRows(ferry, record)
            if (problem?.code == SHARES_NOT_LISTED) {
                OutlinedButton({ onEdit(record, true) }, Modifier.padding(horizontal = 16.dp)) {
                    Text(stringResource(R.string.connection_one_share))
                }
            }
            OutlinedButton(
                { if (tests) run?.cancel() else withLocalNetwork(::test) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
            ) {
                if (tests) CircularProgressIndicator(Modifier.padding(end = 8.dp).size(18.dp), strokeWidth = 2.dp)
                Text(stringResource(if (tests) R.string.stop else R.string.form_test))
            }
            Shares(record, report, tests) { withLocalNetwork(::test) }
            SectionTitle(R.string.connection_settings)
            record.lines(LocalContext.current).forEach { (title, value) ->
                Row(title, R.drawable.ic_info, detail = value)
            }
            Row(
                stringResource(R.string.connection_edit),
                R.drawable.ic_edit,
                onClick = { onEdit(record, false) },
            )
            SectionTitle(R.string.connection_locations)
            val on = places.all.filter { it.connectionId == id && !it.hidden }
            if (on.isEmpty()) Note(stringResource(R.string.connection_no_locations))
            on.forEach { location -> Row(location.name, location.icon(places), onClick = { onOpen(location.id) }) }
            OutlinedButton(
                { removing = Removing.Connection(id) },
                Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 16.dp).testTag("connection-remove"),
            ) { Text(stringResource(R.string.connection_remove), color = MaterialTheme.colorScheme.error) }
        }
    }
    RemovalDialog(ferry, removing, { removing = null }, onRemoved = onBack)
}

/** What an SMB server offers this account. Asking is a test, which lists them on its way. */
@Composable
private fun Shares(
    record: ConnectionRecord,
    report: ConnectionReport?,
    busy: Boolean,
    onList: () -> Unit,
) {
    if (record.kind != ConnectionKind.SMB) return
    SectionTitle(R.string.connection_shares_title)
    if (report?.ok != true) {
        Row(
            stringResource(R.string.connection_shares_list),
            R.drawable.ic_list,
            onClick = if (busy) null else onList,
        )
        return
    }
    if (report.shares.isEmpty()) Note(stringResource(R.string.connection_shares_none))
    report.shares.forEach { Row(it.name, R.drawable.ic_folder_shared, detail = it.comment.ifEmpty { null }) }
}

@Composable
private fun Standing(record: ConnectionRecord) {
    val wrong = record.stateWords()
    val last = record.lastSuccessMs
    Row(
        title = record.kind.words(),
        icon = if (wrong == null) R.drawable.ic_dns else R.drawable.ic_warning,
        detail =
            if (wrong != null) {
                last?.let { "$wrong\n${stringResource(R.string.connection_last, ago(LocalContext.current, it))}" }
                    ?: wrong
            } else if (record.state == ConnectionState.OK && last != null) {
                stringResource(R.string.connection_connected, ago(LocalContext.current, last))
            } else {
                stringResource(R.string.connection_unknown)
            },
        detailColor =
            if (wrong == null) MaterialTheme.colorScheme.onSurfaceVariant else MaterialTheme.colorScheme.error,
    )
}

/** What it is set to, as names and values. The password is never among them, only whether there is one. */
internal fun ConnectionRecord.lines(context: Context): List<Pair<String, String>> {
    val words = { id: Int -> context.getString(id) }
    val rows =
        when (val settings = settings) {
            is ConnectionSettings.Smb -> {
                val smb = settings.smb
                listOf(
                    R.string.form_address to smb.host,
                    R.string.form_away to smb.awayHost,
                    R.string.form_port to smb.port.toString().takeIf { it != "445" },
                    R.string.form_shares to smb.share.ifEmpty { words(R.string.form_all_shares) },
                    R.string.connection_as to
                        when (smb.signIn) {
                            SmbSignIn.ACCOUNT -> smb.user.orEmpty()
                            SmbSignIn.GUEST -> words(R.string.form_guest)
                            SmbSignIn.ANONYMOUS -> words(R.string.form_nobody_long)
                        },
                )
            }

            is ConnectionSettings.WebDav -> {
                val dav = settings.webdav
                listOf(
                    R.string.form_address to dav.url,
                    R.string.connection_as to dav.user,
                    R.string.certificate_trusted to
                        dav.pinnedCertificate?.let { CertificateFacts.lines(CertificateFacts.shown(it)) },
                )
            }

            is ConnectionSettings.S3 -> {
                val s3 = settings.s3
                listOf(
                    R.string.form_bucket to s3.bucket,
                    R.string.form_endpoint to s3.endpoint,
                    R.string.form_region to s3.region,
                    R.string.form_prefix to s3.prefix,
                    R.string.form_access_key to s3.accessKeyId,
                )
            }

            is ConnectionSettings.Ssh -> {
                val ssh = settings.ssh
                listOf(
                    R.string.form_address to ssh.host,
                    R.string.form_away to ssh.awayHost,
                    R.string.form_port to ssh.port.toString().takeIf { it != "22" },
                    R.string.connection_as to ssh.user,
                )
            }

            is ConnectionSettings.GoogleDrive -> {
                return emptyList()
            }
        }
    val password = words(if (hasSecret) R.string.connection_kept else R.string.connection_no_password)
    return (rows + (R.string.connection_password to password))
        .mapNotNull { (title, value) -> value?.ifEmpty { null }?.let { words(title) to it } }
}

/** The form of a connection that is there. */
@Composable
fun ConnectionEditScreen(
    ferry: Ferry,
    id: Long,
    oneShare: Boolean,
    onBack: () -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    // As it was when the form was opened: what happens to it meanwhile does not change what is typed.
    val record = remember(id, places.loaded) { places.connections[id] }
    if (record == null) return Waiting()
    ConnectionFormScreen(ferry, record.kind.name, onBack, record, oneShare) {}
}

/** The way out of a refused sign-in, under the words that say so. */
@Composable
fun SignInAgain(
    ferry: Ferry,
    locationId: Long,
    /** Also for a Drive, where nothing else offers it. */
    drive: Boolean = false,
) {
    val nav = LocalNavigator.current
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val connection = places.connections[places.location(locationId)?.connectionId] ?: return
    // In a folder the folder's own failure says so.
    if (drive) CheckCertificate(ferry, connection.id, connection.stateCode) {}
    if (connection.state != ConnectionState.NEEDS_SIGN_IN) return
    if (connection.kind == ConnectionKind.GOOGLE_DRIVE && !drive) return
    Button({ nav.navigate(ConnectionRoute(connection.id)) }, Modifier.padding(horizontal = 16.dp)) {
        Text(stringResource(R.string.connection_sign_in))
    }
}
