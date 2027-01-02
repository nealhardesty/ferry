package com.roadwaffle.ferry.ui.connections

import android.os.Build
import androidx.annotation.StringRes
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.text.input.TextFieldState
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedSecureTextField
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SegmentedButton
import androidx.compose.material3.SegmentedButtonDefaults
import androidx.compose.material3.SingleChoiceSegmentedButtonRow
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.editableText
import androidx.compose.ui.semantics.inputText
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.viewmodel.compose.viewModel
import com.roadwaffle.ferry.R
import com.roadwaffle.ferry.runtime.Ferry
import com.roadwaffle.ferry.runtime.FoundServer
import com.roadwaffle.ferry.ui.common.BackButton
import com.roadwaffle.ferry.ui.common.CertificateDialog
import com.roadwaffle.ferry.ui.common.CertificateFacts
import com.roadwaffle.ferry.ui.common.ConfirmDialog
import com.roadwaffle.ferry.ui.common.Note
import com.roadwaffle.ferry.ui.common.Row
import com.roadwaffle.ferry.ui.common.SectionTitle
import com.roadwaffle.ferry.ui.common.needsAsking
import com.roadwaffle.ferry.ui.common.openFilesAccess
import com.roadwaffle.ferry.ui.common.rememberLocalNetwork
import com.roadwaffle.ferry.ui.help.HelpLink
import com.roadwaffle.ferry.ui.help.HelpTopic
import com.roadwaffle.ferry.ui.syncs.Toggle
import com.roadwaffle.ferry.ui.wide.readable
import kotlinx.coroutines.launch
import uniffi.ferry_ffi.ConnectionKind
import uniffi.ferry_ffi.ConnectionRecord
import uniffi.ferry_ffi.SmbSignIn

/** What can be added: this phone's files, a server, or an account. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AddLocationScreen(
    ferry: Ferry,
    onBack: () -> Unit,
    onKind: (ConnectionKind) -> Unit,
    onVault: () -> Unit,
    onExistingVault: () -> Unit,
    onRepository: () -> Unit,
    onFound: (FoundServer) -> Unit,
) {
    val places by ferry.places.state.collectAsStateWithLifecycle()
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val hasPhone = places.listed.any(ferry.places::isWholePhone)
    val usePhone: () -> Unit = {
        if (places.storageAllowed) {
            scope.launch { runCatching { ferry.places.phone() }.onSuccess { onBack() } }
        } else {
            context.openFilesAccess()
        }
    }
    Scaffold(
        topBar = {
            TopAppBar(title = { Text(stringResource(R.string.add_title)) }, navigationIcon = { BackButton(onBack) })
        },
    ) { padding ->
        Column(Modifier.padding(padding).verticalScroll(rememberScrollState()).padding(readable())) {
            SectionTitle(R.string.add_on_phone)
            Row(
                title = stringResource(if (places.storageAllowed) R.string.add_on_phone else R.string.home_allow_title),
                icon = R.drawable.ic_smartphone,
                detail =
                    stringResource(
                        when {
                            !places.storageAllowed -> R.string.home_allow_body
                            hasPhone -> R.string.add_phone_done
                            else -> R.string.add_phone_body
                        },
                    ),
                onClick = if (places.storageAllowed && hasPhone) null else usePhone,
            )
            // They add themselves: here are only those that were taken out of Ferry.
            val there = places.known.map { it.path }.toSet()
            places.volumes.filter { places.storageAllowed && it.root.path !in there }.forEach { card ->
                Row(
                    title = card.name,
                    icon = if (card.isUsb) R.drawable.ic_usb else R.drawable.ic_sd_card,
                    detail = stringResource(R.string.card_add_body),
                    onClick = { scope.launch { runCatching { ferry.places.card(card) }.onSuccess { onBack() } } },
                )
            }
            SectionTitle(R.string.add_servers)
            KindRow(R.string.kind_smb, R.string.kind_smb_body, R.drawable.ic_dns) { onKind(ConnectionKind.SMB) }
            KindRow(R.string.kind_webdav, R.string.kind_webdav_body, R.drawable.ic_cloud) {
                onKind(ConnectionKind.WEB_DAV)
            }
            KindRow(R.string.kind_s3, R.string.kind_s3_body, R.drawable.ic_cloud) { onKind(ConnectionKind.S3) }
            KindRow(R.string.kind_drive, R.string.kind_drive_body, R.drawable.ic_cloud) {
                onKind(ConnectionKind.GOOGLE_DRIVE)
            }
            // Below what is always there, so that nothing moves from under a finger when a server answers.
            FoundServers(onFound)
            SectionTitle(R.string.git_repositories)
            KindRow(R.string.git_repository, R.string.git_repository_note, R.drawable.ic_fork_right, onRepository)
            SectionTitle(R.string.vaults)
            KindRow(R.string.vault_new, R.string.vault_new_note, R.drawable.ic_lock, onVault)
            KindRow(R.string.vault_add, R.string.vault_add_note, R.drawable.ic_folder_open, onExistingVault)
            HelpLink(HelpTopic.CONNECTIONS)
        }
    }
}

@Composable
private fun KindRow(
    @StringRes title: Int,
    @StringRes detail: Int,
    icon: Int,
    onClick: (() -> Unit)?,
) = Row(stringResource(title), icon, detail = stringResource(detail), onClick = onClick)

/** Where a server or an account is described, tried, and added. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ConnectionFormScreen(
    ferry: Ferry,
    kindName: String,
    onBack: () -> Unit,
    /** The connection that is changed, instead of adding one. */
    editing: ConnectionRecord? = null,
    oneShare: Boolean = false,
    /** A server found on the network, which the form begins with. */
    found: FoundServer? = null,
    onAdded: (Long) -> Unit,
) {
    val kind = ConnectionKind.valueOf(kindName)
    val model = viewModel { ConnectionFormModel(ferry.core, kind, editing, oneShare, found) }
    val state by model.state.collectAsStateWithLifecycle()
    val form = state.form
    val context = LocalContext.current
    val withLocalNetwork = rememberLocalNetwork()
    state.certificate?.let { asked ->
        CertificateDialog(asked.host, asked.certificate, asked.before, model::answerCertificate)
    }
    state.inTheOpen?.let { job ->
        ConfirmDialog(
            stringResource(R.string.form_http_title),
            stringResource(R.string.form_http_body),
            stringResource(R.string.form_http_go),
            destructive = true,
            onDismiss = model::keepPrivate,
        ) { model.sendInTheOpen(job) }
    }
    Scaffold(
        topBar = {
            TopAppBar(
                title = {
                    Text(
                        editing?.name ?: stringResource(
                            when (kind) {
                                ConnectionKind.SMB -> R.string.form_smb
                                ConnectionKind.WEB_DAV -> R.string.form_webdav
                                else -> R.string.form_s3
                            },
                        ),
                    )
                },
                navigationIcon = { BackButton(onBack) },
            )
        },
    ) { padding ->
        Column(
            Modifier
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(readable())
                .testTag("form"),
        ) {
            when (kind) {
                ConnectionKind.SMB -> {
                    SmbFields(
                        state,
                        state.report
                            ?.shares
                            .orEmpty()
                            .map { it.name },
                        model::change,
                    )
                }

                ConnectionKind.WEB_DAV -> {
                    WebDavFields(form, model::change)
                    form.pinned?.let { TrustedCertificate(it, model::forgetCertificate) }
                }

                else -> {
                    S3Fields(form, model::change)
                }
            }
            SectionTitle(R.string.form_in_ferry)
            Field(R.string.form_name, form.name, placeholder = form.suggestedName()) {
                model.change { f ->
                    f.copy(name = it)
                }
            }
            if (editing == null) {
                Field(R.string.form_folder, form.folder) { model.change { f -> f.copy(folder = it) } }
                Note(stringResource(R.string.form_folder_body))
            }

            ReportRows(state.report.takeIf { state.isCurrent }, state.problem)
            TailscaleAfterTest(ferry, listOf(form.host, form.url, form.endpoint), state.problem?.code)
            if (state.problem != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.CINNAMON_BUN &&
                needsAsking(context)
            ) {
                Note(stringResource(R.string.local_denied), color = MaterialTheme.colorScheme.error)
            }
            if (state.problem?.code == SHARES_NOT_LISTED && form.allShares && state.canChangeShares) {
                OutlinedButton(
                    { model.change { it.copy(allShares = false) } },
                    Modifier.padding(horizontal = 16.dp),
                ) { Text(stringResource(R.string.connection_one_share)) }
            }
            Column(
                Modifier.fillMaxWidth().padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val ready = form.missing() == null && !state.busy
                val named = editing == null || !form.needsShare
                Button(
                    onClick = {
                        if (editing == null) withLocalNetwork { model.add(onAdded) } else model.save(onBack)
                    },
                    modifier = Modifier.fillMaxWidth().testTag("add"),
                    enabled = ready && named,
                ) {
                    if (state.busy) {
                        CircularProgressIndicator(Modifier.size(18.dp), strokeWidth = 2.dp)
                    } else {
                        Text(stringResource(if (editing == null) R.string.add else R.string.save))
                    }
                }
                OutlinedButton(
                    onClick = { if (state.testing) model.stopTest() else withLocalNetwork(model::test) },
                    modifier = Modifier.fillMaxWidth(),
                    enabled = ready || state.testing,
                ) { Text(stringResource(if (state.testing) R.string.stop else R.string.form_test)) }
                if (editing == null && state.canSaveForLater) {
                    OutlinedButton(
                        onClick = { model.saveForLater(onAdded) },
                        modifier = Modifier.fillMaxWidth().testTag("save-later"),
                    ) { Text(stringResource(R.string.form_save_later)) }
                }
                Note(
                    stringResource(
                        form.missing() ?: when {
                            form.needsShare && state.isCurrent && state.report?.ok == true -> R.string.form_choose_share
                            form.needsShare -> R.string.form_find_share
                            editing == null -> R.string.form_untested
                            else -> R.string.form_keeps_secret
                        },
                    ),
                )
            }
            HelpLink(
                HelpTopic.CONNECTIONS,
                at =
                    when (kind) {
                        ConnectionKind.SMB -> "a-nas-or-a-computer"
                        ConnectionKind.WEB_DAV -> "webdav-and-nextcloud"
                        else -> "s3-buckets"
                    },
            )
        }
    }
}

/** The certificate Ferry holds this server to, and the way to look at the server's again. */
@Composable
private fun TrustedCertificate(
    fingerprint: String,
    onForget: () -> Unit,
) {
    Row(
        title = stringResource(R.string.certificate_trusted),
        icon = R.drawable.ic_lock,
        detail = CertificateFacts.lines(CertificateFacts.shown(fingerprint)),
    )
    TextButton(onForget, Modifier.padding(horizontal = 8.dp)) { Text(stringResource(R.string.certificate_forget)) }
    Note(stringResource(R.string.certificate_trusted_note))
}

@Composable
private fun SmbFields(
    state: ConnectionFormState,
    offered: List<String>,
    change: ((ConnectionForm) -> ConnectionForm) -> Unit,
) {
    val form = state.form
    val free = state.canChangeShares
    SectionTitle(R.string.form_server)
    Field(R.string.form_address, form.host, KeyboardType.Uri) { change { f -> f.copy(host = it) } }
    Field(R.string.form_away, form.awayHost, KeyboardType.Uri) { change { f -> f.copy(awayHost = it) } }
    Note(stringResource(R.string.form_away_body))
    Field(R.string.form_port, form.port, KeyboardType.Number) { change { f -> f.copy(port = it) } }
    SectionTitle(R.string.form_sign_in)
    Choice(
        listOf(
            SmbSignIn.ACCOUNT to R.string.form_account,
            SmbSignIn.GUEST to R.string.form_guest,
            SmbSignIn.ANONYMOUS to R.string.form_nobody,
        ),
        form.signIn,
    ) { change { f -> f.copy(signIn = it) } }
    when (form.signIn) {
        SmbSignIn.GUEST -> {
            Note(stringResource(R.string.form_guest_body))
        }

        SmbSignIn.ANONYMOUS -> {
            Note(stringResource(R.string.form_nobody_body))
        }

        else -> {}
    }
    if (form.signIn == SmbSignIn.ACCOUNT) {
        Field(R.string.form_user, form.user) { change { f -> f.copy(user = it) } }
        PasswordField(R.string.form_password, form.password) { change { f -> f.copy(password = it) } }
        Field(R.string.form_domain, form.domain) { change { f -> f.copy(domain = it) } }
    }
    SectionTitle(R.string.form_shares)
    Choice(listOf(true to R.string.form_all_shares, false to R.string.form_one_share), form.allShares, free) {
        change { f -> f.copy(allShares = it) }
    }
    if (!form.allShares) {
        Field(R.string.form_share, form.share, enabled = free) { change { f -> f.copy(share = it) } }
        // What the server listed when it was last tried.
        if (free) {
            offered.forEach { name ->
                Row(name, R.drawable.ic_folder_shared, onClick = { change { f -> f.copy(share = name) } })
            }
        }
    }
    Note(
        stringResource(
            state.sharesUse?.words
                ?: if (form.allShares) R.string.form_all_shares_body else R.string.form_one_share_body,
        ),
    )
}

@Composable
private fun WebDavFields(
    form: ConnectionForm,
    change: ((ConnectionForm) -> ConnectionForm) -> Unit,
) {
    SectionTitle(R.string.form_server)
    Field(R.string.form_address, form.url, KeyboardType.Uri) { change { f -> f.copy(url = it) } }
    Note(stringResource(R.string.form_dav_body))
    SectionTitle(R.string.form_sign_in)
    Field(R.string.form_user, form.user) { change { f -> f.copy(user = it) } }
    PasswordField(R.string.form_password, form.password) { change { f -> f.copy(password = it) } }
    if (form.isInTheOpen()) Note(stringResource(R.string.form_http), color = MaterialTheme.colorScheme.error)
}

@Composable
private fun S3Fields(
    form: ConnectionForm,
    change: ((ConnectionForm) -> ConnectionForm) -> Unit,
) {
    SectionTitle(R.string.form_server)
    Field(R.string.form_endpoint, form.endpoint, KeyboardType.Uri) { change { f -> f.copy(endpoint = it) } }
    Note(stringResource(R.string.form_endpoint_body))
    Field(R.string.form_region, form.region) { change { f -> f.copy(region = it) } }
    Field(R.string.form_bucket, form.bucket) { change { f -> f.copy(bucket = it) } }
    Field(R.string.form_prefix, form.prefix) { change { f -> f.copy(prefix = it) } }
    Note(stringResource(R.string.form_prefix_body))
    Toggle(
        R.string.form_bucket_in_host,
        R.string.form_bucket_in_host_body,
        R.drawable.ic_dns,
        form.isBucketInHost,
    ) { change { f -> f.copy(bucketInHost = it) } }
    SectionTitle(R.string.form_sign_in)
    Field(R.string.form_access_key, form.user) { change { f -> f.copy(user = it) } }
    PasswordField(R.string.form_secret_key, form.password) { change { f -> f.copy(password = it) } }
}

/** Addresses and names are typed as they are: nothing corrects or capitalises them. */
@Composable
private fun Field(
    @StringRes label: Int,
    value: String,
    type: KeyboardType = KeyboardType.Text,
    placeholder: String = "",
    enabled: Boolean = true,
    onChange: (String) -> Unit,
) = OutlinedTextField(
    value = value,
    enabled = enabled,
    onValueChange = onChange,
    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
    label = { Text(stringResource(label)) },
    placeholder = if (placeholder.isEmpty()) null else ({ Text(placeholder) }),
    keyboardOptions =
        KeyboardOptions(
            capitalization = KeyboardCapitalization.None,
            autoCorrectEnabled = false,
            keyboardType = type,
            imeAction = ImeAction.Next,
        ),
    singleLine = true,
)

/**
 * Compose hides a password on the screen and hands it as it is to every
 * accessibility service. What is reported here is bullets, one for each
 * character, as Android's own password fields do: these semantics are the outer ones,
 * so they win. Autofill is given its value separately and still works.
 */
@Composable
internal fun PasswordField(
    @StringRes label: Int,
    value: String,
    onChange: (String) -> Unit,
) {
    // Held in memory only: a saved state would leave the app with the password in it.
    val typed = remember { TextFieldState(value) }
    val change by rememberUpdatedState(onChange)
    LaunchedEffect(typed) { snapshotFlow { typed.text.toString() }.collect { change(it) } }
    OutlinedSecureTextField(
        state = typed,
        modifier =
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).semantics {
                val bullets = AnnotatedString("\u2022".repeat(typed.text.length))
                inputText = bullets
                editableText = bullets
            },
        label = { Text(stringResource(label)) },
    )
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
private fun <T> Choice(
    options: List<Pair<T, Int>>,
    chosen: T,
    enabled: Boolean = true,
    onChoose: (T) -> Unit,
) = SingleChoiceSegmentedButtonRow(
    // As tall as the one whose words take two lines.
    Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp).height(IntrinsicSize.Min),
) {
    options.forEachIndexed { index, (value, words) ->
        SegmentedButton(
            selected = value == chosen,
            onClick = { onChoose(value) },
            shape = SegmentedButtonDefaults.itemShape(index, options.size),
            modifier = Modifier.fillMaxHeight(),
            enabled = enabled,
            // Three leave no room for a check mark beside the words; the filled one is the chosen one.
            icon = { if (options.size < 3) SegmentedButtonDefaults.Icon(value == chosen) },
        ) { Text(stringResource(words), textAlign = TextAlign.Center) }
    }
}
